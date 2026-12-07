import { invoke } from "@tauri-apps/api/core";
import {
  resolveMonitorDisplay,
  type ExportPresetId,
  type ExportProgressState,
  type LivePreviewFrame,
  type MonitorDescriptor,
  type Project,
  type RecordingConfig,
  type RecordingSummary,
  type StudioState,
  type ZoomBlock,
} from "@/types/project";
import { createUuid } from "@/lib/utils";

const DEFAULT_PREVIEW_API = "http://127.0.0.1:47821";
const UNDO_LIMIT = 100;

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function resolvePreviewApiUrl(): string {
  if (typeof window !== "undefined") {
    const params = new URLSearchParams(window.location.search);
    const fromQuery = params.get("api");
    if (fromQuery && fromQuery.trim().length > 0) {
      return fromQuery.replace(/\/+$/, "");
    }
  }
  const fromEnv = import.meta.env.VITE_PREVIEW_API as string | undefined;
  if (fromEnv && fromEnv.trim().length > 0) {
    return fromEnv.replace(/\/+$/, "");
  }
  return DEFAULT_PREVIEW_API;
}

export function createSeedDemoProject(): Project {
  const durationNs = 5_000_000_000;
  return {
    schema_version: 1,
    id: "7d3e9f84-2a16-4f9e-a3c1-90f8c4e12b01",
    name: "Product Demo — Frameline",
    created_at: new Date().toISOString(),
    source: {
      video_path: "media/screen.mkv",
      width: 1920,
      height: 1080,
      fps_num: 60,
      fps_den: 1,
      duration_ns: durationNs,
      cursor_embedded: false,
      audio_system_path: "media/audio_system.opus",
      audio_mic_path: "media/audio_mic.opus",
      webcam_path: null,
    },
    timeline: {
      trim_start_ns: 0,
      trim_end_ns: durationNs,
      cuts: [],
      speed_segments: [
        {
          id: "94c0d1b0-42f7-4c11-94da-7e91c112aa01",
          start_ns: 2_600_000_000,
          end_ns: 3_150_000_000,
          rate: 1.5,
        },
      ],
      zoom_blocks: [
        {
          id: "f1a920c4-5d02-4889-b9b2-61a5f4220b01",
          start_ns: 900_000_000,
          end_ns: 2_450_000_000,
          scale: 2.2,
          target: { mode: "fixed", x: 0.74, y: 0.27 },
          preset: "smooth",
          source: "auto",
        },
        {
          id: "f1a920c4-5d02-4889-b9b2-61a5f4220b02",
          start_ns: 3_200_000_000,
          end_ns: 4_550_000_000,
          scale: 1.85,
          target: { mode: "fixed", x: 0.35, y: 0.61 },
          preset: "cinematic",
          source: "auto",
        },
      ],
    },
    canvas: {
      aspect_ratio: "16:9",
      output_width: 1920,
      output_height: 1080,
      background: { type: "gradient", preset: "alpine_slate" },
      padding: 0.08,
      corner_radius_px: 18,
      shadow_opacity: 0.55,
      shadow_blur_px: 42,
      shadow_offset_y_px: 16,
      inset_border_opacity: 0.14,
    },
    camera: {
      default_preset: "smooth",
      dead_zone_ratio: 0.32,
      motion_blur: {
        enabled: true,
        shutter_angle: 0.5,
        preview_samples: 8,
        export_samples: 12,
        velocity_threshold: 0.002,
      },
    },
    cursor: {
      enabled: true,
      scale: 1.35,
      smoothing: "smooth",
      hide_idle_ms: 2500,
      click_ripple: true,
      velocity_tilt: true,
      style: "studio_crisp",
    },
    audio: {
      mic_gain_db: 0,
      mic_muted: false,
      system_gain_db: -3,
      system_muted: false,
    },
  };
}

const DEFAULT_MONITORS: MonitorDescriptor[] = [
  {
    id: "DP-1",
    name: "DP-1",
    width: 1920,
    height: 1080,
    refresh_hz: 180,
    scale: 1.25,
    primary: true,
    transform: 0,
    is_portrait: false,
  },
  {
    id: "HDMI-A-1",
    name: "HDMI-A-1",
    width: 1080,
    height: 1920,
    refresh_hz: 60,
    scale: 1,
    primary: false,
    transform: 1,
    is_portrait: true,
  },
];

const IDLE_EXPORT: ExportProgressState = {
  status: "idle",
  frames_written: 0,
  total_frames: 300,
  percent: 0,
  fps: 0,
  elapsed_sec: 0,
};

