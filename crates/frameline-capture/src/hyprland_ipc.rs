use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use frameline_core::{
    CursorKind, MonitorGeometry, TelemetryEvent, TelemetryKind, normalize_cursor_pos,
};
use serde::Deserialize;
use tracing::debug;

use crate::{CaptureError, CaptureSourceInfo, CaptureSourceKind, CropRegion};

const IPC_TIMEOUT: Duration = Duration::from_millis(500);
const MAX_SOCKET2_BUFFER_BYTES: usize = 64 * 1024;

#[derive(Debug, Deserialize)]
struct RawHyprlandMonitor {
    name: String,
    width: u32,
    height: u32,
    x: f64,
    y: f64,
    scale: f64,
    #[serde(default)]
    transform: u8,
    #[serde(default)]
    focused: bool,
    #[serde(default)]
    disabled: bool,
}

fn resolve_socket_path(socket_name: &str) -> Option<PathBuf> {
    let signature = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    if signature.is_empty() {
        return None;
    }

    if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR")
        && !runtime_dir.is_empty()
    {
        let candidate = PathBuf::from(runtime_dir)
            .join("hypr")
            .join(&signature)
            .join(socket_name);
        if candidate.exists() {
            return Some(candidate);
        }
    }

    let legacy = PathBuf::from("/tmp")
        .join("hypr")
        .join(&signature)
        .join(socket_name);
    if legacy.exists() {
        return Some(legacy);
    }

    None
}

/// Returns `true` when Hyprland's primary command IPC socket (`.socket.sock`) is present.
pub fn is_available() -> bool {
    resolve_socket_path(".socket.sock").is_some()
}

fn send_command(command: &str) -> Result<String, CaptureError> {
    let path = resolve_socket_path(".socket.sock").ok_or_else(|| {
        CaptureError::HyprlandUnavailable(
            "HYPRLAND_INSTANCE_SIGNATURE or .socket.sock not found".to_string(),
        )
    })?;

    let mut stream = UnixStream::connect(&path)?;
    stream.set_read_timeout(Some(IPC_TIMEOUT))?;
    stream.set_write_timeout(Some(IPC_TIMEOUT))?;
    stream.write_all(command.as_bytes())?;

    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    Ok(response)
}

/// Parses the JSON payload returned by Hyprland's `j/monitors` IPC command.
///
/// Active monitors are sorted so the currently focused monitor is ALWAYS first.
pub fn parse_monitors_json(raw: &str) -> Result<Vec<CaptureSourceInfo>, CaptureError> {
    let monitors: Vec<RawHyprlandMonitor> = serde_json::from_str(raw)?;
    let mut parsed: Vec<CaptureSourceInfo> = monitors
        .into_iter()
        .filter(|m| !m.disabled)
        .map(|m| CaptureSourceInfo {
            id: m.name.clone(),
            name: m.name,
            kind: CaptureSourceKind::Monitor,
            width: m.width,
            height: m.height,
            scale: m.scale,
            transform: m.transform,
            x: m.x,
            y: m.y,
            focused: m.focused,
        })
        .collect();
    parsed.sort_by_key(|m| !m.focused);
    Ok(parsed)
}

/// Parses the `"x, y"` response returned by Hyprland's `cursorpos` IPC command.
pub fn parse_cursor_pos(raw: &str) -> Result<(f64, f64), CaptureError> {
    let trimmed = raw.trim();
    let (raw_x, raw_y) = trimmed
        .split_once(',')
        .ok_or_else(|| CaptureError::Parse(format!("invalid cursorpos payload: {trimmed:?}")))?;

    let x: f64 = raw_x.trim().parse().map_err(|err| {
        CaptureError::Parse(format!("invalid cursorpos x coordinate {raw_x:?}: {err}"))
    })?;
    let y: f64 = raw_y.trim().parse().map_err(|err| {
        CaptureError::Parse(format!("invalid cursorpos y coordinate {raw_y:?}: {err}"))
    })?;

    if !x.is_finite() || !y.is_finite() {
        return Err(CaptureError::Parse(format!(
            "non-finite cursorpos coordinates: ({x}, {y})"
        )));
    }

    Ok((x, y))
}

