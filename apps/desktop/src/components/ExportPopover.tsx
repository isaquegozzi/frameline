import * as React from "react";
import {
  Check,
  ClipboardCopy,
  Download,
  Film,
  X,
} from "lucide-react";
import {
  type ExportPresetId,
  type ExportProgressState,
  type Project,
} from "@/types/project";
import {
  computeTimelineOutputDurationMs,
  estimateExportBytes,
} from "@/lib/bridge";
import { cn, formatBytes, formatTimecode } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Kbd } from "@/components/ui/tooltip";

export interface ExportPopoverProps {
  open: boolean;
  instant: boolean;
  onOpenChange: (open: boolean) => void;
  project: Project;
  encoderLabel: string;
  exportProgress: ExportProgressState;
  onStartExport: (preset: ExportPresetId) => Promise<void>;
  onCancelExport: () => Promise<void>;
  onCopyToClipboard: () => Promise<{ ok: boolean; message: string }>;
}

interface PresetSpec {
  id: ExportPresetId;
  title: string;
  subtitle: string;
  specBadge: string;
  codecBadge: string;
}

const EXPORT_PRESETS: readonly PresetSpec[] = [
  {
    id: "web1080p",
    title: "Web / X / LinkedIn",
    subtitle: "Crisp 60fps MP4 ready for immediate sharing",
    specBadge: "1080p60",
    codecBadge: "H.264",
  },
  {
    id: "crisp4k",
    title: "4K Crisp",
    subtitle: "Master UHD 60fps with razor-sharp UI typography",
    specBadge: "2160p60",
    codecBadge: "HEVC",
  },
  {
    id: "compact_gif",
    title: "Compact GIF",
    subtitle: "Two-pass adaptive palette for docs & PRs",
    specBadge: "720p20",
    codecBadge: "GIF",
  },
];

