//! macOS ScreenCaptureKit backend scaffold.
//!
//! Planned native integration hooks (see `docs/ADR-001-architecture.md`):
//! - **Display & Window Enumeration:** `SCShareableContent::getShareableContentWithCompletionHandler`
//!   combined with `NSScreen` / `CGDisplayBounds` / `backingScaleFactor` for display geometry and
//!   Retina scaling.
//! - **Clean Cursor-Free Frame Stream:** `SCStream` configured via `SCStreamConfiguration` with
//!   `showsCursor = false`, `pixelFormat = kCVPixelFormatType_32BGRA`, and
//!   `minimumFrameInterval = CMTimeMake(1, fps)`, delivering `CMSampleBuffer` frames anchored on
//!   `CMClockGetHostTimeClock()` (`mach_absolute_time`).
//! - **Cursor & Input Telemetry:** `CGEventTapCreate` (`kCGHIDEventTap` / listen-only) for global
//!   pointer moves, button presses (`kCGEventLeftMouseDown`, `kCGEventRightMouseDown`), scroll
//!   deltas, and `NSCursor::currentSystemCursor` shape classification into
//!   `frameline_core::CursorKind`.

use crate::{CaptureBackend, CaptureError, CaptureSourceInfo, PortalProbeReport};

#[derive(Debug, Default)]
pub struct MacosSckBackend;

impl CaptureBackend for MacosSckBackend {
    fn probe(&self) -> Result<PortalProbeReport, CaptureError> {
        Err(CaptureError::UnsupportedPlatform(
            "macOS ScreenCaptureKit backend not yet wired",
        ))
    }

    fn list_sources(&self) -> Result<Vec<CaptureSourceInfo>, CaptureError> {
        Err(CaptureError::UnsupportedPlatform(
            "macOS ScreenCaptureKit source enumeration not yet wired",
        ))
    }
}
