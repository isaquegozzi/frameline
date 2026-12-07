import * as React from "react";
import { Film, ZoomIn } from "lucide-react";
import {
  type Project,
  type SpringPreset,
  type StudioState,
} from "@/types/project";
import { computeTimelineOutputDurationMs, studioBridge } from "@/lib/bridge";
import { type PlaybackClock } from "@/lib/playbackClock";
import { clamp, cn, formatTimecode } from "@/lib/utils";

export type TimelineSelection =
  | { kind: "zoom"; id: string }
  | { kind: "speed"; id: string }
  | { kind: "cut"; id: string }
  | null;

export interface TimelineProps {
  project: Project;
  bundlePath?: string;
  backendMode?: StudioState["backend_mode"];
  playbackClock: PlaybackClock;
  playheadMs: number;
  selection: TimelineSelection;
  onSelect: (selection: TimelineSelection) => void;
  onSeek: (ms: number) => void;
  onUpdateProject: (updater: (draft: Project) => Project, commit?: boolean) => void;
  onAddZoomAtMs: (ms: number) => void;
}

const MIN_BLOCK_NS = 350_000_000;
const MIN_TRIM_SPAN_NS = 500_000_000;

type DragMode =
  | { type: "scrub" }
  | { type: "trim-start" }
  | { type: "trim-end" }
  | {
      type: "zoom-move";
      id: string;
      initialStartNs: number;
      initialEndNs: number;
      originClientX: number;
    }
  | {
      type: "zoom-left";
      id: string;
      initialStartNs: number;
      initialEndNs: number;
      originClientX: number;
    }
  | {
      type: "zoom-right";
      id: string;
      initialStartNs: number;
      initialEndNs: number;
      originClientX: number;
    }
  | {
      type: "speed-move";
      id: string;
      initialStartNs: number;
      initialEndNs: number;
      originClientX: number;
    }
  | {
      type: "speed-left";
      id: string;
      initialStartNs: number;
      initialEndNs: number;
      originClientX: number;
    }
  | {
      type: "speed-right";
      id: string;
      initialStartNs: number;
      initialEndNs: number;
      originClientX: number;
    };

function formatPresetShort(preset: SpringPreset): string {
  switch (preset) {
    case "snappy":
      return "Snappy";
    case "cinematic":
      return "Cinematic";
    case "smooth":
    default:
      return "Smooth";
  }
}