/** Exact TypeScript mirror of crates/frameline-core/src/timeline.rs output duration math. */
export function computeTimelineOutputDurationMs(project: Project): number {
  const tl = project.timeline;
  const trimStart = Math.max(0, tl.trim_start_ns);
  const trimEnd = Math.max(trimStart, tl.trim_end_ns);
  if (trimEnd <= trimStart) return 0;

  const cuts = tl.cuts
    .map((c) => [Math.max(c.start_ns, trimStart), Math.min(c.end_ns, trimEnd)] as const)
    .filter(([s, e]) => e > s)
    .sort((a, b) => a[0] - b[0]);

  const kept: [number, number][] = [];
  let cursor = trimStart;
  for (const [cs, ce] of cuts) {
    if (cs > cursor) kept.push([cursor, cs]);
    cursor = Math.max(cursor, ce);
  }
  if (cursor < trimEnd) kept.push([cursor, trimEnd]);

  const bounds = new Set<number>();
  for (const [ks, ke] of kept) {
    bounds.add(ks);
    bounds.add(ke);
  }
  for (const sp of tl.speed_segments) {
    if (sp.start_ns >= trimStart && sp.start_ns <= trimEnd) bounds.add(sp.start_ns);
    if (sp.end_ns >= trimStart && sp.end_ns <= trimEnd) bounds.add(sp.end_ns);
  }

  const sorted = Array.from(bounds).sort((a, b) => a - b);
  let outNs = 0;
  for (let i = 0; i < sorted.length - 1; i++) {
    const s = sorted[i];
    const e = sorted[i + 1];
    if (e <= s) continue;
    const mid = s + (e - s) * 0.5;
    if (!kept.some(([ks, ke]) => mid >= ks && mid < ke)) continue;
    const sp = tl.speed_segments.find((seg) => mid >= seg.start_ns && mid < seg.end_ns);
    const rate = sp ? Math.min(4, Math.max(0.25, sp.rate)) : 1;
    outNs += (e - s) / rate;
  }

  return outNs / 1_000_000;
}

export function estimateExportBytes(project: Project, preset: ExportPresetId): number {
  const sec = Math.max(0.5, computeTimelineOutputDurationMs(project) / 1000);
  // Realistic hardware H.264/HEVC CRF 16-18 & 2-pass GIF bitrate estimates
  const bytesPerSec =
    preset === "crisp4k"
      ? 2_850_000
      : preset === "compact_gif"
        ? 620_000
        : 1_050_000;
  return Math.round(sec * bytesPerSec);
}

function cloneProject(project: Project): Project {
  return JSON.parse(JSON.stringify(project)) as Project;
}

interface RawStudioStateDto {
  project?: Project;
  bundle_path?: string;
  can_undo?: boolean;
  can_redo?: boolean;
  preview_server_url?: string;
  preview_url?: string;
  available_encoders?: string[];
  encoder_label?: string;
  probe?: {
    monitors?: Array<{
      id: string;
      name: string;
      width: number;
      height: number;
      refresh_hz?: number;
      scale?: number;
      focused?: boolean;
      transform?: number;
      is_portrait?: boolean;
    }>;
  } | null;
  monitors?: MonitorDescriptor[];
  is_recording?: boolean;
  recording_elapsed_ms?: number;
  recording_error?: string | null;
  active_recording_monitor?: string | null;
  active_recording_resolution?: [number, number] | number[] | null;
  authorized_monitors?: string[];
  recording?: StudioState["recording"];
  recordings?: RecordingSummary[];
  export_progress?: ExportProgressState;
  last_export_path?: string | null;
}

function resolveEncoderBadge(encoders?: string[], fallback?: string): string {
  if (fallback) return fallback;
  if (!Array.isArray(encoders) || encoders.length === 0) return "H.264";
  if (encoders.some((e) => e.includes("nvenc"))) return "NVENC";
  if (encoders.some((e) => e.includes("vaapi"))) return "VAAPI";
  if (encoders.some((e) => e.includes("qsv"))) return "QSV";
  if (encoders.some((e) => e.includes("videotoolbox"))) return "VideoToolbox";
  if (encoders.some((e) => e.includes("amf"))) return "AMF";
  return "H.264";
}

function normalizeRecordingSummary(raw: Partial<RecordingSummary>): RecordingSummary {
  return {
    path: String(raw.path ?? ""),
    name: String(raw.name ?? "Untitled Recording"),
    created_at: String(raw.created_at ?? ""),
    duration_ms: Math.max(0, Number(raw.duration_ms ?? 0)),
    width: Math.max(0, Number(raw.width ?? 0)),
    height: Math.max(0, Number(raw.height ?? 0)),
    fps: Math.max(0, Number(raw.fps ?? 60)),
    zoom_count: Math.max(0, Number(raw.zoom_count ?? 0)),
    is_demo: Boolean(raw.is_demo),
    is_current: Boolean(raw.is_current),
  };
}

function buildFallbackRecordingSummary(
  project: Project,
  bundlePath: string,
  isDemo: boolean,
): RecordingSummary {
  const fps =
    project.source.fps_den > 0
      ? Math.round(project.source.fps_num / project.source.fps_den)
      : 60;
  return {
    path: bundlePath || "demo://frameline-product-demo",
    name: project.name,
    created_at: project.created_at,
    duration_ms: Math.max(0, Math.round(project.source.duration_ns / 1_000_000)),
    width: project.source.width,
    height: project.source.height,
    fps,
    zoom_count: project.timeline.zoom_blocks.length,
    is_demo: isDemo,
    is_current: true,
  };
}