/// Parses a single line from Hyprland's `.socket2.sock` event stream into a telemetry event kind.
pub fn parse_socket2_event(line: &str) -> Option<TelemetryKind> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if let Some(rest) = trimmed.strip_prefix("activewindow>>") {
        let (app_id, title) = rest.split_once(',').unwrap_or((rest, ""));
        if app_id.is_empty() && title.is_empty() {
            return None;
        }
        return Some(TelemetryKind::WindowFocus {
            title: title.to_string(),
            app_id: app_id.to_string(),
        });
    }

    if let Some(addr) = trimmed.strip_prefix("activewindowv2>>") {
        let cleaned = addr.trim();
        if cleaned.is_empty() {
            return None;
        }
        return Some(TelemetryKind::WindowFocus {
            title: String::new(),
            app_id: cleaned.to_string(),
        });
    }

    None
}

/// Queries active Hyprland monitors over `.socket.sock` (`j/monitors`), zero subprocesses.
/// Focused monitor is guaranteed to be first in the returned list.
pub fn query_monitors() -> Result<Vec<CaptureSourceInfo>, CaptureError> {
    let raw = send_command("j/monitors")?;
    parse_monitors_json(&raw)
}

/// Parses `"%x %y %w %h"` geometry emitted by `slurp -f "%x %y %w %h"`.
pub fn parse_slurp_output(raw: &str) -> Result<(f64, f64, f64, f64), CaptureError> {
    let trimmed = raw.trim();
    let mut parts = trimmed.split_whitespace();
    let (Some(sx), Some(sy), Some(sw), Some(sh), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return Err(CaptureError::Parse(format!(
            "invalid slurp geometry payload: {trimmed:?}"
        )));
    };

    let parse_num = |label: &str, token: &str| -> Result<f64, CaptureError> {
        let val: f64 = token.parse().map_err(|err| {
            CaptureError::Parse(format!("invalid slurp {label} value {token:?}: {err}"))
        })?;
        if !val.is_finite() {
            return Err(CaptureError::Parse(format!(
                "non-finite slurp {label} value: {val}"
            )));
        }
        Ok(val)
    };

    let x = parse_num("x", sx)?;
    let y = parse_num("y", sy)?;
    let w = parse_num("w", sw)?;
    let h = parse_num("h", sh)?;
    if w <= 0.0 || h <= 0.0 {
        return Err(CaptureError::Parse(format!(
            "slurp selection dimensions must be positive, got {w}x{h}"
        )));
    }
    Ok((x, y, w, h))
}

