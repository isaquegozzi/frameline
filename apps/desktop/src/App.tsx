import * as React from "react";
import {
  ASPECT_RATIO_DIMENSIONS,
  type AspectRatio,
  type ExportPresetId,
  type ExportProgressState,
  type Project,
  type RecordingConfig,
  type StudioState,
  type ZoomBlock,
} from "@/types/project";
import { createSeedDemoProject, studioBridge } from "@/lib/bridge";
import { PlaybackClock } from "@/lib/playbackClock";
import { clamp, createUuid } from "@/lib/utils";
import { TooltipProvider } from "@/components/ui/tooltip";
import { TopBar, type AppMode } from "@/components/TopBar";
import { FloatingRecorderPill } from "@/components/FloatingRecorderPill";
import { PreviewStage } from "@/components/PreviewStage";
import { InspectorRack, type InspectorTab } from "@/components/InspectorRack";
import { Timeline, type TimelineSelection } from "@/components/Timeline";

function initialAppMode(): AppMode {
  if (typeof window !== "undefined") {
    const mode = new URLSearchParams(window.location.search).get("mode");
    if (mode === "recorder") return "recorder";
  }
  return "studio";
}

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;
  const tag = target.tagName;
  if (tag === "TEXTAREA" || tag === "SELECT") return true;
  if (tag === "INPUT") {
    const input = target as HTMLInputElement;
    // Allow Space/shortcuts when focused on range slider or checkbox, ignore for text entry
    return input.type !== "range" && input.type !== "checkbox" && input.type !== "radio";
  }
  return false;
}

