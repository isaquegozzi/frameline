use std::cell::RefCell;
use std::io::Cursor;
use std::mem::size_of;
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
use ashpd::desktop::{PersistMode, ResponseError};
use frameline_core::{MonitorGeometry, TelemetryEvent};
use libspa::buffer::DataType;
use libspa::buffer::meta::{MetaCursor, MetaHeader, MetaHeaderFlags};
use libspa::param::ParamType;
use libspa::param::format::{FormatProperties, MediaSubtype, MediaType};
use libspa::param::format_utils;
use libspa::param::video::{VideoFormat, VideoInfoRaw};
use libspa::pod::serialize::PodSerializer;
use libspa::pod::{ChoiceValue, Object, Pod, Property, Value};
use libspa::utils::{Choice, ChoiceEnum, ChoiceFlags, Direction, Fraction, Id, Rectangle, SpaTypes};
use pipewire as pw;
use pipewire::context::ContextRc;
use pipewire::main_loop::MainLoopRc;
use pipewire::properties::properties;
use pipewire::stream::{StreamBox, StreamFlags, StreamState};
use tracing::{debug, info, warn};

use crate::{hyprland_ipc, optional_evdev, token_store};
use crate::{
    CaptureBackend, CaptureConfig, CaptureCursorStrategy, CaptureError, CaptureResult,
    CaptureSourceInfo, CaptureSourceKind, CapturedFrame, CropRegion, PortalProbeReport,
};

pub const CURSOR_MODE_HIDDEN: u32 = 1;
pub const CURSOR_MODE_EMBEDDED: u32 = 2;
pub const CURSOR_MODE_METADATA: u32 = 4;

/// Pure 3-tier cursor acquisition strategy selector (see ADR-001).
///
/// 1. If the portal advertises `CursorMode::METADATA` (bit 4), select `PipeWireMetadata`.
/// 2. Else if Hyprland IPC is available, `CursorMode::HIDDEN` (bit 1) is advertised, and
///    `prefer_hidden` is true, select `HyprlandIpcHiddenCursor`.
/// 3. Otherwise fall back gracefully to `EmbeddedFallback`.
pub fn select_cursor_strategy(
    available_cursor_modes: u32,
    hyprland_available: bool,
    prefer_hidden: bool,
) -> CaptureCursorStrategy {
    if (available_cursor_modes & CURSOR_MODE_METADATA) != 0 {
        CaptureCursorStrategy::PipeWireMetadata
    } else if hyprland_available
        && (available_cursor_modes & CURSOR_MODE_HIDDEN) != 0
        && prefer_hidden
    {
        CaptureCursorStrategy::HyprlandIpcHiddenCursor
    } else {
        CaptureCursorStrategy::EmbeddedFallback
    }
}

/// Non-modal capability probe against `org.freedesktop.portal.ScreenCast` + Hyprland IPC.
///
/// Queries `AvailableCursorModes` and `AvailableSourceTypes` via D-Bus properties only — never
/// creates a session or triggers an interactive compositor picker dialog.
pub async fn probe_portal_async() -> Result<PortalProbeReport, CaptureError> {
    let screencast = Screencast::new()
        .await
        .map_err(|err| CaptureError::Portal(err.to_string()))?;

    let available_cursor_modes = screencast
        .available_cursor_modes()
        .await
        .map_err(|err| CaptureError::Portal(err.to_string()))?
        .bits();

    let available_source_types = screencast
        .available_source_types()
        .await
        .map_err(|err| CaptureError::Portal(err.to_string()))?
        .bits();

    let hyprland_ipc_available = hyprland_ipc::is_available();
    let monitors = if hyprland_ipc_available {
        match hyprland_ipc::query_monitors() {
            Ok(list) => list,
            Err(err) => {
                warn!("Hyprland IPC monitor enumeration failed during probe: {err}");
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };

    let supports_cursor_metadata = (available_cursor_modes & CURSOR_MODE_METADATA) != 0;
    let chosen_strategy =
        select_cursor_strategy(available_cursor_modes, hyprland_ipc_available, true);
    let input_access = optional_evdev::build_input_access_status(
        optional_evdev::evdev_access_available(),
        hyprland_ipc_available,
    );

    Ok(PortalProbeReport {
        available_cursor_modes,
        available_source_types,
        supports_cursor_metadata,
        hyprland_ipc_available,
        chosen_strategy,
        monitors,
        input_access,
    })
}

static PORTAL_RUNTIME: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();

/// Process-wide immortal Tokio runtime for `ashpd` / `zbus`.
///
/// `ashpd` caches `zbus::Connection::session()` in a process-wide `OnceCell`, spawning zbus's
/// background D-Bus socket driver onto whichever runtime runs the first call. Dropping a temporary
/// runtime after `probe()` kills that background task and deadlocks every subsequent `start()`
/// screencast call. Keeping a single 1-worker runtime alive prevents that deadlock permanently.
fn portal_runtime() -> Result<&'static tokio::runtime::Runtime, CaptureError> {
    let entry = PORTAL_RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("frameline-portal-rt")
            .enable_all()
            .build()
            .map_err(|err| err.to_string())
    });
    entry
        .as_ref()
        .map_err(|err| CaptureError::Runtime(err.clone()))
}

fn run_async_blocking<F, T>(fut: F) -> Result<T, CaptureError>
where
    F: std::future::Future<Output = Result<T, CaptureError>> + Send + 'static,
    T: Send + 'static,
{
    let rt = portal_runtime()?;
    if tokio::runtime::Handle::try_current().is_ok() {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        rt.spawn(async move {
            let _ = tx.send(fut.await);
        });
        rx.recv()
            .map_err(|_| CaptureError::Runtime("portal runtime task cancelled".into()))?
    } else {
        rt.block_on(fut)
    }
}

#[derive(Debug, Default)]
pub struct LinuxPipeWireBackend;

impl CaptureBackend for LinuxPipeWireBackend {
    fn probe(&self) -> Result<PortalProbeReport, CaptureError> {
        run_async_blocking(probe_portal_async())
    }