export function ExportPopover({
  open,
  instant,
  onOpenChange,
  project,
  encoderLabel,
  exportProgress,
  onStartExport,
  onCancelExport,
  onCopyToClipboard,
}: ExportPopoverProps) {
  const [selectedPreset, setSelectedPreset] =
    React.useState<ExportPresetId>("web1080p");
  const [copiedNotice, setCopiedNotice] = React.useState<string | null>(null);

  const isRunning = exportProgress.status === "running";
  const isCompleted = exportProgress.status === "completed";

  const outputDurationMs = React.useMemo(
    () => computeTimelineOutputDurationMs(project),
    [project],
  );

  const estBytes = React.useMemo(
    () => estimateExportBytes(project, selectedPreset),
    [project, selectedPreset],
  );

  const activeCodecBadge =
    selectedPreset === "compact_gif"
      ? "GIF"
      : encoderLabel.toUpperCase().includes("NVENC")
        ? "NVENC"
        : selectedPreset === "crisp4k"
          ? "HEVC"
          : "H.264";

  const handleCopy = React.useCallback(async () => {
    const res = await onCopyToClipboard();
    if (res.ok) {
      setCopiedNotice("Copied");
      window.setTimeout(() => setCopiedNotice(null), 1800);
    }
  }, [onCopyToClipboard]);

  return (
    <Popover open={open} onOpenChange={onOpenChange}>
      <PopoverTrigger asChild>
        <Button
          variant="primary"
          size="md"
          className="h-8 px-3.5 rounded-[var(--radius-sm)] gap-2"
        >
          <Download className="h-3.5 w-3.5" />
          <span>{isRunning ? `Exporting ${Math.round(exportProgress.percent)}%` : "Export"}</span>
        </Button>
      </PopoverTrigger>

      <PopoverContent
        align="end"
        sideOffset={8}
        instant={instant}
        aria-label="Export Studio Master"
        onEscapeKeyDown={(e) => e.stopPropagation()}
        className="w-[376px] max-w-[calc(100vw-24px)] p-3.5"
      >
        <div className="flex items-center justify-between gap-2 pb-3 border-b border-[var(--hairline-default)]">
          <div className="flex items-center gap-2">
            <Film className="h-4 w-4 text-[var(--tungsten)]" />
            <span className="text-[13px] font-semibold text-[var(--ink-primary)]">
              Export Studio Master
            </span>
          </div>
          <div className="flex items-center gap-1.5">
            <span className="hardware-well tabular-mono px-1.5 py-0.5 text-[10px] font-medium rounded-[var(--radius-xs)] text-[var(--tungsten-bright)] border-[var(--tungsten-border)]">
              {activeCodecBadge}
            </span>
            <Kbd>Ctrl+E</Kbd>
          </div>
        </div>

        {/* Preset Selection */}
        <div
          role="radiogroup"
          aria-label="Export preset"
          className="flex flex-col gap-1.5 py-3"
        >
          {EXPORT_PRESETS.map((preset) => {
            const active = selectedPreset === preset.id;
            return (
              <button
                key={preset.id}
                type="button"
                role="radio"
                aria-checked={active}
                disabled={isRunning}
                onClick={() => setSelectedPreset(preset.id)}
                className={cn(
                  "flex items-start justify-between gap-2 w-full rounded-[var(--radius-sm)] px-2.5 py-2 text-left border cursor-pointer",
                  "pressable focus-ring disabled:opacity-50",
                  active
                    ? "rocker-keycap-active border-[var(--tungsten-border)]"
                    : "hardware-well hover:bg-[var(--module-surface)] hover:border-[var(--hairline-default)]",
                )}
              >
                <div className="flex flex-col gap-0.5 min-w-0">
                  <span className="text-[12px] font-semibold text-[var(--ink-primary)]">
                    {preset.title}
                  </span>
                  <span className="text-[11px] text-[var(--ink-muted)] leading-snug">
                    {preset.subtitle}
                  </span>
                </div>
                <div className="flex items-center gap-1 shrink-0 pt-0.5">
                  <span className="tabular-mono text-[10px] font-medium px-1.5 py-0.5 rounded-[var(--radius-xs)] bg-[var(--rack-surface)] text-[var(--ink-secondary)] border border-[var(--hairline-default)]">
                    {preset.specBadge}
                  </span>
                  <span className="tabular-mono text-[10px] font-medium px-1.5 py-0.5 rounded-[var(--radius-xs)] bg-[var(--rack-surface)] text-[var(--ink-muted)] border border-[var(--hairline-subtle)]">
                    {preset.codecBadge}
                  </span>
                </div>
              </button>
            );
          })}
        </div>

        {/* Output Summary Metrics */}
        <div className="hardware-well grid grid-cols-3 gap-2 rounded-[var(--radius-sm)] px-2.5 py-2 mb-3">
          <div className="flex flex-col">
            <span className="text-[10px] font-medium text-[var(--ink-muted)]">
              Est. Size
            </span>
            <span className="tabular-mono text-[12px] font-semibold text-[var(--ink-primary)]">
              {formatBytes(estBytes)}
            </span>
          </div>
          <div className="flex flex-col">
            <span className="text-[10px] font-medium text-[var(--ink-muted)]">
              Duration
            </span>
            <span className="tabular-mono text-[12px] font-semibold text-[var(--ink-primary)]">
              {formatTimecode(outputDurationMs)}
            </span>
          </div>
          <div className="flex flex-col">
            <span className="text-[10px] font-medium text-[var(--ink-muted)]">
              Aspect
            </span>
            <span className="tabular-mono text-[12px] font-semibold text-[var(--ink-primary)]">
              {project.canvas.aspect_ratio}
            </span>
          </div>
        </div>

        {/* Live Render Progress */}
        {(isRunning ||
          isCompleted ||
          exportProgress.status === "cancelled" ||
          exportProgress.status === "failed" ||
          exportProgress.status === "error") && (
          <div className="hardware-well mb-3 rounded-[var(--radius-sm)] p-2.5">
            <div className="flex items-center justify-between text-[11px] mb-1.5">
              <span className="font-medium text-[var(--ink-secondary)]">
                {isRunning
                  ? "Rendering GPU frames"
                  : isCompleted
                    ? "Export complete"
                    : exportProgress.status === "cancelled"
                      ? "Export cancelled"
                      : exportProgress.error ?? "Export error"}
              </span>
              <span className="tabular-mono font-semibold text-[var(--ink-primary)]">
                {Math.round(exportProgress.percent)}%
              </span>
            </div>

            <div className="h-1.5 w-full rounded-[var(--radius-pill)] bg-[var(--module-surface)] overflow-hidden shadow-[inset_0_1px_2px_rgba(0,0,0,0.75)]">
              <div
                className="h-full rounded-[var(--radius-pill)] bg-[var(--tungsten)] transition-[width] duration-150 ease-linear"
                style={{ width: `${Math.min(100, Math.max(0, exportProgress.percent))}%` }}
              />
            </div>

            <div className="mt-1.5 flex items-center justify-between text-[10px] text-[var(--ink-muted)] tabular-mono">
              <span>
                {exportProgress.frames_written} / {exportProgress.total_frames} frames
              </span>
              <span>
                {exportProgress.fps > 0 ? `${exportProgress.fps.toFixed(1)} fps` : "—"}
              </span>
            </div>
          </div>
        )}

        {/* Primary Action Row */}
        <div className="flex items-center gap-2">
          {isRunning ? (
            <Button
              variant="secondary"
              size="md"
              onClick={() => void onCancelExport()}
              className="flex-1 h-9"
            >
              <X className="h-3.5 w-3.5" />
              <span>Cancel Export</span>
            </Button>
          ) : (
            <Button
              variant="primary"
              size="md"
              onClick={() => void onStartExport(selectedPreset)}
              className="flex-1 h-9"
            >
              <Download className="h-3.5 w-3.5" />
              <span>Export {selectedPreset === "compact_gif" ? "GIF" : "Video"}</span>
            </Button>
          )}

          <Button
            variant="secondary"
            size="md"
            disabled={isRunning}
            onClick={() => void handleCopy()}
            className="h-9 px-3 shrink-0"
            title="Copy export file to clipboard"
          >
            {copiedNotice ? (
              <>
                <Check className="h-3.5 w-3.5 text-[var(--tungsten)]" />
                <span>{copiedNotice}</span>
              </>
            ) : (
              <>
                <ClipboardCopy className="h-3.5 w-3.5" />
                <span>Copy</span>
              </>
            )}
          </Button>
        </div>

        {isCompleted && exportProgress.output_path && (
          <div className="mt-2 flex items-center gap-1.5 text-[11px] text-[var(--ink-muted)] truncate">
            <Check className="h-3.5 w-3.5 shrink-0 text-[var(--ink-secondary)]" />
            <span className="tabular-mono truncate" title={exportProgress.output_path}>
              {exportProgress.output_path}
            </span>
          </div>
        )}
      </PopoverContent>
    </Popover>
  );
}
