import * as React from "react";
import {
  AlertCircle,
  AppWindow,
  Crop,
  Loader2,
  Mic,
  Monitor,
  RefreshCw,
  Square,
  Timer,
  Volume2,
  X,
} from "lucide-react";
import {
  resolveMonitorDisplay,
  type CaptureSourceType,
  type MonitorDescriptor,
  type RecordingConfig,
  type StudioState,
} from "@/types/project";
import { studioBridge } from "@/lib/bridge";
import { cn, formatRecordingClock } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { SegmentedControl } from "@/components/ui/segmented";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";

export interface FloatingRecorderPillProps {
  monitors: MonitorDescriptor[];
  previewUrl: string;
  backendMode: StudioState["backend_mode"];
  recordingError: string | null;
  isRecordingBackend: boolean;
  recordingElapsedMs?: number;
  activeRecordingMonitor?: string | null;
  activeRecordingResolution?: [number, number] | null;
  authorizedMonitors?: string[];
  onDismissError?: () => void;
  onResetMonitorToken?: (monitorId?: string) => Promise<void>;
  onStartRecording: (config: RecordingConfig) => Promise<void>;
  onStopRecording: () => Promise<void>;
  onCancelRecording: () => Promise<void>;
  onReturnToStudio: () => void;
}

const SOURCE_OPTIONS: readonly {
  value: CaptureSourceType;
  label: string;
  icon: React.ReactNode;
}[] = [
  { value: "display", label: "Display", icon: <Monitor className="h-3.5 w-3.5" /> },
  { value: "window", label: "Window", icon: <AppWindow className="h-3.5 w-3.5" /> },
  { value: "area", label: "Area", icon: <Crop className="h-3.5 w-3.5" /> },
];

type RecorderPhase = "ready" | "countdown" | "recording";

function pickPreferredMonitorId(monitors: MonitorDescriptor[]): string {
  const primary = monitors.find((m) => m.primary);
  return primary?.id ?? monitors[0]?.id ?? "DP-1";
}

function ViewfinderCornerMarks({
  tone,
}: {
  tone: "idle" | "countdown" | "recording";
}) {
  const stroke =
    tone === "recording"
      ? "var(--record-crimson-top)"
      : tone === "countdown"
        ? "var(--tungsten)"
        : "rgba(244, 242, 236, 0.34)";

  return (
    <div className="pointer-events-none absolute inset-2.5 z-10" aria-hidden="true">
      {/* Top-Left L-mark */}
      <svg
        width="12"
        height="12"
        viewBox="0 0 12 12"
        fill="none"
        className="absolute left-0 top-0"
      >
        <path
          d="M1 11V1H11"
          stroke={stroke}
          strokeWidth="1.4"
          strokeLinecap="square"
        />
      </svg>
      {/* Top-Right L-mark */}
      <svg
        width="12"
        height="12"
        viewBox="0 0 12 12"
        fill="none"
        className="absolute right-0 top-0"
      >
        <path
          d="M1 1H11V11"
          stroke={stroke}
          strokeWidth="1.4"
          strokeLinecap="square"
        />
      </svg>
      {/* Bottom-Left L-mark */}
      <svg
        width="12"
        height="12"
        viewBox="0 0 12 12"
        fill="none"
        className="absolute bottom-0 left-0"
      >
        <path
          d="M1 1V11H11"
          stroke={stroke}
          strokeWidth="1.4"
          strokeLinecap="square"
        />
      </svg>
      {/* Bottom-Right L-mark */}
      <svg
        width="12"
        height="12"
        viewBox="0 0 12 12"
        fill="none"
        className="absolute bottom-0 right-0"
      >
        <path
          d="M11 1V11H1"
          stroke={stroke}
          strokeWidth="1.4"
          strokeLinecap="square"
        />
      </svg>
    </div>
  );
}

