//! Windows DXGI / Windows.Graphics.Capture backend scaffold.
//!
//! Planned native integration hooks (see `docs/ADR-001-architecture.md`):
//! - **Display & Window Enumeration:** `EnumDisplayMonitors` + `GetMonitorInfoW` /
//!   `GetDpiForMonitor` (`MONITOR_DEFAULTTONEAREST`) for physical dimensions, virtual desktop
//!   offset `(x, y)`, and DPI scale factor.
//! - **Clean Cursor-Free Frame Stream:** `Windows.Graphics.Capture` (`GraphicsCaptureSession`
//!   with `SetIsCursorCaptureEnabled(false)` on Windows 10 2004+) backed by D3D11/DXGI staging
//!   or `IDXGIOutputDuplication` fallback on older builds.
//! - **Cursor & Input Telemetry:** High-frequency `GetCursorPos` + `GetCursorInfo` (cursor
//!   visibility and `HCURSOR` shape mapping to `frameline_core::CursorKind`) paired with
//!   optional `SetWindowsHookExW(WH_MOUSE_LL / WH_KEYBOARD_LL)` on a dedicated message-loop
//!   thread anchored to `QueryPerformanceCounter`.

use crate::{CaptureBackend, CaptureError, CaptureSourceInfo, PortalProbeReport};

#[derive(Debug, Default)]
pub struct WindowsDxgiBackend;

impl CaptureBackend for WindowsDxgiBackend {
    fn probe(&self) -> Result<PortalProbeReport, CaptureError> {
        Err(CaptureError::UnsupportedPlatform(
            "Windows DXGI / Windows.Graphics.Capture backend not yet wired",
        ))
    }

    fn list_sources(&self) -> Result<Vec<CaptureSourceInfo>, CaptureError> {
        Err(CaptureError::UnsupportedPlatform(
            "Windows DXGI monitor enumeration not yet wired",
        ))
    }
}
