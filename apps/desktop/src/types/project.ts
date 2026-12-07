export type AspectRatio = "16:9" | "1:1" | "4:3" | "9:16";

export type GradientPreset =
  | "obsidian_mist"
  | "graphite_studio"
  | "alpine_slate"
  | "nordic_dusk"
  | "warm_sandstone"
  | "cedar_amber"
  | "silver_fog"
  | "deep_marine"
  | "velvet_plum"
  | "paper_ivory";

export type BackgroundStyle =
  | { type: "gradient"; preset: GradientPreset }
  | { type: "solid"; rgba: [number, number, number, number] }
  | { type: "wallpaper"; path: string; blur_px: number };

export interface SourceMedia {
  video_path: string;
  width: number;
  height: number;
  fps_num: number;
  fps_den: number;
  duration_ns: number;
  cursor_embedded: boolean;
  audio_system_path: string | null;
  audio_mic_path: string | null;
  webcam_path?: string | null;
}

export interface CutSegment {
  id: string;
  start_ns: number;
  end_ns: number;
}

export interface SpeedSegment {
  id: string;
  start_ns: number;
  end_ns: number;
  rate: number;
}

export type ZoomTarget =
  | { mode: "auto_cursor" }
  | { mode: "fixed"; x: number; y: number };

export type SpringPreset = "snappy" | "smooth" | "cinematic";

export type ZoomSource = "auto" | "manual";

export interface ZoomBlock {
  id: string;
  start_ns: number;
  end_ns: number;
  scale: number;
  target: ZoomTarget;
  preset: SpringPreset;
  source: ZoomSource;
}

export interface Timeline {
  trim_start_ns: number;
  trim_end_ns: number;
  cuts: CutSegment[];
  speed_segments: SpeedSegment[];
  zoom_blocks: ZoomBlock[];
}

export interface CanvasStyle {
  aspect_ratio: AspectRatio;
  output_width: number;
  output_height: number;
  background: BackgroundStyle;
  padding: number;
  corner_radius_px: number;
  shadow_opacity: number;
  shadow_blur_px: number;
  shadow_offset_y_px: number;
  inset_border_opacity: number;
}

export interface MotionBlurConfig {
  enabled: boolean;
  shutter_angle: number;
  preview_samples: number;
  export_samples: number;
  velocity_threshold: number;
}

export interface CameraConfig {
  default_preset: SpringPreset;
  dead_zone_ratio: number;
  motion_blur: MotionBlurConfig;
}

export type CursorSmoothingPreset = "off" | "crisp" | "smooth" | "cinematic";

export type CursorVisualStyle = "studio_crisp" | "high_contrast" | "minimal_dot";

export interface CursorConfig {
  enabled: boolean;
  scale: number;
  smoothing: CursorSmoothingPreset;
  hide_idle_ms: number;
  click_ripple: boolean;
  velocity_tilt: boolean;
  style: CursorVisualStyle;
}

export interface AudioMixConfig {
  mic_gain_db: number;
  mic_muted: boolean;
  system_gain_db: number;
  system_muted: boolean;
}

export interface Project {
  schema_version: number;
  id: string;
  name: string;
  created_at: string;
  source: SourceMedia;
  timeline: Timeline;
  canvas: CanvasStyle;
  camera: CameraConfig;
  cursor: CursorConfig;
  audio: AudioMixConfig;
}

export type ExportPresetId = "web1080p" | "crisp4k" | "compact_gif";

export interface ExportProgressState {
  status: "idle" | "running" | "completed" | "cancelled" | "failed" | "error";
  is_exporting?: boolean;
  frames_written: number;
  total_frames: number;
  percent: number;
  fps: number;
  elapsed_sec: number;
  encoder_used?: string | null;
  output_path?: string | null;
  file_size_bytes?: number | null;
  error?: string | null;
}

export type CaptureSourceType = "display" | "window" | "area";

export interface MonitorDescriptor {
  id: string;
  name: string;
  width: number;
  height: number;
  refresh_hz?: number;
  scale?: number;
  primary?: boolean;
  transform?: number;
  is_portrait?: boolean;
}

export interface MonitorDisplayMeta {
  logicalWidth: number;
  logicalHeight: number;
  isPortrait: boolean;
  orientation: "Vertical" | "Horizontal";
  shortLabel: string;
  detailLabel: string;
}

export function resolveMonitorDisplay(monitor: MonitorDescriptor): MonitorDisplayMeta {
  const rotatedByTransform =
    typeof monitor.transform === "number" && Math.abs(monitor.transform) % 2 === 1;
  const isPortrait = Boolean(
    monitor.is_portrait ?? (rotatedByTransform || monitor.height > monitor.width),
  );
  const swapDims = isPortrait && monitor.width > monitor.height;
  const logicalWidth = swapDims ? monitor.height : monitor.width;
  const logicalHeight = swapDims ? monitor.width : monitor.height;
  const orientation = isPortrait ? "Vertical" : "Horizontal";
  const shortLabel = `${monitor.name} · ${logicalWidth}×${logicalHeight}${isPortrait ? " Vertical" : ""}`;
  const detailLabel = `${monitor.name} · ${logicalWidth}×${logicalHeight} ${orientation}${monitor.refresh_hz ? ` · ${Math.round(monitor.refresh_hz)}Hz` : ""}`;
  return {
    logicalWidth,
    logicalHeight,
    isPortrait,
    orientation,
    shortLabel,
    detailLabel,
  };
}

export interface RecordingConfig {
  source: CaptureSourceType;
  monitor_id: string;
  force_repick?: boolean;
  mic_enabled: boolean;
  system_audio_enabled: boolean;
  webcam_enabled: boolean;
  countdown_sec: number;
}

