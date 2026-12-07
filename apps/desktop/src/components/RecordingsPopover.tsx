import * as React from "react";
import {
  AlertCircle,
  ChevronDown,
  Disc,
  Film,
  FolderOpen,
  Loader2,
  Trash2,
} from "lucide-react";
import { type RecordingSummary, type StudioState } from "@/types/project";
import { studioBridge } from "@/lib/bridge";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";

export interface RecordingsPopoverProps {
  currentProjectName: string;
  recordings: RecordingSummary[];
  backendMode: StudioState["backend_mode"];
  onOpenRecording: (path: string) => Promise<void>;
  onDeleteRecording: (path: string) => Promise<void>;
  onNewRecording: () => void;
  onRefreshRecordings?: () => Promise<void>;
}

function formatShortDuration(ms: number): string {
  const totalSec = Math.max(0, Math.round(ms / 1000));
  const minutes = Math.floor(totalSec / 60);
  const seconds = totalSec % 60;
  return `${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`;
}

function RecordingThumbnail({
  path,
  name,
  backendMode,
}: {
  path: string;
  name: string;
  backendMode: StudioState["backend_mode"];
}) {
  const [failed, setFailed] = React.useState(false);

  React.useEffect(() => {
    setFailed(false);
  }, [path]);

  const showImg =
    backendMode !== "offline_demo" &&
    !failed &&
    path.trim().length > 0 &&
    !path.startsWith("demo://");

  return (
    <div className="relative flex h-[48px] w-[84px] shrink-0 items-center justify-center overflow-hidden rounded-[var(--radius-xs)] border border-[var(--hairline-default)] bg-[var(--control-inset)]">
      {showImg ? (
        <img
          src={studioBridge.getThumbnailUrl(path)}
          alt={`Thumbnail for ${name}`}
          loading="lazy"
          onError={() => setFailed(true)}
          className="h-full w-full object-cover"
        />
      ) : (
        <Film
          className="h-4 w-4 text-[var(--ink-muted)]"
          aria-hidden="true"
        />
      )}
    </div>
  );
}

