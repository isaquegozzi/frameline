import { z } from "zod";

export const HostSchema = z.object({
  os: z.string(),
  session: z.string(),
  cpu: z.string(),
  gpu: z.string(),
});

export const FramelineMetricsSchema = z.object({
  stack: z.string(),
  desktop_binary_mb: z.number(),
  cli_binary_mb: z.number(),
  cold_start_ms: z.number(),
  idle_ram_mb: z.number(),
  idle_private_heap_mb: z.number(),
  gpu_warm_ram_mb: z.number(),
  idle_cpu_percent: z.number(),
  gpu_preview_720p_fps: z.number(),
  gpu_preview_720p_ms: z.number(),
  export_1080p60_5s_sec: z.number(),
  export_1080p60_fps: z.number(),
  gpu_stress_600f_rss_delta_mb: z.number(),
  encoder: z.string(),
});

export const ElectronBaselineMetricsSchema = z.object({
  stack: z.string(),
  source_note: z.string(),
  desktop_binary_mb: z.number(),
  cold_start_ms: z.number(),
  idle_ram_mb: z.number(),
  idle_cpu_percent: z.number(),
  export_1080p60_5s_sec: z.number(),
  export_1080p60_fps: z.number(),
});

export const LaunchPropsSchema = z.object({
  measured_at: z.string(),
  host: HostSchema,
  frameline: FramelineMetricsSchema,
  baseline_electron_openscreen: ElectronBaselineMetricsSchema,
});

export type LaunchProps = z.infer<typeof LaunchPropsSchema>;

/**
 * Exact measured values from ../../benchmarks/results.json.
 * Overridable at render time via: --props ../../benchmarks/results.json
 */
export const DEFAULT_LAUNCH_PROPS: LaunchProps = {
  measured_at: "2026-12-07T17:08:07Z",
  host: {
    os: "Omarchy",
    session: "wayland / Hyprland",
    cpu: "AMD Ryzen 5 5600G with Radeon Graphics",
    gpu: "NVIDIA GeForce RTX 3060",
  },
  frameline: {
    stack: "Rust + wgpu (Vulkan) + Tauri 2",
    desktop_binary_mb: 15.4,
    cli_binary_mb: 15.6,
    cold_start_ms: 9.0,
    idle_ram_mb: 8.5,
    idle_private_heap_mb: 1.1,
    gpu_warm_ram_mb: 466.6,
    idle_cpu_percent: 0.0,
    gpu_preview_720p_fps: 767.3,
    gpu_preview_720p_ms: 1.3,
    export_1080p60_5s_sec: 4.32,
    export_1080p60_fps: 69.4,
    gpu_stress_600f_rss_delta_mb: -0.1,
    encoder: "h264_nvenc",
  },
  baseline_electron_openscreen: {
    stack: "Electron + Chromium + Node.js",
    source_note:
      "Published typical Electron/Chromium desktop studio baseline (OpenScreen / Electron v32 Linux x64 AppImage)",
    desktop_binary_mb: 148.0,
    cold_start_ms: 1850.0,
    idle_ram_mb: 420.0,
    idle_cpu_percent: 3.8,
    export_1080p60_5s_sec: 11.4,
    export_1080p60_fps: 26.3,
  },
};

export const FPS = 60;
export const TOTAL_DURATION_FRAMES = 2400;

export const BEATS = {
  hook: { from: 0, durationInFrames: 360 },
  baseline: { from: 360, durationInFrames: 420 },
  reveal: { from: 780, durationInFrames: 540 },
  demo: { from: 1320, durationInFrames: 780 },
  outro: { from: 2100, durationInFrames: 300 },
} as const;
