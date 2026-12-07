import * as React from "react";
import {
  CircleHelp,
  Clapperboard,
  Disc,
  Redo2,
  Undo2,
} from "lucide-react";
import {
  type ExportPresetId,
  type ExportProgressState,
  type Project,
  type RecordingSummary,
  type StudioState,
} from "@/types/project";
import { formatRecordingClock } from "@/lib/utils";
import { FramelineMark } from "@/components/FramelineMark";
import { ExportPopover } from "@/components/ExportPopover";
import { RecordingsPopover } from "@/components/RecordingsPopover";
import { Button } from "@/components/ui/button";
import { SegmentedControl } from "@/components/ui/segmented";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import {
  Kbd,
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";

export type AppMode = "recorder" | "studio";

export interface TopBarProps {
  mode: AppMode;
  onModeChange: (mode: AppMode) => void;
  project: Project;
  recordings: RecordingSummary[];
  isRecording: boolean;
  recordingElapsedMs: number;
  onOpenRecording: (path: string) => Promise<void>;
  onDeleteRecording: (path: string) => Promise<void>;
  onRefreshRecordings: () => Promise<void>;
  onNewRecording: () => void;
  canUndo: boolean;
  canRedo: boolean;
  onUndo: () => void;
  onRedo: () => void;
  backendMode: StudioState["backend_mode"];
  encoderLabel: string;
  exportOpen: boolean;
  exportInstant: boolean;
  onExportOpenChange: (open: boolean) => void;
  exportProgress: ExportProgressState;
  onStartExport: (preset: ExportPresetId) => Promise<void>;
  onCancelExport: () => Promise<void>;
  onCopyToClipboard: () => Promise<{ ok: boolean; message: string }>;
}

const MODE_OPTIONS: readonly {
  value: AppMode;
  label: string;
  icon: React.ReactNode;
}[] = [
  { value: "recorder", label: "Recorder", icon: <Disc className="h-3.5 w-3.5" /> },
  { value: "studio", label: "Studio", icon: <Clapperboard className="h-3.5 w-3.5" /> },
];

const SHORTCUTS: readonly { action: string; keys: string[] }[] = [
  { action: "Play / Pause", keys: ["Space"] },
  { action: "Add Zoom at Playhead", keys: ["Z"] },
  { action: "Split / Cut at Playhead", keys: ["S"] },
  { action: "Delete Selected Block", keys: ["Del"] },
  { action: "Undo", keys: ["Ctrl", "Z"] },
  { action: "Redo", keys: ["Ctrl", "Shift", "Z"] },
  { action: "Toggle Export Sheet", keys: ["Ctrl", "E"] },
  { action: "Clear Selection", keys: ["Esc"] },
];

function TopBarImpl({
  mode,
  onModeChange,
  project,
  recordings,
  isRecording,
  recordingElapsedMs,
  onOpenRecording,
  onDeleteRecording,
  onRefreshRecordings,
  onNewRecording,
  canUndo,
  canRedo,
  onUndo,
  onRedo,
  backendMode,
  encoderLabel,
  exportOpen,
  exportInstant,
  onExportOpenChange,
  exportProgress,
  onStartExport,
  onCancelExport,
  onCopyToClipboard,
}: TopBarProps) {
  return (
    <header className="chassis-surface flex h-[48px] shrink-0 items-center justify-between gap-2 lg:gap-3 border-b border-[var(--hairline-default)] px-3 lg:px-3.5 min-w-0 overflow-hidden">
      {/* Left: Brand aperture mark + Recordings Library trigger + mode toggle + active REC pill */}
      <div className="flex items-center gap-2 lg:gap-2.5 min-w-0">
        <div className="flex items-center gap-2 text-[var(--ink-primary)] shrink-0">
          <FramelineMark className="h-[18px] w-[18px]" />
          <span className="hidden sm:inline text-[13px] font-semibold tracking-tight">
            Frameline
          </span>
        </div>

        <div className="h-4 w-px bg-[var(--hairline-default)] shrink-0" />

        <RecordingsPopover
          currentProjectName={project.name}
          recordings={recordings}
          backendMode={backendMode}
          onOpenRecording={onOpenRecording}
          onDeleteRecording={onDeleteRecording}
          onNewRecording={onNewRecording}
          onRefreshRecordings={onRefreshRecordings}
        />

        <SegmentedControl
          value={mode}
          options={MODE_OPTIONS}
          onChange={onModeChange}
          ariaLabel="Application workspace mode"
          size="sm"
          className="shrink-0"
        />

        {isRecording && mode !== "recorder" && (
          <button
            type="button"
            onClick={() => onModeChange("recorder")}
            aria-label="Recording in progress — return to Recorder"
            className="btn-record-shutter inline-flex h-7 shrink-0 items-center gap-1.5 rounded-[var(--radius-pill)] px-2.5 text-[11px] font-semibold cursor-pointer pressable focus-ring"
          >
            <span
              className="h-1.5 w-1.5 rounded-full bg-[#FFFFFF] rec-dot-pulse"
              aria-hidden="true"
            />
            <span className="tabular-mono">REC</span>
            {recordingElapsedMs > 0 && (
              <span className="hidden xl:inline tabular-mono font-medium opacity-90">
                {formatRecordingClock(recordingElapsedMs)}
              </span>
            )}
          </button>
        )}
      </div>

      {/* Center: Undo / Redo + Shortcuts popover */}
      <div className="flex items-center gap-1 shrink-0">
        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              variant="ghost"
              size="icon"
              disabled={!canUndo || mode !== "studio"}
              onClick={onUndo}
              aria-label="Undo"
            >
              <Undo2 className="h-4 w-4" />
            </Button>
          </TooltipTrigger>
          <TooltipContent>
            <span>Undo</span>
            <Kbd>Ctrl+Z</Kbd>
          </TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              variant="ghost"
              size="icon"
              disabled={!canRedo || mode !== "studio"}
              onClick={onRedo}
              aria-label="Redo"
            >
              <Redo2 className="h-4 w-4" />
            </Button>
          </TooltipTrigger>
          <TooltipContent>
            <span>Redo</span>
            <Kbd>Ctrl+Shift+Z</Kbd>
          </TooltipContent>
        </Tooltip>

        <div className="mx-1 h-4 w-px bg-[var(--hairline-subtle)]" />

        <Popover>
          <PopoverTrigger asChild>
            <Button
              variant="ghost"
              size="sm"
              className="h-7 px-1.5 xl:px-2 text-[var(--ink-muted)] hover:text-[var(--ink-primary)]"
              aria-label="Keyboard shortcuts"
            >
              <CircleHelp className="h-3.5 w-3.5" />
              <span className="hidden xl:inline text-[11px]">Shortcuts</span>
            </Button>
          </PopoverTrigger>
          <PopoverContent
            align="center"
            sideOffset={8}
            aria-label="Keyboard Shortcuts"
            onEscapeKeyDown={(e) => e.stopPropagation()}
            className="w-[272px] p-3"
          >
            <div className="flex items-center justify-between pb-2 mb-2 border-b border-[var(--hairline-default)]">
              <span className="text-[12px] font-semibold text-[var(--ink-primary)]">
                Keyboard Shortcuts
              </span>
              <span className="text-[10px] text-[var(--ink-muted)]">
                Instant 0ms response
              </span>
            </div>
            <ul className="flex flex-col gap-1.5">
              {SHORTCUTS.map((s) => (
                <li
                  key={s.action}
                  className="flex items-center justify-between gap-2 text-[11px]"
                >
                  <span className="text-[var(--ink-secondary)]">{s.action}</span>
                  <span className="inline-flex items-center gap-1">
                    {s.keys.map((k) => (
                      <Kbd key={k}>{k}</Kbd>
                    ))}
                  </span>
                </li>
              ))}
            </ul>
          </PopoverContent>
        </Popover>
      </div>

      {/* Right: Quiet engine readout + 1-Click Export CTA */}
      <div className="flex items-center gap-2 lg:gap-2.5 shrink-0">
        <div
          className="hardware-well hidden xl:inline-flex items-center gap-1.5 rounded-[var(--radius-xs)] px-2 py-1"
          title={
            backendMode === "offline_demo"
              ? "Interactive Studio Preview (start preview daemon for live wgpu feed)"
              : "Connected to unified Rust wgpu compositor"
          }
        >
          <span
            className="h-1.5 w-1.5 rounded-full"
            style={{
              backgroundColor:
                backendMode === "offline_demo"
                  ? "var(--ink-muted)"
                  : "var(--tungsten)",
            }}
          />
          <span className="tabular-mono text-[10px] font-medium text-[var(--ink-secondary)]">
            {backendMode === "offline_demo" ? "Studio Preview" : "wgpu 60fps"}
          </span>
        </div>

        <ExportPopover
          open={exportOpen}
          instant={exportInstant}
          onOpenChange={onExportOpenChange}
          project={project}
          encoderLabel={encoderLabel}
          exportProgress={exportProgress}
          onStartExport={onStartExport}
          onCancelExport={onCancelExport}
          onCopyToClipboard={onCopyToClipboard}
        />
      </div>
    </header>
  );
}

export const TopBar = React.memo(TopBarImpl);
TopBar.displayName = "TopBar";