    fn list_sources(&self) -> Result<Vec<CaptureSourceInfo>, CaptureError> {
        if hyprland_ipc::is_available() {
            hyprland_ipc::query_monitors()
        } else {
            Ok(Vec::new())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NegotiatedPixelFormat {
    Bgra,
    Bgrx,
    Rgba,
    Rgbx,
}

impl NegotiatedPixelFormat {
    fn from_spa(fmt: VideoFormat) -> Option<Self> {
        match fmt {
            VideoFormat::BGRA => Some(Self::Bgra),
            VideoFormat::BGRx => Some(Self::Bgrx),
            VideoFormat::RGBA => Some(Self::Rgba),
            VideoFormat::RGBx => Some(Self::Rgbx),
            _ => None,
        }
    }
}

pub(crate) fn convert_video_buffer_to_rgba(
    src: &[u8],
    width: u32,
    height: u32,
    stride: usize,
    format: NegotiatedPixelFormat,
) -> Result<Vec<u8>, CaptureError> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 {
        return Err(CaptureError::UnsupportedFormat(
            "empty video frame dimensions".into(),
        ));
    }

    let row_bytes = w
        .checked_mul(4)
        .ok_or_else(|| CaptureError::UnsupportedFormat("frame width overflow".into()))?;
    if stride < row_bytes {
        return Err(CaptureError::UnsupportedFormat(format!(
            "buffer stride {stride} is smaller than row byte width {row_bytes}"
        )));
    }

    let min_required = (h - 1)
        .checked_mul(stride)
        .and_then(|v| v.checked_add(row_bytes))
        .ok_or_else(|| CaptureError::UnsupportedFormat("buffer layout overflow".into()))?;
    if src.len() < min_required {
        return Err(CaptureError::UnsupportedFormat(format!(
            "buffer too small: got {} bytes, need at least {min_required} for {width}x{height} (stride {stride})",
            src.len()
        )));
    }

    let out_len = row_bytes
        .checked_mul(h)
        .ok_or_else(|| CaptureError::UnsupportedFormat("output RGBA size overflow".into()))?;
    let mut out = vec![0u8; out_len];

    for y in 0..h {
        let src_row = &src[y * stride..y * stride + row_bytes];
        let dst_row = &mut out[y * row_bytes..(y + 1) * row_bytes];
        match format {
            NegotiatedPixelFormat::Rgba => {
                dst_row.copy_from_slice(src_row);
            }
            NegotiatedPixelFormat::Rgbx => {
                for (s, d) in src_row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
                {
                    *d = [s[0], s[1], s[2], 255];
                }
            }
            NegotiatedPixelFormat::Bgra => {
                for (s, d) in src_row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
                {
                    *d = [s[2], s[1], s[0], s[3]];
                }
            }
            NegotiatedPixelFormat::Bgrx => {
                for (s, d) in src_row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
                {
                    *d = [s[2], s[1], s[0], 255];
                }
            }
        }
    }

    Ok(out)
}

pub(crate) fn match_stream_monitor_info(
    monitors: &[CaptureSourceInfo],
    stream_pos: Option<(i32, i32)>,
    stream_size: Option<(i32, i32)>,
) -> Option<CaptureSourceInfo> {
    let size_and_orientation_matches = |m: &CaptureSourceInfo, sw: i32, sh: i32| -> bool {
        let geom = m.to_monitor_geometry();
        let (lw, lh) = geom.logical_size();
        let same_orientation = (lw >= lh) == (sw >= sh);
        if !same_orientation {
            return false;
        }
        let sw_f = f64::from(sw);
        let sh_f = f64::from(sh);
        let logical_match = (lw - sw_f).abs() <= 2.0 && (lh - sh_f).abs() <= 2.0;
        let (pw, ph) = m.oriented_physical_size();
        let physical_match = pw == sw as u32 && ph == sh as u32;
        logical_match || physical_match
    };

    // 1. Exact position + compatible size/orientation (when portal provides true desktop coordinates)
    if let Some((px, py)) = stream_pos {
        let pos_matches = |m: &&CaptureSourceInfo| {
            let pos_ok = (m.x - f64::from(px)).abs() <= 2.0 && (m.y - f64::from(py)).abs() <= 2.0;
            if !pos_ok {
                return false;
            }
            match stream_size {
                Some((sw, sh)) if sw > 0 && sh > 0 => size_and_orientation_matches(m, sw, sh),
                _ => true,
            }
        };
        if let Some(matched) = monitors.iter().find(pos_matches) {
            return Some(matched.clone());
        }
    }

    // 2. Orientation + logical/physical size match (handles XDPH reporting stream_pos=(0,0) for any monitor)
    if let Some((sw, sh)) = stream_size
        && sw > 0
        && sh > 0
    {
        if let Some(focused_match) = monitors
            .iter()
            .filter(|m| m.focused)
            .find(|m| size_and_orientation_matches(m, sw, sh))
        {
            return Some(focused_match.clone());
        }
        if let Some(any_match) = monitors
            .iter()
            .find(|m| size_and_orientation_matches(m, sw, sh))
        {
            return Some(any_match.clone());
        }
        let same_orientation_only = |m: &&CaptureSourceInfo| {
            let (lw, lh) = m.to_monitor_geometry().logical_size();
            (lw >= lh) == (sw >= sh)
        };
        if let Some(focused_orient) = monitors
            .iter()
            .filter(|m| m.focused)
            .find(same_orientation_only)
        {
            return Some(focused_orient.clone());
        }
        if let Some(any_orient) = monitors.iter().find(same_orientation_only) {
            return Some(any_orient.clone());
        }
        return None;
    }

    monitors
        .iter()
        .find(|m| m.focused)
        .or_else(|| monitors.first())
        .cloned()
}

pub(crate) fn match_stream_monitor(
    monitors: &[CaptureSourceInfo],
    stream_pos: Option<(i32, i32)>,
    stream_size: Option<(i32, i32)>,
) -> MonitorGeometry {
    if let Some(matched) = match_stream_monitor_info(monitors, stream_pos, stream_size) {
        return matched.to_monitor_geometry();
    }

    if let Some(focused) = monitors.iter().find(|m| m.focused) {
        return focused.to_monitor_geometry();
    }
    if let Some(first) = monitors.first() {
        return first.to_monitor_geometry();
    }

    let (x, y) = stream_pos.map_or((0.0, 0.0), |(px, py)| (f64::from(px), f64::from(py)));
    let (w, h) = stream_size.map_or((1920, 1080), |(sw, sh)| {
        (
            u32::try_from(sw).unwrap_or(1920),
            u32::try_from(sh).unwrap_or(1080),
        )
    });
    MonitorGeometry {
        x,
        y,
        physical_width: w.max(1),
        physical_height: h.max(1),
        scale: 1.0,
        transform: 0,
    }
}

pub(crate) fn select_portal_source_type(source_kind: CaptureSourceKind) -> SourceType {
    match source_kind {
        CaptureSourceKind::Monitor | CaptureSourceKind::Region => SourceType::MONITOR,
        CaptureSourceKind::Window => SourceType::WINDOW,
        CaptureSourceKind::Virtual => SourceType::VIRTUAL,
    }
}

pub(crate) fn compute_token_key(
    source_kind: CaptureSourceKind,
    target_monitor: Option<&str>,
) -> Option<String> {
    match source_kind {
        CaptureSourceKind::Monitor | CaptureSourceKind::Region => {
            match target_monitor.map(str::trim).filter(|s| !s.is_empty()) {
                Some(name) => Some(token_store::monitor_token_key(name)),
                None => Some("default".to_string()),
            }
        }
        CaptureSourceKind::Window | CaptureSourceKind::Virtual => None,
    }
}

pub(crate) fn resolve_portal_restore_token(
    config: &CaptureConfig,
    stored_for_key: Option<String>,
) -> Option<String> {
    if !matches!(
        config.source_kind,
        CaptureSourceKind::Monitor | CaptureSourceKind::Region
    ) {
        return None;
    }
    if config.force_repick {
        return None;
    }
    resolve_effective_restore_token(config.restore_token.as_deref(), stored_for_key)
}

pub(crate) fn is_wrong_monitor_for_saved_token(
    used_saved_token: bool,
    expected_monitor: Option<&str>,
    monitors: &[CaptureSourceInfo],
    actual_monitor: Option<&CaptureSourceInfo>,
    stream_size: Option<(i32, i32)>,
) -> bool {
    if !used_saved_token {
        return false;
    }
    let Some(expected_name) = expected_monitor.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };

    if let Some(actual) = actual_monitor
        && actual.name != expected_name
    {
        return true;
    }

    if let (Some(expected_info), Some((sw, sh))) = (
        monitors.iter().find(|m| m.name == expected_name),
        stream_size,
    ) && sw > 0
        && sh > 0
    {
        let (ew, eh) = expected_info.oriented_physical_size();
        let expected_landscape = ew >= eh;
        let stream_landscape = sw >= sh;
        if expected_landscape != stream_landscape {
            return true;
        }
    }

    false
}

pub(crate) fn token_save_key_for_actual_monitor(
    source_kind: CaptureSourceKind,
    actual_monitor: Option<&CaptureSourceInfo>,
    target_monitor: Option<&str>,
) -> Option<String> {
    if !matches!(
        source_kind,
        CaptureSourceKind::Monitor | CaptureSourceKind::Region
    ) {
        return None;
    }
    if let Some(actual) = actual_monitor {
        return Some(token_store::monitor_token_key(&actual.name));
    }
    if target_monitor
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_none()
    {
        return Some("default".to_string());
    }
    None
}

pub(crate) fn clamp_crop_region(
    src_w: u32,
    src_h: u32,
    crop: CropRegion,
) -> Option<CropRegion> {
    if src_w < 2 || src_h < 2 {
        return None;
    }
    let mut x = crop.x.min(src_w.saturating_sub(2));
    let mut y = crop.y.min(src_h.saturating_sub(2));
    let max_w = (src_w.saturating_sub(x) & !1).max(2);
    let max_h = (src_h.saturating_sub(y) & !1).max(2);
    if x.saturating_add(max_w) > src_w {
        x = src_w.saturating_sub(max_w);
    }
    if y.saturating_add(max_h) > src_h {
        y = src_h.saturating_sub(max_h);
    }
    let width = (crop.width & !1).clamp(2, max_w);
    let height = (crop.height & !1).clamp(2, max_h);
    Some(CropRegion {
        x,
        y,
        width,
        height,
    })
}

pub(crate) fn crop_rgba_frame(
    rgba: &[u8],
    src_w: u32,
    src_h: u32,
    crop: CropRegion,
) -> Option<(u32, u32, Vec<u8>, CropRegion)> {
    let sw = src_w as usize;
    let sh = src_h as usize;
    let expected = sw.checked_mul(sh)?.checked_mul(4)?;
    if rgba.len() < expected {
        return None;
    }
    let clamped = clamp_crop_region(src_w, src_h, crop)?;
    let dst_w = clamped.width as usize;
    let dst_h = clamped.height as usize;
    let src_stride = sw * 4;
    let dst_stride = dst_w * 4;
    let x_off = (clamped.x as usize) * 4;

    let mut out = vec![0u8; dst_stride.checked_mul(dst_h)?];
    for row in 0..dst_h {
        let src_start = ((clamped.y as usize) + row) * src_stride + x_off;
        let dst_start = row * dst_stride;
        out[dst_start..dst_start + dst_stride]
            .copy_from_slice(&rgba[src_start..src_start + dst_stride]);
    }
    Some((clamped.width, clamped.height, out, clamped))
}

pub(crate) fn remap_telemetry_for_crop(
    events: &mut [TelemetryEvent],
    stream_w: u32,
    stream_h: u32,
    crop: CropRegion,
) {
    if stream_w == 0 || stream_h == 0 || crop.width == 0 || crop.height == 0 {
        return;
    }
    let u0 = f64::from(crop.x) / f64::from(stream_w);
    let v0 = f64::from(crop.y) / f64::from(stream_h);
    let uw = f64::from(crop.width) / f64::from(stream_w);
    let vh = f64::from(crop.height) / f64::from(stream_h);
    if uw <= 0.0 || vh <= 0.0 {
        return;
    }
    const EPS: f64 = 1e-5;
    for ev in events.iter_mut() {
        let nu = (f64::from(ev.x) - u0) / uw;
        let nv = (f64::from(ev.y) - v0) / vh;
        let inside = (-EPS..=1.0 + EPS).contains(&nu) && (-EPS..=1.0 + EPS).contains(&nv);
        ev.x = nu.clamp(0.0, 1.0) as f32;
        ev.y = nv.clamp(0.0, 1.0) as f32;
        ev.visible = ev.visible && inside;
    }
}

fn serialize_pod_object(obj: Object) -> Result<Vec<u8>, CaptureError> {
    let (cursor, _written) =
        PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Object(obj)).map_err(|err| {
            CaptureError::PipeWire(format!("SPA pod serialization failed: {err:?}"))
        })?;
    Ok(cursor.into_inner())
}