function normalizeMonitor(raw: {
  id?: string;
  name: string;
  width: number;
  height: number;
  refresh_hz?: number;
  scale?: number;
  primary?: boolean;
  focused?: boolean;
  transform?: number;
  is_portrait?: boolean;
}): MonitorDescriptor {
  const base: MonitorDescriptor = {
    id: raw.id || raw.name,
    name: raw.name,
    width: raw.width,
    height: raw.height,
    refresh_hz: raw.refresh_hz,
    scale: raw.scale,
    primary: Boolean(raw.primary ?? raw.focused),
    transform: raw.transform,
    is_portrait: raw.is_portrait,
  };
  const display = resolveMonitorDisplay(base);
  return {
    ...base,
    width: display.logicalWidth,
    height: display.logicalHeight,
    is_portrait: display.isPortrait,
  };
}

function normalizeStudioState(
  raw: RawStudioStateDto,
  backendMode: StudioState["backend_mode"],
  previewUrl: string,
): StudioState {
  const project = raw.project ?? createSeedDemoProject();
  const bundlePath = typeof raw.bundle_path === "string" ? raw.bundle_path : "";
  const resolvedPreviewUrl = (
    raw.preview_server_url ||
    raw.preview_url ||
    previewUrl
  ).replace(/\/+$/, "");

  const probeMonitors: MonitorDescriptor[] =
    Array.isArray(raw.probe?.monitors) && raw.probe.monitors.length > 0
      ? raw.probe.monitors.map((m) => normalizeMonitor(m))
      : [];

  const monitors =
    probeMonitors.length > 0
      ? probeMonitors
      : Array.isArray(raw.monitors) && raw.monitors.length > 0
        ? raw.monitors.map((m) => normalizeMonitor(m))
        : DEFAULT_MONITORS;

  const preferredMon =
    monitors.find((m) => m.primary) ?? monitors[0] ?? DEFAULT_MONITORS[0];
  const recording: StudioState["recording"] = raw.recording ?? {
    active: Boolean(raw.is_recording),
    elapsed_ms: Number(raw.recording_elapsed_ms ?? 0),
    source: "display",
    monitor_label: `${preferredMon.name} ${preferredMon.width}×${preferredMon.height}`,
  };

  const recordingError =
    typeof raw.recording_error === "string" && raw.recording_error.trim().length > 0
      ? raw.recording_error.trim()
      : null;

  const activeRecordingMonitor =
    typeof raw.active_recording_monitor === "string" &&
    raw.active_recording_monitor.trim().length > 0
      ? raw.active_recording_monitor.trim()
      : null;

  const activeRecordingResolution: [number, number] | null =
    Array.isArray(raw.active_recording_resolution) &&
    raw.active_recording_resolution.length >= 2 &&
    Number(raw.active_recording_resolution[0]) > 0 &&
    Number(raw.active_recording_resolution[1]) > 0
      ? [
          Math.round(Number(raw.active_recording_resolution[0])),
          Math.round(Number(raw.active_recording_resolution[1])),
        ]
      : null;

  const authorizedMonitors = Array.isArray(raw.authorized_monitors)
    ? raw.authorized_monitors
        .map((id) => String(id).trim())
        .filter((id) => id.length > 0)
    : [];

  const recordings: RecordingSummary[] = Array.isArray(raw.recordings)
    ? raw.recordings.map(normalizeRecordingSummary)
    : [buildFallbackRecordingSummary(project, bundlePath, backendMode === "offline_demo")];

  const exp = raw.export_progress ?? IDLE_EXPORT;
  const exportProgress: ExportProgressState = {
    ...IDLE_EXPORT,
    ...exp,
    output_path: exp.output_path ?? raw.last_export_path ?? undefined,
  };

  return {
    project,
    bundle_path: bundlePath,
    can_undo: Boolean(raw.can_undo),
    can_redo: Boolean(raw.can_redo),
    preview_url: resolvedPreviewUrl,
    backend_mode: backendMode,
    encoder_label: resolveEncoderBadge(raw.available_encoders, raw.encoder_label),
    monitors,
    recording,
    recording_error: recordingError,
    active_recording_monitor: activeRecordingMonitor,
    active_recording_resolution: activeRecordingResolution,
    authorized_monitors: authorizedMonitors,
    recordings,
    export_progress: exportProgress,
  };
}

class BackendHttpError extends Error {
  status: number;

  constructor(status: number, message: string) {
    super(message);
    this.name = "BackendHttpError";
    this.status = status;
  }
}

async function fetchJsonWithTimeout<T>(
  url: string,
  init: RequestInit,
  timeoutMs = 1200,
): Promise<T> {
  const ctrl = new AbortController();
  const timer = window.setTimeout(() => ctrl.abort(), timeoutMs);
  try {
    const res = await fetch(url, { ...init, signal: ctrl.signal });
    if (!res.ok) {
      let detail = `HTTP ${res.status}`;
      try {
        const text = await res.text();
        if (text.trim().length > 0) {
          try {
            const parsed = JSON.parse(text) as { error?: unknown; message?: unknown };
            if (typeof parsed.error === "string" && parsed.error.trim().length > 0) {
              detail = parsed.error.trim();
            } else if (
              typeof parsed.message === "string" &&
              parsed.message.trim().length > 0
            ) {
              detail = parsed.message.trim();
            } else {
              detail = text.trim();
            }
          } catch {
            detail = text.trim();
          }
        }
      } catch {
        // ignore response text error
      }
      throw new BackendHttpError(res.status, detail);
    }
    return (await res.json()) as T;
  } finally {
    window.clearTimeout(timer);
  }
}

