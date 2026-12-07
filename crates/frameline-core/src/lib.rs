#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod auto_zoom;
pub mod camera;
pub mod cursor_smooth;
pub mod project;
pub mod spring;
pub mod telemetry;
pub mod timeline;

pub use auto_zoom::{AutoZoomConfig, generate_auto_zoom_blocks};
pub use camera::{CameraFrameSample, CameraState, CameraTrackEvaluator, clamp_camera_center};
pub use cursor_smooth::{
    CursorSmoothingPreset, OneEuroFilter1D, OneEuroFilter2D, OneEuroParams, SmoothedCursorSample,
    sample_cursor_at, smooth_telemetry_track,
};
pub use project::{
    AspectRatio, AudioMixConfig, BackgroundStyle, CameraConfig, CanvasStyle, CursorConfig,
    CursorVisualStyle, CutSegment, GradientPreset, GradientSpec, MotionBlurConfig, Project,
    ProjectBundle, ProjectError, SourceMedia, SpeedSegment, Timeline, UndoStack, ZoomBlock,
    ZoomSource, ZoomTarget,
};
pub use spring::{SpringParams, SpringPreset, SpringState};
pub use telemetry::{
    CursorKind, MonitorGeometry, MouseButton, TelemetryEvent, TelemetryKind, normalize_cursor_pos,
    read_events_jsonl, write_events_jsonl,
};
pub use timeline::{SourceTimeSample, TimelineMapper};