fn build_enum_format_pod(target_fps: u32) -> Result<Vec<u8>, CaptureError> {
    let clamped_fps = target_fps.clamp(1, 240);
    let obj = libspa::pod::object!(
        SpaTypes::ObjectParamFormat,
        ParamType::EnumFormat,
        libspa::pod::property!(FormatProperties::MediaType, Id, MediaType::Video),
        libspa::pod::property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        libspa::pod::property!(
            FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            VideoFormat::BGRA,
            VideoFormat::BGRA,
            VideoFormat::BGRx,
            VideoFormat::RGBA,
            VideoFormat::RGBx
        ),
        libspa::pod::property!(
            FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            Rectangle {
                width: 1920,
                height: 1080,
            },
            Rectangle {
                width: 1,
                height: 1,
            },
            Rectangle {
                width: 8192,
                height: 8192,
            }
        ),
        libspa::pod::property!(
            FormatProperties::VideoFramerate,
            Choice,
            Range,
            Fraction,
            Fraction {
                num: clamped_fps,
                denom: 1,
            },
            Fraction { num: 0, denom: 1 },
            Fraction {
                num: 240,
                denom: 1,
            }
        ),
    );
    serialize_pod_object(obj)
}

fn build_shm_buffers_pod() -> Result<Vec<u8>, CaptureError> {
    let data_types_mask =
        (1_i32 << DataType::MemPtr.as_raw()) | (1_i32 << DataType::MemFd.as_raw());
    let obj = Object {
        type_: SpaTypes::ObjectParamBuffers.as_raw(),
        id: ParamType::Buffers.as_raw(),
        properties: vec![
            Property::new(
                libspa::sys::SPA_PARAM_BUFFERS_buffers,
                Value::Choice(ChoiceValue::Int(Choice(
                    ChoiceFlags::empty(),
                    ChoiceEnum::Range {
                        default: 8,
                        min: 4,
                        max: 16,
                    },
                ))),
            ),
            Property::new(libspa::sys::SPA_PARAM_BUFFERS_blocks, Value::Int(1)),
            Property::new(
                libspa::sys::SPA_PARAM_BUFFERS_dataType,
                Value::Int(data_types_mask),
            ),
        ],
    };
    serialize_pod_object(obj)
}

fn build_header_meta_pod() -> Result<Vec<u8>, CaptureError> {
    let size = i32::try_from(size_of::<libspa::sys::spa_meta_header>()).unwrap_or(32);
    let obj = Object {
        type_: SpaTypes::ObjectParamMeta.as_raw(),
        id: ParamType::Meta.as_raw(),
        properties: vec![
            Property::new(
                libspa::sys::SPA_PARAM_META_type,
                Value::Id(Id(libspa::sys::SPA_META_Header)),
            ),
            Property::new(libspa::sys::SPA_PARAM_META_size, Value::Int(size)),
        ],
    };
    serialize_pod_object(obj)
}

fn build_cursor_meta_pod() -> Result<Vec<u8>, CaptureError> {
    let min_size = i32::try_from(size_of::<libspa::sys::spa_meta_cursor>()).unwrap_or(32);
    let default_size = min_size + 64 * 64 * 4 + 64;
    let max_size = min_size + 256 * 256 * 4 + 256;
    let obj = Object {
        type_: SpaTypes::ObjectParamMeta.as_raw(),
        id: ParamType::Meta.as_raw(),
        properties: vec![
            Property::new(
                libspa::sys::SPA_PARAM_META_type,
                Value::Id(Id(libspa::sys::SPA_META_Cursor)),
            ),
            Property::new(
                libspa::sys::SPA_PARAM_META_size,
                Value::Choice(ChoiceValue::Int(Choice(
                    ChoiceFlags::empty(),
                    ChoiceEnum::Range {
                        default: default_size,
                        min: min_size,
                        max: max_size,
                    },
                ))),
            ),
        ],
    };
    serialize_pod_object(obj)
}

struct NegotiatedSession {
    session: ashpd::desktop::Session<Screencast>,
    pw_fd: OwnedFd,
    node_id: u32,
    stream_pos: Option<(i32, i32)>,
    stream_size: Option<(i32, i32)>,
    restore_token: Option<String>,
    strategy: CaptureCursorStrategy,
}

pub(crate) fn resolve_effective_restore_token(
    configured: Option<&str>,
    stored: Option<String>,
) -> Option<String> {
    match configured {
        Some(token) => {
            let trimmed = token.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        }
        None => stored.and_then(|token| {
            let trimmed = token.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        }),
    }
}

fn map_portal_error(err: ashpd::Error) -> CaptureError {
    if matches!(err, ashpd::Error::Response(ResponseError::Cancelled)) {
        CaptureError::Cancelled
    } else {
        CaptureError::Portal(err.to_string())
    }
}