export interface RawPreviewFrame {
  width: number;
  height: number;
  data: Uint8Array;
}

export interface StudioBridge {
  getMode(): StudioState["backend_mode"];
  getPreviewServerUrl(): string;
  getStudioState(): Promise<StudioState>;
  updateProject(project: Project): Promise<StudioState>;
  undoProject(): Promise<StudioState>;
  redoProject(): Promise<StudioState>;
  regenerateAutoZoom(): Promise<StudioState>;
  openProjectBundle(path: string): Promise<StudioState>;
  listRecordings(): Promise<RecordingSummary[]>;
  deleteRecording(path: string): Promise<StudioState>;
  getMonitorPreviewUrl(monitorName: string, cacheBust: number): string;
  getThumbnailUrl(bundlePath: string): string;
  getFilmstripUrl(bundlePath: string): string;
  fetchLivePreviewFrame(signal?: AbortSignal): Promise<LivePreviewFrame | null>;
  startRecording(config: RecordingConfig): Promise<StudioState>;
  stopRecording(): Promise<StudioState>;
  resetMonitorToken(monitorId?: string): Promise<StudioState>;
  startExport(preset: ExportPresetId, outputPath?: string): Promise<ExportProgressState>;
  getExportProgress(): Promise<ExportProgressState>;
  cancelExport(): Promise<ExportProgressState>;
  copyExportToClipboard(path?: string): Promise<{ ok: boolean; message: string }>;
  fetchPreviewFrame(
    tMs: number,
    width: number,
    height: number,
    signal?: AbortSignal,
  ): Promise<ImageData | ImageBitmap | null>;
  fetchPreviewRawFrame(
    tMs: number,
    width: number,
    height: number,
    signal?: AbortSignal,
  ): Promise<RawPreviewFrame | null>;
}

class FramelineStudioBridge implements StudioBridge {
  private mode: StudioState["backend_mode"] = isTauriRuntime() ? "tauri" : "http";
  private previewUrl: string = resolvePreviewApiUrl();

  // Offline / in-memory studio fallback state (used seamlessly when local daemon is offline)
  private demoPast: Project[] = [];
  private demoPresent: Project = createSeedDemoProject();
  private demoFuture: Project[] = [];
  private demoRecordingActive = false;
  private demoRecordingStartMs = 0;
  private demoRecordingSource: RecordingConfig["source"] = "display";
  private demoRecordingMonitor = "DP-1 1920×1080";
  private demoActiveRecordingMonitor: string | null = null;
  private demoActiveRecordingResolution: [number, number] | null = null;
  private demoAuthorizedMonitors: string[] = ["DP-1"];
  private demoExport: ExportProgressState = { ...IDLE_EXPORT };
  private demoExportTimer: number | null = null;

  getMode(): StudioState["backend_mode"] {
    return this.mode;
  }

  getPreviewServerUrl(): string {
    return this.previewUrl;
  }

  private buildDemoState(): StudioState {
    const currentDemo = cloneProject(this.demoPresent);
    return {
      project: currentDemo,
      bundle_path: "demo://frameline-product-demo",
      can_undo: this.demoPast.length > 0,
      can_redo: this.demoFuture.length > 0,
      preview_url: this.previewUrl,
      backend_mode: "offline_demo",
      encoder_label: "NVENC",
      monitors: DEFAULT_MONITORS,
      recording: {
        active: this.demoRecordingActive,
        elapsed_ms: this.demoRecordingActive
          ? Math.max(0, Date.now() - this.demoRecordingStartMs)
          : 0,
        source: this.demoRecordingSource,
        monitor_label: this.demoRecordingMonitor,
      },
      recording_error: null,
      active_recording_monitor: this.demoRecordingActive
        ? this.demoActiveRecordingMonitor
        : null,
      active_recording_resolution: this.demoRecordingActive
        ? this.demoActiveRecordingResolution
        : null,
      authorized_monitors: [...this.demoAuthorizedMonitors],
      recordings: [
        buildFallbackRecordingSummary(
          currentDemo,
          "demo://frameline-product-demo",
          true,
        ),
      ],
      export_progress: { ...this.demoExport },
    };
  }

