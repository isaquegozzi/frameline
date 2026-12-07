use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::cursor_smooth::CursorSmoothingPreset;
use crate::spring::SpringPreset;
use crate::telemetry::{TelemetryError, TelemetryEvent, read_events_jsonl, write_events_jsonl};

pub const CURRENT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Error)]
pub enum ProjectError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Telemetry error: {0}")]
    Telemetry(#[from] TelemetryError),
    #[error("Unsupported project schema version: {0}")]
    UnsupportedSchema(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AspectRatio {
    #[default]
    #[serde(rename = "16:9")]
    Ratio16x9,
    #[serde(rename = "1:1")]
    Ratio1x1,
    #[serde(rename = "4:3")]
    Ratio4x3,
    #[serde(rename = "9:16")]
    Ratio9x16,
}

impl AspectRatio {
    pub const fn ratio(self) -> f32 {
        match self {
            Self::Ratio16x9 => 16.0 / 9.0,
            Self::Ratio1x1 => 1.0,
            Self::Ratio4x3 => 4.0 / 3.0,
            Self::Ratio9x16 => 9.0 / 16.0,
        }
    }

    pub const fn default_1080_dimensions(self) -> (u32, u32) {
        match self {
            Self::Ratio16x9 => (1920, 1080),
            Self::Ratio1x1 => (1080, 1080),
            Self::Ratio4x3 => (1440, 1080),
            Self::Ratio9x16 => (1080, 1920),
        }
    }

    pub const fn default_4k_dimensions(self) -> (u32, u32) {
        match self {
            Self::Ratio16x9 => (3840, 2160),
            Self::Ratio1x1 => (2160, 2160),
            Self::Ratio4x3 => (2880, 2160),
            Self::Ratio9x16 => (2160, 3840),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GradientPreset {
    #[default]
    ObsidianMist,
    GraphiteStudio,
    AlpineSlate,
    NordicDusk,
    WarmSandstone,
    CedarAmber,
    SilverFog,
    DeepMarine,
    VelvetPlum,
    PaperIvory,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientSpec {
    pub id: GradientPreset,
    pub label: &'static str,
    pub stop_a: [f32; 4],
    pub stop_b: [f32; 4],
    pub stop_c: [f32; 4],
    pub angle_rad: f32,
}

impl GradientPreset {
    pub const ALL: [Self; 10] = [
        Self::ObsidianMist,
        Self::GraphiteStudio,
        Self::AlpineSlate,
        Self::NordicDusk,
        Self::WarmSandstone,
        Self::CedarAmber,
        Self::SilverFog,
        Self::DeepMarine,
        Self::VelvetPlum,
        Self::PaperIvory,
    ];

    pub const fn spec(self) -> GradientSpec {
        match self {
            Self::ObsidianMist => GradientSpec {
                id: self,
                label: "Obsidian Mist",
                stop_a: [0.06, 0.08, 0.12, 1.0],
                stop_b: [0.12, 0.15, 0.22, 1.0],
                stop_c: [0.08, 0.10, 0.14, 1.0],
                angle_rad: 0.65,
            },
            Self::GraphiteStudio => GradientSpec {
                id: self,
                label: "Graphite Studio",
                stop_a: [0.09, 0.095, 0.11, 1.0],
                stop_b: [0.18, 0.19, 0.22, 1.0],
                stop_c: [0.11, 0.115, 0.13, 1.0],
                angle_rad: 0.85,
            },
            Self::AlpineSlate => GradientSpec {
                id: self,
                label: "Alpine Slate",
                stop_a: [0.11, 0.17, 0.24, 1.0],
                stop_b: [0.22, 0.31, 0.42, 1.0],
                stop_c: [0.14, 0.21, 0.29, 1.0],
                angle_rad: 0.55,
            },
            Self::NordicDusk => GradientSpec {
                id: self,
                label: "Nordic Dusk",
                stop_a: [0.13, 0.12, 0.20, 1.0],
                stop_b: [0.24, 0.22, 0.36, 1.0],
                stop_c: [0.15, 0.18, 0.26, 1.0],
                angle_rad: 0.72,
            },
            Self::WarmSandstone => GradientSpec {
                id: self,
                label: "Warm Sandstone",
                stop_a: [0.76, 0.71, 0.65, 1.0],
                stop_b: [0.89, 0.85, 0.79, 1.0],
                stop_c: [0.72, 0.67, 0.62, 1.0],
                angle_rad: 0.60,
            },
            Self::CedarAmber => GradientSpec {
                id: self,
                label: "Cedar Amber",
                stop_a: [0.20, 0.13, 0.10, 1.0],
                stop_b: [0.42, 0.25, 0.17, 1.0],
                stop_c: [0.17, 0.11, 0.10, 1.0],
                angle_rad: 0.50,
            },
            Self::SilverFog => GradientSpec {
                id: self,
                label: "Silver Fog",
                stop_a: [0.78, 0.81, 0.86, 1.0],
                stop_b: [0.91, 0.93, 0.96, 1.0],
                stop_c: [0.82, 0.85, 0.90, 1.0],
                angle_rad: 0.78,
            },
            Self::DeepMarine => GradientSpec {
                id: self,
                label: "Deep Marine",
                stop_a: [0.05, 0.12, 0.18, 1.0],
                stop_b: [0.10, 0.27, 0.34, 1.0],
                stop_c: [0.06, 0.16, 0.23, 1.0],
                angle_rad: 0.62,
            },
            Self::VelvetPlum => GradientSpec {
                id: self,
                label: "Velvet Plum",
                stop_a: [0.16, 0.09, 0.15, 1.0],
                stop_b: [0.31, 0.17, 0.27, 1.0],
                stop_c: [0.12, 0.09, 0.16, 1.0],
                angle_rad: 0.70,
            },
            Self::PaperIvory => GradientSpec {
                id: self,
                label: "Paper Ivory",
                stop_a: [0.91, 0.90, 0.87, 1.0],
                stop_b: [0.96, 0.95, 0.93, 1.0],
                stop_c: [0.87, 0.86, 0.83, 1.0],
                angle_rad: 0.80,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BackgroundStyle {
    Gradient { preset: GradientPreset },
    Solid { rgba: [f32; 4] },
    Wallpaper { path: String, blur_px: f32 },
}

impl Default for BackgroundStyle {
    fn default() -> Self {
        Self::Gradient {
            preset: GradientPreset::AlpineSlate,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceMedia {
    pub video_path: String,
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub duration_ns: u64,
    #[serde(default)]
    pub cursor_embedded: bool,
    #[serde(default)]
    pub audio_system_path: Option<String>,
    #[serde(default)]
    pub audio_mic_path: Option<String>,
    #[serde(default)]
    pub webcam_path: Option<String>,
}

impl SourceMedia {
    pub fn fps(&self) -> f64 {
        if self.fps_den == 0 {
            60.0
        } else {
            f64::from(self.fps_num) / f64::from(self.fps_den)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CutSegment {
    pub id: Uuid,
    pub start_ns: u64,
    pub end_ns: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeedSegment {
    pub id: Uuid,
    pub start_ns: u64,
    pub end_ns: u64,
    pub rate: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ZoomTarget {
    AutoCursor,
    Fixed { x: f32, y: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ZoomSource {
    #[default]
    Auto,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoomBlock {
    pub id: Uuid,
    pub start_ns: u64,
    pub end_ns: u64,
    pub scale: f32,
    pub target: ZoomTarget,
    #[serde(default)]
    pub preset: SpringPreset,
    #[serde(default)]
    pub source: ZoomSource,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Timeline {
    pub trim_start_ns: u64,
    pub trim_end_ns: u64,
    #[serde(default)]
    pub cuts: Vec<CutSegment>,
    #[serde(default)]
    pub speed_segments: Vec<SpeedSegment>,
    #[serde(default)]
    pub zoom_blocks: Vec<ZoomBlock>,
}

impl Timeline {
    pub fn full(duration_ns: u64) -> Self {
        Self {
            trim_start_ns: 0,
            trim_end_ns: duration_ns,
            cuts: Vec::new(),
            speed_segments: Vec::new(),
            zoom_blocks: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanvasStyle {
    pub aspect_ratio: AspectRatio,
    pub output_width: u32,
    pub output_height: u32,
    pub background: BackgroundStyle,
    /// Padding fraction of min(output_width, output_height) in `0.0..=0.25`.
    pub padding: f32,
    pub corner_radius_px: f32,
    pub shadow_opacity: f32,
    pub shadow_blur_px: f32,
    pub shadow_offset_y_px: f32,
    pub inset_border_opacity: f32,
}

impl Default for CanvasStyle {
    fn default() -> Self {
        Self {
            aspect_ratio: AspectRatio::Ratio16x9,
            output_width: 1920,
            output_height: 1080,
            background: BackgroundStyle::default(),
            padding: 0.08,
            corner_radius_px: 18.0,
            shadow_opacity: 0.55,
            shadow_blur_px: 42.0,
            shadow_offset_y_px: 16.0,
            inset_border_opacity: 0.14,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionBlurConfig {
    pub enabled: bool,
    /// Shutter angle normalized in `0.0..=1.0` (`0.5` = 180-degree cinematic shutter).
    pub shutter_angle: f32,
    pub preview_samples: u32,
    pub export_samples: u32,
    pub velocity_threshold: f32,
}

impl Default for MotionBlurConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            shutter_angle: 0.5,
            preview_samples: 8,
            export_samples: 12,
            velocity_threshold: 0.002,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraConfig {
    pub default_preset: SpringPreset,
    pub dead_zone_ratio: f32,
    pub motion_blur: MotionBlurConfig,
}

impl Default for CameraConfig {
    fn default() -> Self {
        Self {
            default_preset: SpringPreset::Smooth,
            dead_zone_ratio: 0.32,
            motion_blur: MotionBlurConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CursorVisualStyle {
    #[default]
    StudioCrisp,
    HighContrast,
    MinimalDot,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CursorConfig {
    pub enabled: bool,
    pub scale: f32,
    pub smoothing: CursorSmoothingPreset,
    pub hide_idle_ms: u64,
    pub click_ripple: bool,
    pub velocity_tilt: bool,
    pub style: CursorVisualStyle,
}

impl Default for CursorConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            scale: 1.35,
            smoothing: CursorSmoothingPreset::Smooth,
            hide_idle_ms: 2500,
            click_ripple: true,
            velocity_tilt: true,
            style: CursorVisualStyle::StudioCrisp,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioMixConfig {
    pub mic_gain_db: f32,
    pub mic_muted: bool,
    pub system_gain_db: f32,
    pub system_muted: bool,
}

impl Default for AudioMixConfig {
    fn default() -> Self {
        Self {
            mic_gain_db: 0.0,
            mic_muted: false,
            system_gain_db: 0.0,
            system_muted: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub schema_version: u32,
    pub id: Uuid,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub source: SourceMedia,
    pub timeline: Timeline,
    pub canvas: CanvasStyle,
    pub camera: CameraConfig,
    pub cursor: CursorConfig,
    pub audio: AudioMixConfig,
}

impl Project {
    pub fn new(name: impl Into<String>, source: SourceMedia) -> Self {
        let duration = source.duration_ns;
        let cursor_enabled = !source.cursor_embedded;
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            id: Uuid::new_v4(),
            name: name.into(),
            created_at: Utc::now(),
            source,
            timeline: Timeline::full(duration),
            canvas: CanvasStyle::default(),
            camera: CameraConfig::default(),
            cursor: CursorConfig {
                enabled: cursor_enabled,
                ..CursorConfig::default()
            },
            audio: AudioMixConfig::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProjectBundle {
    pub root_dir: PathBuf,
    pub project: Project,
    pub events: Vec<TelemetryEvent>,
}

impl ProjectBundle {
    pub fn project_json_path(root: &Path) -> PathBuf {
        root.join("project.json")
    }

    pub fn telemetry_path(root: &Path) -> PathBuf {
        root.join("telemetry").join("events.jsonl")
    }

    pub fn video_abs_path(&self) -> PathBuf {
        self.root_dir.join(&self.project.source.video_path)
    }

    pub fn create_new(
        root_dir: impl AsRef<Path>,
        project: Project,
        events: Vec<TelemetryEvent>,
    ) -> Result<Self, ProjectError> {
        let root = root_dir.as_ref().to_path_buf();
        fs::create_dir_all(root.join("media"))?;
        fs::create_dir_all(root.join("telemetry"))?;
        fs::create_dir_all(root.join("assets"))?;
        fs::create_dir_all(root.join("cache").join("thumbnails"))?;

        let bundle = Self {
            root_dir: root,
            project,
            events,
        };
        bundle.save()?;
        Ok(bundle)
    }

    pub fn save(&self) -> Result<(), ProjectError> {
        let json = serde_json::to_string_pretty(&self.project)?;
        fs::write(Self::project_json_path(&self.root_dir), json)?;
        write_events_jsonl(&Self::telemetry_path(&self.root_dir), &self.events)?;
        Ok(())
    }

    pub fn load(root_dir: impl AsRef<Path>) -> Result<Self, ProjectError> {
        let root = root_dir.as_ref().to_path_buf();
        let raw = fs::read_to_string(Self::project_json_path(&root))?;
        let project: Project = serde_json::from_str(&raw)?;
        if project.schema_version > CURRENT_SCHEMA_VERSION {
            return Err(ProjectError::UnsupportedSchema(project.schema_version));
        }
        let telemetry_file = Self::telemetry_path(&root);
        let events = if telemetry_file.exists() {
            read_events_jsonl(&telemetry_file)?
        } else {
            Vec::new()
        };
        Ok(Self {
            root_dir: root,
            project,
            events,
        })
    }
}

/// Bounded immutable-snapshot Undo/Redo stack for non-destructive project edits.
#[derive(Debug, Clone)]
pub struct UndoStack<T: Clone> {
    past: Vec<T>,
    present: T,
    future: Vec<T>,
    capacity: usize,
}

impl<T: Clone> UndoStack<T> {
    pub fn new(initial: T, capacity: usize) -> Self {
        Self {
            past: Vec::new(),
            present: initial,
            future: Vec::new(),
            capacity: capacity.max(1),
        }
    }

    pub fn current(&self) -> &T {
        &self.present
    }

    pub fn push(&mut self, next: T) {
        let prev = std::mem::replace(&mut self.present, next);
        self.past.push(prev);
        if self.past.len() > self.capacity {
            let overflow = self.past.len() - self.capacity;
            self.past.drain(0..overflow);
        }
        self.future.clear();
    }

    pub fn undo(&mut self) -> Option<&T> {
        let prev = self.past.pop()?;
        let cur = std::mem::replace(&mut self.present, prev);
        self.future.push(cur);
        Some(&self.present)
    }

    pub fn redo(&mut self) -> Option<&T> {
        let next = self.future.pop()?;
        let cur = std::mem::replace(&mut self.present, next);
        self.past.push(cur);
        Some(&self.present)
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_stack_roundtrips_and_truncates_future() {
        let mut stack = UndoStack::new(1_u32, 3);
        stack.push(2);
        stack.push(3);
        stack.push(4);
        stack.push(5); // capacity 3 -> oldest dropped
        assert_eq!(*stack.current(), 5);
        assert_eq!(stack.undo(), Some(&4));
        assert_eq!(stack.undo(), Some(&3));
        assert_eq!(stack.redo(), Some(&4));
        stack.push(99);
        assert!(!stack.can_redo());
        assert_eq!(*stack.current(), 99);
    }
}