/// Maps a logical `slurp` rectangle onto the Hyprland monitor containing its center and converts
/// logical coordinates into physical stream [`CropRegion`] pixels with even `width` and `height`.
pub fn resolve_slurp_crop_region(
    raw: &str,
    monitors: &[CaptureSourceInfo],
) -> Result<(Option<String>, CropRegion), CaptureError> {
    let (sx, sy, sw, sh) = parse_slurp_output(raw)?;
    let cx = sx + sw * 0.5;
    let cy = sy + sh * 0.5;

    let contains_center = |m: &&CaptureSourceInfo| {
        let (lw, lh) = m.to_monitor_geometry().logical_size();
        cx >= m.x && cx <= m.x + lw && cy >= m.y && cy <= m.y + lh
    };

    let matched = monitors.iter().find(contains_center).or_else(|| {
        monitors.iter().max_by(|a, b| {
            let overlap = |m: &CaptureSourceInfo| {
                let (lw, lh) = m.to_monitor_geometry().logical_size();
                let ox = ((sx + sw).min(m.x + lw) - sx.max(m.x)).max(0.0);
                let oy = ((sy + sh).min(m.y + lh) - sy.max(m.y)).max(0.0);
                ox * oy
            };
            overlap(a).total_cmp(&overlap(b))
        })
    });

    let Some(mon) = matched else {
        let x = sx.max(0.0).round() as u32;
        let y = sy.max(0.0).round() as u32;
        let width = ((sw.round() as u32) & !1).max(2);
        let height = ((sh.round() as u32) & !1).max(2);
        return Ok((None, CropRegion { x, y, width, height }));
    };

    let geom = mon.to_monitor_geometry();
    let (lw, lh) = geom.logical_size();
    let (stream_w, stream_h) = mon.oriented_physical_size();
    if lw <= 0.0 || lh <= 0.0 || stream_w < 2 || stream_h < 2 {
        return Err(CaptureError::Parse(format!(
            "invalid geometry for matched monitor {}",
            mon.name
        )));
    }

    let scale_x = f64::from(stream_w) / lw;
    let scale_y = f64::from(stream_h) / lh;

    let local_x0 = (sx - mon.x).clamp(0.0, lw);
    let local_y0 = (sy - mon.y).clamp(0.0, lh);
    let local_x1 = (sx + sw - mon.x).clamp(0.0, lw);
    let local_y1 = (sy + sh - mon.y).clamp(0.0, lh);

    let mut px = (local_x0 * scale_x)
        .round()
        .clamp(0.0, f64::from(stream_w)) as u32;
    let mut py = (local_y0 * scale_y)
        .round()
        .clamp(0.0, f64::from(stream_h)) as u32;
    let px1 = (local_x1 * scale_x)
        .round()
        .clamp(0.0, f64::from(stream_w)) as u32;
    let py1 = (local_y1 * scale_y)
        .round()
        .clamp(0.0, f64::from(stream_h)) as u32;

    px = px.min(stream_w.saturating_sub(2));
    py = py.min(stream_h.saturating_sub(2));

    let max_even_w = (stream_w.saturating_sub(px) & !1).max(2);
    let max_even_h = (stream_h.saturating_sub(py) & !1).max(2);
    if px.saturating_add(max_even_w) > stream_w {
        px = stream_w.saturating_sub(max_even_w);
    }
    if py.saturating_add(max_even_h) > stream_h {
        py = stream_h.saturating_sub(max_even_h);
    }

    let raw_w = px1.saturating_sub(px);
    let raw_h = py1.saturating_sub(py);
    let width = (raw_w & !1).clamp(2, max_even_w);
    let height = (raw_h & !1).clamp(2, max_even_h);

    Ok((
        Some(mon.name.clone()),
        CropRegion {
            x: px,
            y: py,
            width,
            height,
        },
    ))
}