function SpringCurveGlyph({ preset }: { preset: SpringPreset }) {
  const path =
    preset === "snappy"
      ? "M1.5 9.5C3.5 9.5 3.8 2.2 6.2 2.2C8.2 2.2 9.5 2.5 12.5 2.5"
      : preset === "cinematic"
        ? "M1.5 9.5C5.2 9.5 6.8 6.4 8.6 4.4C10.0 2.9 11.2 2.5 12.5 2.5"
        : "M1.5 9.5C4.5 9.5 5.2 2.5 8.5 2.5H12.5";

  return (
    <svg
      width="13"
      height="11"
      viewBox="0 0 14 11"
      fill="none"
      aria-hidden="true"
      className="shrink-0 opacity-90"
    >
      <path
        d={path}
        stroke="currentColor"
        strokeWidth="1.45"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

const FRAME_TICKS = [8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96] as const;

function TimelineImpl({
  project,
  bundlePath = "",
  backendMode = "offline_demo",
  playbackClock,
  playheadMs,
  selection,
  onSelect,
  onSeek,
  onUpdateProject,
  onAddZoomAtMs,
}: TimelineProps) {
  const lanesRef = React.useRef<HTMLDivElement | null>(null);
  const needleRef = React.useRef<HTMLDivElement | null>(null);
  const lanesWidthRef = React.useRef<number>(0);
  const dragRef = React.useRef<DragMode | null>(null);

  const durationNs = Math.max(project.source.duration_ns, 1_000_000_000);
  const durationMs = durationNs / 1_000_000;
  const durationMsRef = React.useRef<number>(durationMs);
  durationMsRef.current = durationMs;

  const updateNeedlePosition = React.useCallback((ms: number) => {
    const needle = needleRef.current;
    if (!needle) return;
    const width = lanesWidthRef.current;
    const dur = Math.max(durationMsRef.current, 1);
    const px = clamp(ms / dur, 0, 1) * width;
    needle.style.transform = `translate3d(${px}px, 0, 0)`;
  }, []);

  // GPU-composited direct-DOM playhead needle (0 React re-renders, 0 layout queries per frame)
  React.useLayoutEffect(() => {
    const el = lanesRef.current;
    if (!el) return;

    const measure = () => {
      lanesWidthRef.current = el.getBoundingClientRect().width;
      updateNeedlePosition(playbackClock.getMs());
    };

    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);

    const unsubscribe = playbackClock.subscribe(updateNeedlePosition);
    return () => {
      unsubscribe();
      ro.disconnect();
    };
  }, [playbackClock, updateNeedlePosition]);

  // Keep needle aligned when duration or synced playhead changes (open/delete/seek/pause)
  React.useLayoutEffect(() => {
    updateNeedlePosition(playbackClock.getMs());
  }, [durationMs, playheadMs, playbackClock, updateNeedlePosition]);
  const outputDurationMs = React.useMemo(
    () => computeTimelineOutputDurationMs(project),
    [project],
  );

  // Real cached video filmstrip from backend `/api/filmstrip?path=...`
  const filmstripUrl = React.useMemo(() => {
    if (
      backendMode === "offline_demo" ||
      !bundlePath ||
      bundlePath.trim().length === 0 ||
      bundlePath.startsWith("demo://")
    ) {
      return null;
    }
    return studioBridge.getFilmstripUrl(bundlePath);
  }, [backendMode, bundlePath]);

  const [loadedFilmstripUrl, setLoadedFilmstripUrl] = React.useState<string | null>(
    null,
  );

  React.useEffect(() => {
    if (!filmstripUrl) {
      setLoadedFilmstripUrl(null);
      return;
    }
    let cancelled = false;
    const img = new Image();
    img.onload = () => {
      if (!cancelled) setLoadedFilmstripUrl(filmstripUrl);
    };
    img.onerror = () => {
      if (!cancelled) setLoadedFilmstripUrl(null);
    };
    img.src = filmstripUrl;
    return () => {
      cancelled = true;
    };
  }, [filmstripUrl]);

  const nsToPct = (ns: number) => `${clamp((ns / durationNs) * 100, 0, 100)}%`;

  const clientXToNs = React.useCallback(
    (clientX: number): number => {
      const el = lanesRef.current;
      if (!el) return 0;
      const rect = el.getBoundingClientRect();
      const frac = clamp((clientX - rect.left) / Math.max(rect.width, 1), 0, 1);
      return Math.round(frac * durationNs);
    },
    [durationNs],
  );

  const deltaXToDeltaNs = React.useCallback(
    (dxPx: number): number => {
      const el = lanesRef.current;
      if (!el) return 0;
      const rect = el.getBoundingClientRect();
      return Math.round((dxPx / Math.max(rect.width, 1)) * durationNs);
    },
    [durationNs],
  );

  const applyDrag = React.useCallback(
    (clientX: number, commit: boolean) => {
      const drag = dragRef.current;
      if (!drag) return;

      if (drag.type === "scrub") {
        const ns = clientXToNs(clientX);
        onSeek(ns / 1_000_000);
        return;
      }

      if (drag.type === "trim-start") {
        const ns = clientXToNs(clientX);
        onUpdateProject(
          (p) => ({
            ...p,
            timeline: {
              ...p.timeline,
              trim_start_ns: clamp(
                ns,
                0,
                Math.max(0, p.timeline.trim_end_ns - MIN_TRIM_SPAN_NS),
              ),
            },
          }),
          commit,
        );
        return;
      }

      if (drag.type === "trim-end") {
        const ns = clientXToNs(clientX);
        onUpdateProject(
          (p) => ({
            ...p,
            timeline: {
              ...p.timeline,
              trim_end_ns: clamp(
                ns,
                Math.min(durationNs, p.timeline.trim_start_ns + MIN_TRIM_SPAN_NS),
                durationNs,
              ),
            },
          }),
          commit,
        );
        return;
      }

      const dNs = deltaXToDeltaNs(clientX - drag.originClientX);

      if (drag.type === "zoom-move") {
        const span = drag.initialEndNs - drag.initialStartNs;
        const nextStart = clamp(
          drag.initialStartNs + dNs,
          0,
          Math.max(0, durationNs - span),
        );
        const nextEnd = nextStart + span;
        onUpdateProject(
          (p) => ({
            ...p,
            timeline: {
              ...p.timeline,
              zoom_blocks: p.timeline.zoom_blocks.map((b) =>
                b.id === drag.id
                  ? { ...b, start_ns: nextStart, end_ns: nextEnd }
                  : b,
              ),
            },
          }),
          commit,
        );
        return;
      }

      if (drag.type === "zoom-left") {
        const nextStart = clamp(
          drag.initialStartNs + dNs,
          0,
          Math.max(0, drag.initialEndNs - MIN_BLOCK_NS),
        );
        onUpdateProject(
          (p) => ({
            ...p,
            timeline: {
              ...p.timeline,
              zoom_blocks: p.timeline.zoom_blocks.map((b) =>
                b.id === drag.id ? { ...b, start_ns: nextStart } : b,
              ),
            },
          }),
          commit,
        );
        return;
      }

      if (drag.type === "zoom-right") {
        const nextEnd = clamp(
          drag.initialEndNs + dNs,
          Math.min(durationNs, drag.initialStartNs + MIN_BLOCK_NS),
          durationNs,
        );
        onUpdateProject(
          (p) => ({
            ...p,
            timeline: {
              ...p.timeline,
              zoom_blocks: p.timeline.zoom_blocks.map((b) =>
                b.id === drag.id ? { ...b, end_ns: nextEnd } : b,
              ),
            },
          }),
          commit,
        );
        return;
      }

      if (drag.type === "speed-move") {
        const span = drag.initialEndNs - drag.initialStartNs;
        const nextStart = clamp(
          drag.initialStartNs + dNs,
          0,
          Math.max(0, durationNs - span),
        );
        const nextEnd = nextStart + span;
        onUpdateProject(
          (p) => ({
            ...p,
            timeline: {
              ...p.timeline,
              speed_segments: p.timeline.speed_segments.map((s) =>
                s.id === drag.id
                  ? { ...s, start_ns: nextStart, end_ns: nextEnd }
                  : s,
              ),
            },
          }),
          commit,
        );
        return;
      }

      if (drag.type === "speed-left") {
        const nextStart = clamp(
          drag.initialStartNs + dNs,
          0,
          Math.max(0, drag.initialEndNs - MIN_BLOCK_NS),
        );
        onUpdateProject(
          (p) => ({
            ...p,
            timeline: {
              ...p.timeline,
              speed_segments: p.timeline.speed_segments.map((s) =>
                s.id === drag.id ? { ...s, start_ns: nextStart } : s,
              ),
            },
          }),
          commit,
        );
        return;
      }

      if (drag.type === "speed-right") {
        const nextEnd = clamp(
          drag.initialEndNs + dNs,
          Math.min(durationNs, drag.initialStartNs + MIN_BLOCK_NS),
          durationNs,
        );
        onUpdateProject(
          (p) => ({
            ...p,
            timeline: {
              ...p.timeline,
              speed_segments: p.timeline.speed_segments.map((s) =>
                s.id === drag.id ? { ...s, end_ns: nextEnd } : s,
              ),
            },
          }),
          commit,
        );
      }
    },
    [clientXToNs, deltaXToDeltaNs, durationNs, onSeek, onUpdateProject],
  );

  const startDrag = (e: React.PointerEvent<HTMLElement>, mode: DragMode) => {
    e.stopPropagation();
    e.preventDefault();
    dragRef.current = mode;
    e.currentTarget.setPointerCapture(e.pointerId);
    if (mode.type === "scrub") {
      applyDrag(e.clientX, false);
    }
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLElement>) => {
    if (!dragRef.current) return;
    applyDrag(e.clientX, false);
  };

  const handlePointerUp = (e: React.PointerEvent<HTMLElement>) => {
    if (!dragRef.current) return;
    applyDrag(e.clientX, true);
    dragRef.current = null;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
  };

  const rulerTicks = React.useMemo(() => {
    const totalSec = durationMs / 1000;
    const majorStep =
      totalSec <= 8 ? 1 : totalSec <= 25 ? 2 : totalSec <= 60 ? 5 : 10;
    const ticks: { sec: number; pct: number; major: boolean }[] = [];
    const subStep = majorStep / 2;
    for (let s = 0; s <= totalSec + 0.001; s += subStep) {
      const pct = clamp((s / totalSec) * 100, 0, 100);
      const isMajor =
        Math.abs(s % majorStep) < 0.01 ||
        Math.abs((s % majorStep) - majorStep) < 0.01;
      ticks.push({ sec: Number(s.toFixed(1)), pct, major: isMajor });
    }
    return ticks;
  }, [durationMs]);

  const waveformBars = React.useMemo(() => {
    const count = 72;
    return Array.from({ length: count }, (_, i) => {
      const wave =
        0.26 +
        0.34 * Math.abs(Math.sin(i * 0.42 + 0.7)) +
        0.24 * Math.abs(Math.cos(i * 0.19));
      return Math.round(wave * 100);
    });
  }, []);

  const trimStartPct = clamp(
    (project.timeline.trim_start_ns / durationNs) * 100,
    0,
    100,
  );
  const trimEndPct = clamp(
    (project.timeline.trim_end_ns / durationNs) * 100,
    0,
    100,
  );
  const isTrimmed = trimStartPct > 0.2 || trimEndPct < 99.8;

  return (
    <section
      aria-label="Studio Timeline"
      className="chassis-surface flex h-[180px] shrink-0 flex-col border-t border-[var(--hairline-default)] select-none overflow-hidden"
    >
      {/* Timeline Header Bar */}
      <div className="flex h-7 shrink-0 items-center justify-between border-b border-[var(--hairline-subtle)] px-3.5 text-[11px]">
        <div className="flex items-center gap-3">
          <span className="font-semibold text-[var(--ink-secondary)]">Timeline</span>
          <span className="tabular-mono text-[var(--ink-muted)]">
            {project.timeline.zoom_blocks.length} zoom
            {project.timeline.zoom_blocks.length === 1 ? "" : "s"}
            {project.timeline.speed_segments.length > 0
              ? ` · ${project.timeline.speed_segments.length} speed`
              : ""}
            {project.timeline.cuts.length > 0
              ? ` · ${project.timeline.cuts.length} cut${project.timeline.cuts.length === 1 ? "" : "s"}`
              : ""}
          </span>
        </div>

        <div className="flex items-center gap-3 text-[var(--ink-muted)]">
          <span className="hidden sm:inline">Double-click Zoom lane to add</span>
          <span className="hardware-well tabular-mono rounded-[4px] px-1.5 py-0.5 text-[10px] font-medium text-[var(--ink-primary)]">
            Out {formatTimecode(outputDurationMs)}
          </span>
        </div>
      </div>

      {/* Main 2-Track Grid: Left Rail Labels + Right Interactive Tracks */}
      <div className="flex flex-1 min-h-0">
        {/* Track Labels Column */}
        <div className="flex w-[88px] shrink-0 flex-col border-r border-[var(--hairline-subtle)] bg-[var(--rack-surface)]">
          <div className="h-[26px] border-b border-[var(--hairline-subtle)] px-3 flex items-center">
            <span className="tabular-mono text-[10px] font-medium text-[var(--ink-muted)]">
              SEC
            </span>
          </div>
          <div className="flex flex-1 items-center gap-1.5 border-b border-[var(--hairline-subtle)] px-3 text-[11px] font-medium text-[var(--ink-secondary)]">
            <Film className="h-3.5 w-3.5 text-[var(--ink-muted)] shrink-0" />
            <span>Video</span>
          </div>
          <div className="flex flex-1 items-center gap-1.5 px-3 text-[11px] font-medium text-[var(--ink-secondary)]">
            <ZoomIn className="h-3.5 w-3.5 text-[var(--tungsten)] shrink-0" />
            <span>Zoom</span>
          </div>
        </div>

        {/* Interactive Scrub & Recessed Track Channel Surface */}
        <div
          className="relative flex flex-1 flex-col min-w-0 bg-[var(--well-inset)] shadow-[inset_0_1px_3px_rgba(0,0,0,0.72)] px-3 overflow-hidden"
          onPointerMove={handlePointerMove}
          onPointerUp={handlePointerUp}
          onPointerCancel={handlePointerUp}
        >
          {/* Full-bleed Ruler Backdrop & Hairline */}
          <div
            aria-hidden="true"
            className="pointer-events-none absolute inset-x-0 top-0 h-[26px] border-b border-[var(--hairline-subtle)] bg-[var(--rack-surface)]"
          />

          <div ref={lanesRef} className="relative flex flex-1 flex-col min-w-0">
            {/* Ruler Strip */}
            <div
              role="slider"
              aria-label="Timeline scrubber"
              aria-valuemin={0}
              aria-valuemax={Math.round(durationMs)}
              aria-valuenow={Math.round(playheadMs)}
              aria-valuetext={formatTimecode(playheadMs)}
              tabIndex={0}
              onPointerDown={(e) => startDrag(e, { type: "scrub" })}
              onKeyDown={(e) => {
                if (e.key === "ArrowLeft") {
                  e.preventDefault();
                  onSeek(Math.max(0, playbackClock.getMs() - 100));
                } else if (e.key === "ArrowRight") {
                  e.preventDefault();
                  onSeek(Math.min(durationMs, playbackClock.getMs() + 100));
                }
              }}
              className="relative h-[26px] shrink-0 cursor-ew-resize focus-ring focus-visible:outline-offset-[-2px]"
            >
              {rulerTicks.map((tick, idx) => (
                <div
                  key={`${tick.sec}-${idx}`}
                  className="pointer-events-none absolute top-0 bottom-0"
                  style={{ left: `${tick.pct}%` }}
                >
                  <div
                    className={cn(
                      "absolute bottom-0 w-px",
                      tick.major
                        ? "h-2.5 bg-[var(--ink-disabled)]"
                        : "h-1.5 bg-[var(--hairline-default)]",
                    )}
                  />
                  {tick.major && tick.pct <= 96 && (
                    <span className="tabular-mono absolute top-1 left-1.5 text-[10px] font-medium text-[var(--ink-muted)]">
                      {Math.round(tick.sec)}s
                    </span>
                  )}
                </div>
              ))}
            </div>

            {/* Track 1: Real Video Filmstrip, Machined Trim Brackets, Cuts & Speed Segments */}
            <div
              className="relative flex-1 py-1.5"
              onClick={() => onSelect(null)}
            >
              <div
                aria-hidden="true"
                className="pointer-events-none absolute -inset-x-3 bottom-0 h-px bg-[var(--hairline-subtle)]"
              />
              <div className="relative h-full w-full overflow-hidden rounded-[6px]">
                {/* Base Video Clip Body with Real Filmstrip */}
                <div className="relative h-full w-full overflow-hidden rounded-[6px] bg-[var(--module-surface)] border border-[var(--hairline-default)] shadow-[inset_0_1px_0_rgba(255,255,255,0.05)]">
                  {/* Real Cached Video Filmstrip Layer */}
                  {loadedFilmstripUrl ? (
                    <div
                      aria-hidden="true"
                      className="pointer-events-none absolute inset-0 opacity-55"
                      style={{
                        backgroundImage: `url("${loadedFilmstripUrl}")`,
                        backgroundSize: "100% 100%",
                        backgroundRepeat: "no-repeat",
                      }}
                    />
                  ) : (
                    /* Subtle monochrome studio waveform fallback when offline/demo */
                    <div className="pointer-events-none absolute inset-0 flex items-center justify-between px-1.5 opacity-28">
                      {waveformBars.map((pct, i) => (
                        <div
                          key={i}
                          className="w-[2px] rounded-full bg-[var(--ink-muted)]"
                          style={{
                            height: `${Math.max(14, Math.round(pct * 0.48))}%`,
                          }}
                        />
                      ))}
                    </div>
                  )}

                  {/* Crisp Frame Tick Marks Overlay */}
                  <div
                    aria-hidden="true"
                    className="pointer-events-none absolute inset-0"
                  >
                    {FRAME_TICKS.map((pct) => (
                      <div
                        key={pct}
                        className="absolute inset-y-0 w-px bg-[rgba(255,255,255,0.06)]"
                        style={{ left: `${pct}%` }}
                      />
                    ))}
                  </div>

                  {/* Subtle Active Tungsten Gate Border when Trimmed */}
                  {isTrimmed && (
                    <div
                      aria-hidden="true"
                      className="pointer-events-none absolute inset-y-0 border-y border-[var(--tungsten)]/65 z-10"
                      style={{
                        left: `${trimStartPct}%`,
                        width: `${Math.max(0, trimEndPct - trimStartPct)}%`,
                      }}
                    />
                  )}

                  {/* Dimmed Trimmed Outer Tails */}
                  {trimStartPct > 0 && (
                    <div
                      className="pointer-events-none absolute inset-y-0 left-0 bg-[rgba(9,10,12,0.78)] z-10"
                      style={{ width: `${trimStartPct}%` }}
                    />
                  )}
                  {trimEndPct < 100 && (
                    <div
                      className="pointer-events-none absolute inset-y-0 right-0 bg-[rgba(9,10,12,0.78)] z-10"
                      style={{ width: `${100 - trimEndPct}%` }}
                    />
                  )}

                  {/* Non-Destructive Cut Segments */}
                  {project.timeline.cuts.map((cut) => {
                    const selected =
                      selection?.kind === "cut" && selection.id === cut.id;
                    const leftPct = (cut.start_ns / durationNs) * 100;
                    const widthPct = Math.max(
                      1,
                      ((cut.end_ns - cut.start_ns) / durationNs) * 100,
                    );
                    return (
                      <button
                        key={cut.id}
                        type="button"
                        aria-label="Cut segment"
                        onClick={(e) => {
                          e.stopPropagation();
                          onSelect({ kind: "cut", id: cut.id });
                        }}
                        style={{
                          left: `${leftPct}%`,
                          width: `${widthPct}%`,
                          backgroundImage:
                            "repeating-linear-gradient(-45deg, rgba(196,44,52,0.34) 0px, rgba(196,44,52,0.34) 4px, rgba(9,10,12,0.72) 4px, rgba(9,10,12,0.72) 8px)",
                        }}
                        className={cn(
                          "absolute inset-y-0.5 rounded-[4px] border cursor-pointer focus-ring z-15",
                          selected
                            ? "border-[var(--record-crimson-top)] z-20"
                            : "border-[rgba(196,44,52,0.50)]",
                        )}
                      >
                        <span className="sr-only">
                          Cut segment (press Delete to restore)
                        </span>
                      </button>
                    );
                  })}

                  {/* Speed Segment Pills (Cool Anodized Steel Blue contrast against warm tungsten zooms) */}
                  {project.timeline.speed_segments.map((seg) => {
                    const selected =
                      selection?.kind === "speed" && selection.id === seg.id;
                    const leftPct = (seg.start_ns / durationNs) * 100;
                    const widthPct = Math.max(
                      3,
                      ((seg.end_ns - seg.start_ns) / durationNs) * 100,
                    );
                    return (
                      <div
                        key={seg.id}
                        role="button"
                        tabIndex={0}
                        aria-label={`${seg.rate.toFixed(seg.rate % 1 === 0 ? 0 : 1)}× speed segment`}
                        onClick={(e) => {
                          e.stopPropagation();
                          onSelect({ kind: "speed", id: seg.id });
                        }}
                        onDoubleClick={(e) => {
                          e.stopPropagation();
                          const nextRate = seg.rate >= 2 ? 1.5 : 2;
                          onUpdateProject(
                            (p) => ({
                              ...p,
                              timeline: {
                                ...p.timeline,
                                speed_segments: p.timeline.speed_segments.map((s) =>
                                  s.id === seg.id ? { ...s, rate: nextRate } : s,
                                ),
                              },
                            }),
                            true,
                          );
                        }}
                        onPointerDown={(e) => {
                          onSelect({ kind: "speed", id: seg.id });
                          startDrag(e, {
                            type: "speed-move",
                            id: seg.id,
                            initialStartNs: seg.start_ns,
                            initialEndNs: seg.end_ns,
                            originClientX: e.clientX,
                          });
                        }}
                        style={{
                          left: `${leftPct}%`,
                          width: `${widthPct}%`,
                        }}
                        className={cn(
                          "group absolute inset-y-1 flex items-center justify-center rounded-[5px] border px-2 cursor-grab active:cursor-grabbing focus-ring",
                          "bg-[var(--speed-pill-bg)]/92 text-[var(--speed-pill-fg)] shadow-[inset_0_1px_0_rgba(255,255,255,0.08)]",
                          selected
                            ? "border-[var(--speed-pill-fg)] z-20"
                            : "border-[var(--speed-pill-border)] z-15 hover:border-[var(--speed-pill-fg)]",
                        )}
                        title="Drag to move · Double-click to toggle 1.5× / 2× · Delete to remove"
                      >
                        <div
                          onPointerDown={(e) => {
                            onSelect({ kind: "speed", id: seg.id });
                            startDrag(e, {
                              type: "speed-left",
                              id: seg.id,
                              initialStartNs: seg.start_ns,
                              initialEndNs: seg.end_ns,
                              originClientX: e.clientX,
                            });
                          }}
                          className="absolute inset-y-0 left-0 w-2 cursor-ew-resize"
                        />
                        <span className="tabular-mono text-[11px] font-semibold truncate pointer-events-none">
                          {seg.rate.toFixed(seg.rate % 1 === 0 ? 0 : 1)}×
                        </span>
                        <div
                          onPointerDown={(e) => {
                            onSelect({ kind: "speed", id: seg.id });
                            startDrag(e, {
                              type: "speed-right",
                              id: seg.id,
                              initialStartNs: seg.start_ns,
                              initialEndNs: seg.end_ns,
                              originClientX: e.clientX,
                            });
                          }}
                          className="absolute inset-y-0 right-0 w-2 cursor-ew-resize"
                        />
                      </div>
                    );
                  })}
                </div>

                {/* Left Machined Tungsten Trim Bracket (cleanly inset inside lane bounds — 0 overflow!) */}
                <div
                  role="slider"
                  aria-label="Trim start"
                  aria-valuemin={0}
                  aria-valuemax={Math.round(durationMs)}
                  aria-valuenow={Math.round(project.timeline.trim_start_ns / 1_000_000)}
                  aria-valuetext={formatTimecode(
                    project.timeline.trim_start_ns / 1_000_000,
                  )}
                  tabIndex={0}
                  onPointerDown={(e) => startDrag(e, { type: "trim-start" })}
                  onKeyDown={(e) => {
                    if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
                      e.preventDefault();
                      const deltaNs =
                        e.key === "ArrowRight" ? 100_000_000 : -100_000_000;
                      onUpdateProject(
                        (p) => ({
                          ...p,
                          timeline: {
                            ...p.timeline,
                            trim_start_ns: clamp(
                              p.timeline.trim_start_ns + deltaNs,
                              0,
                              Math.max(
                                0,
                                p.timeline.trim_end_ns - MIN_TRIM_SPAN_NS,
                              ),
                            ),
                          },
                        }),
                        true,
                      );
                    }
                  }}
                  style={{ left: nsToPct(project.timeline.trim_start_ns) }}
                  title="Drag to trim start"
                  className={cn(
                    "absolute inset-y-0 w-[10px] cursor-ew-resize z-30 flex items-center justify-center group focus-ring",
                    "rounded-l-[5px] rounded-r-[2px] bg-[linear-gradient(180deg,#F0B462_0%,#D99238_100%)]",
                    "shadow-[inset_0_1px_0_rgba(255,255,255,0.38),1px_0_4px_rgba(0,0,0,0.65)]",
                    trimStartPct <= 1.5 ? "translate-x-0" : "-translate-x-1/2",
                  )}
                >
                  <span
                    aria-hidden="true"
                    className="flex items-center gap-[1.5px]"
                  >
                    <span className="h-3.5 w-[1.5px] rounded-full bg-[#090A0C]/65" />
                    <span className="h-3.5 w-[1.5px] rounded-full bg-[#090A0C]/65" />
                  </span>
                </div>

                {/* Right Machined Tungsten Trim Bracket (cleanly inset inside lane bounds — 0 overflow!) */}
                <div
                  role="slider"
                  aria-label="Trim end"
                  aria-valuemin={0}
                  aria-valuemax={Math.round(durationMs)}
                  aria-valuenow={Math.round(project.timeline.trim_end_ns / 1_000_000)}
                  aria-valuetext={formatTimecode(
                    project.timeline.trim_end_ns / 1_000_000,
                  )}
                  tabIndex={0}
                  onPointerDown={(e) => startDrag(e, { type: "trim-end" })}
                  onKeyDown={(e) => {
                    if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
                      e.preventDefault();
                      const deltaNs =
                        e.key === "ArrowRight" ? 100_000_000 : -100_000_000;
                      onUpdateProject(
                        (p) => ({
                          ...p,
                          timeline: {
                            ...p.timeline,
                            trim_end_ns: clamp(
                              p.timeline.trim_end_ns + deltaNs,
                              Math.min(
                                durationNs,
                                p.timeline.trim_start_ns + MIN_TRIM_SPAN_NS,
                              ),
                              durationNs,
                            ),
                          },
                        }),
                        true,
                      );
                    }
                  }}
                  style={{ left: nsToPct(project.timeline.trim_end_ns) }}
                  title="Drag to trim end"
                  className={cn(
                    "absolute inset-y-0 w-[10px] cursor-ew-resize z-30 flex items-center justify-center group focus-ring",
                    "rounded-r-[5px] rounded-l-[2px] bg-[linear-gradient(180deg,#F0B462_0%,#D99238_100%)]",
                    "shadow-[inset_0_1px_0_rgba(255,255,255,0.38),-1px_0_4px_rgba(0,0,0,0.65)]",
                    trimEndPct >= 98.5 ? "-translate-x-full" : "-translate-x-1/2",
                  )}
                >
                  <span
                    aria-hidden="true"
                    className="flex items-center gap-[1.5px]"
                  >
                    <span className="h-3.5 w-[1.5px] rounded-full bg-[#090A0C]/65" />
                    <span className="h-3.5 w-[1.5px] rounded-full bg-[#090A0C]/65" />
                  </span>
                </div>
              </div>
            </div>

            {/* Track 2: Sculpted Warm Tungsten Zoom Pills */}
            <div
              className="relative flex-1 py-1.5"
              onClick={() => onSelect(null)}
              onDoubleClick={(e) => {
                const ns = clientXToNs(e.clientX);
                onAddZoomAtMs(ns / 1_000_000);
              }}
            >
              {project.timeline.zoom_blocks.map((blk) => {
                const selected =
                  selection?.kind === "zoom" && selection.id === blk.id;
                const leftPct = (blk.start_ns / durationNs) * 100;
                const widthPct = Math.max(
                  4,
                  ((blk.end_ns - blk.start_ns) / durationNs) * 100,
                );
                return (
                  <div
                    key={blk.id}
                    role="button"
                    tabIndex={0}
                    aria-label={`${blk.scale.toFixed(1)}× · ${formatPresetShort(blk.preset)} zoom`}
                    aria-pressed={selected}
                    onClick={(e) => {
                      e.stopPropagation();
                      onSelect({ kind: "zoom", id: blk.id });
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault();
                        onSelect({ kind: "zoom", id: blk.id });
                      }
                    }}
                    onPointerDown={(e) => {
                      onSelect({ kind: "zoom", id: blk.id });
                      startDrag(e, {
                        type: "zoom-move",
                        id: blk.id,
                        initialStartNs: blk.start_ns,
                        initialEndNs: blk.end_ns,
                        originClientX: e.clientX,
                      });
                    }}
                    style={{
                      left: `${leftPct}%`,
                      width: `${widthPct}%`,
                    }}
                    className={cn(
                      "group absolute inset-y-1 flex items-center justify-between overflow-hidden rounded-[8px] border px-3",
                      "cursor-grab active:cursor-grabbing focus-ring",
                      "shadow-[inset_0_1px_0_rgba(255,255,255,0.08),0_1px_3px_rgba(0,0,0,0.48)]",
                      "transition-[background-color,border-color,box-shadow] duration-150",
                      selected
                        ? "bg-[var(--zoom-pill-bg-selected)] text-[var(--zoom-pill-fg-selected)] border-[var(--tungsten)] z-20"
                        : "bg-[var(--zoom-pill-bg)] text-[var(--zoom-pill-fg)] border-[var(--zoom-pill-border)] z-10 hover:bg-[var(--zoom-pill-bg-selected)] hover:border-[rgba(232,164,76,0.52)]",
                    )}
                  >
                    {/* Left Micro-Grip Resize Handle */}
                    <div
                      onPointerDown={(e) => {
                        onSelect({ kind: "zoom", id: blk.id });
                        startDrag(e, {
                          type: "zoom-left",
                          id: blk.id,
                          initialStartNs: blk.start_ns,
                          initialEndNs: blk.end_ns,
                          originClientX: e.clientX,
                        });
                      }}
                      className="absolute inset-y-0 left-0 w-3 cursor-ew-resize flex items-center justify-center"
                      title="Resize zoom start"
                    >
                      <span className="flex items-center gap-[1.5px] opacity-45 group-hover:opacity-95 transition-opacity duration-150">
                        <span className="h-3.5 w-[1.5px] rounded-full bg-[var(--tungsten)]" />
                        <span className="h-3.5 w-[1.5px] rounded-full bg-[var(--tungsten)]" />
                      </span>
                    </div>

                    {/* Pill Content: Spring Curve SVG + Tabular Mono Scale + Preset */}
                    <span className="flex items-center gap-1.5 min-w-0 px-1 pointer-events-none">
                      <SpringCurveGlyph preset={blk.preset} />
                      <span className="tabular-mono text-[11px] font-semibold truncate">
                        {blk.scale.toFixed(1)}×
                      </span>
                      <span className="hidden min-[520px]:inline text-[11px] font-medium opacity-80 truncate">
                        {formatPresetShort(blk.preset)}
                      </span>
                    </span>

                    {/* Right Micro-Grip Resize Handle */}
                    <div
                      onPointerDown={(e) => {
                        onSelect({ kind: "zoom", id: blk.id });
                        startDrag(e, {
                          type: "zoom-right",
                          id: blk.id,
                          initialStartNs: blk.start_ns,
                          initialEndNs: blk.end_ns,
                          originClientX: e.clientX,
                        });
                      }}
                      className="absolute inset-y-0 right-0 w-3 cursor-ew-resize flex items-center justify-center"
                      title="Resize zoom end"
                    >
                      <span className="flex items-center gap-[1.5px] opacity-45 group-hover:opacity-95 transition-opacity duration-150">
                        <span className="h-3.5 w-[1.5px] rounded-full bg-[var(--tungsten)]" />
                        <span className="h-3.5 w-[1.5px] rounded-full bg-[var(--tungsten)]" />
                      </span>
                    </div>
                  </div>
                );
              })}
            </div>

            {/* Cinema Tungsten Optical Playhead Needle (1.5px) + Chamfered Top Indicator Cap */}
            <div
              ref={needleRef}
              className="pointer-events-none absolute top-0 bottom-0 left-0 z-40 will-change-transform"
            >
              <svg
                width="13"
                height="13"
                viewBox="0 0 13 13"
                fill="none"
                aria-hidden="true"
                className="absolute -left-[6.5px] top-0 drop-shadow-[0_1px_2px_rgba(0,0,0,0.75)]"
              >
                <path
                  d="M2.2 0.75H10.8C11.4 0.75 11.9 1.25 11.9 1.85V7.1L6.5 12.2L1.1 7.1V1.85C1.1 1.25 1.6 0.75 2.2 0.75Z"
                  fill="var(--tungsten)"
                  stroke="#090A0C"
                  strokeWidth="0.9"
                />
                <path
                  d="M3 2.2H10"
                  stroke="rgba(255,255,255,0.45)"
                  strokeWidth="1"
                  strokeLinecap="round"
                />
              </svg>
              <div className="absolute -left-[0.75px] top-[11px] bottom-0 w-[1.5px] bg-[var(--playhead-color)] shadow-[0_0_4px_rgba(0,0,0,0.7)]" />
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}

export const Timeline = React.memo(TimelineImpl);
Timeline.displayName = "Timeline";