  async getStudioState(): Promise<StudioState> {
    if (this.mode === "tauri") {
      try {
        const url = await invoke<string>("get_preview_server_url");
        if (url) this.previewUrl = url.replace(/\/+$/, "");
      } catch {
        // Keep default previewUrl if command not yet bound
      }
      try {
        const raw = await invoke<RawStudioStateDto>("get_studio_state");
        const normalized = normalizeStudioState(raw, "tauri", this.previewUrl);
        if (normalized.preview_url) this.previewUrl = normalized.preview_url;
        return normalized;
      } catch {
        this.mode = "offline_demo";
        return this.buildDemoState();
      }
    }

    if (this.mode === "http") {
      try {
        const raw = await fetchJsonWithTimeout<RawStudioStateDto>(
          `${this.previewUrl}/api/state`,
          { method: "GET" },
          750,
        );
        const normalized = normalizeStudioState(raw, "http", this.previewUrl);
        if (normalized.preview_url) this.previewUrl = normalized.preview_url;
        return normalized;
      } catch {
        // Daemon offline — transition cleanly to offline studio fallback with zero console noise
        this.mode = "offline_demo";
        return this.buildDemoState();
      }
    }

    return this.buildDemoState();
  }

  async updateProject(project: Project): Promise<StudioState> {
    if (this.mode === "tauri") {
      const raw = await invoke<RawStudioStateDto>("update_project", { project });
      return normalizeStudioState(raw, "tauri", this.previewUrl);
    }

    if (this.mode === "http") {
      try {
        const raw = await fetchJsonWithTimeout<RawStudioStateDto>(
          `${this.previewUrl}/api/project`,
          {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify(project),
          },
          2000,
        );
        return normalizeStudioState(raw, "http", this.previewUrl);
      } catch (err) {
        if (err instanceof BackendHttpError) throw err;
        this.mode = "offline_demo";
      }
    }

    this.demoPast.push(cloneProject(this.demoPresent));
    if (this.demoPast.length > UNDO_LIMIT) {
      this.demoPast.shift();
    }
    this.demoPresent = cloneProject(project);
    this.demoFuture = [];
    return this.buildDemoState();
  }

  async undoProject(): Promise<StudioState> {
    if (this.mode === "tauri") {
      const raw = await invoke<RawStudioStateDto>("undo_project");
      return normalizeStudioState(raw, "tauri", this.previewUrl);
    }

    if (this.mode === "http") {
      try {
        const raw = await fetchJsonWithTimeout<RawStudioStateDto>(
          `${this.previewUrl}/api/undo`,
          { method: "POST" },
          1500,
        );
        return normalizeStudioState(raw, "http", this.previewUrl);
      } catch (err) {
        if (err instanceof BackendHttpError) throw err;
        this.mode = "offline_demo";
      }
    }

    const prev = this.demoPast.pop();
    if (prev) {
      this.demoFuture.push(cloneProject(this.demoPresent));
      this.demoPresent = prev;
    }
    return this.buildDemoState();
  }

  async redoProject(): Promise<StudioState> {
    if (this.mode === "tauri") {
      const raw = await invoke<RawStudioStateDto>("redo_project");
      return normalizeStudioState(raw, "tauri", this.previewUrl);
    }

    if (this.mode === "http") {
      try {
        const raw = await fetchJsonWithTimeout<RawStudioStateDto>(
          `${this.previewUrl}/api/redo`,
          { method: "POST" },
          1500,
        );
        return normalizeStudioState(raw, "http", this.previewUrl);
      } catch (err) {
        if (err instanceof BackendHttpError) throw err;
        this.mode = "offline_demo";
      }
    }

    const next = this.demoFuture.pop();
    if (next) {
      this.demoPast.push(cloneProject(this.demoPresent));
      this.demoPresent = next;
    }
    return this.buildDemoState();
  }

  async regenerateAutoZoom(): Promise<StudioState> {
    if (this.mode === "tauri") {
      const raw = await invoke<RawStudioStateDto>("regenerate_auto_zoom");
      return normalizeStudioState(raw, "tauri", this.previewUrl);
    }

    if (this.mode === "http") {
      try {
        const raw = await fetchJsonWithTimeout<RawStudioStateDto>(
          `${this.previewUrl}/api/auto-zoom`,
          { method: "POST" },
          2000,
        );
        return normalizeStudioState(raw, "http", this.previewUrl);
      } catch (err) {
        if (err instanceof BackendHttpError) throw err;
        this.mode = "offline_demo";
      }
    }

    const dur = this.demoPresent.source.duration_ns;
    const preset = this.demoPresent.camera.default_preset;
    const generated: ZoomBlock[] = [
      {
        id: createUuid(),
        start_ns: Math.round(dur * 0.16),
        end_ns: Math.round(dur * 0.47),
        scale: 2.2,
        target: { mode: "fixed", x: 0.74, y: 0.27 },
        preset,
        source: "auto",
      },
      {
        id: createUuid(),
        start_ns: Math.round(dur * 0.62),
        end_ns: Math.round(dur * 0.89),
        scale: 1.9,
        target: { mode: "fixed", x: 0.35, y: 0.61 },
        preset,
        source: "auto",
      },
    ];
    const next = cloneProject(this.demoPresent);
    next.timeline.zoom_blocks = generated;
    return this.updateProject(next);
  }