export function App() {
  const [mode, setMode] = React.useState<AppMode>(initialAppMode);
  const [studio, setStudio] = React.useState<StudioState>(() => {
    const seed = createSeedDemoProject();
    return {
      project: seed,
      bundle_path: "",
      can_undo: false,
      can_redo: false,
      preview_url: studioBridge.getPreviewServerUrl(),
      backend_mode: studioBridge.getMode(),
      encoder_label: "NVENC",
      monitors: [
        {
          id: "DP-1",
          name: "DP-1",
          width: 1920,
          height: 1080,
          refresh_hz: 180,
          primary: true,
        },
      ],
      recording: {
        active: false,
        elapsed_ms: 0,
        source: "display",
        monitor_label: "DP-1 1920×1080",
      },
      recording_error: null,
      active_recording_monitor: null,
      active_recording_resolution: null,
      authorized_monitors: [],
      recordings: [
        {
          path: "demo://frameline-product-demo",
          name: seed.name,
          created_at: seed.created_at,
          duration_ms: Math.round(seed.source.duration_ns / 1_000_000),
          width: seed.source.width,
          height: seed.source.height,
          fps: 60,
          zoom_count: seed.timeline.zoom_blocks.length,
          is_demo: true,
          is_current: true,
        },
      ],
      export_progress: {
        status: "idle",
        frames_written: 0,
        total_frames: 300,
        percent: 0,
        fps: 0,
        elapsed_sec: 0,
      },
    };
  });

  const [recordingError, setRecordingError] = React.useState<string | null>(null);

  const playbackClockRef = React.useRef<PlaybackClock | null>(null);
  if (playbackClockRef.current === null) {
    playbackClockRef.current = new PlaybackClock(1550);
  }
  const playbackClock = playbackClockRef.current;

  const [playheadMs, setPlayheadMs] = React.useState<number>(1550);
  const [isPlaying, setIsPlaying] = React.useState<boolean>(false);
  const [inspectorTab, setInspectorTab] = React.useState<InspectorTab>("background");
  const [selection, setSelection] = React.useState<TimelineSelection>(null);
  const [exportOpen, setExportOpen] = React.useState<boolean>(false);
  const [exportInstant, setExportInstant] = React.useState<boolean>(false);

  const project = studio.project;
  const durationNs = Math.max(project.source.duration_ns, 1_000_000_000);
  const durationMs = durationNs / 1_000_000;

  const debouncedCommitRef = React.useRef<number | null>(null);
  const latestProjectRef = React.useRef<Project>(project);
  latestProjectRef.current = project;
  const isPlayingRef = React.useRef<boolean>(isPlaying);
  isPlayingRef.current = isPlaying;
  const durationMsRef = React.useRef<number>(durationMs);
  durationMsRef.current = durationMs;

  // Hydrate initial state from Tauri / HTTP daemon (falls back cleanly to seeded demo)
  React.useEffect(() => {
    let mounted = true;
    void studioBridge.getStudioState().then((next) => {
      if (!mounted) return;
      setStudio(next);
      const nextDurMs = Math.max(next.project.source.duration_ns / 1_000_000, 1000);
      const clamped = clamp(playbackClock.getMs(), 0, nextDurMs);
      playbackClock.setMs(clamped);
      setPlayheadMs(clamped);
    });
    return () => {
      mounted = false;
      if (debouncedCommitRef.current !== null) {
        window.clearTimeout(debouncedCommitRef.current);
      }
    };
  }, [playbackClock]);

  // Poll live export progress while running
  React.useEffect(() => {
    if (studio.export_progress.status !== "running") return;
    const timer = window.setInterval(() => {
      void studioBridge.getExportProgress().then((progress: ExportProgressState) => {
        setStudio((prev) => ({ ...prev, export_progress: progress }));
      });
    }, 140);
    return () => window.clearInterval(timer);
  }, [studio.export_progress.status]);

  // Refresh monitor probes & recordings when entering Recorder mode (handles async startup probes)
  React.useEffect(() => {
    if (mode !== "recorder" || studio.backend_mode === "offline_demo") return;
    let active = true;
    void studioBridge.getStudioState().then((fresh) => {
      if (!active) return;
      setStudio((prev) => ({
        ...prev,
        monitors: fresh.monitors,
        recordings: fresh.recordings,
        recording: fresh.recording,
        recording_error: fresh.recording_error,
        active_recording_monitor: fresh.active_recording_monitor,
        active_recording_resolution: fresh.active_recording_resolution,
        authorized_monitors: fresh.authorized_monitors,
        preview_url: fresh.preview_url,
      }));
    });
    return () => {
      active = false;
    };
  }, [mode, studio.backend_mode]);

  // Gently poll backend recording status while active (keeps TopBar REC pill accurate & catches async worker errors)
  React.useEffect(() => {
    if (!studio.recording.active || studio.backend_mode === "offline_demo") return;
    let cancelled = false;
    const timer = window.setInterval(() => {
      void studioBridge
        .getStudioState()
        .then((fresh) => {
          if (cancelled) return;
          setStudio((prev) => ({
            ...prev,
            monitors: fresh.monitors,
            recordings: fresh.recordings,
            recording: fresh.recording,
            recording_error: fresh.recording_error,
            active_recording_monitor: fresh.active_recording_monitor,
            active_recording_resolution: fresh.active_recording_resolution,
            authorized_monitors: fresh.authorized_monitors,
          }));
          if (fresh.recording_error) {
            setRecordingError(fresh.recording_error);
          }
        })
        .catch(() => {
          // transient poll failure; ignore until next tick
        });
    }, 1500);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [studio.backend_mode, studio.recording.active]);

  // 60fps zero-re-render playback loop honoring trim bounds, cuts, and speed multipliers
  React.useEffect(() => {
    if (!isPlaying || mode !== "studio") return;
    let rafId = 0;
    let lastTs = performance.now();

    const tick = (now: number) => {
      const dtMs = Math.min(64, Math.max(0, now - lastTs));
      lastTs = now;

      const prevMs = playbackClock.getMs();
      const p = latestProjectRef.current;
      const trimStartMs = p.timeline.trim_start_ns / 1_000_000;
      const trimEndMs = Math.max(
        trimStartMs + 100,
        p.timeline.trim_end_ns / 1_000_000,
      );
      const prevNs = prevMs * 1_000_000;

      // Speed multiplier at current timestamp
      const speedSeg = p.timeline.speed_segments.find(
        (s) => prevNs >= s.start_ns && prevNs < s.end_ns,
      );
      const rate = speedSeg ? clamp(speedSeg.rate, 0.25, 4) : 1;

      let nextMs = prevMs + dtMs * rate;

      // Skip smoothly over non-destructive cut regions
      const nextNs = nextMs * 1_000_000;
      const cut = p.timeline.cuts.find(
        (c) => nextNs >= c.start_ns && nextNs < c.end_ns,
      );
      if (cut) {
        nextMs = cut.end_ns / 1_000_000;
      }

      if (nextMs >= trimEndMs) {
        playbackClock.setMs(trimStartMs);
      } else {
        playbackClock.setMs(clamp(nextMs, trimStartMs, trimEndMs));
      }

      rafId = window.requestAnimationFrame(tick);
    };

    rafId = window.requestAnimationFrame(tick);
    return () => window.cancelAnimationFrame(rafId);
  }, [isPlaying, mode, playbackClock]);

  const handleTogglePlay = React.useCallback(() => {
    if (isPlayingRef.current) {
      setPlayheadMs(playbackClock.getMs());
      setIsPlaying(false);
    } else {
      setIsPlaying(true);
    }
  }, [playbackClock]);

  const handleSeek = React.useCallback(
    (ms: number) => {
      const clamped = clamp(ms, 0, durationMsRef.current);
      if (isPlayingRef.current) {
        setIsPlaying(false);
      }
      playbackClock.setMs(clamped);
      setPlayheadMs(clamped);
    },
    [playbackClock],
  );

  const handleModeChange = React.useCallback(
    (nextMode: AppMode) => {
      if (nextMode === "recorder" && isPlayingRef.current) {
        setPlayheadMs(playbackClock.getMs());
        setIsPlaying(false);
      }
      setMode(nextMode);
    },
    [playbackClock],
  );

  const handleReturnToStudio = React.useCallback(() => {
    setMode("studio");
  }, []);

  const commitProjectToBackend = React.useCallback(async (nextProject: Project) => {
    const updated = await studioBridge.updateProject(nextProject);
    setStudio(updated);
  }, []);

  const handleUpdateProject = React.useCallback(
    (updater: (draft: Project) => Project, commit = true) => {
      const next = updater(latestProjectRef.current);
      latestProjectRef.current = next;
      setStudio((prev) => ({
        ...prev,
        project: next,
        can_undo: true,
        can_redo: false,
      }));

      if (debouncedCommitRef.current !== null) {
        window.clearTimeout(debouncedCommitRef.current);
        debouncedCommitRef.current = null;
      }

      if (commit) {
        void commitProjectToBackend(next);
      } else {
        debouncedCommitRef.current = window.setTimeout(() => {
          debouncedCommitRef.current = null;
          void commitProjectToBackend(latestProjectRef.current);
        }, 140);
      }
    },
    [commitProjectToBackend],
  );

  const handleUndo = React.useCallback(() => {
    void studioBridge.undoProject().then((updated) => {
      setStudio(updated);
      setSelection((sel) => {
        if (!sel) return null;
        if (
          sel.kind === "zoom" &&
          !updated.project.timeline.zoom_blocks.some((b) => b.id === sel.id)
        ) {
          return null;
        }
        if (
          sel.kind === "speed" &&
          !updated.project.timeline.speed_segments.some((s) => s.id === sel.id)
        ) {
          return null;
        }
        if (
          sel.kind === "cut" &&
          !updated.project.timeline.cuts.some((c) => c.id === sel.id)
        ) {
          return null;
        }
        return sel;
      });
    });
  }, []);

  const handleRedo = React.useCallback(() => {
    void studioBridge.redoProject().then((updated) => {
      setStudio(updated);
    });
  }, []);

  const handleSelectTimelineItem = React.useCallback((sel: TimelineSelection) => {
    setSelection(sel);
    if (sel?.kind === "zoom") {
      setInspectorTab("zoom");
    }
  }, []);

  const handleAddZoomAtMs = React.useCallback(
    (centerMs: number) => {
      const p = latestProjectRef.current;
      const durNs = Math.max(p.source.duration_ns, 1_000_000_000);
      const blockDurNs = Math.min(1_400_000_000, Math.round(durNs * 0.3));
      const centerNs = Math.round(centerMs * 1_000_000);
      const startNs = clamp(
        centerNs - Math.round(blockDurNs * 0.35),
        0,
        Math.max(0, durNs - blockDurNs),
      );
      const endNs = clamp(startNs + blockDurNs, startNs + 350_000_000, durNs);
      const newBlock: ZoomBlock = {
        id: createUuid(),
        start_ns: startNs,
        end_ns: endNs,
        scale: 2.0,
        target: { mode: "fixed", x: 0.5, y: 0.48 },
        preset: p.camera.default_preset,
        source: "manual",
      };

      handleUpdateProject(
        (draft) => ({
          ...draft,
          timeline: {
            ...draft.timeline,
            zoom_blocks: [...draft.timeline.zoom_blocks, newBlock].sort(
              (a, b) => a.start_ns - b.start_ns,
            ),
          },
        }),
        true,
      );
      setSelection({ kind: "zoom", id: newBlock.id });
      setInspectorTab("zoom");
    },
    [handleUpdateProject],
  );

  const handleAddZoomAtPlayhead = React.useCallback(() => {
    handleAddZoomAtMs(playbackClock.getMs());
  }, [handleAddZoomAtMs, playbackClock]);

  const handleSplitAtPlayhead = React.useCallback(() => {
    const p = latestProjectRef.current;
    const durNs = Math.max(p.source.duration_ns, 1_000_000_000);
    const playNs = Math.round(playbackClock.getMs() * 1_000_000);
    const cutSpanNs = Math.min(450_000_000, Math.round(durNs * 0.1));
    const startNs = clamp(playNs, p.timeline.trim_start_ns, Math.max(p.timeline.trim_start_ns, p.timeline.trim_end_ns - cutSpanNs));
    const endNs = clamp(startNs + cutSpanNs, startNs + 150_000_000, p.timeline.trim_end_ns);
    if (endNs <= startNs) return;

    const cutId = createUuid();
    handleUpdateProject(
      (draft) => ({
        ...draft,
        timeline: {
          ...draft.timeline,
          cuts: [...draft.timeline.cuts, { id: cutId, start_ns: startNs, end_ns: endNs }].sort(
            (a, b) => a.start_ns - b.start_ns,
          ),
        },
      }),
      true,
    );
    setSelection({ kind: "cut", id: cutId });
  }, [handleUpdateProject, playbackClock]);

  const handleAddSpeedAtPlayhead = React.useCallback(() => {
    const p = latestProjectRef.current;
    const durNs = Math.max(p.source.duration_ns, 1_000_000_000);
    const spanNs = Math.min(900_000_000, Math.round(durNs * 0.22));
    const startNs = clamp(
      Math.round(playbackClock.getMs() * 1_000_000),
      0,
      Math.max(0, durNs - spanNs),
    );
    const endNs = clamp(startNs + spanNs, startNs + 350_000_000, durNs);
    const id = createUuid();
    handleUpdateProject(
      (draft) => ({
        ...draft,
        timeline: {
          ...draft.timeline,
          speed_segments: [
            ...draft.timeline.speed_segments,
            { id, start_ns: startNs, end_ns: endNs, rate: 2.0 },
          ].sort((a, b) => a.start_ns - b.start_ns),
        },
      }),
      true,
    );
    setSelection({ kind: "speed", id });
  }, [handleUpdateProject, playbackClock]);

  const handleDeleteSelected = React.useCallback(() => {
    if (!selection) return;
    if (selection.kind === "zoom") {
      handleUpdateProject(
        (draft) => ({
          ...draft,
          timeline: {
            ...draft.timeline,
            zoom_blocks: draft.timeline.zoom_blocks.filter(
              (b) => b.id !== selection.id,
            ),
          },
        }),
        true,
      );
    } else if (selection.kind === "speed") {
      handleUpdateProject(
        (draft) => ({
          ...draft,
          timeline: {
            ...draft.timeline,
            speed_segments: draft.timeline.speed_segments.filter(
              (s) => s.id !== selection.id,
            ),
          },
        }),
        true,
      );
    } else if (selection.kind === "cut") {
      handleUpdateProject(
        (draft) => ({
          ...draft,
          timeline: {
            ...draft.timeline,
            cuts: draft.timeline.cuts.filter((c) => c.id !== selection.id),
          },
        }),
        true,
      );
    }
    setSelection(null);
  }, [handleUpdateProject, selection]);

  const handleDeleteZoomBlock = React.useCallback(
    (id: string) => {
      handleUpdateProject(
        (draft) => ({
          ...draft,
          timeline: {
            ...draft.timeline,
            zoom_blocks: draft.timeline.zoom_blocks.filter((b) => b.id !== id),
          },
        }),
        true,
      );
      setSelection((prev) =>
        prev?.kind === "zoom" && prev.id === id ? null : prev,
      );
    },
    [handleUpdateProject],
  );

  const handleAspectRatioChange = React.useCallback(
    (ratio: AspectRatio) => {
      const dims = ASPECT_RATIO_DIMENSIONS[ratio];
      handleUpdateProject(
        (draft) => ({
          ...draft,
          canvas: {
            ...draft.canvas,
            aspect_ratio: ratio,
            output_width: dims.width,
            output_height: dims.height,
          },
        }),
        true,
      );
    },
    [handleUpdateProject],
  );

  const handleSetFocalPoint = React.useCallback(
    (blockId: string, x: number, y: number, commit: boolean) => {
      handleUpdateProject(
        (draft) => ({
          ...draft,
          timeline: {
            ...draft.timeline,
            zoom_blocks: draft.timeline.zoom_blocks.map((b) =>
              b.id === blockId ? { ...b, target: { mode: "fixed", x, y } } : b,
            ),
          },
        }),
        commit,
      );
    },
    [handleUpdateProject],
  );

  const handleRegenerateAutoZoom = React.useCallback(async () => {
    const updated = await studioBridge.regenerateAutoZoom();
    setStudio(updated);
    const first = updated.project.timeline.zoom_blocks[0];
    setSelection(first ? { kind: "zoom", id: first.id } : null);
  }, []);

  const handleOpenRecording = React.useCallback(async (path: string) => {
    setIsPlaying(false);
    const updated = await studioBridge.openProjectBundle(path);
    latestProjectRef.current = updated.project;
    setStudio(updated);
    setSelection(null);
    playbackClock.setMs(0);
    setPlayheadMs(0);
    setMode("studio");
  }, [playbackClock]);

  const handleDeleteRecording = React.useCallback(async (path: string) => {
    setIsPlaying(false);
    const updated = await studioBridge.deleteRecording(path);
    latestProjectRef.current = updated.project;
    setStudio(updated);
    const nextDurMs = Math.max(updated.project.source.duration_ns / 1_000_000, 1000);
    const clamped = clamp(playbackClock.getMs(), 0, nextDurMs);
    playbackClock.setMs(clamped);
    setPlayheadMs(clamped);
    setSelection(null);
  }, [playbackClock]);

  const handleRefreshRecordings = React.useCallback(async () => {
    try {
      const recordings = await studioBridge.listRecordings();
      setStudio((prev) => ({ ...prev, recordings }));
    } catch {
      // preserve current list on transient error
    }
  }, []);

  const handleNewRecording = React.useCallback(() => {
    if (isPlayingRef.current) {
      setPlayheadMs(playbackClock.getMs());
      setIsPlaying(false);
    }
    setMode("recorder");
  }, [playbackClock]);

  const handleStartRecording = React.useCallback(async (config: RecordingConfig) => {
    if (isPlayingRef.current) {
      setPlayheadMs(playbackClock.getMs());
      setIsPlaying(false);
    }
    setRecordingError(null);
    try {
      const updated = await studioBridge.startRecording(config);
      setStudio(updated);
      if (updated.recording_error) {
        setRecordingError(updated.recording_error);
        throw new Error(updated.recording_error);
      }
      if (!updated.recording.active) {
        const msg = "Capture did not start. Verify screen recording permission and monitor selection.";
        setRecordingError(msg);
        throw new Error(msg);
      }
    } catch (err) {
      const fallbackMsg = err instanceof Error ? err.message : String(err);
      let resolvedMsg = fallbackMsg;
      try {
        const fresh = await studioBridge.getStudioState();
        setStudio(fresh);
        if (fresh.recording_error) {
          resolvedMsg = fresh.recording_error;
        }
      } catch {
        // ignore secondary refresh failure
      }
      setRecordingError(resolvedMsg);
      throw new Error(resolvedMsg);
    }
  }, [playbackClock]);

  const handleStopRecording = React.useCallback(async () => {
    setRecordingError(null);
    try {
      const updated = await studioBridge.stopRecording();
      let finalState = updated;
      try {
        const refreshedRecordings = await studioBridge.listRecordings();
        if (Array.isArray(refreshedRecordings) && refreshedRecordings.length > 0) {
          finalState = { ...updated, recordings: refreshedRecordings };
        }
      } catch {
        // keep recordings returned directly by stopRecording
      }

      latestProjectRef.current = finalState.project;
      setStudio(finalState);

      if (finalState.recording_error) {
        setRecordingError(finalState.recording_error);
        throw new Error(finalState.recording_error);
      }

      setSelection(null);
      playbackClock.setMs(0);
      setPlayheadMs(0);
      setMode("studio");
      setIsPlaying(true);
    } catch (err) {
      const fallbackMsg = err instanceof Error ? err.message : String(err);
      let resolvedMsg = fallbackMsg;
      try {
        const fresh = await studioBridge.getStudioState();
        latestProjectRef.current = fresh.project;
        setStudio(fresh);
        if (fresh.recording_error) {
          resolvedMsg = fresh.recording_error;
        }
      } catch {
        // ignore secondary refresh failure
      }
      setRecordingError(resolvedMsg);
      throw new Error(resolvedMsg);
    }
  }, [playbackClock]);

  const handleCancelRecording = React.useCallback(async () => {
    setRecordingError(null);
    try {
      const updated = await studioBridge.stopRecording();
      latestProjectRef.current = updated.project;
      setStudio(updated);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setRecordingError(msg);
      throw err;
    }
  }, []);

  const handleDismissRecordingError = React.useCallback(() => {
    setRecordingError(null);
    setStudio((prev) =>
      prev.recording_error ? { ...prev, recording_error: null } : prev,
    );
  }, []);

  const handleResetMonitorToken = React.useCallback(async (monitorId?: string) => {
    const updated = await studioBridge.resetMonitorToken(monitorId);
    setStudio((prev) => ({
      ...prev,
      monitors: updated.monitors,
      authorized_monitors: updated.authorized_monitors,
      active_recording_monitor: updated.active_recording_monitor,
      active_recording_resolution: updated.active_recording_resolution,
    }));
  }, []);

  const handleStartExport = React.useCallback(async (preset: ExportPresetId) => {
    const progress = await studioBridge.startExport(preset);
    setStudio((prev) => ({ ...prev, export_progress: progress }));
  }, []);

  const handleCancelExport = React.useCallback(async () => {
    const progress = await studioBridge.cancelExport();
    setStudio((prev) => ({ ...prev, export_progress: progress }));
  }, []);

  const handleCopyExportToClipboard = React.useCallback(async () => {
    return studioBridge.copyExportToClipboard(
      studio.export_progress.output_path ?? undefined,
    );
  }, [studio.export_progress.output_path]);

  // Global keyboard shortcuts (instantaneous 0ms response; ignored while typing in text inputs)
  React.useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (isEditableTarget(e.target)) return;

      const mod = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();

      if (mod && key === "e") {
        e.preventDefault();
        setExportInstant(true);
        setExportOpen((v) => !v);
        return;
      }

      if (e.key === "Escape") {
        if (e.defaultPrevented) return;
        if (exportOpen) {
          e.preventDefault();
          setExportInstant(true);
          setExportOpen(false);
          return;
        }
        if (selection) {
          setSelection(null);
        }
        return;
      }

      if (mode !== "studio") return;

      if (mod && key === "z") {
        e.preventDefault();
        if (e.shiftKey) {
          handleRedo();
        } else {
          handleUndo();
        }
        return;
      }

      if (mod && key === "y") {
        e.preventDefault();
        handleRedo();
        return;
      }

      if (e.code === "Space" && !mod) {
        e.preventDefault();
        handleTogglePlay();
        return;
      }

      if (key === "z" && !mod && !e.altKey) {
        e.preventDefault();
        handleAddZoomAtPlayhead();
        return;
      }

      if (key === "s" && !mod && !e.altKey) {
        e.preventDefault();
        handleSplitAtPlayhead();
        return;
      }

      if ((e.key === "Delete" || e.key === "Backspace") && selection) {
        e.preventDefault();
        handleDeleteSelected();
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    exportOpen,
    handleAddZoomAtPlayhead,
    handleDeleteSelected,
    handleRedo,
    handleSplitAtPlayhead,
    handleTogglePlay,
    handleUndo,
    mode,
    selection,
  ]);

  const selectedZoomBlock = React.useMemo(() => {
    if (selection?.kind !== "zoom") return null;
    return (
      project.timeline.zoom_blocks.find((b) => b.id === selection.id) ?? null
    );
  }, [project.timeline.zoom_blocks, selection]);

  const handleExportOpenChange = React.useCallback((open: boolean) => {
    setExportInstant(false);
    setExportOpen(open);
  }, []);

  return (
    <TooltipProvider>
      <div className="flex h-full w-full flex-col overflow-hidden bg-[var(--stage-canvas)] text-[var(--ink-primary)]">
        <TopBar
          mode={mode}
          onModeChange={handleModeChange}
          project={project}
          recordings={studio.recordings}
          isRecording={studio.recording.active}
          recordingElapsedMs={studio.recording.elapsed_ms}
          onOpenRecording={handleOpenRecording}
          onDeleteRecording={handleDeleteRecording}
          onRefreshRecordings={handleRefreshRecordings}
          onNewRecording={handleNewRecording}
          canUndo={studio.can_undo}
          canRedo={studio.can_redo}
          onUndo={handleUndo}
          onRedo={handleRedo}
          backendMode={studio.backend_mode}
          encoderLabel={studio.encoder_label}
          exportOpen={exportOpen}
          exportInstant={exportInstant}
          onExportOpenChange={handleExportOpenChange}
          exportProgress={studio.export_progress}
          onStartExport={handleStartExport}
          onCancelExport={handleCancelExport}
          onCopyToClipboard={handleCopyExportToClipboard}
        />

        {mode === "recorder" ? (
          <FloatingRecorderPill
            monitors={studio.monitors}
            previewUrl={studio.preview_url}
            backendMode={studio.backend_mode}
            recordingError={recordingError ?? studio.recording_error}
            isRecordingBackend={studio.recording.active}
            recordingElapsedMs={studio.recording.elapsed_ms}
            activeRecordingMonitor={studio.active_recording_monitor}
            activeRecordingResolution={studio.active_recording_resolution}
            authorizedMonitors={studio.authorized_monitors}
            onDismissError={handleDismissRecordingError}
            onResetMonitorToken={handleResetMonitorToken}
            onStartRecording={handleStartRecording}
            onStopRecording={handleStopRecording}
            onCancelRecording={handleCancelRecording}
            onReturnToStudio={handleReturnToStudio}
          />
        ) : (
          <main className="flex flex-1 flex-col min-h-0 min-w-0 overflow-hidden">
            <h1 className="sr-only">Frameline Studio</h1>
            {/* Upper Workspace: Center Preview Stage (~70%) + Right Inspector Rack (264px / 312px) */}
            <div className="flex flex-1 min-h-0 min-w-0 overflow-hidden">
              <PreviewStage
                project={project}
                backendMode={studio.backend_mode}
                playbackClock={playbackClock}
                playheadMs={playheadMs}
                durationMs={durationMs}
                isPlaying={isPlaying}
                selectedZoomBlock={selectedZoomBlock}
                onTogglePlay={handleTogglePlay}
                onAspectRatioChange={handleAspectRatioChange}
                onAddZoomAtPlayhead={handleAddZoomAtPlayhead}
                onSplitAtPlayhead={handleSplitAtPlayhead}
                onAddSpeedAtPlayhead={handleAddSpeedAtPlayhead}
                onSetFocalPoint={handleSetFocalPoint}
              />

              <InspectorRack
                project={project}
                activeTab={inspectorTab}
                onTabChange={setInspectorTab}
                selectedZoomBlock={selectedZoomBlock}
                onUpdateProject={handleUpdateProject}
                onAddZoomAtPlayhead={handleAddZoomAtPlayhead}
                onDeleteZoomBlock={handleDeleteZoomBlock}
                onRegenerateAutoZoom={handleRegenerateAutoZoom}
              />
            </div>

            {/* Bottom 2-Track Timeline (180px) */}
            <Timeline
              project={project}
              bundlePath={studio.bundle_path}
              backendMode={studio.backend_mode}
              playbackClock={playbackClock}
              playheadMs={playheadMs}
              selection={selection}
              onSelect={handleSelectTimelineItem}
              onSeek={handleSeek}
              onUpdateProject={handleUpdateProject}
              onAddZoomAtMs={handleAddZoomAtMs}
            />
          </main>
        )}
      </div>
    </TooltipProvider>
  );
}

export default App;