/// Invokes `slurp -f "%x %y %w %h"` to interactively pick a screen area, identifies the Hyprland
/// monitor containing its center, and converts logical selection coordinates into a physical
/// stream [`CropRegion`] with even `width` and `height`.
///
/// Returns [`CaptureError::Cancelled`] when the user cancels `slurp` (e.g. pressing Escape).
pub fn select_area_with_slurp() -> Result<(Option<String>, CropRegion), CaptureError> {
    let output = Command::new("slurp")
        .args(["-f", "%x %y %w %h"])
        .stdin(Stdio::null())
        .output()
        .map_err(|err| {
            if err.kind() == ErrorKind::NotFound {
                CaptureError::Parse(
                    "slurp is not installed; install slurp for Area capture on Wayland".to_string(),
                )
            } else {
                CaptureError::Io(err)
            }
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr_trimmed = stderr.trim();
        let stderr_lower = stderr_trimmed.to_ascii_lowercase();
        if stderr_trimmed.is_empty()
            || stderr_lower.contains("cancel")
            || (output.status.code() == Some(1) && !stderr_lower.contains("connect"))
        {
            return Err(CaptureError::Cancelled);
        }
        return Err(CaptureError::Parse(format!(
            "slurp failed ({}): {stderr_trimmed}",
            output.status
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let monitors = if is_available() {
        query_monitors().unwrap_or_default()
    } else {
        Vec::new()
    };
    resolve_slurp_crop_region(&stdout, &monitors)
}

/// Queries current global compositor cursor coordinates over `.socket.sock` (`cursorpos`).
pub fn query_cursor_pos() -> Result<(f64, f64), CaptureError> {
    let raw = send_command("cursorpos")?;
    parse_cursor_pos(&raw)
}

struct Socket2Listener {
    stream: UnixStream,
    buf: Vec<u8>,
    closed: bool,
}

impl Socket2Listener {
    fn connect_nonblocking() -> Option<Self> {
        let path = resolve_socket_path(".socket2.sock")?;
        let stream = match UnixStream::connect(&path) {
            Ok(s) => s,
            Err(err) => {
                debug!("could not connect to Hyprland .socket2.sock: {err}");
                return None;
            }
        };
        if let Err(err) = stream.set_nonblocking(true) {
            debug!("could not set .socket2.sock nonblocking: {err}");
            return None;
        }
        Some(Self {
            stream,
            buf: Vec::with_capacity(1024),
            closed: false,
        })
    }

    fn drain_window_focus(
        &mut self,
        t_ns: u64,
        x: f32,
        y: f32,
        visible: bool,
        out: &mut Vec<TelemetryEvent>,
    ) {
        if self.closed {
            return;
        }

        let mut chunk = [0u8; 2048];
        loop {
            match self.stream.read(&mut chunk) {
                Ok(0) => {
                    self.closed = true;
                    break;
                }
                Ok(n) => {
                    if self.buf.len().saturating_add(n) > MAX_SOCKET2_BUFFER_BYTES {
                        self.buf.clear();
                    }
                    self.buf.extend_from_slice(&chunk[..n]);
                }
                Err(err)
                    if err.kind() == ErrorKind::WouldBlock
                        || err.kind() == ErrorKind::Interrupted =>
                {
                    break;
                }
                Err(err) => {
                    debug!("Hyprland .socket2.sock read failed: {err}");
                    self.closed = true;
                    break;
                }
            }
        }

        let mut saw_rich_activewindow = false;
        while let Some(newline_pos) = self.buf.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = self.buf.drain(..=newline_pos).collect();
            let line = String::from_utf8_lossy(&line_bytes);
            let is_v1 = line.starts_with("activewindow>>");
            let is_v2 = line.starts_with("activewindowv2>>");

            if is_v2 && saw_rich_activewindow {
                // Hyprland emits `activewindow>>class,title` immediately followed by
                // `activewindowv2>>address`; keep the richer class+title event without duplicating.
                saw_rich_activewindow = false;
                continue;
            }

            if let Some(kind) = parse_socket2_event(&line) {
                if is_v1 {
                    saw_rich_activewindow = true;
                }
                out.push(TelemetryEvent {
                    t_ns,
                    x: x.clamp(0.0, 1.0),
                    y: y.clamp(0.0, 1.0),
                    visible,
                    cursor_kind: CursorKind::Default,
                    kind,
                });
            }
        }
    }
}

fn elapsed_ns(origin: Instant) -> u64 {
    u64::try_from(origin.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

/// Polls Hyprland `cursorpos` at `hz` for `duration`, normalizing into `[0.0, 1.0]` UV coordinates
/// for `monitor` and opportunistically capturing `WindowFocus` events from `.socket2.sock`.
pub fn sample_cursor_for_duration(
    monitor: MonitorGeometry,
    duration: Duration,
    hz: u32,
) -> Result<Vec<TelemetryEvent>, CaptureError> {
    if !is_available() {
        return Err(CaptureError::HyprlandUnavailable(
            "Hyprland IPC socket is not available".to_string(),
        ));
    }

    let effective_hz = hz.max(1);
    let interval = Duration::from_secs_f64(1.0 / f64::from(effective_hz));
    let origin = Instant::now();
    let mut events = Vec::new();
    let mut socket2 = Socket2Listener::connect_nonblocking();

    let (gx, gy) = query_cursor_pos()?;
    let (mut last_u, mut last_v, mut last_visible) = normalize_cursor_pos(gx, gy, &monitor);
    let t0 = elapsed_ns(origin);
    events.push(TelemetryEvent::pointer_move(
        t0,
        last_u,
        last_v,
        last_visible,
    ));

    let mut tick: u64 = 1;
    while origin.elapsed() < duration {
        let next_target = interval.saturating_mul(u32::try_from(tick).unwrap_or(u32::MAX));
        let target = next_target.min(duration);
        if let Some(remaining) = target.checked_sub(origin.elapsed())
            && !remaining.is_zero()
        {
            thread::sleep(remaining);
        }

        let t_ns = elapsed_ns(origin);
        match query_cursor_pos() {
            Ok((gx, gy)) => {
                let (u, v, inside) = normalize_cursor_pos(gx, gy, &monitor);
                last_u = u;
                last_v = v;
                last_visible = inside;
                events.push(TelemetryEvent::pointer_move(t_ns, u, v, inside));
            }
            Err(err) => {
                debug!("Hyprland cursorpos sample failed: {err}");
            }
        }

        if let Some(ref mut listener) = socket2 {
            listener.drain_window_focus(t_ns, last_u, last_v, last_visible, &mut events);
        }

        tick = tick.saturating_add(1);
    }

    events.sort_by_key(|e| e.t_ns);
    Ok(events)
}

fn run_cursor_tracker(
    monitor: MonitorGeometry,
    hz: u32,
    origin: Instant,
    stop: Arc<AtomicBool>,
) -> Vec<TelemetryEvent> {
    let effective_hz = hz.max(1);
    let interval = Duration::from_secs_f64(1.0 / f64::from(effective_hz));
    let loop_start = Instant::now();
    let mut events = Vec::new();
    let mut socket2 = Socket2Listener::connect_nonblocking();

    let mut last_u = 0.5_f32;
    let mut last_v = 0.5_f32;
    let mut last_visible = false;
    let mut tick: u64 = 0;

    while !stop.load(Ordering::Acquire) {
        let t_ns = elapsed_ns(origin);
        match query_cursor_pos() {
            Ok((gx, gy)) => {
                let (u, v, inside) = normalize_cursor_pos(gx, gy, &monitor);
                last_u = u;
                last_v = v;
                last_visible = inside;
                events.push(TelemetryEvent::pointer_move(t_ns, u, v, inside));
            }
            Err(err) => {
                debug!("Hyprland cursor tracker sample error: {err}");
            }
        }

        if let Some(ref mut listener) = socket2 {
            listener.drain_window_focus(t_ns, last_u, last_v, last_visible, &mut events);
        }

        tick = tick.saturating_add(1);
        let next_target = interval.saturating_mul(u32::try_from(tick).unwrap_or(u32::MAX));
        while !stop.load(Ordering::Acquire) {
            let Some(remaining) = next_target.checked_sub(loop_start.elapsed()) else {
                break;
            };
            if remaining.is_zero() {
                break;
            }
            thread::sleep(remaining.min(Duration::from_millis(15)));
        }
    }

    events.sort_by_key(|e| e.t_ns);
    events
}

/// Spawns a background cursor + window-focus tracker anchored on `origin` that runs until `stop`
/// becomes `true`.
pub fn spawn_cursor_tracker(
    monitor: MonitorGeometry,
    hz: u32,
    origin: Instant,
    stop: Arc<AtomicBool>,
) -> JoinHandle<Vec<TelemetryEvent>> {
    let stop_fallback = Arc::clone(&stop);
    thread::Builder::new()
        .name("frameline-hypr-cursor".to_string())
        .spawn(move || run_cursor_tracker(monitor, hz, origin, stop))
        .unwrap_or_else(|_| {
            thread::spawn(move || run_cursor_tracker(monitor, hz, origin, stop_fallback))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cursor_pos_valid_and_invalid() {
        assert_eq!(parse_cursor_pos("1517, 425\n").unwrap(), (1517.0, 425.0));
        assert_eq!(parse_cursor_pos("-12.5,0").unwrap(), (-12.5, 0.0));
        assert_eq!(parse_cursor_pos("  0 , 1080  ").unwrap(), (0.0, 1080.0));

        assert!(parse_cursor_pos("1517 425").is_err());
        assert!(parse_cursor_pos("abc, 10").is_err());
        assert!(parse_cursor_pos("NaN, 10").is_err());
        assert!(parse_cursor_pos("inf, 10").is_err());
    }

    #[test]
    fn parses_hyprland_monitors_json_with_scale_and_transform() {
        let json = r#"[
            {
                "id": 0,
                "name": "HDMI-A-1",
                "width": 1920,
                "height": 1080,
                "x": 0,
                "y": 0,
                "scale": 1.0,
                "transform": 1,
                "focused": false,
                "disabled": false
            },
            {
                "id": 1,
                "name": "DP-1",
                "width": 1920,
                "height": 1080,
                "x": 1080,
                "y": 0,
                "scale": 1.25,
                "transform": 0,
                "focused": true,
                "disabled": false
            },
            {
                "id": 2,
                "name": "DP-2",
                "width": 2560,
                "height": 1440,
                "x": 3000,
                "y": 0,
                "scale": 1.0,
                "transform": 0,
                "focused": false,
                "disabled": true
            }
        ]"#;

        let monitors = parse_monitors_json(json).unwrap();
        assert_eq!(monitors.len(), 2);

        // Focused monitor (DP-1) MUST be sorted first, followed by unfocused monitors.
        assert_eq!(monitors[0].name, "DP-1");
        assert_eq!(monitors[0].width, 1920);
        assert_eq!(monitors[0].height, 1080);
        assert!((monitors[0].scale - 1.25).abs() < 1e-9);
        assert!((monitors[0].x - 1080.0).abs() < 1e-9);
        assert!(monitors[0].focused);

        assert_eq!(monitors[1].name, "HDMI-A-1");
        assert_eq!(monitors[1].kind, CaptureSourceKind::Monitor);
        assert_eq!(monitors[1].transform, 1);
        assert!(!monitors[1].focused);

        let geom = monitors[0].to_monitor_geometry();
        let (u, v, inside) = normalize_cursor_pos(1080.0 + 768.0, 432.0, &geom);
        assert!(inside);
        assert!((u - 0.5).abs() < 1e-5);
        assert!((v - 0.5).abs() < 1e-5);
    }

    #[test]
    fn parses_slurp_output_and_maps_scaled_and_rotated_monitor_crops() {
        assert_eq!(
            parse_slurp_output("1180 80 800 400\n").unwrap(),
            (1180.0, 80.0, 800.0, 400.0)
        );
        assert!(parse_slurp_output("100 200 0 50").is_err());
        assert!(parse_slurp_output("100 200").is_err());
        assert!(parse_slurp_output("abc 10 20 30").is_err());

        let monitors = vec![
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

        // Selection centered on scaled DP-1 (scale=1.25, x=1080, logical 1536x864 -> physical 1920x1080)
        let (mon_dp1, crop_dp1) = resolve_slurp_crop_region("1180 80 800 400\n", &monitors).unwrap();
        assert_eq!(mon_dp1.as_deref(), Some("DP-1"));
        assert_eq!(
            crop_dp1,
            CropRegion {
                x: 125,
                y: 100,
                width: 1000,
                height: 500,
            }
        );
        assert_eq!(crop_dp1.width % 2, 0);
        assert_eq!(crop_dp1.height % 2, 0);

        // Selection centered on portrait rotated HDMI-A-1 (transform=1, 1080x1920) with odd sizes
        let (mon_hdmi, crop_hdmi) =
            resolve_slurp_crop_region("100 200 501 703", &monitors).unwrap();
        assert_eq!(mon_hdmi.as_deref(), Some("HDMI-A-1"));
        assert_eq!(
            crop_hdmi,
            CropRegion {
                x: 100,
                y: 200,
                width: 500,
                height: 702,
            }
        );
        assert_eq!(crop_hdmi.width % 2, 0);
        assert_eq!(crop_hdmi.height % 2, 0);

        // Cross-monitor drag mostly on DP-1 clamps cleanly to DP-1 stream bounds
        let (mon_clamp, crop_clamp) =
            resolve_slurp_crop_region("1000 100 1600 900", &monitors).unwrap();
        assert_eq!(mon_clamp.as_deref(), Some("DP-1"));
        assert_eq!(crop_clamp.x, 0);
        assert!(crop_clamp.x + crop_clamp.width <= 1920);
        assert!(crop_clamp.y + crop_clamp.height <= 1080);
        assert_eq!(crop_clamp.width % 2, 0);
        assert_eq!(crop_clamp.height % 2, 0);

        // Empty monitor list still returns even crop with None monitor
        let (mon_none, crop_none) = resolve_slurp_crop_region("50 60 301 205", &[]).unwrap();
        assert_eq!(mon_none, None);
        assert_eq!(
            crop_none,
            CropRegion {
                x: 50,
                y: 60,
                width: 300,
                height: 204,
            }
        );
    }

    #[test]
    fn parses_socket2_window_focus_events() {
        assert_eq!(
            parse_socket2_event("activewindow>>Alacritty,nvim src/lib.rs, main\n"),
            Some(TelemetryKind::WindowFocus {
                app_id: "Alacritty".into(),
                title: "nvim src/lib.rs, main".into(),
            })
        );
        assert_eq!(
            parse_socket2_event("activewindowv2>>55d1a9c0\n"),
            Some(TelemetryKind::WindowFocus {
                app_id: "55d1a9c0".into(),
                title: String::new(),
            })
        );
        assert_eq!(parse_socket2_event("workspace>>2\n"), None);
        assert_eq!(parse_socket2_event("activewindow>>,\n"), None);
    }

    #[test]
    fn live_hyprland_ipc_sampling_when_running_in_hyprland() {
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() || !is_available() {
            return;
        }

        let monitors = query_monitors().unwrap();
        assert!(
            !monitors.is_empty(),
            "expected at least one active monitor from Hyprland IPC"
        );

        let target = monitors
            .iter()
            .find(|m| m.focused)
            .unwrap_or(&monitors[0])
            .to_monitor_geometry();

        let (gx, gy) = query_cursor_pos().unwrap();
        assert!(gx.is_finite() && gy.is_finite());

        let events =
            sample_cursor_for_duration(target, Duration::from_millis(150), 120).unwrap();
        assert!(
            events.len() >= 5,
            "expected multiple cursor samples over 150ms, got {}",
            events.len()
        );
        for pair in events.windows(2) {
            assert!(pair[0].t_ns <= pair[1].t_ns);
        }
        for ev in &events {
            assert!((0.0..=1.0).contains(&ev.x));
            assert!((0.0..=1.0).contains(&ev.y));
        }

        // Also exercise spawn_cursor_tracker briefly.
        let stop = Arc::new(AtomicBool::new(false));
        let origin = Instant::now();
        let handle = spawn_cursor_tracker(target, 120, origin, Arc::clone(&stop));
        thread::sleep(Duration::from_millis(60));
        stop.store(true, Ordering::Release);
        let tracked = handle.join().unwrap();
        assert!(!tracked.is_empty());
    }
}