export function FloatingRecorderPill({
  monitors,
  previewUrl,
  backendMode,
  recordingError,
  isRecordingBackend,
  recordingElapsedMs = 0,
  activeRecordingMonitor = null,
  activeRecordingResolution = null,
  authorizedMonitors = [],
  onDismissError,
  onResetMonitorToken,
  onStartRecording,
  onStopRecording,
  onCancelRecording,
  onReturnToStudio,
}: FloatingRecorderPillProps) {
  const [source, setSource] = React.useState<CaptureSourceType>("display");
  const [monitorId, setMonitorId] = React.useState<string>(() =>
    pickPreferredMonitorId(monitors),
  );
  const [micEnabled, setMicEnabled] = React.useState(true);
  const [systemEnabled, setSystemEnabled] = React.useState(true);
  const [countdownEnabled, setCountdownEnabled] = React.useState(true);
  const [forceRepickArmed, setForceRepickArmed] = React.useState(false);
  const [isResettingToken, setIsResettingToken] = React.useState(false);

  const [phase, setPhase] = React.useState<RecorderPhase>(() =>
    isRecordingBackend ? "recording" : "ready",
  );
  const [countdownVal, setCountdownVal] = React.useState(3);
  const [elapsedMs, setElapsedMs] = React.useState<number>(() =>
    isRecordingBackend ? recordingElapsedMs : 0,
  );
  const [isStarting, setIsStarting] = React.useState(false);
  const [isStopping, setIsStopping] = React.useState(false);
  const [localError, setLocalError] = React.useState<string | null>(null);

  // Double-buffered monitor preview state (zero flicker during 2s refreshes)
  const [committedPreviewSrc, setCommittedPreviewSrc] = React.useState<string | null>(
    null,
  );
  const [previewStatus, setPreviewStatus] = React.useState<
    "loading" | "ready" | "unavailable"
  >("loading");
  const [hasLiveFrame, setHasLiveFrame] = React.useState(false);
  const [liveFrameDims, setLiveFrameDims] = React.useState<[number, number] | null>(
    null,
  );

  const countdownTimerRef = React.useRef<number | null>(null);
  const clockIntervalRef = React.useRef<number | null>(null);
  const recordStartRef = React.useRef<number>(
    performance.now() - (isRecordingBackend ? recordingElapsedMs : 0),
  );
  const hasManualMonitorChoiceRef = React.useRef<boolean>(false);
  const lastPreviewMonitorRef = React.useRef<string>("");
  const committedObjectUrlRef = React.useRef<string | null>(null);
  const prevBackendRecordingRef = React.useRef<boolean>(isRecordingBackend);
  const liveCanvasRef = React.useRef<HTMLCanvasElement | null>(null);

  React.useEffect(() => {
    return () => {
      if (committedObjectUrlRef.current) {
        URL.revokeObjectURL(committedObjectUrlRef.current);
        committedObjectUrlRef.current = null;
      }
    };
  }, []);

  // Keep preferred/primary monitor selected when async backend probe arrives
  React.useEffect(() => {
    if (monitors.length === 0) return;
    const stillValid = monitors.some((m) => m.id === monitorId);
    if (!hasManualMonitorChoiceRef.current || !stillValid) {
      setMonitorId(pickPreferredMonitorId(monitors));
    }
  }, [monitorId, monitors]);

  const activeMonitor = React.useMemo(
    () =>
      monitors.find((m) => m.id === monitorId) ??
      monitors.find((m) => m.primary) ??
      monitors[0] ?? {
        id: "DP-1",
        name: "DP-1",
        width: 1920,
        height: 1080,
        refresh_hz: 60,
        primary: true,
        transform: 0,
        is_portrait: false,
      },
    [monitors, monitorId],
  );

  const activeMonitorMeta = React.useMemo(
    () => resolveMonitorDisplay(activeMonitor),
    [activeMonitor],
  );

  const isSelectedMonitorAuthorized = React.useMemo(
    () =>
      !forceRepickArmed &&
      authorizedMonitors.some(
        (id) => id === activeMonitor.id || id === activeMonitor.name,
      ),
    [activeMonitor.id, activeMonitor.name, authorizedMonitors, forceRepickArmed],
  );

  // Actual live recording readout (prefers backend active_recording_monitor / resolution / live frame dims)
  const actualRecordingDisplay = React.useMemo(() => {
    const monName = activeRecordingMonitor || activeMonitor.name;
    const matchedMon = monitors.find(
      (m) => m.id === monName || m.name === monName,
    );
    const matchedMeta = matchedMon
      ? resolveMonitorDisplay(matchedMon)
      : activeMonitorMeta;

    const dims: [number, number] = activeRecordingResolution
      ? activeRecordingResolution
      : liveFrameDims
        ? liveFrameDims
        : [matchedMeta.logicalWidth, matchedMeta.logicalHeight];

    const isPortraitStream = dims[1] > dims[0];
    return {
      monitorName: monName,
      width: dims[0],
      height: dims[1],
      isPortrait: isPortraitStream,
      label: `${monName} ${dims[0]}×${dims[1]}${isPortraitStream ? " Vertical" : ""}`,
    };
  }, [
    activeMonitor.name,
    activeMonitorMeta,
    activeRecordingMonitor,
    activeRecordingResolution,
    liveFrameDims,
    monitors,
  ]);

  const clearTimers = React.useCallback(() => {
    if (countdownTimerRef.current !== null) {
      window.clearInterval(countdownTimerRef.current);
      countdownTimerRef.current = null;
    }
    if (clockIntervalRef.current !== null) {
      window.clearInterval(clockIntervalRef.current);
      clockIntervalRef.current = null;
    }
  }, []);

  const startClockLoop = React.useCallback((initialElapsedMs: number) => {
    if (clockIntervalRef.current !== null) {
      window.clearInterval(clockIntervalRef.current);
    }
    recordStartRef.current = performance.now() - Math.max(0, initialElapsedMs);
    setElapsedMs(Math.max(0, initialElapsedMs));
    clockIntervalRef.current = window.setInterval(() => {
      setElapsedMs(performance.now() - recordStartRef.current);
    }, 50);
  }, []);

  React.useEffect(() => clearTimers, [clearTimers]);

  // Synchronize with backend active recording state
  React.useEffect(() => {
    const wasActive = prevBackendRecordingRef.current;
    prevBackendRecordingRef.current = isRecordingBackend;

    if (isRecordingBackend && !isStopping) {
      if (phase !== "recording") {
        clearTimers();
        setPhase("recording");
        startClockLoop(recordingElapsedMs);
      } else if (clockIntervalRef.current === null) {
        startClockLoop(recordingElapsedMs);
      }
    } else if (
      wasActive &&
      !isRecordingBackend &&
      phase === "recording" &&
      !isStopping
    ) {
      clearTimers();
      setPhase("ready");
      setElapsedMs(0);
      setLiveFrameDims(null);
    }
  }, [
    clearTimers,
    isRecordingBackend,
    isStopping,
    phase,
    recordingElapsedMs,
    startClockLoop,
  ]);

  // Double-buffered monitor preview refresh every ~2000ms while ready/countdown
  const shouldPollMonitorPreview = phase !== "recording";
  React.useEffect(() => {
    if (!shouldPollMonitorPreview) return;

    if (backendMode === "offline_demo") {
      setPreviewStatus("unavailable");
      return;
    }

    let cancelled = false;
    let timerId: number | null = null;
    let activeController: AbortController | null = null;

    if (lastPreviewMonitorRef.current !== activeMonitor.name) {
      lastPreviewMonitorRef.current = activeMonitor.name;
      if (committedObjectUrlRef.current) {
        URL.revokeObjectURL(committedObjectUrlRef.current);
        committedObjectUrlRef.current = null;
      }
      setCommittedPreviewSrc(null);
      setPreviewStatus("loading");
    }

    const pollSnapshot = async () => {
      if (cancelled) return;
      if (document.visibilityState === "hidden") {
        timerId = window.setTimeout(() => {
          void pollSnapshot();
        }, 2000);
        return;
      }

      activeController = new AbortController();
      const nextUrl = studioBridge.getMonitorPreviewUrl(
        activeMonitor.name,
        Date.now(),
      );

      try {
        const res = await fetch(nextUrl, {
          method: "GET",
          cache: "no-store",
          signal: activeController.signal,
        });
        if (cancelled) return;

        if (res.status === 204 || !res.ok) {
          setPreviewStatus((prev) => (prev === "ready" ? prev : "unavailable"));
        } else {
          const blob = await res.blob();
          if (cancelled || blob.size === 0) return;

          const objectUrl = URL.createObjectURL(blob);
          const preloader = new Image();
          preloader.src = objectUrl;
          try {
            await preloader.decode();
          } catch {
            // Fall back cleanly if browser rejects decode; img will still render
          }

          if (cancelled) {
            URL.revokeObjectURL(objectUrl);
            return;
          }

          const prevUrl = committedObjectUrlRef.current;
          committedObjectUrlRef.current = objectUrl;
          setCommittedPreviewSrc(objectUrl);
          setPreviewStatus("ready");
          if (prevUrl) {
            window.setTimeout(() => URL.revokeObjectURL(prevUrl), 250);
          }
        }
      } catch {
        if (!cancelled) {
          setPreviewStatus((prev) => (prev === "ready" ? prev : "unavailable"));
        }
      } finally {
        if (!cancelled) {
          timerId = window.setTimeout(() => {
            void pollSnapshot();
          }, 2000);
        }
      }
    };

    void pollSnapshot();

    return () => {
      cancelled = true;
      if (activeController) {
        activeController.abort();
      }
      if (timerId !== null) {
        window.clearTimeout(timerId);
      }
    };
  }, [activeMonitor.name, backendMode, previewUrl, shouldPollMonitorPreview]);

  // Live PipeWire frame canvas loop (~12-15fps) while recording
  React.useEffect(() => {
    if (phase !== "recording") {
      setHasLiveFrame(false);
      setLiveFrameDims(null);
      return;
    }

    if (backendMode === "offline_demo") {
      setHasLiveFrame(false);
      return;
    }

    let cancelled = false;
    let timerId: number | null = null;
    let lastSeq = -1;
    let activeController: AbortController | null = null;
    let cachedCtx: CanvasRenderingContext2D | null = null;
    let cachedImageData: ImageData | null = null;
    let liveFrameShown = false;

    const pollLiveFrame = async () => {
      if (cancelled) return;
      const startTs = performance.now();
      activeController = new AbortController();

      try {
        const frame = await studioBridge.fetchLivePreviewFrame(
          activeController.signal,
        );
        if (!cancelled && frame && frame.seq !== lastSeq) {
          const canvas = liveCanvasRef.current;
          if (canvas) {
            if (canvas.width !== frame.width || canvas.height !== frame.height) {
              canvas.width = frame.width;
              canvas.height = frame.height;
              cachedCtx = canvas.getContext("2d");
              cachedImageData = cachedCtx
                ? cachedCtx.createImageData(frame.width, frame.height)
                : null;
            }
            const ctx = cachedCtx ?? (cachedCtx = canvas.getContext("2d"));
            if (ctx) {
              if (
                !cachedImageData ||
                cachedImageData.width !== frame.width ||
                cachedImageData.height !== frame.height
              ) {
                cachedImageData = ctx.createImageData(frame.width, frame.height);
              }
              cachedImageData.data.set(frame.rgba);
              ctx.putImageData(cachedImageData, 0, 0);
              lastSeq = frame.seq;
              if (!liveFrameShown) {
                liveFrameShown = true;
                setHasLiveFrame(true);
              }
              setLiveFrameDims((prev) =>
                prev && prev[0] === frame.width && prev[1] === frame.height
                  ? prev
                  : [frame.width, frame.height],
              );
            }
          }
        }
      } finally {
        if (!cancelled) {
          const elapsed = performance.now() - startTs;
          const nextDelayMs = Math.max(16, 75 - elapsed);
          timerId = window.setTimeout(() => {
            void pollLiveFrame();
          }, nextDelayMs);
        }
      }
    };

    void pollLiveFrame();

    return () => {
      cancelled = true;
      if (activeController) {
        activeController.abort();
      }
      if (timerId !== null) {
        window.clearTimeout(timerId);
      }
    };
  }, [backendMode, phase, previewUrl]);

  const beginLiveRecording = React.useCallback(async () => {
    clearTimers();
    setLocalError(null);
    onDismissError?.();
    setIsStarting(true);

    const config: RecordingConfig = {
      source,
      monitor_id: activeMonitor.id,
      force_repick: forceRepickArmed,
      mic_enabled: micEnabled,
      system_audio_enabled: systemEnabled,
      webcam_enabled: false,
      countdown_sec: countdownEnabled ? 3 : 0,
    };

    try {
      await onStartRecording(config);
      setForceRepickArmed(false);
      setPhase("recording");
      startClockLoop(0);
    } catch (err) {
      setPhase("ready");
      setElapsedMs(0);
      setLocalError(err instanceof Error ? err.message : String(err));
    } finally {
      setIsStarting(false);
    }
  }, [
    activeMonitor.id,
    clearTimers,
    countdownEnabled,
    forceRepickArmed,
    micEnabled,
    onDismissError,
    onStartRecording,
    source,
    startClockLoop,
    systemEnabled,
  ]);

  const handleRecordTrigger = React.useCallback(() => {
    if (isStarting || isStopping) return;
    setLocalError(null);
    onDismissError?.();

    if (!countdownEnabled) {
      void beginLiveRecording();
      return;
    }
    clearTimers();
    setCountdownVal(3);
    setPhase("countdown");
    let remaining = 3;
    countdownTimerRef.current = window.setInterval(() => {
      remaining -= 1;
      if (remaining <= 0) {
        clearTimers();
        void beginLiveRecording();
      } else {
        setCountdownVal(remaining);
      }
    }, 850);
  }, [
    beginLiveRecording,
    clearTimers,
    countdownEnabled,
    isStarting,
    isStopping,
    onDismissError,
  ]);

  const handleStop = React.useCallback(async () => {
    if (isStopping) return;
    clearTimers();
    setLocalError(null);
    setIsStopping(true);
    try {
      await onStopRecording();
      setPhase("ready");
      setElapsedMs(0);
      setLiveFrameDims(null);
    } catch (err) {
      setLocalError(err instanceof Error ? err.message : String(err));
      setPhase("ready");
      setElapsedMs(0);
    } finally {
      setIsStopping(false);
    }
  }, [clearTimers, isStopping, onStopRecording]);

  const handleCancel = React.useCallback(async () => {
    if (isStopping) return;
    clearTimers();
    const wasRecording = phase === "recording";
    if (!wasRecording) {
      setPhase("ready");
      setElapsedMs(0);
      return;
    }

    setLocalError(null);
    setIsStopping(true);
    try {
      await onCancelRecording();
    } catch (err) {
      setLocalError(err instanceof Error ? err.message : String(err));
    } finally {
      setPhase("ready");
      setElapsedMs(0);
      setLiveFrameDims(null);
      setIsStopping(false);
    }
  }, [clearTimers, isStopping, onCancelRecording, phase]);

  const handleSelectMonitor = React.useCallback((nextId: string) => {
    hasManualMonitorChoiceRef.current = true;
    setMonitorId(nextId);
    setForceRepickArmed(false);
  }, []);

  const handleRepickClick = React.useCallback(async () => {
    if (isResettingToken || isStarting) return;
    setForceRepickArmed(true);
    if (!onResetMonitorToken) return;
    setIsResettingToken(true);
    try {
      await onResetMonitorToken(activeMonitor.id);
    } catch {
      // Keep forceRepickArmed so the next startRecording forces portal picker
    } finally {
      setIsResettingToken(false);
    }
  }, [activeMonitor.id, isResettingToken, isStarting, onResetMonitorToken]);

  const activeError = localError || recordingError;

  const handleDismissActiveError = React.useCallback(() => {
    setLocalError(null);
    onDismissError?.();
  }, [onDismissError]);

  const viewfinderTone =
    phase === "recording"
      ? "recording"
      : phase === "countdown"
        ? "countdown"
        : "idle";

  return (
    <main className="stage-darkroom relative flex flex-1 flex-col items-center justify-center gap-4 px-3 py-4 sm:px-6 overflow-hidden">
      <h1 className="sr-only">Frameline Screen Recorder</h1>

      {/* Cinema Viewfinder Frame (Optical Darkroom Bezel + 12px L-Corner Registration Marks) */}
      <div
        aria-label="Live screen viewfinder"
        className="relative w-full max-w-[780px] aspect-video max-h-[54vh] rounded-[var(--radius-lg)] border border-[var(--hairline-default)] bg-[#0A0B0E] overflow-hidden shadow-[inset_0_1px_0_rgba(255,255,255,0.06),0_24px_60px_-20px_rgba(0,0,0,0.88)]"
      >
        <ViewfinderCornerMarks tone={viewfinderTone} />

        {phase === "recording" ? (
          <>
            {/* Keep last monitor snapshot faintly behind until PipeWire frame #1 arrives */}
            {!hasLiveFrame && committedPreviewSrc && (
              <img
                src={committedPreviewSrc}
                alt={`Starting live capture of ${actualRecordingDisplay.monitorName}`}
                className="absolute inset-0 h-full w-full object-contain opacity-30"
              />
            )}

            <canvas
              ref={liveCanvasRef}
              aria-label={`Live PipeWire recording feed from ${actualRecordingDisplay.monitorName}`}
              className={cn(
                "relative h-full w-full object-contain transition-opacity duration-150",
                hasLiveFrame ? "opacity-100" : "opacity-0",
              )}
            />

            {!hasLiveFrame && (
              <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center gap-2 bg-[rgba(9,10,12,0.52)] px-4 text-center">
                <span className="h-2.5 w-2.5 rounded-full bg-[var(--record-crimson-top)] rec-dot-pulse" />
                <span className="text-[12px] font-medium text-[var(--ink-primary)]">
                  {isStopping
                    ? "Finalizing recording and generating auto-zoom…"
                    : "Connecting to PipeWire capture stream…"}
                </span>
                <span className="tabular-mono text-[11px] text-[var(--ink-muted)]">
                  {actualRecordingDisplay.label}
                </span>
              </div>
            )}

            {/* Top-left live REC badge reflecting ACTUAL stream monitor & dimensions */}
            <div
              className="pointer-events-none absolute left-4 top-4 z-20 inline-flex items-center gap-2 rounded-[var(--radius-pill)] border border-[rgba(255,255,255,0.14)] bg-[rgba(12,13,16,0.90)] px-2.5 py-1 shadow-[0_4px_16px_rgba(0,0,0,0.55)]"
            >
              <span
                className="h-2 w-2 rounded-full bg-[var(--record-crimson-top)] rec-dot-pulse"
                aria-hidden="true"
              />
              <span className="tabular-mono text-[11px] font-semibold text-[var(--ink-primary)]">
                REC {formatRecordingClock(elapsedMs)}
              </span>
              <span className="text-[11px] text-[var(--ink-disabled)]" aria-hidden="true">
                ·
              </span>
              <span className="tabular-mono text-[11px] font-medium text-[var(--ink-secondary)]">
                {isStopping ? "Saving…" : actualRecordingDisplay.label}
              </span>
            </div>
          </>
        ) : (
          <>
            {committedPreviewSrc ? (
              <img
                src={committedPreviewSrc}
                alt={`Live preview of ${activeMonitor.name}`}
                className={cn(
                  "h-full w-full object-contain transition-opacity duration-200",
                  phase === "countdown" && "opacity-40",
                )}
              />
            ) : (
              <div
                className={cn(
                  "flex h-full w-full flex-col items-center justify-center gap-2.5 px-6 text-center transition-opacity duration-200",
                  phase === "countdown" && "opacity-40",
                )}
              >
                <div className="hardware-well flex h-11 w-11 items-center justify-center rounded-[var(--radius-md)] text-[var(--ink-muted)]">
                  {previewStatus === "loading" ? (
                    <Loader2 className="h-4 w-4 animate-spin text-[var(--tungsten)]" aria-hidden="true" />
                  ) : (
                    <Monitor className="h-4 w-4 text-[var(--ink-secondary)]" aria-hidden="true" />
                  )}
                </div>
                <p className="text-[13px] font-semibold text-[var(--ink-primary)] tracking-[-0.01em]">
                  {source === "display"
                    ? activeMonitorMeta.shortLabel
                    : `Ready to record ${source}`}
                </p>
                <p className="max-w-sm text-[11px] text-[var(--ink-muted)] leading-relaxed">
                  {previewStatus === "loading"
                    ? "Acquiring live monitor viewfinder…"
                    : "Lossless capture, isolated audio tracks, and 120 Hz cursor telemetry into a .frameline studio bundle."}
                </p>
              </div>
            )}

            {/* Top-left Viewfinder Preview Readout */}
            <div
              className="pointer-events-none absolute left-4 top-4 z-20 inline-flex items-center gap-1.5 rounded-[var(--radius-pill)] border border-[rgba(255,255,255,0.11)] bg-[rgba(12,13,16,0.90)] px-2.5 py-1 shadow-[0_4px_14px_rgba(0,0,0,0.48)]"
            >
              <span
                className="h-1.5 w-1.5 rounded-full"
                style={{
                  backgroundColor:
                    previewStatus === "ready"
                      ? "var(--tungsten)"
                      : "var(--ink-muted)",
                }}
                aria-hidden="true"
              />
              <span className="tabular-mono text-[11px] font-medium text-[var(--ink-primary)]">
                Preview · {activeMonitor.name} {activeMonitorMeta.logicalWidth}×
                {activeMonitorMeta.logicalHeight}
                {activeMonitorMeta.isPortrait ? " Vertical" : ""}
              </span>
            </div>

            {/* Top-right Quiet Orientation & Portal Token Status Chip */}
            <div
              className="pointer-events-none absolute right-4 top-4 z-20 hidden sm:inline-flex items-center gap-1.5 rounded-[var(--radius-pill)] border border-[rgba(255,255,255,0.09)] bg-[rgba(12,13,16,0.90)] px-2.5 py-1 shadow-[0_4px_12px_rgba(0,0,0,0.44)]"
            >
              <span
                className="h-1.5 w-1.5 rounded-full"
                style={{
                  backgroundColor: isSelectedMonitorAuthorized
                    ? "#9CD6A4"
                    : "var(--tungsten)",
                }}
                aria-hidden="true"
              />
              <span className="text-[10px] font-medium text-[var(--ink-secondary)]">
                {activeMonitorMeta.orientation}
                {forceRepickArmed
                  ? " · Re-pick armed"
                  : isSelectedMonitorAuthorized
                    ? " · Instant"
                    : " · Portal pick"}
              </span>
            </div>

            {/* Circular 3-2-1 Countdown Overlay directly over Viewfinder */}
            {phase === "countdown" && (
              <div
                className="pointer-events-none absolute inset-0 z-30 flex flex-col items-center justify-center gap-3"
                style={{ backgroundColor: "rgba(9, 10, 12, 0.42)" }}
              >
                <div
                  className="tabular-mono flex h-24 w-24 items-center justify-center rounded-full border border-[var(--tungsten-border)] text-[44px] font-semibold text-[var(--ink-primary)]"
                  style={{
                    backgroundColor: "rgba(17, 18, 21, 0.94)",
                    boxShadow: "var(--ring-popover)",
                  }}
                  aria-live="assertive"
                >
                  {countdownVal}
                </div>
                <p
                  className="rounded-[var(--radius-pill)] border border-[var(--hairline-default)] px-3 py-1 text-[12px] font-medium text-[var(--ink-secondary)]"
                  style={{ backgroundColor: "rgba(17, 18, 21, 0.90)" }}
                >
                  Capturing{" "}
                  <span className="tabular-mono text-[var(--tungsten-bright)]">
                    {activeMonitorMeta.shortLabel}
                  </span>
                </p>
              </div>
            )}
          </>
        )}
      </div>

      {/* Inline Darkroom Recording Error Alert Banner */}
      {activeError && (
        <div
          role="alert"
          className="flex w-full max-w-[780px] items-start gap-2.5 rounded-[var(--radius-md)] border px-3 py-2 text-[12px] text-[var(--ink-primary)]"
          style={{
            backgroundColor:
              "color-mix(in srgb, var(--record-crimson) 15%, var(--rack-surface))",
            borderColor:
              "color-mix(in srgb, var(--record-crimson) 48%, transparent)",
          }}
        >
          <AlertCircle
            className="mt-0.5 h-4 w-4 shrink-0 text-[var(--record-crimson-top)]"
            aria-hidden="true"
          />
          <div className="min-w-0 flex-1 leading-snug break-words">
            <span className="font-semibold text-[var(--ink-primary)]">
              Recording error:{" "}
            </span>
            <span className="text-[var(--ink-secondary)]">{activeError}</span>
          </div>
          <button
            type="button"
            onClick={handleDismissActiveError}
            aria-label="Dismiss recording error"
            className="flex h-6 w-6 shrink-0 items-center justify-center rounded-[var(--radius-xs)] text-[var(--ink-muted)] hover:bg-[var(--control-surface)] hover:text-[var(--ink-primary)] focus-ring cursor-pointer"
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      )}

      {/* Zero-Clip Machined Capture Console Deck (2-group responsive layout; never clips at 917px!) */}
      <div
        role="region"
        aria-label="Capture Console Controls"
        className={cn(
          "chassis-surface flex flex-wrap items-center justify-center gap-x-2.5 gap-y-2",
          "w-fit max-w-[calc(100vw-24px)] rounded-[var(--radius-lg)] border border-[var(--hairline-default)] px-2.5 py-2",
          "shadow-[inset_0_1px_0_rgba(255,255,255,0.07),0_18px_46px_-14px_rgba(0,0,0,0.82)]",
        )}
      >
        {phase === "recording" ? (
          <div className="flex flex-wrap items-center justify-center gap-2.5 px-1">
            <div className="hardware-well flex items-center gap-2 rounded-[var(--radius-sm)] px-2.5 h-9">
              <span
                className="h-2.5 w-2.5 rounded-full bg-[var(--record-crimson-top)] rec-dot-pulse"
                aria-hidden="true"
              />
              <span
                className="tabular-mono text-[13px] font-semibold text-[var(--ink-primary)] min-w-[66px]"
                aria-live="off"
              >
                {formatRecordingClock(elapsedMs)}
              </span>
            </div>

            <div className="hidden sm:block h-5 w-px bg-[var(--hairline-default)]" />

            <span className="tabular-mono text-[11px] font-medium text-[var(--ink-secondary)] px-1 whitespace-nowrap">
              {actualRecordingDisplay.label}
            </span>

            <div className="hidden sm:block h-5 w-px bg-[var(--hairline-default)]" />

            <div className="flex items-center gap-1.5">
              <Button
                variant="primary"
                size="md"
                disabled={isStopping}
                onClick={() => void handleStop()}
                className="h-9 px-3.5 rounded-[8px]"
              >
                {isStopping ? (
                  <>
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    <span>Saving…</span>
                  </>
                ) : (
                  <>
                    <Square className="h-3.5 w-3.5 fill-current" />
                    <span>Stop</span>
                  </>
                )}
              </Button>
              <Button
                variant="ghost"
                size="md"
                disabled={isStopping}
                onClick={() => void handleCancel()}
                className="h-9 px-2.5 rounded-[8px]"
                aria-label="Cancel recording"
              >
                <X className="h-3.5 w-3.5" />
                <span>Cancel</span>
              </Button>
            </div>
          </div>
        ) : phase === "countdown" ? (
          <div className="flex items-center gap-2.5 px-2">
            <div className="flex items-center gap-2">
              <span className="h-2 w-2 rounded-full bg-[var(--tungsten)]" />
              <span className="text-[12px] font-medium text-[var(--ink-secondary)]">
                Starting capture in{" "}
                <span className="tabular-mono font-semibold text-[var(--ink-primary)]">
                  {countdownVal}s
                </span>
              </span>
            </div>
            <div className="h-5 w-px bg-[var(--hairline-default)]" />
            <Button
              variant="ghost"
              size="md"
              onClick={() => void handleCancel()}
              className="h-8 px-3 rounded-[var(--radius-sm)]"
            >
              <X className="h-3.5 w-3.5" />
              <span>Cancel</span>
            </Button>
          </div>
        ) : (
          <>
            {/* Console Group 1: Source Rocker + Monitor Selector + Re-pick */}
            <div className="flex flex-wrap items-center justify-center gap-1.5 min-w-0">
              <SegmentedControl
                value={source}
                options={SOURCE_OPTIONS}
                onChange={setSource}
                ariaLabel="Capture source type"
                size="md"
              />

              {/* Active Monitor Selector with Orientation & Authorization LED */}
              <div className="shrink-0">
                <Select value={activeMonitor.id} onValueChange={handleSelectMonitor}>
                  <SelectTrigger
                    aria-label="Active display"
                    className="h-[36px] min-w-[178px] w-auto max-w-[238px] px-2.5 whitespace-nowrap"
                  >
                    <span className="flex items-center gap-2 min-w-0">
                      <span
                        aria-hidden="true"
                        title={
                          isSelectedMonitorAuthorized
                            ? "Authorized — instant capture"
                            : "Wayland portal picker will confirm display"
                        }
                        className="h-1.5 w-1.5 shrink-0 rounded-full"
                        style={{
                          backgroundColor: isSelectedMonitorAuthorized
                            ? "#9CD6A4"
                            : "var(--tungsten)",
                        }}
                      />
                      <SelectValue className="whitespace-nowrap truncate">
                        <span className="tabular-mono block text-[11px] font-medium text-[var(--ink-primary)] whitespace-nowrap truncate">
                          {activeMonitorMeta.shortLabel}
                        </span>
                      </SelectValue>
                    </span>
                  </SelectTrigger>
                  <SelectContent>
                    {monitors.map((m) => {
                      const meta = resolveMonitorDisplay(m);
                      const authed = authorizedMonitors.some(
                        (id) => id === m.id || id === m.name,
                      );
                      return (
                        <SelectItem key={m.id} value={m.id}>
                          <span className="inline-flex items-center gap-2 whitespace-nowrap">
                            <span
                              aria-hidden="true"
                              className="h-1.5 w-1.5 shrink-0 rounded-full"
                              style={{
                                backgroundColor: authed
                                  ? "#9CD6A4"
                                  : "var(--tungsten)",
                              }}
                            />
                            <span className="tabular-mono text-[11px] font-medium text-[var(--ink-primary)]">
                              {m.name} · {meta.logicalWidth}×{meta.logicalHeight}
                            </span>
                            <span className="rounded-[4px] border border-[var(--hairline-subtle)] bg-[var(--well-inset)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--ink-secondary)]">
                              {meta.orientation}
                            </span>
                            {m.refresh_hz ? (
                              <span className="tabular-mono text-[10px] text-[var(--ink-muted)]">
                                {Math.round(m.refresh_hz)}Hz
                              </span>
                            ) : null}
                          </span>
                        </SelectItem>
                      );
                    })}
                  </SelectContent>
                </Select>
              </div>

              {/* Compact Re-pick Keycap */}
              <Tooltip>
                <TooltipTrigger asChild>
                  <Button
                    variant="secondary"
                    size="sm"
                    active={forceRepickArmed}
                    disabled={isResettingToken || isStarting}
                    onClick={() => void handleRepickClick()}
                    aria-label="Re-pick display or window in Wayland picker"
                    aria-pressed={forceRepickArmed}
                    className={cn(
                      "h-[36px] px-2.5 gap-1.5 shrink-0",
                      forceRepickArmed && "text-[var(--tungsten-bright)]",
                    )}
                  >
                    <RefreshCw
                      className={cn(
                        "h-3.5 w-3.5 shrink-0",
                        isResettingToken && "animate-spin",
                        forceRepickArmed
                          ? "text-[var(--tungsten)]"
                          : "text-[var(--ink-secondary)]",
                      )}
                      aria-hidden="true"
                    />
                    <span className="text-[11px]">Re-pick</span>
                  </Button>
                </TooltipTrigger>
                <TooltipContent>
                  <span>Choose display/window in Wayland picker</span>
                </TooltipContent>
              </Tooltip>
            </div>

            <div className="hidden min-[1060px]:block h-5 w-px bg-[var(--hairline-default)]" />

            {/* Console Group 2: Tactile Audio/Countdown Switches + Cinema Shutter Record Button */}
            <div className="flex flex-wrap items-center justify-center gap-1.5">
              <div className="hardware-well flex items-center gap-0.5 p-[3px] rounded-[9px]">
                <ConsoleToggleKey
                  label="Mic"
                  active={micEnabled}
                  onClick={() => setMicEnabled((v) => !v)}
                  icon={<Mic className="h-3.5 w-3.5" />}
                />
                <ConsoleToggleKey
                  label="System"
                  active={systemEnabled}
                  onClick={() => setSystemEnabled((v) => !v)}
                  icon={<Volume2 className="h-3.5 w-3.5" />}
                />
                <ConsoleToggleKey
                  label="3s"
                  ariaLabel="3 second countdown"
                  active={countdownEnabled}
                  onClick={() => setCountdownEnabled((v) => !v)}
                  icon={<Timer className="h-3.5 w-3.5" />}
                />
              </div>

              <div className="pl-1">
                <Button
                  variant="record"
                  size="md"
                  disabled={isStarting}
                  onClick={handleRecordTrigger}
                  className="h-[34px] px-4 rounded-[8px] gap-2"
                >
                  {isStarting ? (
                    <>
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      <span>Starting…</span>
                    </>
                  ) : (
                    <>
                      <span
                        className="h-2 w-2 rounded-full bg-[#FFFFFF] shadow-[0_0_0_1px_rgba(0,0,0,0.2)]"
                        aria-hidden="true"
                      />
                      <span>Record</span>
                    </>
                  )}
                </Button>
              </div>
            </div>
          </>
        )}
      </div>

      {/* Subtle return link to Studio when idle */}
      {phase === "ready" && (
        <button
          type="button"
          onClick={onReturnToStudio}
          className="inline-flex min-h-[28px] items-center text-[12px] font-medium text-[var(--ink-muted)] hover:text-[var(--ink-primary)] focus-ring rounded-[var(--radius-xs)] px-2.5 py-1 cursor-pointer transition-colors duration-150"
        >
          Return to Studio Editor
        </button>
      )}
    </main>
  );
}

function ConsoleToggleKey({
  label,
  ariaLabel,
  active,
  onClick,
  icon,
}: {
  label: string;
  ariaLabel?: string;
  active: boolean;
  onClick: () => void;
  icon: React.ReactNode;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={active}
      aria-label={ariaLabel ?? label}
      onClick={onClick}
      className={cn(
        "inline-flex items-center gap-1.5 h-[30px] px-2.5 rounded-[6px] border text-[11px] font-medium cursor-pointer select-none whitespace-nowrap",
        "pressable focus-ring",
        active
          ? "rocker-keycap-active"
          : "bg-transparent text-[var(--ink-muted)] border-transparent hover:text-[var(--ink-secondary)]",
      )}
    >
      {icon}
      <span>{label}</span>
      <span
        aria-hidden="true"
        className={cn(
          "h-1.5 w-1.5 rounded-full transition-colors duration-150",
          active ? "bg-[var(--tungsten)]" : "bg-[var(--ink-disabled)]",
        )}
      />
    </button>
  );
}