async fn negotiate_portal_session(
    config: &CaptureConfig,
    restore_token_to_send: Option<&str>,
) -> Result<NegotiatedSession, CaptureError> {
    let screencast = Screencast::new().await.map_err(map_portal_error)?;

    let available_cursor_modes = screencast
        .available_cursor_modes()
        .await
        .map_err(map_portal_error)?
        .bits();
    let available_source_types = screencast
        .available_source_types()
        .await
        .map_err(map_portal_error)?;

    let hyprland_available = hyprland_ipc::is_available();
    let strategy = select_cursor_strategy(
        available_cursor_modes,
        hyprland_available,
        config.prefer_hidden_cursor,
    );

    let cursor_mode = match strategy {
        CaptureCursorStrategy::PipeWireMetadata => CursorMode::METADATA,
        CaptureCursorStrategy::HyprlandIpcHiddenCursor => CursorMode::HIDDEN,
        CaptureCursorStrategy::EmbeddedFallback => CursorMode::EMBEDDED,
    };

    let desired_source = select_portal_source_type(config.source_kind);
    let selected_sources = if available_source_types.contains(desired_source) {
        desired_source
    } else {
        available_source_types
    };

    let persist_mode = match config.source_kind {
        CaptureSourceKind::Monitor | CaptureSourceKind::Region => PersistMode::ExplicitlyRevoked,
        CaptureSourceKind::Window | CaptureSourceKind::Virtual => PersistMode::DoNot,
    };

    let session = screencast
        .create_session(Default::default())
        .await
        .map_err(map_portal_error)?;

    let mut options = SelectSourcesOptions::default()
        .set_cursor_mode(cursor_mode)
        .set_sources(selected_sources)
        .set_multiple(false)
        .set_persist_mode(persist_mode);
    if matches!(
        config.source_kind,
        CaptureSourceKind::Monitor | CaptureSourceKind::Region
    ) && let Some(token) = restore_token_to_send
    {
        options = options.set_restore_token(token);
    }

    screencast
        .select_sources(&session, options)
        .await
        .map_err(map_portal_error)?
        .response()
        .map_err(map_portal_error)?;

    let streams = screencast
        .start(&session, None, Default::default())
        .await
        .map_err(map_portal_error)?
        .response()
        .map_err(map_portal_error)?;

    let restore_token = streams
        .restore_token()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(ToOwned::to_owned);
    let first_stream = streams.streams().first().ok_or(CaptureError::NoStreams)?;
    let node_id = first_stream.pipe_wire_node_id();
    let stream_pos = first_stream.position();
    let stream_size = first_stream.size();

    let pw_fd = screencast
        .open_pipe_wire_remote(&session, Default::default())
        .await
        .map_err(map_portal_error)?;

    info!(
        node_id,
        source_kind = ?config.source_kind,
        ?strategy,
        ?stream_pos,
        ?stream_size,
        used_token = restore_token_to_send.is_some(),
        "negotiated Wayland screencast portal session"
    );

    Ok(NegotiatedSession {
        session,
        pw_fd,
        node_id,
        stream_pos,
        stream_size,
        restore_token,
        strategy,
    })
}

async fn negotiate_verified_portal_session(
    config: &CaptureConfig,
    monitors: &[CaptureSourceInfo],
) -> Result<(NegotiatedSession, Option<CaptureSourceInfo>), CaptureError> {
    let is_monitor_like = matches!(
        config.source_kind,
        CaptureSourceKind::Monitor | CaptureSourceKind::Region
    );
    let token_key = compute_token_key(config.source_kind, config.target_monitor.as_deref());
    let stored_for_key = if config.restore_token.is_none() && !config.force_repick {
        token_key
            .as_deref()
            .and_then(token_store::load_restore_token_for)
    } else {
        None
    };
    let initial_token = resolve_portal_restore_token(config, stored_for_key);
    let used_saved_token = initial_token.is_some();

    let mut negotiated = negotiate_portal_session(config, initial_token.as_deref()).await?;
    let mut actual_monitor = if is_monitor_like {
        match_stream_monitor_info(monitors, negotiated.stream_pos, negotiated.stream_size)
    } else {
        None
    };

    // CRITICAL WRONG-MONITOR ORIENTATION GUARD:
    // If a saved token opened a different monitor or wrong orientation (e.g. expected landscape DP-1
    // but got portrait HDMI-A-1), close the session, clear the bad token, and repick ONCE without
    // any restore token so the compositor picker lets the user select the intended display.
    if is_monitor_like
        && is_wrong_monitor_for_saved_token(
            used_saved_token,
            config.target_monitor.as_deref(),
            monitors,
            actual_monitor.as_ref(),
            negotiated.stream_size,
        )
    {
        warn!(
            expected = ?config.target_monitor,
            actual = ?actual_monitor.as_ref().map(|m| m.name.as_str()),
            stream_size = ?negotiated.stream_size,
            "saved portal restore token opened wrong monitor/orientation; clearing token and re-picking once"
        );
        let _ = negotiated.session.close().await;
        if let Some(ref key) = token_key
            && let Err(err) = token_store::clear_restore_token_for(key)
        {
            warn!(key = %key, error = %err, "failed clearing mismatched restore token");
        }
        negotiated = negotiate_portal_session(config, None).await?;
        actual_monitor =
            match_stream_monitor_info(monitors, negotiated.stream_pos, negotiated.stream_size);
    }

    // Persist returned restore_token strictly under the ACTUAL monitor's key (never for Window,
    // and never saving one monitor's token under another monitor's key).
    if let Some(ref token) = negotiated.restore_token
        && let Some(save_key) = token_save_key_for_actual_monitor(
            config.source_kind,
            actual_monitor.as_ref(),
            config.target_monitor.as_deref(),
        )
        && let Err(err) = token_store::save_restore_token_for(&save_key, token)
    {
        warn!(key = %save_key, error = %err, "failed persisting screencast restore token");
    }

    Ok((negotiated, actual_monitor))
}

struct SharedCaptureState {
    video_info: VideoInfoRaw,
    pixel_format: Option<NegotiatedPixelFormat>,
    width: u32,
    height: u32,
    output_width: u32,
    output_height: u32,
    applied_crop: Option<CropRegion>,
    matched_monitor: Option<String>,
    framerate: Fraction,
    frame_count: u64,
    first_pts_anchor: Option<(u64, u64)>,
    meta_cursor_events: Vec<TelemetryEvent>,
    error: Option<CaptureError>,
    finished: bool,
}

struct StreamUserData<F> {
    shared: Rc<RefCell<SharedCaptureState>>,
    on_frame: F,
    mainloop: MainLoopRc,
    strategy: CaptureCursorStrategy,
    source_kind: CaptureSourceKind,
    monitors: Vec<CaptureSourceInfo>,
    stream_pos: Option<(i32, i32)>,
    crop_region: Option<CropRegion>,
    origin: Instant,
    duration_limit_ns: Option<u64>,
    stop_flag: Arc<AtomicBool>,
}