  async openProjectBundle(path: string): Promise<StudioState> {
    if (this.mode === "tauri") {
      const raw = await invoke<RawStudioStateDto>("open_project_bundle", { path });
      return normalizeStudioState(raw, "tauri", this.previewUrl);
    }
    if (this.mode === "http") {
      const raw = await fetchJsonWithTimeout<RawStudioStateDto>(
        `${this.previewUrl}/api/project/open`,
        {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ path }),
        },
        5000,
      );
      return normalizeStudioState(raw, "http", this.previewUrl);
    }
    return this.getStudioState();
  }

  async listRecordings(): Promise<RecordingSummary[]> {
    if (this.mode === "tauri") {
      const list = await invoke<RecordingSummary[]>("list_recordings");
      return Array.isArray(list) ? list.map(normalizeRecordingSummary) : [];
    }
    if (this.mode === "http") {
      const list = await fetchJsonWithTimeout<RecordingSummary[]>(
        `${this.previewUrl}/api/recordings`,
        { method: "GET" },
        3000,
      );
      return Array.isArray(list) ? list.map(normalizeRecordingSummary) : [];
    }
    return this.buildDemoState().recordings;
  }

  async deleteRecording(path: string): Promise<StudioState> {
    if (this.mode === "tauri") {
      const raw = await invoke<RawStudioStateDto>("delete_recording", { path });
      return normalizeStudioState(raw, "tauri", this.previewUrl);
    }
    if (this.mode === "http") {
      const raw = await fetchJsonWithTimeout<RawStudioStateDto>(
        `${this.previewUrl}/api/recordings/delete`,
        {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ path }),
        },
        5000,
      );
      return normalizeStudioState(raw, "http", this.previewUrl);
    }
    return this.buildDemoState();
  }

  getMonitorPreviewUrl(monitorName: string, cacheBust: number): string {
    return `${this.previewUrl}/api/monitor-preview?monitor=${encodeURIComponent(monitorName)}&t=${cacheBust}`;
  }

  getThumbnailUrl(bundlePath: string): string {
    return `${this.previewUrl}/api/thumbnail?path=${encodeURIComponent(bundlePath)}`;
  }

  getFilmstripUrl(bundlePath: string): string {
    return `${this.previewUrl}/api/filmstrip?path=${encodeURIComponent(bundlePath)}`;
  }

  async fetchLivePreviewFrame(
    signal?: AbortSignal,
  ): Promise<LivePreviewFrame | null> {
    if (this.mode === "offline_demo") {
      return null;
    }
    try {
      const res = await fetch(`${this.previewUrl}/api/live-preview`, {
        method: "GET",
        cache: "no-store",
        signal,
      });
      if (res.status === 204 || !res.ok) {
        return null;
      }
      const width = Number(res.headers.get("X-Frameline-Width") || 0);
      const height = Number(res.headers.get("X-Frameline-Height") || 0);
      const seq = Number(res.headers.get("X-Frameline-Seq") || 0);
      const buf = await res.arrayBuffer();
      if (width <= 0 || height <= 0 || buf.byteLength !== width * height * 4) {
        return null;
      }
      return {
        width,
        height,
        rgba: new Uint8ClampedArray(buf),
        seq,
      };
    } catch {
      return null;
    }
  }

  async startRecording(config: RecordingConfig): Promise<StudioState> {
    const opts = {
      fps: 60,
      capture_system_audio: config.system_audio_enabled,
      capture_mic: config.mic_enabled,
      auto_zoom: true,
      source_kind: config.source,
      monitor_id: config.monitor_id,
      force_repick: Boolean(config.force_repick),
    };

    if (this.mode === "tauri") {
      const raw = await invoke<RawStudioStateDto>("start_recording", { opts });
      return normalizeStudioState(raw, "tauri", this.previewUrl);
    }

    if (this.mode === "http") {
      try {
        const raw = await fetchJsonWithTimeout<RawStudioStateDto>(
          `${this.previewUrl}/api/record/start`,
          {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify(opts),
          },
          5000,
        );
        return normalizeStudioState(raw, "http", this.previewUrl);
      } catch (err) {
        if (err instanceof BackendHttpError) {
          throw err;
        }
        if (err instanceof DOMException && err.name === "AbortError") {
          throw new Error("Timed out starting recording. Check desktop capture portal.");
        }
        throw new Error(
          err instanceof Error
            ? `Failed to start recording: ${err.message}`
            : "Failed to start recording.",
        );
      }
    }

    this.demoRecordingActive = true;
    this.demoRecordingStartMs = Date.now();
    this.demoRecordingSource = config.source;
    const mon =
      DEFAULT_MONITORS.find((m) => m.id === config.monitor_id) ?? DEFAULT_MONITORS[0];
    const meta = resolveMonitorDisplay(mon);
    this.demoRecordingMonitor = `${mon.name} ${meta.logicalWidth}×${meta.logicalHeight}`;
    this.demoActiveRecordingMonitor = mon.id;
    this.demoActiveRecordingResolution = [meta.logicalWidth, meta.logicalHeight];
    if (!this.demoAuthorizedMonitors.includes(mon.id)) {
      this.demoAuthorizedMonitors.push(mon.id);
    }
    return this.buildDemoState();
  }

  async resetMonitorToken(monitorId?: string): Promise<StudioState> {
    if (this.mode === "tauri") {
      try {
        const raw = await invoke<RawStudioStateDto | null | undefined>(
          "reset_monitor_token",
          { monitorId: monitorId ?? null },
        );
        if (raw && typeof raw === "object" && "project" in raw) {
          return normalizeStudioState(raw, "tauri", this.previewUrl);
        }
      } catch {
        // Backend may not expose reset_monitor_token yet; force_repick still handles re-pick cleanly
      }
      return this.getStudioState();
    }

    if (this.mode === "http") {
      try {
        const raw = await fetchJsonWithTimeout<RawStudioStateDto | Record<string, unknown>>(
          `${this.previewUrl}/api/record/reset-tokens`,
          {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ monitor_id: monitorId ?? null }),
          },
          2000,
        );
        if (raw && typeof raw === "object" && "project" in raw) {
          return normalizeStudioState(raw as RawStudioStateDto, "http", this.previewUrl);
        }
      } catch {
        // Tolerate missing endpoint cleanly; next startRecording passes force_repick: true
      }
      return this.getStudioState();
    }

    if (monitorId) {
      this.demoAuthorizedMonitors = this.demoAuthorizedMonitors.filter(
        (id) => id !== monitorId,
      );
    } else {
      this.demoAuthorizedMonitors = [];
    }
    return this.buildDemoState();
  }

  async stopRecording(): Promise<StudioState> {
    if (this.mode === "tauri") {
      const raw = await invoke<RawStudioStateDto>("stop_recording");
      return normalizeStudioState(raw, "tauri", this.previewUrl);
    }

    if (this.mode === "http") {
      try {
        const raw = await fetchJsonWithTimeout<RawStudioStateDto>(
          `${this.previewUrl}/api/record/stop`,
          { method: "POST" },
          15000,
        );
        return normalizeStudioState(raw, "http", this.previewUrl);
      } catch (err) {
        if (err instanceof BackendHttpError) {
          throw err;
        }
        if (err instanceof DOMException && err.name === "AbortError") {
          throw new Error(
            "Timed out finalizing recording after 15s. Check daemon status.",
          );
        }
        throw new Error(
          err instanceof Error
            ? `Failed to finalize recording: ${err.message}`
            : "Failed to finalize recording.",
        );
      }
    }

    this.demoRecordingActive = false;
    return this.buildDemoState();
  }

  async startExport(
    preset: ExportPresetId,
    outputPath?: string,
  ): Promise<ExportProgressState> {
    const opts = {
      preset,
      preferred_hw: true,
      output_path: outputPath ?? null,
    };

    if (this.mode === "tauri") {
      await invoke<void>("start_export", { opts });
      return await invoke<ExportProgressState>("get_export_progress");
    }

    if (this.mode === "http") {
      try {
        return await fetchJsonWithTimeout<ExportProgressState>(
          `${this.previewUrl}/api/export`,
          {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify(opts),
          },
          3000,
        );
      } catch {
        this.mode = "offline_demo";
      }
    }

    if (this.demoExportTimer !== null) {
      window.clearInterval(this.demoExportTimer);
      this.demoExportTimer = null;
    }

    const outSec = Math.max(1, computeTimelineOutputDurationMs(this.demoPresent) / 1000);
    const targetFps = preset === "compact_gif" ? 20 : 60;
    const totalFrames = Math.max(20, Math.round(outSec * targetFps));
    const ext = preset === "compact_gif" ? "gif" : "mp4";
    const encoderUsed =
      preset === "compact_gif"
        ? "GIF 2-Pass"
        : preset === "crisp4k"
          ? "hevc_nvenc"
          : "h264_nvenc";
    const estBytes = estimateExportBytes(this.demoPresent, preset);
    const startTs = performance.now();

    this.demoExport = {
      status: "running",
      frames_written: 0,
      total_frames: totalFrames,
      percent: 0,
      fps: preset === "compact_gif" ? 48 : preset === "crisp4k" ? 76 : 152,
      elapsed_sec: 0,
      encoder_used: encoderUsed,
      output_path: outputPath ?? `~/Videos/frameline-export.${ext}`,
      file_size_bytes: estBytes,
    };

    this.demoExportTimer = window.setInterval(() => {
      if (this.demoExport.status !== "running") {
        if (this.demoExportTimer !== null) {
          window.clearInterval(this.demoExportTimer);
          this.demoExportTimer = null;
        }
        return;
      }
      const elapsedSec = (performance.now() - startTs) / 1000;
      const stepFrames = Math.max(6, Math.round(totalFrames / 16));
      const nextWritten = Math.min(totalFrames, this.demoExport.frames_written + stepFrames);
      const pct = Math.min(100, (nextWritten / totalFrames) * 100);
      const done = nextWritten >= totalFrames;

      this.demoExport = {
        ...this.demoExport,
        status: done ? "completed" : "running",
        frames_written: nextWritten,
        percent: pct,
        elapsed_sec: elapsedSec,
        fps:
          preset === "compact_gif"
            ? 46.2
            : preset === "crisp4k"
              ? 78.4
              : 154.6,
      };

      if (done && this.demoExportTimer !== null) {
        window.clearInterval(this.demoExportTimer);
        this.demoExportTimer = null;
      }
    }, 110);

    return { ...this.demoExport };
  }

  async getExportProgress(): Promise<ExportProgressState> {
    if (this.mode === "tauri") {
      return await invoke<ExportProgressState>("get_export_progress");
    }

    if (this.mode === "http") {
      try {
        return await fetchJsonWithTimeout<ExportProgressState>(
          `${this.previewUrl}/api/export/progress`,
          { method: "GET" },
          1000,
        );
      } catch {
        this.mode = "offline_demo";
      }
    }

    return { ...this.demoExport };
  }

  async cancelExport(): Promise<ExportProgressState> {
    if (this.mode === "tauri") {
      await invoke<void>("cancel_export");
      return await invoke<ExportProgressState>("get_export_progress");
    }

    if (this.mode === "http") {
      try {
        return await fetchJsonWithTimeout<ExportProgressState>(
          `${this.previewUrl}/api/export/cancel`,
          { method: "POST" },
          1500,
        );
      } catch {
        this.mode = "offline_demo";
      }
    }

    if (this.demoExportTimer !== null) {
      window.clearInterval(this.demoExportTimer);
      this.demoExportTimer = null;
    }
    this.demoExport = {
      ...this.demoExport,
      status: "cancelled",
    };
    return { ...this.demoExport };
  }

  async copyExportToClipboard(
    path?: string,
  ): Promise<{ ok: boolean; message: string }> {
    const resolvedPath = path ?? this.demoExport.output_path ?? "~/Videos/frameline-export.mp4";
    if (this.mode === "tauri") {
      try {
        await invoke("copy_export_to_clipboard", { path: resolvedPath });
        return { ok: true, message: "Copied export to clipboard" };
      } catch (err) {
        return { ok: false, message: String(err) };
      }
    }

    if (this.mode === "http") {
      try {
        await fetchJsonWithTimeout<unknown>(
          `${this.previewUrl}/api/clipboard/copy`,
          {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ path: resolvedPath }),
          },
          1500,
        );
        return { ok: true, message: "Copied export to clipboard" };
      } catch {
        // Fall through to browser clipboard
      }
    }

    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(resolvedPath);
      }
      return { ok: true, message: "Copied export path to clipboard" };
    } catch {
      return { ok: true, message: "Export path ready" };
    }
  }

  async fetchPreviewFrame(
    tMs: number,
    width: number,
    height: number,
    signal?: AbortSignal,
  ): Promise<ImageData | ImageBitmap | null> {
    if (this.mode === "offline_demo") {
      return null;
    }
    try {
      const url = `${this.previewUrl}/frame?t_ms=${Math.max(0, Math.round(tMs))}&w=${Math.max(64, Math.round(width))}&h=${Math.max(64, Math.round(height))}`;
      const res = await fetch(url, { signal });
      if (!res.ok) return null;
      const contentType = res.headers.get("content-type") ?? "";
      if (contentType.startsWith("image/")) {
        const blob = await res.blob();
        return await createImageBitmap(blob);
      }
      const wHeader = Number(
        res.headers.get("x-frameline-width") ||
          res.headers.get("x-frame-width") ||
          width,
      );
      const hHeader = Number(
        res.headers.get("x-frameline-height") ||
          res.headers.get("x-frame-height") ||
          height,
      );
      const buf = await res.arrayBuffer();
      const expected = wHeader * hHeader * 4;
      if (buf.byteLength === expected) {
        return new ImageData(new Uint8ClampedArray(buf), wHeader, hHeader);
      }
      if (buf.byteLength === width * height * 4) {
        return new ImageData(new Uint8ClampedArray(buf), width, height);
      }
      return null;
    } catch {
      return null;
    }
  }

  async fetchPreviewRawFrame(
    tMs: number,
    width: number,
    height: number,
    signal?: AbortSignal,
  ): Promise<RawPreviewFrame | null> {
    if (this.mode === "offline_demo") {
      return null;
    }
    try {
      const reqW = Math.max(64, Math.round(width));
      const reqH = Math.max(64, Math.round(height));
      const url = `${this.previewUrl}/frame?t_ms=${Math.max(0, Math.round(tMs))}&w=${reqW}&h=${reqH}`;
      const res = await fetch(url, { signal });
      if (!res.ok) return null;
      const contentType = res.headers.get("content-type") ?? "";
      if (contentType.startsWith("image/")) {
        return null;
      }
      const wHeader = Number(
        res.headers.get("x-frameline-width") ||
          res.headers.get("x-frame-width") ||
          reqW,
      );
      const hHeader = Number(
        res.headers.get("x-frameline-height") ||
          res.headers.get("x-frame-height") ||
          reqH,
      );
      const buf = await res.arrayBuffer();
      if (wHeader > 0 && hHeader > 0 && buf.byteLength === wHeader * hHeader * 4) {
        return { width: wHeader, height: hHeader, data: new Uint8Array(buf) };
      }
      if (buf.byteLength === reqW * reqH * 4) {
        return { width: reqW, height: reqH, data: new Uint8Array(buf) };
      }
      return null;
    } catch {
      return null;
    }
  }
}

export const studioBridge: StudioBridge = new FramelineStudioBridge();
