#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

use frameline_core::{MonitorGeometry, TelemetryEvent};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[cfg(target_os = "linux")]
pub mod audio_pipewire;
#[cfg(target_os = "linux")]
pub mod hyprland_ipc;
#[cfg(target_os = "linux")]
pub mod linux_pipewire;
#[cfg(target_os = "macos")]
pub mod macos_sck;
#[cfg(target_os = "linux")]
pub mod optional_evdev;
pub mod token_store;
#[cfg(target_os = "windows")]
pub mod windows_dxgi;

#[cfg(target_os = "linux")]
pub use audio_pipewire::{
    AudioCaptureConfig, AudioCaptureHandle, AudioCaptureSummary, AudioDeviceInfo,
    list_audio_devices,
};
#[cfg(target_os = "linux")]
pub use hyprland_ipc::select_area_with_slurp;
#[cfg(target_os = "linux")]
pub use linux_pipewire::{
    LinuxPipeWireBackend, capture_screencast_blocking, probe_portal_async, select_cursor_strategy,
};
#[cfg(target_os = "linux")]
pub use optional_evdev::{evdev_access_available, probe_input_access};
pub use token_store::{
    clear_restore_token_for, default_token_path, default_tokens_dir, list_saved_token_keys,
    load_restore_token, load_restore_token_for, monitor_token_key, save_restore_token,
    save_restore_token_for,
};

#[derive(Debug, Error)]
pub enum CaptureError {
    #[error("I/O error during capture: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON parse error during capture: {0}")]
    Json(#[from] serde_json::Error),

    #[error("failed to parse capture data: {0}")]
    Parse(String),

    #[error("Hyprland IPC is unavailable: {0}")]
    HyprlandUnavailable(String),

    #[error("desktop portal error: {0}")]
    Portal(String),

    #[error("PipeWire error: {0}")]
    PipeWire(String),

    #[error("portal returned no video streams")]
    NoStreams,

    #[error("unsupported video format or buffer layout: {0}")]
    UnsupportedFormat(String),

    #[error("capture session cancelled")]
    Cancelled,

    #[error("frame callback error: {0}")]
    Callback(String),

    #[error("async runtime error: {0}")]
    Runtime(String),

    #[error("capture backend is not yet implemented on this platform: {0}")]
    UnsupportedPlatform(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureSourceKind {
    Monitor,
    Window,
    Region,
    Virtual,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureSourceInfo {
    pub id: String,
    pub name: String,
    pub kind: CaptureSourceKind,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub transform: u8,
    pub x: f64,
    pub y: f64,
    pub focused: bool,
}

impl CaptureSourceInfo {
    pub fn to_monitor_geometry(&self) -> MonitorGeometry {
        MonitorGeometry {
            x: self.x,
            y: self.y,
            physical_width: self.width,
            physical_height: self.height,
            scale: self.scale,
            transform: self.transform,
        }
    }

    /// Physical pixel dimensions after applying 90/270-degree output rotation (`transform % 2 == 1`).
    pub fn oriented_physical_size(&self) -> (u32, u32) {
        if self.transform % 2 == 1 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CropRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureCursorStrategy {
    PipeWireMetadata,
    HyprlandIpcHiddenCursor,
    EmbeddedFallback,
}

/// Diagnostic summary of non-root input telemetry capabilities on the current host.
///
/// Frameline never requests root privileges or requires membership in the `input` group:
/// - When `hyprland_ipc` is `true`, cursor positions and window-focus transitions are read from
///   Hyprland's Unix IPC sockets.
/// - When `evdev_readable` is `true`, optional click and keystroke telemetry can inspect readable
///   `/dev/input/event*` devices; otherwise auto-zoom relies cleanly on cursor dwell and
///   window-focus events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputAccessStatus {
    pub evdev_readable: bool,
    pub hyprland_ipc: bool,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PortalProbeReport {
    pub available_cursor_modes: u32,
    pub available_source_types: u32,
    pub supports_cursor_metadata: bool,
    pub hyprland_ipc_available: bool,
    pub chosen_strategy: CaptureCursorStrategy,
    pub monitors: Vec<CaptureSourceInfo>,
    pub input_access: InputAccessStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureConfig {
    pub fps: u32,
    pub duration_sec: Option<f64>,
    pub restore_token: Option<String>,
    pub prefer_hidden_cursor: bool,
    pub capture_system_audio: bool,
    pub capture_mic: bool,
    pub source_kind: CaptureSourceKind,
    pub target_monitor: Option<String>,
    pub force_repick: bool,
    pub crop_region: Option<CropRegion>,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            fps: 60,
            duration_sec: None,
            restore_token: None,
            prefer_hidden_cursor: true,
            capture_system_audio: false,
            capture_mic: false,
            source_kind: CaptureSourceKind::Monitor,
            target_monitor: None,
            force_repick: false,
            crop_region: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedFrame {
    pub pts_ns: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub monitor_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureResult {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration_ns: u64,
    pub cursor_embedded: bool,
    pub strategy: CaptureCursorStrategy,
    pub restore_token: Option<String>,
    pub frame_count: u64,
    pub events: Vec<TelemetryEvent>,
    pub matched_monitor: Option<String>,
}

pub trait CaptureBackend: Send {
    fn probe(&self) -> Result<PortalProbeReport, CaptureError>;
    fn list_sources(&self) -> Result<Vec<CaptureSourceInfo>, CaptureError>;
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
#[derive(Debug, Default)]
struct UnsupportedBackend;

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
impl CaptureBackend for UnsupportedBackend {
    fn probe(&self) -> Result<PortalProbeReport, CaptureError> {
        Err(CaptureError::UnsupportedPlatform(std::env::consts::OS))
    }

    fn list_sources(&self) -> Result<Vec<CaptureSourceInfo>, CaptureError> {
        Err(CaptureError::UnsupportedPlatform(std::env::consts::OS))
    }
}

pub fn default_backend() -> Box<dyn CaptureBackend> {
    #[cfg(target_os = "linux")]
    {
        Box::new(linux_pipewire::LinuxPipeWireBackend)
    }
    #[cfg(target_os = "windows")]
    {
        Box::new(windows_dxgi::WindowsDxgiBackend)
    }
    #[cfg(target_os = "macos")]
    {
        Box::new(macos_sck::MacosSckBackend)
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        Box::new(UnsupportedBackend)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_info_converts_to_monitor_geometry() {
        let src = CaptureSourceInfo {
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
        };
        let geom = src.to_monitor_geometry();
        assert_eq!(geom.physical_width, 1920);
        assert_eq!(geom.physical_height, 1080);
        assert!((geom.scale - 1.25).abs() < 1e-9);
        assert!((geom.x - 1080.0).abs() < 1e-9);
        assert_eq!(geom.transform, 0);
    }

    #[test]
    fn default_capture_config_has_sane_defaults() {
        let cfg = CaptureConfig::default();
        assert_eq!(cfg.fps, 60);
        assert!(cfg.prefer_hidden_cursor);
        assert!(cfg.duration_sec.is_none());
        assert!(cfg.restore_token.is_none());
        assert_eq!(cfg.source_kind, CaptureSourceKind::Monitor);
        assert!(cfg.target_monitor.is_none());
        assert!(!cfg.force_repick);
        assert!(cfg.crop_region.is_none());
    }
}
