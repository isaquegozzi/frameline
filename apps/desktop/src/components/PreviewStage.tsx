import * as React from "react";
import {
  Crosshair,
  FastForward,
  Pause,
  Play,
  Scissors,
  ZoomIn,
} from "lucide-react";
import {
  ASPECT_RATIO_DIMENSIONS,
  type AspectRatio,
  type Project,
  type StudioState,
  type ZoomBlock,
} from "@/types/project";
import { studioBridge } from "@/lib/bridge";
import { type PlaybackClock } from "@/lib/playbackClock";
import { WebGLFrameBlitter } from "@/lib/webglBlitter";
import {
  computeInnerFrameRect,
  renderFallbackStudioFrame,
  sampleDemoCursor,
} from "@/lib/fallbackRenderer";
import { clamp, cn, formatTimecode } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { SegmentedControl, type SegmentedOption } from "@/components/ui/segmented";
import {
  Kbd,
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";

export interface PreviewStageProps {
  project: Project;
  backendMode: StudioState["backend_mode"];
  playbackClock: PlaybackClock;
  playheadMs: number;
  durationMs: number;
  isPlaying: boolean;
  selectedZoomBlock: ZoomBlock | null;
  onTogglePlay: () => void;
  onAspectRatioChange: (ratio: AspectRatio) => void;
  onAddZoomAtPlayhead: () => void;
  onSplitAtPlayhead: () => void;
  onAddSpeedAtPlayhead: () => void;
  onSetFocalPoint: (
    blockId: string,
    x: number,
    y: number,
    commit: boolean,
  ) => void;
}

function AspectFrameGlyph({ ratio }: { ratio: AspectRatio }) {
  const rectProps =
    ratio === "16:9"
      ? { x: 1.5, y: 4.5, width: 11, height: 6 }
      : ratio === "1:1"
        ? { x: 3, y: 3, width: 8, height: 8 }
        : ratio === "4:3"
          ? { x: 2, y: 3.5, width: 10, height: 7.5 }
          : { x: 4, y: 1.5, width: 6, height: 11 };

  return (
    <svg
      width="13"
      height="13"
      viewBox="0 0 14 14"
      fill="none"
      aria-hidden="true"
      className="shrink-0 opacity-85"
    >
      <rect
        {...rectProps}
        rx="1.25"
        stroke="currentColor"
        strokeWidth="1.35"
      />
    </svg>
  );
}

const ASPECT_OPTIONS: readonly SegmentedOption<AspectRatio>[] = [
  { value: "16:9", label: "16:9", icon: <AspectFrameGlyph ratio="16:9" /> },
  { value: "1:1", label: "1:1", icon: <AspectFrameGlyph ratio="1:1" /> },
  { value: "4:3", label: "4:3", icon: <AspectFrameGlyph ratio="4:3" /> },
  { value: "9:16", label: "9:16", icon: <AspectFrameGlyph ratio="9:16" /> },
];

function PreviewStageImpl({
  project,
  backendMode,
  playbackClock,
  playheadMs,
  durationMs,
  isPlaying,
  selectedZoomBlock,
  onTogglePlay,
  onAspectRatioChange,
  onAddZoomAtPlayhead,
  onSplitAtPlayhead,
  onAddSpeedAtPlayhead,
  onSetFocalPoint,
}: PreviewStageProps) {
  const stageContainerRef = React.useRef<HTMLDivElement | null>(null);
  const canvasRef = React.useRef<HTMLCanvasElement | null>(null);
  const frameWrapRef = React.useRef<HTMLDivElement | null>(null);
  const timecodeRef = React.useRef<HTMLSpanElement | null>(null);
  const focalLineXRef = React.useRef<HTMLDivElement | null>(null);
  const focalLineYRef = React.useRef<HTMLDivElement | null>(null);
  const focalRingRef = React.useRef<HTMLDivElement | null>(null);

  const [containerSize, setContainerSize] = React.useState({ w: 960, h: 540 });
  const [draggingFocal, setDraggingFocal] = React.useState(false);
  const [webglFailed, setWebglFailed] = React.useState(false);

  const useWebGl = backendMode !== "offline_demo" && !webglFailed;

  // Measure available stage space so canvas fits any aspect ratio cleanly without overflow
  React.useEffect(() => {
    const el = stageContainerRef.current;
    if (!el) return;

    const update = () => {
      const rect = el.getBoundingClientRect();
      if (rect.width > 0 && rect.height > 0) {
        setContainerSize({
          w: Math.floor(rect.width),
          h: Math.floor(rect.height),
        });
      }
    };

    update();
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const aspectSpec = ASPECT_RATIO_DIMENSIONS[project.canvas.aspect_ratio];

  // Adaptive playback resolution: 720p @ 1x DPR while playing, crisp 960p @ <=1.5x DPR when paused
  const fittedStage = React.useMemo(() => {
    const padX = 28;
    const padY = 20;
    const availW = Math.max(240, containerSize.w - padX * 2);
    const availH = Math.max(160, containerSize.h - padY * 2);
    const targetAr = aspectSpec.ratio;

    let cssW = availW;
    let cssH = availW / targetAr;
    if (cssH > availH) {
      cssH = availH;
      cssW = availH * targetAr;
    }

    const rawDpr = window.devicePixelRatio || 1;
    const isLiveBackend = backendMode !== "offline_demo";
    const effectiveDpr =
      isLiveBackend && isPlaying
        ? 1
        : isLiveBackend
          ? Math.min(rawDpr, 1.5)
          : Math.min(rawDpr, 2);
    const maxEdge = !isLiveBackend ? 1280 : isPlaying ? 720 : 960;

    let pxW = Math.round(cssW * effectiveDpr);
    let pxH = Math.round(cssH * effectiveDpr);
    const largest = Math.max(pxW, pxH);
    if (largest > maxEdge) {
      const s = maxEdge / largest;
      pxW = Math.max(64, Math.round(pxW * s));
      pxH = Math.max(64, Math.round(pxH * s));
    }
    pxW = Math.max(64, pxW - (pxW % 2));
    pxH = Math.max(64, pxH - (pxH % 2));

    return {
      cssW: Math.floor(cssW),
      cssH: Math.floor(cssH),
      pxW,
      pxH,
    };
  }, [aspectSpec.ratio, backendMode, containerSize.h, containerSize.w, isPlaying]);

  // Mutable refs for zero-re-render imperative frame & overlay updates
  const projectRef = React.useRef(project);
  projectRef.current = project;
  const durationMsRef = React.useRef(durationMs);
  durationMsRef.current = durationMs;
  const isPlayingRef = React.useRef(isPlaying);
  isPlayingRef.current = isPlaying;
  const selectedZoomBlockRef = React.useRef(selectedZoomBlock);
  selectedZoomBlockRef.current = selectedZoomBlock;
  const useWebGlRef = React.useRef(useWebGl);
  useWebGlRef.current = useWebGl;
  const fittedStageRef = React.useRef(fittedStage);
  fittedStageRef.current = fittedStage;

  const blitterRef = React.useRef<WebGLFrameBlitter | null>(null);
  const fallbackCanvasRef = React.useRef<HTMLCanvasElement | null>(null);
  const fallback2dImageDataRef = React.useRef<ImageData | null>(null);
  const hasLiveFrameRef = React.useRef<boolean>(false);

  const pausedInFlightRef = React.useRef<boolean>(false);
  const pausedQueuedRef = React.useRef<number | null>(null);
  const pausedAbortRef = React.useRef<AbortController | null>(null);

  // Manage WebGL2/WebGL1 blitter lifecycle (canvas key swaps cleanly between "gl" and "2d")
  React.useEffect(() => {
    if (!useWebGl) {
      if (blitterRef.current) {
        blitterRef.current.dispose();
        blitterRef.current = null;
      }
      return;
    }

    const canvas = canvasRef.current;
    if (!canvas) return;

    const blitter = WebGLFrameBlitter.create(canvas);
    if (!blitter) {
      setWebglFailed(true);
      return;
    }

    blitterRef.current = blitter;
    hasLiveFrameRef.current = false;

    const handleContextLost = (e: Event) => {
      e.preventDefault();
      setWebglFailed(true);
    };
    canvas.addEventListener("webglcontextlost", handleContextLost);

    return () => {
      canvas.removeEventListener("webglcontextlost", handleContextLost);
      blitter.dispose();
      if (blitterRef.current === blitter) {
        blitterRef.current = null;
      }
    };
  }, [useWebGl]);

  const drawOfflineCanvas = React.useCallback((tMs: number) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const { pxW, pxH } = fittedStageRef.current;
    if (canvas.width !== pxW || canvas.height !== pxH) {
      canvas.width = pxW;
      canvas.height = pxH;
    }
    renderFallbackStudioFrame(ctx, pxW, pxH, projectRef.current, tMs);
  }, []);

  const blitFallbackFrame = React.useCallback((tMs: number, pxW: number, pxH: number) => {
    if (useWebGlRef.current && blitterRef.current) {
      let offscreen = fallbackCanvasRef.current;
      if (!offscreen) {
        offscreen = document.createElement("canvas");
        fallbackCanvasRef.current = offscreen;
      }
      if (offscreen.width !== pxW || offscreen.height !== pxH) {
        offscreen.width = pxW;
        offscreen.height = pxH;
      }
      const ctx = offscreen.getContext("2d");
      if (ctx) {
        renderFallbackStudioFrame(ctx, pxW, pxH, projectRef.current, tMs);
        blitterRef.current.blitCanvas(offscreen);
      }
      return;
    }

    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    if (canvas.width !== pxW || canvas.height !== pxH) {
      canvas.width = pxW;
      canvas.height = pxH;
    }
    renderFallbackStudioFrame(ctx, pxW, pxH, projectRef.current, tMs);
  }, []);

  const blitRawFrame = React.useCallback(
    (data: Uint8Array, width: number, height: number): boolean => {
      if (useWebGlRef.current) {
        let blitter = blitterRef.current;
        if (!blitter && canvasRef.current) {
          blitter = WebGLFrameBlitter.create(canvasRef.current);
          if (!blitter) {
            setWebglFailed(true);
            return false;
          }
          blitterRef.current = blitter;
        }
        if (!blitter) return false;
        const ok = blitter.blit(data, width, height);
        if (ok) {
          hasLiveFrameRef.current = true;
        }
        return ok;
      }

      const canvas = canvasRef.current;
      if (!canvas) return false;
      if (canvas.width !== width || canvas.height !== height) {
        canvas.width = width;
        canvas.height = height;
      }
      const ctx = canvas.getContext("2d");
      if (!ctx) return false;

      let img = fallback2dImageDataRef.current;
      if (!img || img.width !== width || img.height !== height) {
        img = ctx.createImageData(width, height);
        fallback2dImageDataRef.current = img;
      }
      img.data.set(data);
      ctx.putImageData(img, 0, 0);
      hasLiveFrameRef.current = true;
      return true;
    },
    [],
  );

  // Single-slot coalesced paused/scrub frame fetcher (crisp 960p, zero ImageData churn)
  const requestPausedFrame = React.useCallback(
    (tMs: number) => {
      if (isPlayingRef.current || backendMode === "offline_demo") return;

      if (pausedInFlightRef.current) {
        pausedQueuedRef.current = tMs;
        return;
      }

      pausedInFlightRef.current = true;
      const controller = new AbortController();
      pausedAbortRef.current = controller;
      const { pxW, pxH } = fittedStageRef.current;

      void studioBridge
        .fetchPreviewRawFrame(tMs, pxW, pxH, controller.signal)
        .then((frame) => {
          if (controller.signal.aborted || isPlayingRef.current) return;
          if (frame) {
            blitRawFrame(frame.data, frame.width, frame.height);
          } else if (!hasLiveFrameRef.current) {
            blitFallbackFrame(tMs, pxW, pxH);
          }
        })
        .finally(() => {
          if (pausedAbortRef.current === controller) {
            pausedAbortRef.current = null;
          }
          pausedInFlightRef.current = false;
          if (!isPlayingRef.current && pausedQueuedRef.current !== null) {
            const nextT = pausedQueuedRef.current;
            pausedQueuedRef.current = null;
            requestPausedFrame(nextT);
          }
        });
    },
    [backendMode, blitFallbackFrame, blitRawFrame],
  );

  // Abort any in-flight paused fetch on unmount
  React.useEffect(() => {
    return () => {
      if (pausedAbortRef.current) {
        pausedAbortRef.current.abort();
        pausedAbortRef.current = null;
      }
      pausedQueuedRef.current = null;
    };
  }, []);

  // Paused / scrub / project-edit redraws (plus immediate crisp 960p fetch when playback pauses)
  React.useEffect(() => {
    if (backendMode === "offline_demo") {
      drawOfflineCanvas(playbackClock.getMs());
      return;
    }
    if (!isPlaying) {
      requestPausedFrame(playheadMs);
    }
  }, [
    backendMode,
    drawOfflineCanvas,
    fittedStage,
    isPlaying,
    playbackClock,
    playheadMs,
    project,
    requestPausedFrame,
    useWebGl,
  ]);

  // Autonomous fetch-blit loop during live playback (0 React re-renders, <=1 in-flight, >=8ms dedupe)
  React.useEffect(() => {
    if (!isPlaying || backendMode === "offline_demo") return;

    if (pausedAbortRef.current) {
      pausedAbortRef.current.abort();
      pausedAbortRef.current = null;
    }
    pausedQueuedRef.current = null;

    let cancelled = false;
    let inFlight = false;
    let lastRequestedMs = Number.NEGATIVE_INFINITY;
    let activeController: AbortController | null = null;

    const pump = () => {
      if (cancelled || inFlight) return;
      const roundedMs = Math.round(playbackClock.getMs());
      if (Math.abs(roundedMs - lastRequestedMs) < 8) {
        return;
      }

      inFlight = true;
      lastRequestedMs = roundedMs;
      const controller = new AbortController();
      activeController = controller;
      const { pxW, pxH } = fittedStageRef.current;

      void studioBridge
        .fetchPreviewRawFrame(roundedMs, pxW, pxH, controller.signal)
        .then((frame) => {
          if (cancelled || controller.signal.aborted) return;
          if (frame) {
            blitRawFrame(frame.data, frame.width, frame.height);
          }
        })
        .finally(() => {
          if (activeController === controller) {
            activeController = null;
          }
          inFlight = false;
          if (!cancelled) {
            const nextRounded = Math.round(playbackClock.getMs());
            if (Math.abs(nextRounded - lastRequestedMs) >= 8) {
              pump();
            }
          }
        });
    };

    pump();
    const unsubscribe = playbackClock.subscribe(() => {
      if (!inFlight && !cancelled) {
        pump();
      }
    });

    return () => {
      cancelled = true;
      unsubscribe();
      if (activeController) {
        activeController.abort();
      }
    };
  }, [backendMode, blitRawFrame, isPlaying, playbackClock]);

  // Zero-re-render offline demo Canvas2D playback loop
  React.useEffect(() => {
    if (!isPlaying || backendMode !== "offline_demo") return;
    return playbackClock.subscribe((ms) => {
      drawOfflineCanvas(ms);
    });
  }, [backendMode, drawOfflineCanvas, isPlaying, playbackClock]);

  // Compute CSS inner frame rectangle for Direct Focal Aperture Picking
  const innerFrameCss = React.useMemo(
    () =>
      computeInnerFrameRect(
        fittedStage.cssW,
        fittedStage.cssH,
        project.source.width,
        project.source.height,
        project.canvas.padding,
      ),
    [
      fittedStage.cssH,
      fittedStage.cssW,
      project.canvas.padding,
      project.source.height,
      project.source.width,
    ],
  );
  const innerFrameCssRef = React.useRef(innerFrameCss);
  innerFrameCssRef.current = innerFrameCss;

  // Imperative timecode & auto-cursor focal reticle updates via playbackClock (0 React state writes)
  React.useEffect(() => {
    const syncOverlay = (ms: number) => {
      const tcEl = timecodeRef.current;
      if (tcEl) {
        const nextText = formatTimecode(ms);
        if (tcEl.textContent !== nextText) {
          tcEl.textContent = nextText;
        }
      }

      const block = selectedZoomBlockRef.current;
      if (block && block.target.mode !== "fixed") {
        const cursor = sampleDemoCursor(ms, durationMsRef.current);
        const frame = innerFrameCssRef.current;
        const xPx = frame.x + cursor.x * frame.w;
        const yPx = frame.y + cursor.y * frame.h;
        if (focalLineXRef.current) {
          focalLineXRef.current.style.transform = `translate3d(${xPx}px, 0, 0)`;
        }
        if (focalLineYRef.current) {
          focalLineYRef.current.style.transform = `translate3d(0, ${yPx}px, 0)`;
        }
        if (focalRingRef.current) {
          focalRingRef.current.style.transform = `translate3d(${xPx}px, ${yPx}px, 0)`;
        }
      }
    };

    syncOverlay(playbackClock.getMs());
    return playbackClock.subscribe(syncOverlay);
  }, [playbackClock]);

  const liveClockMs = playbackClock.getMs();
  const focalCoords = React.useMemo(() => {
    if (!selectedZoomBlock) return null;
    if (selectedZoomBlock.target.mode === "fixed") {
      return {
        x: selectedZoomBlock.target.x,
        y: selectedZoomBlock.target.y,
        isFixed: true,
      };
    }
    const cursor = sampleDemoCursor(liveClockMs, durationMs);
    return { x: cursor.x, y: cursor.y, isFixed: false };
  }, [durationMs, liveClockMs, selectedZoomBlock]);

  const updateFocalFromPointer = React.useCallback(
    (clientX: number, clientY: number, commit: boolean) => {
      if (!selectedZoomBlock || !frameWrapRef.current) return;
      const rect = frameWrapRef.current.getBoundingClientRect();
      const localX = clientX - rect.left;
      const localY = clientY - rect.top;
      const nx = clamp(
        (localX - innerFrameCss.x) / Math.max(innerFrameCss.w, 1),
        0.02,
        0.98,
      );
      const ny = clamp(
        (localY - innerFrameCss.y) / Math.max(innerFrameCss.h, 1),
        0.02,
        0.98,
      );
      onSetFocalPoint(
        selectedZoomBlock.id,
        Number(nx.toFixed(3)),
        Number(ny.toFixed(3)),
        commit,
      );
    },
    [innerFrameCss, onSetFocalPoint, selectedZoomBlock],
  );

  const handleStagePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!selectedZoomBlock) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    setDraggingFocal(true);
    updateFocalFromPointer(e.clientX, e.clientY, false);
  };

  const handleStagePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!draggingFocal || !selectedZoomBlock) return;
    updateFocalFromPointer(e.clientX, e.clientY, false);
  };

  const handleStagePointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!draggingFocal || !selectedZoomBlock) return;
    setDraggingFocal(false);
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    updateFocalFromPointer(e.clientX, e.clientY, true);
  };

  return (
    <section
      aria-label="Preview Stage"
      className="stage-darkroom flex flex-1 min-w-0 min-h-0 flex-col"
    >
      {/* Optical Darkroom Viewport */}
      <div
        ref={stageContainerRef}
        className="relative flex flex-1 min-h-0 w-full items-center justify-center overflow-hidden"
      >
        <div
          ref={frameWrapRef}
          onPointerDown={handleStagePointerDown}
          onPointerMove={handleStagePointerMove}
          onPointerUp={handleStagePointerUp}
          onPointerCancel={handleStagePointerUp}
          style={{
            width: `${fittedStage.cssW}px`,
            height: `${fittedStage.cssH}px`,
          }}
          className={cn(
            "relative overflow-hidden rounded-[var(--radius-md)] border border-[rgba(255,255,255,0.10)] bg-[var(--well-inset)]",
            "shadow-[0_24px_64px_-22px_rgba(0,0,0,0.88)]",
            selectedZoomBlock && "cursor-crosshair",
          )}
        >
          <canvas
            key={useWebGl ? "gl" : "2d"}
            ref={canvasRef}
            className="block h-full w-full"
          />

          {/* Signature Interaction: Cinema Tungsten Optical Focal Aperture Reticle */}
          {selectedZoomBlock && focalCoords && (
            <div
              aria-label="Zoom focal aperture reticle"
              className="pointer-events-none absolute inset-0"
            >
              {/* Subtle dashed screen bounds indicator while aiming */}
              <div
                className="absolute border border-dashed border-[var(--tungsten-border)] rounded-[4px]"
                style={{
                  left: `${innerFrameCss.x}px`,
                  top: `${innerFrameCss.y}px`,
                  width: `${innerFrameCss.w}px`,
                  height: `${innerFrameCss.h}px`,
                }}
              />

              {/* Tungsten Crosshair Hairlines */}
              <div
                ref={focalLineXRef}
                className="absolute left-0 top-0 bottom-0 w-px will-change-transform"
                style={{
                  transform: `translate3d(${innerFrameCss.x + focalCoords.x * innerFrameCss.w}px, 0, 0)`,
                  backgroundColor: "rgba(232, 164, 76, 0.34)",
                }}
              />
              <div
                ref={focalLineYRef}
                className="absolute left-0 right-0 top-0 h-px will-change-transform"
                style={{
                  transform: `translate3d(0, ${innerFrameCss.y + focalCoords.y * innerFrameCss.h}px, 0)`,
                  backgroundColor: "rgba(232, 164, 76, 0.34)",
                }}
              />

              {/* Center Optical Aperture Ring + Recessed Mono Coordinate Readout */}
              <div
                ref={focalRingRef}
                className="absolute left-0 top-0 will-change-transform"
                style={{
                  transform: `translate3d(${innerFrameCss.x + focalCoords.x * innerFrameCss.w}px, ${innerFrameCss.y + focalCoords.y * innerFrameCss.h}px, 0)`,
                }}
              >
                <div className="-translate-x-1/2 -translate-y-1/2">
                  <div
                    className={cn(
                      "relative flex h-8 w-8 items-center justify-center rounded-full border-[1.5px] shadow-[0_2px_10px_rgba(0,0,0,0.65)]",
                      focalCoords.isFixed
                        ? "border-[var(--tungsten)] bg-[rgba(12,13,16,0.52)]"
                        : "border-dashed border-[var(--tungsten-bright)] bg-[rgba(12,13,16,0.42)]",
                    )}
                  >
                    <span className="h-1.5 w-1.5 rounded-full bg-[var(--tungsten)] ring-2 ring-[rgba(9,10,12,0.7)]" />
                  </div>

                  <div className="hardware-well absolute left-1/2 top-9 -translate-x-1/2 whitespace-nowrap rounded-[var(--radius-xs)] border-[var(--tungsten-border)] bg-[rgba(12,13,16,0.92)] px-2 py-0.5 text-[10px] font-medium text-[var(--tungsten-bright)] tabular-mono shadow-[0_4px_14px_rgba(0,0,0,0.65)]">
                    {focalCoords.isFixed
                      ? `${focalCoords.x.toFixed(2)}, ${focalCoords.y.toFixed(2)} · ${selectedZoomBlock.scale.toFixed(1)}×`
                      : "Auto Cursor · Drag to lock"}
                  </div>
                </div>
              </div>

              {/* Top-left subtle Tungsten Aperture indicator */}
              <div className="hardware-well absolute left-2.5 top-2.5 inline-flex items-center gap-1.5 rounded-[var(--radius-xs)] border-[var(--tungsten-border)] bg-[rgba(12,13,16,0.88)] px-2 py-1 text-[11px] font-medium text-[var(--tungsten-bright)]">
                <Crosshair className="h-3 w-3 text-[var(--tungsten)]" />
                <span>Focal Aperture</span>
              </div>
            </div>
          )}
        </div>
      </div>

      {/* Machined Studio Transport & Quick-Action Console */}
      <div className="chassis-surface flex h-[48px] shrink-0 items-center justify-between gap-1.5 lg:gap-3 border-t border-[var(--hairline-default)] px-2.5 lg:px-3.5 min-w-0 overflow-hidden">
        {/* Left: Machined Round Play/Pause + Recessed IBM Plex Mono Timecode Well */}
        <div className="flex items-center gap-2 shrink-0">
          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                variant="secondary"
                size="icon"
                onClick={onTogglePlay}
                aria-label={isPlaying ? "Pause playback" : "Play preview"}
                className="h-8 w-8 rounded-full"
              >
                {isPlaying ? (
                  <Pause className="h-3.5 w-3.5 fill-current text-[var(--tungsten)]" />
                ) : (
                  <Play className="h-3.5 w-3.5 fill-current translate-x-[1px] text-[var(--ink-primary)]" />
                )}
              </Button>
            </TooltipTrigger>
            <TooltipContent>
              <span>{isPlaying ? "Pause" : "Play"}</span>
              <Kbd>Space</Kbd>
            </TooltipContent>
          </Tooltip>

          <div
            className="hardware-well tabular-mono flex h-8 items-center gap-1.5 rounded-[var(--radius-sm)] px-2.5 text-[11px] whitespace-nowrap"
            aria-label="Current playback time"
          >
            <span
              ref={timecodeRef}
              className="font-semibold text-[var(--ink-primary)]"
            >
              {formatTimecode(liveClockMs)}
            </span>
            <span className="hidden min-[860px]:inline text-[var(--ink-disabled)]">/</span>
            <span className="hidden min-[860px]:inline text-[var(--ink-muted)]">
              {formatTimecode(durationMs)}
            </span>
          </div>
        </div>

        {/* Center: Aspect Ratio Hardware Rocker with Proportional SVG Frame Icons */}
        <SegmentedControl
          value={project.canvas.aspect_ratio}
          options={ASPECT_OPTIONS}
          onChange={onAspectRatioChange}
          ariaLabel="Output canvas aspect ratio"
          size="sm"
          className="shrink-0"
          optionClassName="tabular-mono"
        />

        {/* Right: Machined Timeline Action Keycaps */}
        <div className="flex items-center gap-1.5 shrink-0">
          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                variant="secondary"
                size="sm"
                onClick={onAddZoomAtPlayhead}
                className="gap-1.5 px-2 lg:px-2.5"
              >
                <ZoomIn className="h-3.5 w-3.5 text-[var(--tungsten)]" />
                <span>+ Zoom</span>
              </Button>
            </TooltipTrigger>
            <TooltipContent>
              <span>Add zoom block at playhead</span>
              <Kbd>Z</Kbd>
            </TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                variant="secondary"
                size="sm"
                onClick={onSplitAtPlayhead}
                className="gap-1.5 px-2 lg:px-2.5"
              >
                <Scissors className="h-3.5 w-3.5 text-[var(--ink-secondary)]" />
                <span>Split</span>
              </Button>
            </TooltipTrigger>
            <TooltipContent>
              <span>Insert non-destructive cut at playhead</span>
              <Kbd>S</Kbd>
            </TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                variant="secondary"
                size="sm"
                onClick={onAddSpeedAtPlayhead}
                className="gap-1.5 px-2 lg:px-2.5"
              >
                <FastForward className="h-3.5 w-3.5 text-[var(--speed-pill-fg)]" />
                <span className="tabular-mono">
                  <span className="hidden min-[980px]:inline">Speed </span>2×
                </span>
              </Button>
            </TooltipTrigger>
            <TooltipContent>
              <span>Add 2× speed segment at playhead</span>
            </TooltipContent>
          </Tooltip>
        </div>
      </div>
    </section>
  );
}

export const PreviewStage = React.memo(PreviewStageImpl);
PreviewStage.displayName = "PreviewStage";