export interface RecordingState {
  active: boolean;
  elapsed_ms: number;
  source: CaptureSourceType;
  monitor_label: string;
}

export interface RecordingSummary {
  path: string;
  name: string;
  created_at: string;
  duration_ms: number;
  width: number;
  height: number;
  fps: number;
  zoom_count: number;
  is_demo: boolean;
  is_current: boolean;
}

export interface LivePreviewFrame {
  width: number;
  height: number;
  rgba: Uint8ClampedArray<ArrayBuffer>;
  seq: number;
}

export interface StudioState {
  project: Project;
  bundle_path: string;
  can_undo: boolean;
  can_redo: boolean;
  preview_url: string;
  backend_mode: "tauri" | "http" | "offline_demo";
  encoder_label: string;
  monitors: MonitorDescriptor[];
  recording: RecordingState;
  recording_error: string | null;
  active_recording_monitor: string | null;
  active_recording_resolution: [number, number] | null;
  authorized_monitors: string[];
  recordings: RecordingSummary[];
  export_progress: ExportProgressState;
}

export interface GradientPresetMeta {
  id: GradientPreset;
  label: string;
  stopA: [number, number, number, number];
  stopB: [number, number, number, number];
  stopC: [number, number, number, number];
  angleRad: number;
  css: string;
}

function rgbStr(c: [number, number, number, number]): string {
  return `rgb(${Math.round(c[0] * 255)}, ${Math.round(c[1] * 255)}, ${Math.round(c[2] * 255)})`;
}

function makeGradientMeta(
  id: GradientPreset,
  label: string,
  stopA: [number, number, number, number],
  stopB: [number, number, number, number],
  stopC: [number, number, number, number],
  angleRad: number,
): GradientPresetMeta {
  const deg = Math.round((angleRad * 180) / Math.PI + 90);
  return {
    id,
    label,
    stopA,
    stopB,
    stopC,
    angleRad,
    css: `linear-gradient(${deg}deg, ${rgbStr(stopA)} 0%, ${rgbStr(stopB)} 52%, ${rgbStr(stopC)} 100%)`,
  };
}

/** Exact 10 curated studio gradient presets from crates/frameline-core/src/project.rs */
export const GRADIENT_PRESETS: readonly GradientPresetMeta[] = [
  makeGradientMeta("obsidian_mist", "Obsidian Mist", [0.06, 0.08, 0.12, 1], [0.12, 0.15, 0.22, 1], [0.08, 0.1, 0.14, 1], 0.65),
  makeGradientMeta("graphite_studio", "Graphite Studio", [0.09, 0.095, 0.11, 1], [0.18, 0.19, 0.22, 1], [0.11, 0.115, 0.13, 1], 0.85),
  makeGradientMeta("alpine_slate", "Alpine Slate", [0.11, 0.17, 0.24, 1], [0.22, 0.31, 0.42, 1], [0.14, 0.21, 0.29, 1], 0.55),
  makeGradientMeta("nordic_dusk", "Nordic Dusk", [0.13, 0.12, 0.2, 1], [0.24, 0.22, 0.36, 1], [0.15, 0.18, 0.26, 1], 0.72),
  makeGradientMeta("warm_sandstone", "Warm Sandstone", [0.76, 0.71, 0.65, 1], [0.89, 0.85, 0.79, 1], [0.72, 0.67, 0.62, 1], 0.6),
  makeGradientMeta("cedar_amber", "Cedar Amber", [0.2, 0.13, 0.1, 1], [0.42, 0.25, 0.17, 1], [0.17, 0.11, 0.1, 1], 0.5),
  makeGradientMeta("silver_fog", "Silver Fog", [0.78, 0.81, 0.86, 1], [0.91, 0.93, 0.96, 1], [0.82, 0.85, 0.9, 1], 0.78),
  makeGradientMeta("deep_marine", "Deep Marine", [0.05, 0.12, 0.18, 1], [0.1, 0.27, 0.34, 1], [0.06, 0.16, 0.23, 1], 0.62),
  makeGradientMeta("velvet_plum", "Velvet Plum", [0.16, 0.09, 0.15, 1], [0.31, 0.17, 0.27, 1], [0.12, 0.09, 0.16, 1], 0.7),
  makeGradientMeta("paper_ivory", "Paper Ivory", [0.91, 0.9, 0.87, 1], [0.96, 0.95, 0.93, 1], [0.87, 0.86, 0.83, 1], 0.8),
] as const;

export const SOLID_SWATCHES: readonly { label: string; rgba: [number, number, number, number] }[] = [
  { label: "Obsidian", rgba: [0.055, 0.063, 0.078, 1] },
  { label: "Slate Ink", rgba: [0.11, 0.125, 0.153, 1] },
  { label: "Steel Dusk", rgba: [0.169, 0.212, 0.267, 1] },
  { label: "Warm Stone", rgba: [0.22, 0.204, 0.192, 1] },
  { label: "Mist Gray", rgba: [0.82, 0.835, 0.86, 1] },
  { label: "Warm Paper", rgba: [0.937, 0.925, 0.902, 1] },
] as const;

export const ASPECT_RATIO_DIMENSIONS: Record<AspectRatio, { width: number; height: number; ratio: number }> = {
  "16:9": { width: 1920, height: 1080, ratio: 16 / 9 },
  "1:1": { width: 1080, height: 1080, ratio: 1 },
  "4:3": { width: 1440, height: 1080, ratio: 4 / 3 },
  "9:16": { width: 1080, height: 1920, ratio: 9 / 16 },
};