fn elapsed_ns(origin: Instant) -> u64 {
    u64::try_from(origin.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

/// Runs a complete blocking Wayland screencast capture session via `ashpd` + PipeWire.
///
/// Negotiates the optimal cursor strategy (`PipeWireMetadata`, `HyprlandIpcHiddenCursor`, or
/// `EmbeddedFallback`), attaches to the PipeWire node, converts incoming frames to tightly packed
/// RGBA, streams each frame to `on_frame`, and stops cleanly on `stop_flag` or
/// `config.duration_sec`.
pub fn capture_screencast_blocking<F>(
    config: CaptureConfig,
    stop_flag: Arc<AtomicBool>,
    on_frame: F,
) -> Result<CaptureResult, CaptureError>
where
    F: FnMut(CapturedFrame) -> Result<(), CaptureError> + Send + 'static,
{
    if stop_flag.load(Ordering::Acquire) {
        return Err(CaptureError::Cancelled);
    }

    if config.capture_system_audio || config.capture_mic {
        debug!(
            system_audio = config.capture_system_audio,
            mic = config.capture_mic,
            "audio capture requested; video capture session initialized"
        );
    }

    let monitors = if hyprland_ipc::is_available() {
        hyprland_ipc::query_monitors().unwrap_or_default()
    } else {
        Vec::new()
    };

    let stop_for_portal = Arc::clone(&stop_flag);
    let config_for_portal = config.clone();
    let monitors_for_portal = monitors.clone();
    let (negotiated, actual_monitor) = run_async_blocking(async move {
        let stop_fut = async move {
            while !stop_for_portal.load(Ordering::Acquire) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::select! {
            res = negotiate_verified_portal_session(&config_for_portal, &monitors_for_portal) => res,
            () = stop_fut => Err(CaptureError::Cancelled),
        }
    })?;
    let NegotiatedSession {
        session,
        pw_fd,
        node_id,
        stream_pos,
        stream_size,
        restore_token,
        strategy,
    } = negotiated;

    let actual_monitor_name = actual_monitor.as_ref().map(|m| m.name.clone());

    let capture_origin = Instant::now();
    let duration_limit_ns = config
        .duration_sec
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(|d| (d * 1_000_000_000.0) as u64);

    let tracker_stop = Arc::new(AtomicBool::new(false));
    let cursor_tracker = if strategy == CaptureCursorStrategy::HyprlandIpcHiddenCursor {
        let target_monitor_geom = actual_monitor
            .as_ref()
            .map(CaptureSourceInfo::to_monitor_geometry)
            .unwrap_or_else(|| match_stream_monitor(&monitors, stream_pos, stream_size));
        Some(hyprland_ipc::spawn_cursor_tracker(
            target_monitor_geom,
            120,
            capture_origin,
            Arc::clone(&tracker_stop),
        ))
    } else {
        None
    };

    let shared = Rc::new(RefCell::new(SharedCaptureState {
        video_info: VideoInfoRaw::new(),
        pixel_format: None,
        width: 0,
        height: 0,
        output_width: 0,
        output_height: 0,
        applied_crop: None,
        matched_monitor: actual_monitor_name.clone(),
        framerate: Fraction { num: 0, denom: 0 },
        frame_count: 0,
        first_pts_anchor: None,
        meta_cursor_events: Vec::new(),
        error: None,
        finished: false,
    }));

    let run_pipewire_result: Result<(), CaptureError> = (|| {
        pw::init();

        let mainloop = MainLoopRc::new(None)
            .map_err(|err| CaptureError::PipeWire(format!("MainLoop::new failed: {err}")))?;
        let context = ContextRc::new(&mainloop, None)
            .map_err(|err| CaptureError::PipeWire(format!("Context::new failed: {err}")))?;
        let core = context
            .connect_fd_rc(pw_fd, None)
            .map_err(|err| CaptureError::PipeWire(format!("Context::connect_fd failed: {err}")))?;

        let props = properties! {
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Screen",
        };
        let stream = StreamBox::new(&core, "frameline-capture", props)
            .map_err(|err| CaptureError::PipeWire(format!("Stream::new failed: {err}")))?;

        let user_data = StreamUserData {
            shared: Rc::clone(&shared),
            on_frame,
            mainloop: mainloop.clone(),
            strategy,
            source_kind: config.source_kind,
            monitors: monitors.clone(),
            stream_pos,
            crop_region: config.crop_region,
            origin: capture_origin,
            duration_limit_ns,
            stop_flag: Arc::clone(&stop_flag),
        };

        let _listener = stream
            .add_local_listener_with_user_data(user_data)
            .state_changed(|_stream, data, old, new| {
                debug!(?old, ?new, "PipeWire video stream state changed");
                match new {
                    StreamState::Error(msg) => {
                        if let Ok(mut state) = data.shared.try_borrow_mut() {
                            state.error = Some(CaptureError::PipeWire(msg));
                            state.finished = true;
                        }
                        data.mainloop.quit();
                    }
                    StreamState::Unconnected if old == StreamState::Streaming => {
                        if let Ok(mut state) = data.shared.try_borrow_mut() {
                            state.finished = true;
                        }
                        data.mainloop.quit();
                    }
                    _ => {}
                }
            })
            .param_changed(|stream, data, id, param| {
                let Some(param) = param else {
                    return;
                };
                if id != ParamType::Format.as_raw() {
                    return;
                }

                let Ok((media_type, media_subtype)) = format_utils::parse_format(param) else {
                    return;
                };
                if media_type != MediaType::Video || media_subtype != MediaSubtype::Raw {
                    return;
                }

                let mut info = VideoInfoRaw::new();
                if let Err(err) = info.parse(param) {
                    warn!("failed to parse negotiated VideoInfoRaw: {err:?}");
                    return;
                }

                let size = info.size();
                let fmt = info.format();
                let pixel_format = NegotiatedPixelFormat::from_spa(fmt);
                debug!(
                    width = size.width,
                    height = size.height,
                    ?fmt,
                    framerate = ?info.framerate(),
                    "negotiated PipeWire video format"
                );

                if let Ok(mut state) = data.shared.try_borrow_mut() {
                    state.video_info = info;
                    state.pixel_format = pixel_format;
                    state.width = size.width;
                    state.height = size.height;
                    state.framerate = info.framerate();
                    if state.matched_monitor.is_none()
                        && matches!(
                            data.source_kind,
                            CaptureSourceKind::Monitor | CaptureSourceKind::Region
                        )
                        && !data.monitors.is_empty()
                        && size.width > 0
                        && size.height > 0
                    {
                        state.matched_monitor = match_stream_monitor_info(
                            &data.monitors,
                            data.stream_pos,
                            Some((size.width as i32, size.height as i32)),
                        )
                        .map(|m| m.name);
                    }
                    if pixel_format.is_none() {
                        state.error = Some(CaptureError::UnsupportedFormat(format!(
                            "unsupported SPA video format: {fmt:?}"
                        )));
                        state.finished = true;
                        data.mainloop.quit();
                        return;
                    }
                }

                let mut pod_buffers: Vec<Vec<u8>> = Vec::new();
                if let Ok(buf_pod) = build_shm_buffers_pod() {
                    pod_buffers.push(buf_pod);
                }
                if let Ok(header_pod) = build_header_meta_pod() {
                    pod_buffers.push(header_pod);
                }
                if data.strategy == CaptureCursorStrategy::PipeWireMetadata
                    && let Ok(cursor_pod) = build_cursor_meta_pod()
                {
                    pod_buffers.push(cursor_pod);
                }

                let mut pod_refs: Vec<&Pod> = pod_buffers
                    .iter()
                    .filter_map(|bytes| Pod::from_bytes(bytes))
                    .collect();
                if !pod_refs.is_empty()
                    && let Err(err) = stream.update_params(&mut pod_refs)
                {
                    warn!("PipeWire stream.update_params failed: {err}");
                }
            })
            .process(|stream, data| {
                let (extracted_frame, should_stop) = {
                    let Some(mut buffer) = stream.dequeue_buffer() else {
                        return;
                    };

                    let now_ns = elapsed_ns(data.origin);

                    let (width, height, pixel_format, pts_ns, should_stop) = {
                        let Ok(mut state) = data.shared.try_borrow_mut() else {
                            return;
                        };
                        if state.finished {
                            data.mainloop.quit();
                            return;
                        }

                        let header = buffer.find_meta::<MetaHeader>();
                        let discont = header
                            .as_ref()
                            .is_some_and(|h| h.flags().contains(MetaHeaderFlags::DISCONT));
                        let pts_ns = if let Some(h) = header.filter(|h| !discont && h.pts() >= 0) {
                            let raw_pts = h.pts() as u64;
                            match state.first_pts_anchor {
                                Some((base_pts, base_origin)) if raw_pts >= base_pts => {
                                    base_origin.saturating_add(raw_pts - base_pts)
                                }
                                _ => {
                                    state.first_pts_anchor = Some((raw_pts, now_ns));
                                    now_ns
                                }
                            }
                        } else {
                            now_ns
                        };

                        if data.strategy == CaptureCursorStrategy::PipeWireMetadata
                            && state.width > 0
                            && state.height > 0
                            && let Some(cursor_meta) = buffer.find_meta::<MetaCursor>()
                            && cursor_meta.is_valid()
                        {
                            let pos = cursor_meta.position();
                            let empty_bitmap = cursor_meta
                                .bitmap()
                                .is_some_and(|b| b.size().width == 0 && b.size().height == 0);
                            let in_bounds = pos.x >= 0
                                && pos.y >= 0
                                && (pos.x as u32) <= state.width
                                && (pos.y as u32) <= state.height;
                            let visible = in_bounds && !empty_bitmap;
                            let u = (pos.x as f32 / state.width as f32).clamp(0.0, 1.0);
                            let v = (pos.y as f32 / state.height as f32).clamp(0.0, 1.0);
                            state
                                .meta_cursor_events
                                .push(TelemetryEvent::pointer_move(pts_ns, u, v, visible));
                        }

                        let stop_requested = data.stop_flag.load(Ordering::Acquire)
                            || data.duration_limit_ns.is_some_and(|limit| now_ns >= limit);

                        (
                            state.width,
                            state.height,
                            state.pixel_format,
                            pts_ns,
                            stop_requested,
                        )
                    };

                    if width == 0 || height == 0 {
                        if should_stop {
                            if let Ok(mut state) = data.shared.try_borrow_mut() {
                                state.finished = true;
                            }
                            data.mainloop.quit();
                        }
                        return;
                    }

                    let Some(pixel_format) = pixel_format else {
                        return;
                    };

                    let mut converted: Option<(CapturedFrame, Option<CropRegion>)> = None;
                    let datas = buffer.datas_mut();
                    if let Some(first_data) = datas.first_mut() {
                        let chunk_offset = first_data.chunk().offset() as usize;
                        let chunk_size = first_data.chunk().size() as usize;
                        let chunk_stride = first_data.chunk().stride();

                        if chunk_size > 0
                            && let Some(mapped) = first_data.data()
                        {
                            let end = chunk_offset.saturating_add(chunk_size).min(mapped.len());
                            if chunk_offset < end {
                                let stride = if chunk_stride > 0 {
                                    chunk_stride as usize
                                } else {
                                    (width as usize).saturating_mul(4)
                                };

                                match convert_video_buffer_to_rgba(
                                    &mapped[chunk_offset..end],
                                    width,
                                    height,
                                    stride,
                                    pixel_format,
                                ) {
                                    Ok(rgba) => {
                                        let (out_w, out_h, out_rgba, applied_crop) =
                                            if let Some(crop) = data.crop_region {
                                                match crop_rgba_frame(&rgba, width, height, crop) {
                                                    Some((cw, ch, cropped, clamped)) => {
                                                        (cw, ch, cropped, Some(clamped))
                                                    }
                                                    None => (width, height, rgba, None),
                                                }
                                            } else if (width % 2 != 0 || height % 2 != 0)
                                                && width >= 2
                                                && height >= 2
                                            {
                                                let even_crop = CropRegion {
                                                    x: 0,
                                                    y: 0,
                                                    width: width & !1,
                                                    height: height & !1,
                                                };
                                                match crop_rgba_frame(&rgba, width, height, even_crop)
                                                {
                                                    Some((cw, ch, cropped, _)) => {
                                                        (cw, ch, cropped, None)
                                                    }
                                                    None => (width, height, rgba, None),
                                                }
                                            } else {
                                                (width, height, rgba, None)
                                            };

                                        let monitor_name = data
                                            .shared
                                            .try_borrow()
                                            .ok()
                                            .and_then(|s| s.matched_monitor.clone());

                                        converted = Some((
                                            CapturedFrame {
                                                pts_ns,
                                                width: out_w,
                                                height: out_h,
                                                rgba: out_rgba,
                                                monitor_name,
                                            },
                                            applied_crop,
                                        ));
                                    }
                                    Err(err) => {
                                        debug!("skipping unconvertible PipeWire frame: {err}");
                                    }
                                }
                            }
                        }
                    }

                    // Explicitly return the SHM buffer to PipeWire BEFORE running user callbacks
                    // so xdg-desktop-portal-hyprland never runs out of buffers.
                    drop(buffer);
                    (converted, should_stop)
                };

                if let Some((frame, applied_crop)) = extracted_frame {
                    let out_w = frame.width;
                    let out_h = frame.height;
                    match (data.on_frame)(frame) {
                        Ok(()) => {
                            if let Ok(mut state) = data.shared.try_borrow_mut() {
                                state.frame_count = state.frame_count.saturating_add(1);
                                state.output_width = out_w;
                                state.output_height = out_h;
                                if applied_crop.is_some() {
                                    state.applied_crop = applied_crop;
                                }
                            }
                        }
                        Err(err) => {
                            if let Ok(mut state) = data.shared.try_borrow_mut() {
                                state.error = Some(err);
                                state.finished = true;
                            }
                            data.mainloop.quit();
                            return;
                        }
                    }
                }

                if should_stop {
                    if let Ok(mut state) = data.shared.try_borrow_mut() {
                        state.finished = true;
                    }
                    data.mainloop.quit();
                }
            })
            .register()
            .map_err(|err| CaptureError::PipeWire(format!("stream listener failed: {err}")))?;

        let format_pod_bytes = build_enum_format_pod(config.fps)?;
        let format_pod = Pod::from_bytes(&format_pod_bytes)
            .ok_or_else(|| CaptureError::PipeWire("invalid EnumFormat SPA pod".into()))?;
        let mut params = [format_pod];

        stream
            .connect(
                Direction::Input,
                Some(node_id),
                StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
                &mut params,
            )
            .map_err(|err| CaptureError::PipeWire(format!("Stream::connect failed: {err}")))?;

        // Periodic stop/duration watchdog so static screens still exit cleanly on time.
        let timer = mainloop.loop_().add_timer({
            let mainloop = mainloop.clone();
            let stop_flag = Arc::clone(&stop_flag);
            let shared = Rc::clone(&shared);
            move |_| {
                let stop_now = stop_flag.load(Ordering::Acquire)
                    || duration_limit_ns
                        .is_some_and(|limit| elapsed_ns(capture_origin) >= limit);
                if stop_now {
                    if let Ok(mut state) = shared.try_borrow_mut() {
                        state.finished = true;
                    }
                    mainloop.quit();
                }
            }
        });
        timer
            .update_timer(
                Some(Duration::from_millis(20)),
                Some(Duration::from_millis(20)),
            )
            .into_result()
            .map_err(|err| CaptureError::PipeWire(format!("watchdog timer failed: {err:?}")))?;

        mainloop.run();

        let _ = stream.disconnect();
        Ok(())
    })();

    tracker_stop.store(true, Ordering::Release);
    let hyprland_events = cursor_tracker
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();

    let _ = run_async_blocking(async move {
        let _ = session.close().await;
        Ok(())
    });

    run_pipewire_result?;

    let mut state = shared
        .try_borrow_mut()
        .map_err(|_| CaptureError::PipeWire("capture state remained borrowed".into()))?;

    if let Some(err) = state.error.take() {
        return Err(err);
    }

    let duration_ns = elapsed_ns(capture_origin);
    let fps = if state.framerate.denom > 0 && state.framerate.num > 0 {
        f64::from(state.framerate.num) / f64::from(state.framerate.denom)
    } else if duration_ns > 0 && state.frame_count > 0 {
        (state.frame_count as f64) / (duration_ns as f64 / 1_000_000_000.0)
    } else {
        f64::from(config.fps.max(1))
    };

    let mut events = match strategy {
        CaptureCursorStrategy::PipeWireMetadata => std::mem::take(&mut state.meta_cursor_events),
        CaptureCursorStrategy::HyprlandIpcHiddenCursor => hyprland_events,
        CaptureCursorStrategy::EmbeddedFallback => Vec::new(),
    };
    if let Some(clamped_crop) = state.applied_crop {
        remap_telemetry_for_crop(&mut events, state.width, state.height, clamped_crop);
    }
    events.sort_by_key(|e| e.t_ns);

    let final_width = if state.output_width > 0 {
        state.output_width
    } else {
        state.width
    };
    let final_height = if state.output_height > 0 {
        state.output_height
    } else {
        state.height
    };

    Ok(CaptureResult {
        width: final_width,
        height: final_height,
        fps,
        duration_ns,
        cursor_embedded: strategy == CaptureCursorStrategy::EmbeddedFallback,
        strategy,
        restore_token,
        frame_count: state.frame_count,
        events,
        matched_monitor: state.matched_monitor.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CaptureSourceKind;

    #[test]
    fn select_cursor_strategy_matrix() {
        // Bit 4 (Metadata) always takes priority.
        assert_eq!(
            select_cursor_strategy(CURSOR_MODE_METADATA, false, false),
            CaptureCursorStrategy::PipeWireMetadata
        );
        assert_eq!(
            select_cursor_strategy(
                CURSOR_MODE_HIDDEN | CURSOR_MODE_EMBEDDED | CURSOR_MODE_METADATA,
                true,
                true
            ),
            CaptureCursorStrategy::PipeWireMetadata
        );
        assert_eq!(
            select_cursor_strategy(CURSOR_MODE_EMBEDDED | CURSOR_MODE_METADATA, true, false),
            CaptureCursorStrategy::PipeWireMetadata
        );

        // Bit 4 absent + Hyprland IPC + bit 1 (Hidden) + prefer_hidden -> HyprlandIpcHiddenCursor.
        assert_eq!(
            select_cursor_strategy(CURSOR_MODE_HIDDEN | CURSOR_MODE_EMBEDDED, true, true),
            CaptureCursorStrategy::HyprlandIpcHiddenCursor
        );
        assert_eq!(
            select_cursor_strategy(CURSOR_MODE_HIDDEN, true, true),
            CaptureCursorStrategy::HyprlandIpcHiddenCursor
        );

        // Fallbacks when prefer_hidden is false, Hyprland unavailable, or Hidden bit missing.
        assert_eq!(
            select_cursor_strategy(CURSOR_MODE_HIDDEN | CURSOR_MODE_EMBEDDED, true, false),
            CaptureCursorStrategy::EmbeddedFallback
        );
        assert_eq!(
            select_cursor_strategy(CURSOR_MODE_HIDDEN | CURSOR_MODE_EMBEDDED, false, true),
            CaptureCursorStrategy::EmbeddedFallback
        );
        assert_eq!(
            select_cursor_strategy(CURSOR_MODE_EMBEDDED, true, true),
            CaptureCursorStrategy::EmbeddedFallback
        );
        assert_eq!(
            select_cursor_strategy(0, false, false),
            CaptureCursorStrategy::EmbeddedFallback
        );
    }

    #[test]
    fn converts_bgra_bgrx_rgba_rgbx_with_row_padding() {
        // 2x2 image with stride 12 (8 bytes pixels + 4 bytes padding per row)
        let src = [
            10, 20, 30, 128, 40, 50, 60, 200, 0xFF, 0xFF, 0xFF, 0xFF, // row 0
            70, 80, 90, 10, 100, 110, 120, 255, 0xEE, 0xEE, 0xEE, 0xEE, // row 1
        ];

        let bgra =
            convert_video_buffer_to_rgba(&src, 2, 2, 12, NegotiatedPixelFormat::Bgra).unwrap();
        assert_eq!(
            bgra,
            vec![
                30, 20, 10, 128, 60, 50, 40, 200, // row 0
                90, 80, 70, 10, 120, 110, 100, 255, // row 1
            ]
        );

        let bgrx =
            convert_video_buffer_to_rgba(&src, 2, 2, 12, NegotiatedPixelFormat::Bgrx).unwrap();
        assert_eq!(
            bgrx,
            vec![
                30, 20, 10, 255, 60, 50, 40, 255, // row 0
                90, 80, 70, 255, 120, 110, 100, 255, // row 1
            ]
        );

        let rgba =
            convert_video_buffer_to_rgba(&src, 2, 2, 12, NegotiatedPixelFormat::Rgba).unwrap();
        assert_eq!(
            rgba,
            vec![
                10, 20, 30, 128, 40, 50, 60, 200, // row 0
                70, 80, 90, 10, 100, 110, 120, 255, // row 1
            ]
        );

        let rgbx =
            convert_video_buffer_to_rgba(&src, 2, 2, 12, NegotiatedPixelFormat::Rgbx).unwrap();
        assert_eq!(
            rgbx,
            vec![
                10, 20, 30, 255, 40, 50, 60, 255, // row 0
                70, 80, 90, 255, 100, 110, 120, 255, // row 1
            ]
        );

        // Stride smaller than row width or truncated buffer returns error without panicking.
        assert!(convert_video_buffer_to_rgba(&src, 2, 2, 4, NegotiatedPixelFormat::Bgra).is_err());
        assert!(
            convert_video_buffer_to_rgba(&src[..10], 2, 2, 12, NegotiatedPixelFormat::Bgra).is_err()
        );
    }

    #[test]
    fn builds_valid_spa_negotiation_pods() {
        let enum_fmt = build_enum_format_pod(60).unwrap();
        assert!(Pod::from_bytes(&enum_fmt).is_some());

        let buffers = build_shm_buffers_pod().unwrap();
        assert!(Pod::from_bytes(&buffers).is_some());

        let header = build_header_meta_pod().unwrap();
        assert!(Pod::from_bytes(&header).is_some());

        let cursor = build_cursor_meta_pod().unwrap();
        assert!(Pod::from_bytes(&cursor).is_some());
    }

    #[test]
    fn matches_monitor_by_position_and_logical_size() {
        let monitors = vec![
            CaptureSourceInfo {
                id: "HDMI-A-1".into(),
                name: "HDMI-A-1".into(),
                kind: CaptureSourceKind::Monitor,
                width: 1920,
                height: 1080,
                scale: 1.0,
                transform: 1,
                x: 0.0,
                y: 0.0,
                focused: false,
            },
            CaptureSourceInfo {
                id: "DP-1".into(),
                name: "DP-1".into(),
                kind: CaptureSourceKind::Monitor,
                width: 1920,
                height: 1080,
                scale: 1.25,
                transform: 0,
                x: 1080.0,
                y: 0.0,
                focused: true,
            },
        ];

        let by_pos = match_stream_monitor(&monitors, Some((0, 0)), None);
        assert_eq!(by_pos.transform, 1);

        let by_logical_size = match_stream_monitor(&monitors, None, Some((1536, 864)));
        assert!((by_logical_size.x - 1080.0).abs() < 1e-6);
        assert!((by_logical_size.scale - 1.25).abs() < 1e-6);
    }

    #[test]
    fn resolves_configured_vs_stored_restore_token() {
        assert_eq!(
            resolve_effective_restore_token(Some("  explicit-tok  "), Some("stored-tok".into())),
            Some("explicit-tok".into())
        );
        assert_eq!(
            resolve_effective_restore_token(None, Some(" stored-tok \n".into())),
            Some("stored-tok".into())
        );
        assert_eq!(
            resolve_effective_restore_token(Some("   "), Some("stored-tok".into())),
            None
        );
        assert_eq!(
            resolve_effective_restore_token(None, Some("   ".into())),
            None
        );
        assert_eq!(resolve_effective_restore_token(None, None), None);
    }

    #[test]
    fn source_type_mapping_token_resolution_and_wrong_monitor_guard() {
        assert_eq!(
            select_portal_source_type(CaptureSourceKind::Monitor),
            SourceType::MONITOR
        );
        assert_eq!(
            select_portal_source_type(CaptureSourceKind::Region),
            SourceType::MONITOR
        );
        assert_eq!(
            select_portal_source_type(CaptureSourceKind::Window),
            SourceType::WINDOW
        );

        assert_eq!(
            compute_token_key(CaptureSourceKind::Monitor, Some("DP-1")).as_deref(),
            Some("display_DP-1")
        );
        assert_eq!(
            compute_token_key(CaptureSourceKind::Region, Some("HDMI-A-1")).as_deref(),
            Some("display_HDMI-A-1")
        );
        assert_eq!(
            compute_token_key(CaptureSourceKind::Monitor, None).as_deref(),
            Some("default")
        );
        assert_eq!(
            compute_token_key(CaptureSourceKind::Window, Some("DP-1")),
            None
        );

        // Window capture MUST NEVER receive a restore token, even if configured or stored.
        let win_cfg = CaptureConfig {
            source_kind: CaptureSourceKind::Window,
            restore_token: Some("leaked-token".into()),
            ..CaptureConfig::default()
        };
        assert_eq!(
            resolve_portal_restore_token(&win_cfg, Some("stored-tok".into())),
            None
        );

        // force_repick MUST suppress any stored or configured restore token.
        let repick_cfg = CaptureConfig {
            source_kind: CaptureSourceKind::Monitor,
            target_monitor: Some("DP-1".into()),
            force_repick: true,
            restore_token: Some("explicit".into()),
            ..CaptureConfig::default()
        };
        assert_eq!(
            resolve_portal_restore_token(&repick_cfg, Some("stored".into())),
            None
        );

        // Normal Monitor capture resolves its own stored token cleanly.
        let dp1_cfg = CaptureConfig {
            source_kind: CaptureSourceKind::Monitor,
            target_monitor: Some("DP-1".into()),
            ..CaptureConfig::default()
        };
        assert_eq!(
            resolve_portal_restore_token(&dp1_cfg, Some("dp1-token".into())),
            Some("dp1-token".into())
        );

        // Wrong-monitor orientation guard: expected landscape DP-1, saved token opened portrait HDMI-A-1.
        let monitors = vec![
            CaptureSourceInfo {
                id: "DP-1".into(),
                name: "DP-1".into(),
                kind: CaptureSourceKind::Monitor,
                width: 1920,
                height: 1080,
                scale: 1.0,
                transform: 0,
                x: 1080.0,
                y: 0.0,
                focused: true,
            },
            CaptureSourceInfo {
                id: "HDMI-A-1".into(),
                name: "HDMI-A-1".into(),
                kind: CaptureSourceKind::Monitor,
                width: 1920,
                height: 1080,
                scale: 1.0,
                transform: 1,
                x: 0.0,
                y: 0.0,
                focused: false,
            },
        ];

        let matched_hdmi = match_stream_monitor_info(&monitors, Some((0, 0)), Some((1080, 1920)));
        assert_eq!(
            matched_hdmi.as_ref().map(|m| m.name.as_str()),
            Some("HDMI-A-1")
        );

        let matched_dp1 = match_stream_monitor_info(&monitors, Some((0, 0)), Some((1920, 1080)));
        assert_eq!(matched_dp1.as_ref().map(|m| m.name.as_str()), Some("DP-1"));

        // Saved token opened HDMI-A-1 when DP-1 was expected -> MUST trigger guard!
        assert!(is_wrong_monitor_for_saved_token(
            true,
            Some("DP-1"),
            &monitors,
            matched_hdmi.as_ref(),
            Some((1080, 1920)),
        ));
        // Interactive pick (used_saved_token = false) -> MUST NOT trigger guard.
        assert!(!is_wrong_monitor_for_saved_token(
            false,
            Some("DP-1"),
            &monitors,
            matched_hdmi.as_ref(),
            Some((1080, 1920)),
        ));
        // Saved token opened DP-1 when DP-1 was expected -> OK.
        assert!(!is_wrong_monitor_for_saved_token(
            true,
            Some("DP-1"),
            &monitors,
            matched_dp1.as_ref(),
            Some((1920, 1080)),
        ));

        // Token persistence MUST key by actual_monitor, NEVER saving HDMI-A-1 under DP-1.
        assert_eq!(
            token_save_key_for_actual_monitor(
                CaptureSourceKind::Monitor,
                matched_hdmi.as_ref(),
                Some("DP-1"),
            )
            .as_deref(),
            Some("display_HDMI-A-1")
        );
        assert_eq!(
            token_save_key_for_actual_monitor(
                CaptureSourceKind::Window,
                matched_dp1.as_ref(),
                Some("DP-1"),
            ),
            None
        );
    }

    #[test]
    fn crops_rgba_frame_and_remaps_cursor_telemetry_into_subrect() {
        // 8x6 synthetic image where each pixel encodes (x*10, y*20, 128, 255)
        let src_w = 8_u32;
        let src_h = 6_u32;
        let mut rgba = Vec::with_capacity((src_w * src_h * 4) as usize);
        for y in 0..src_h {
            for x in 0..src_w {
                rgba.extend_from_slice(&[(x * 10) as u8, (y * 20) as u8, 128, 255]);
            }
        }

        // Request odd size 5x5 at (2, 1) -> clamped to even 4x4 at (2, 1)
        let crop = CropRegion {
            x: 2,
            y: 1,
            width: 5,
            height: 5,
        };
        let (cw, ch, cropped, clamped) = crop_rgba_frame(&rgba, src_w, src_h, crop).unwrap();
        assert_eq!((cw, ch), (4, 4));
        assert_eq!(
            clamped,
            CropRegion {
                x: 2,
                y: 1,
                width: 4,
                height: 4,
            }
        );
        assert_eq!(cropped.len(), 4 * 4 * 4);
        // Top-left of cropped image must equal pixel (2, 1) of source
        assert_eq!(&cropped[0..4], &[20, 20, 128, 255]);
        // Bottom-right of cropped image must equal pixel (5, 4) of source
        let last = (3 * 4 + 3) * 4;
        assert_eq!(&cropped[last..last + 4], &[50, 80, 128, 255]);

        // Cursor telemetry remapping: stream 1000x500, crop x=200..600 (u: 0.2..0.6), y=100..300 (v: 0.2..0.6)
        let mut events = vec![
            TelemetryEvent::pointer_move(10, 0.4, 0.4, true), // center of crop -> (0.5, 0.5, true)
            TelemetryEvent::pointer_move(20, 0.2, 0.6, true), // bottom-left corner -> (0.0, 1.0, true)
            TelemetryEvent::pointer_move(30, 0.1, 0.4, true), // left of crop -> (0.0, 0.5, false)
        ];
        remap_telemetry_for_crop(
            &mut events,
            1000,
            500,
            CropRegion {
                x: 200,
                y: 100,
                width: 400,
                height: 200,
            },
        );
        assert!((events[0].x - 0.5).abs() < 1e-5);
        assert!((events[0].y - 0.5).abs() < 1e-5);
        assert!(events[0].visible);

        assert!(events[1].x.abs() < 1e-5);
        assert!((events[1].y - 1.0).abs() < 1e-5);
        assert!(events[1].visible);

        assert!(events[2].x.abs() < 1e-5);
        assert!((events[2].y - 0.5).abs() < 1e-5);
        assert!(!events[2].visible);
    }

    #[test]
    fn live_non_modal_portal_probe_when_desktop_session_available() {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
            return;
        }

        let backend = crate::default_backend();
        let report = backend.probe().unwrap();
        assert_ne!(
            report.available_source_types, 0,
            "ScreenCast portal should advertise at least one source type"
        );
        assert_eq!(
            report.supports_cursor_metadata,
            (report.available_cursor_modes & CURSOR_MODE_METADATA) != 0
        );
        assert_eq!(
            report.chosen_strategy,
            select_cursor_strategy(
                report.available_cursor_modes,
                report.hyprland_ipc_available,
                true
            )
        );

        assert_eq!(
            report.input_access.hyprland_ipc,
            report.hyprland_ipc_available
        );
        assert_eq!(
            report.input_access.evdev_readable,
            optional_evdev::evdev_access_available()
        );
        assert!(!report.input_access.note.is_empty());

        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
            && hyprland_ipc::is_available()
        {
            assert!(report.hyprland_ipc_available);
            assert!(!report.monitors.is_empty());
            if !report.supports_cursor_metadata
                && (report.available_cursor_modes & CURSOR_MODE_HIDDEN) != 0
            {
                assert_eq!(
                    report.chosen_strategy,
                    CaptureCursorStrategy::HyprlandIpcHiddenCursor
                );
            }
        }
    }
}