export function RecordingsPopover({
  currentProjectName,
  recordings,
  backendMode,
  onOpenRecording,
  onDeleteRecording,
  onNewRecording,
  onRefreshRecordings,
}: RecordingsPopoverProps) {
  const [open, setOpen] = React.useState(false);
  const [openingPath, setOpeningPath] = React.useState<string | null>(null);
  const [deletingPath, setDeletingPath] = React.useState<string | null>(null);
  const [actionError, setActionError] = React.useState<string | null>(null);

  const userRecordingsCount = React.useMemo(
    () => recordings.filter((rec) => !rec.is_demo).length,
    [recordings],
  );

  const handleOpenChange = React.useCallback(
    (nextOpen: boolean) => {
      setOpen(nextOpen);
      if (nextOpen) {
        setActionError(null);
        if (onRefreshRecordings) {
          void onRefreshRecordings();
        }
      }
    },
    [onRefreshRecordings],
  );

  const handleSelectRecording = React.useCallback(
    async (rec: RecordingSummary) => {
      if (openingPath || deletingPath) return;
      setActionError(null);
      setOpeningPath(rec.path);
      try {
        await onOpenRecording(rec.path);
        setOpen(false);
      } catch (err) {
        setActionError(err instanceof Error ? err.message : String(err));
      } finally {
        setOpeningPath(null);
      }
    },
    [deletingPath, onOpenRecording, openingPath],
  );

  const handleDelete = React.useCallback(
    async (e: React.MouseEvent, rec: RecordingSummary) => {
      e.stopPropagation();
      if (rec.is_demo || deletingPath || openingPath) return;
      setActionError(null);
      setDeletingPath(rec.path);
      try {
        await onDeleteRecording(rec.path);
      } catch (err) {
        setActionError(err instanceof Error ? err.message : String(err));
      } finally {
        setDeletingPath(null);
      }
    },
    [deletingPath, onDeleteRecording, openingPath],
  );

  const handleNew = React.useCallback(() => {
    setOpen(false);
    onNewRecording();
  }, [onNewRecording]);

  return (
    <Popover open={open} onOpenChange={handleOpenChange}>
      <PopoverTrigger asChild>
        <button
          type="button"
          aria-label={`${currentProjectName} — Open Recordings Library (${userRecordingsCount} recordings)`}
          title={currentProjectName}
          className={cn(
            "btn-keycap inline-flex h-7 max-w-[172px] sm:max-w-[204px] lg:max-w-[236px] xl:max-w-[270px] items-center gap-1.5 rounded-[var(--radius-sm)] px-2 text-left cursor-pointer select-none",
            "pressable focus-ring",
            open && "border-[var(--tungsten-border)]",
          )}
        >
          <FolderOpen
            className="h-3.5 w-3.5 shrink-0 text-[var(--ink-muted)]"
            aria-hidden="true"
          />
          <span className="min-w-0 flex-1 truncate text-[12px] font-medium text-[var(--ink-primary)]">
            {currentProjectName}
          </span>
          <span
            aria-hidden="true"
            className="hardware-well tabular-mono inline-flex h-[18px] min-w-[18px] shrink-0 items-center justify-center rounded-[var(--radius-xs)] px-1 text-[10px] font-medium text-[var(--ink-secondary)]"
          >
            {userRecordingsCount}
          </span>
          <ChevronDown
            className={cn(
              "h-3 w-3 shrink-0 text-[var(--ink-muted)] transition-transform duration-150",
              open && "rotate-180",
            )}
            aria-hidden="true"
          />
        </button>
      </PopoverTrigger>

      <PopoverContent
        align="start"
        sideOffset={8}
        aria-label="Recordings Library"
        onEscapeKeyDown={(e) => e.stopPropagation()}
        className="w-[360px] max-w-[calc(100vw-24px)] p-0 overflow-hidden"
      >
        {/* Header */}
        <div className="flex items-center justify-between gap-2 border-b border-[var(--hairline-default)] px-3.5 py-2.5">
          <div className="flex items-center gap-2 min-w-0">
            <span className="text-[13px] font-semibold text-[var(--ink-primary)]">
              Recordings
            </span>
            <span
              className="tabular-mono inline-flex h-[18px] min-w-[18px] items-center justify-center rounded-[var(--radius-xs)] border border-[var(--hairline-subtle)] bg-[var(--control-inset)] px-1.5 text-[10px] font-medium text-[var(--ink-secondary)]"
              title={`${userRecordingsCount} saved ${userRecordingsCount === 1 ? "recording" : "recordings"}`}
            >
              {userRecordingsCount}
            </span>
          </div>

          <Button
            variant="secondary"
            size="sm"
            onClick={handleNew}
            className="h-7 px-2.5 text-[11px] gap-1.5"
          >
            <Disc className="h-3 w-3 text-[var(--record-crimson-top)]" />
            <span>New Recording</span>
          </Button>
        </div>

        {/* Inline Error Notice */}
        {actionError && (
          <div
            role="alert"
            className="mx-3 mt-2.5 flex items-start gap-2 rounded-[var(--radius-sm)] border px-2.5 py-2 text-[11px] text-[var(--ink-primary)]"
            style={{
              backgroundColor:
                "color-mix(in srgb, var(--record-crimson) 14%, var(--rack-surface))",
              borderColor:
                "color-mix(in srgb, var(--record-crimson) 45%, transparent)",
            }}
          >
            <AlertCircle
              className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--record-crimson-hover)]"
              aria-hidden="true"
            />
            <span className="min-w-0 flex-1 break-words leading-snug">
              {actionError}
            </span>
          </div>
        )}

        {/* Scrollable Recordings List */}
        <div
          role="list"
          aria-label="Available recordings"
          className="studio-scroll flex max-h-[340px] flex-col gap-1 overflow-y-auto p-2"
        >
          {recordings.map((rec) => {
            const isOpening = openingPath === rec.path;
            const isDeleting = deletingPath === rec.path;
            const busy = isOpening || isDeleting;
            const zoomLabel =
              rec.zoom_count === 1 ? "1 zoom" : `${rec.zoom_count} zooms`;

            return (
              <div
                key={rec.path || rec.name}
                role="listitem"
                className={cn(
                  "group flex items-center gap-1.5 rounded-[var(--radius-sm)] border p-1.5 transition-[background-color,border-color] duration-150",
                  rec.is_current
                    ? "rocker-keycap-active border-[var(--tungsten-border)]"
                    : "bg-transparent border-transparent hover:bg-[var(--module-surface)] hover:border-[var(--hairline-default)]",
                )}
              >
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void handleSelectRecording(rec)}
                  className="flex min-w-0 flex-1 items-center gap-2.5 rounded-[var(--radius-xs)] text-left cursor-pointer focus-ring disabled:opacity-60"
                >
                  <RecordingThumbnail
                    path={rec.path}
                    name={rec.name}
                    backendMode={backendMode}
                  />

                  <div className="flex min-w-0 flex-1 flex-col gap-1">
                    <div className="flex items-center gap-1.5 min-w-0">
                      {rec.is_current && (
                        <span
                          className="h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--tungsten)]"
                          title="Active project"
                          aria-label="Active"
                        />
                      )}
                      <span
                        className="truncate text-[12px] font-medium text-[var(--ink-primary)]"
                        title={rec.name}
                      >
                        {rec.name}
                      </span>
                      {rec.is_demo && (
                        <span className="shrink-0 rounded-[var(--radius-xs)] border border-[var(--hairline-default)] bg-[var(--control-inset)] px-1.5 py-0.5 text-[10px] font-medium leading-none text-[var(--ink-muted)]">
                          Demo
                        </span>
                      )}
                    </div>

                    <div className="tabular-mono flex items-center gap-1 text-[11px] text-[var(--ink-muted)] truncate">
                      <span>{formatShortDuration(rec.duration_ms)}</span>
                      <span aria-hidden="true">·</span>
                      <span>
                        {rec.width}×{rec.height}
                      </span>
                      <span aria-hidden="true">·</span>
                      <span>{zoomLabel}</span>
                    </div>
                  </div>

                  {isOpening && (
                    <Loader2
                      className="h-3.5 w-3.5 shrink-0 animate-spin text-[var(--ink-secondary)]"
                      aria-hidden="true"
                    />
                  )}
                </button>

                {!rec.is_demo && (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={(e) => void handleDelete(e, rec)}
                    aria-label={`Delete ${rec.name}`}
                    title={`Delete ${rec.name}`}
                    className={cn(
                      "flex h-7 w-7 min-h-[28px] min-w-[28px] shrink-0 items-center justify-center rounded-[var(--radius-xs)] border border-transparent text-[var(--ink-muted)] cursor-pointer",
                      "pressable focus-ring hover:bg-[var(--control-inset)] hover:border-[var(--hairline-default)] hover:text-[var(--record-crimson-hover)] disabled:opacity-40",
                    )}
                  >
                    {isDeleting ? (
                      <Loader2
                        className="h-3.5 w-3.5 animate-spin"
                        aria-hidden="true"
                      />
                    ) : (
                      <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                    )}
                  </button>
                )}
              </div>
            );
          })}
        </div>

        {/* Empty user-recordings hint */}
        {userRecordingsCount === 0 && (
          <div className="border-t border-[var(--hairline-subtle)] bg-[var(--control-inset)] px-3.5 py-2.5 text-[11px] text-[var(--ink-muted)] leading-snug">
            No recordings yet — switch to Recorder to capture your screen.
          </div>
        )}
      </PopoverContent>
    </Popover>
  );
}
