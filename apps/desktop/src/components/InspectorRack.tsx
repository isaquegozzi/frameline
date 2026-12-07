import * as React from "react";
import {
  Check,
  Crosshair,
  Focus,
  Image as ImageIcon,
  Mic,
  MicOff,
  MousePointer2,
  Palette,
  RotateCcw,
  Trash2,
  Volume2,
  VolumeX,
  ZoomIn,
} from "lucide-react";
import {
  GRADIENT_PRESETS,
  SOLID_SWATCHES,
  type CursorSmoothingPreset,
  type CursorVisualStyle,
  type GradientPreset,
  type Project,
  type SpringPreset,
  type ZoomBlock,
} from "@/types/project";
import { cn, rgbaToCss, rgbaToHex } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { StudioSlider } from "@/components/ui/slider";
import { Switch } from "@/components/ui/switch";
import { SegmentedControl } from "@/components/ui/segmented";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";

export type InspectorTab = "background" | "zoom" | "cursor" | "audio";

export interface InspectorRackProps {
  project: Project;
  activeTab: InspectorTab;
  onTabChange: (tab: InspectorTab) => void;
  selectedZoomBlock: ZoomBlock | null;
  onUpdateProject: (updater: (draft: Project) => Project, commit?: boolean) => void;
  onAddZoomAtPlayhead: () => void;
  onDeleteZoomBlock: (id: string) => void;
  onRegenerateAutoZoom: () => Promise<void>;
}

type BackgroundMode = "gradient" | "solid" | "wallpaper";

const BG_MODE_OPTIONS: readonly { value: BackgroundMode; label: string }[] = [
  { value: "gradient", label: "Gradient" },
  { value: "solid", label: "Solid" },
  { value: "wallpaper", label: "Wallpaper" },
];

const SPRING_OPTIONS: readonly { value: SpringPreset; label: string }[] = [
  { value: "snappy", label: "Snappy" },
  { value: "smooth", label: "Smooth" },
  { value: "cinematic", label: "Cinematic" },
];

const TARGET_MODE_OPTIONS: readonly {
  value: "auto_cursor" | "fixed";
  label: string;
}[] = [
  { value: "auto_cursor", label: "Auto Cursor" },
  { value: "fixed", label: "Fixed Point" },
];

const SMOOTHING_OPTIONS: readonly {
  value: CursorSmoothingPreset;
  label: string;
}[] = [
  { value: "off", label: "Off" },
  { value: "crisp", label: "Crisp" },
  { value: "smooth", label: "Smooth" },
  { value: "cinematic", label: "Cinematic" },
];

const CURSOR_STYLE_OPTIONS: readonly {
  value: CursorVisualStyle;
  label: string;
}[] = [
  { value: "studio_crisp", label: "Studio Crisp" },
  { value: "high_contrast", label: "High Contrast" },
  { value: "minimal_dot", label: "Minimal Dot" },
];

function hexToRgba(hex: string): [number, number, number, number] {
  const clean = hex.replace("#", "");
  if (clean.length !== 6) return [0.11, 0.125, 0.153, 1];
  const r = parseInt(clean.slice(0, 2), 16) / 255;
  const g = parseInt(clean.slice(2, 4), 16) / 255;
  const b = parseInt(clean.slice(4, 6), 16) / 255;
  return [
    Number.isFinite(r) ? r : 0.11,
    Number.isFinite(g) ? g : 0.125,
    Number.isFinite(b) ? b : 0.153,
    1,
  ];
}

function InspectorRackImpl({
  project,
  activeTab,
  onTabChange,
  selectedZoomBlock,
  onUpdateProject,
  onAddZoomAtPlayhead,
  onDeleteZoomBlock,
  onRegenerateAutoZoom,
}: InspectorRackProps) {
  const [autoZoomBusy, setAutoZoomBusy] = React.useState(false);

  const bgMode: BackgroundMode = project.canvas.background.type;

  const setBackgroundMode = (nextMode: BackgroundMode) => {
    onUpdateProject(
      (p) => ({
        ...p,
        canvas: {
          ...p.canvas,
          background:
            nextMode === "gradient"
              ? { type: "gradient", preset: "alpine_slate" }
              : nextMode === "solid"
                ? { type: "solid", rgba: [0.11, 0.125, 0.153, 1] }
                : {
                    type: "wallpaper",
                    path: "assets/studio-backdrop.png",
                    blur_px: 12,
                  },
        },
      }),
      true,
    );
  };

  const setGradientPreset = (preset: GradientPreset) => {
    onUpdateProject(
      (p) => ({
        ...p,
        canvas: {
          ...p.canvas,
          background: { type: "gradient", preset },
        },
      }),
      true,
    );
  };

  const updateSelectedZoom = (
    updater: (blk: ZoomBlock) => ZoomBlock,
    commit = true,
  ) => {
    if (!selectedZoomBlock) return;
    const id = selectedZoomBlock.id;
    onUpdateProject(
      (p) => ({
        ...p,
        timeline: {
          ...p.timeline,
          zoom_blocks: p.timeline.zoom_blocks.map((b) =>
            b.id === id ? updater(b) : b,
          ),
        },
      }),
      commit,
    );
  };

  const handleAutoZoomClick = async () => {
    setAutoZoomBusy(true);
    try {
      await onRegenerateAutoZoom();
    } finally {
      setAutoZoomBusy(false);
    }
  };

  const currentBg = project.canvas.background;
  const activeGradientLabel =
    currentBg.type === "gradient"
      ? GRADIENT_PRESETS.find((g) => g.id === currentBg.preset)?.label
      : null;

  return (
    <aside
      aria-label="Studio Inspector Rack"
      className="chassis-surface flex w-[272px] lg:w-[316px] shrink-0 flex-col border-l border-[var(--hairline-default)] min-h-0 overflow-hidden"
    >
      <Tabs
        value={activeTab}
        onValueChange={(v) => onTabChange(v as InspectorTab)}
        className="flex flex-1 flex-col min-h-0 min-w-0"
      >
        <div className="shrink-0 p-2.5 lg:p-3 border-b border-[var(--hairline-default)]">
          <TabsList aria-label="Inspector sections">
            <TabsTrigger value="background">
              <Palette className="h-[15px] w-[15px]" />
              <span>Background</span>
            </TabsTrigger>
            <TabsTrigger value="zoom">
              <ZoomIn className="h-[15px] w-[15px]" />
              <span>Zoom</span>
            </TabsTrigger>
            <TabsTrigger value="cursor">
              <MousePointer2 className="h-[15px] w-[15px]" />
              <span>Cursor</span>
            </TabsTrigger>
            <TabsTrigger value="audio">
              <Volume2 className="h-[15px] w-[15px]" />
              <span>Audio</span>
            </TabsTrigger>
          </TabsList>
        </div>

        <div className="studio-scroll flex-1 overflow-y-auto px-3 py-3">
          {/* ── Tab 1: Background ── */}
          <TabsContent value="background" className="flex flex-col gap-3">
            <ModuleCard
              title="Backdrop"
              trailing={
                activeGradientLabel ? (
                  <span className="text-[11px] font-medium text-[var(--ink-secondary)]">
                    {activeGradientLabel}
                  </span>
                ) : null
              }
            >
              <SegmentedControl
                value={bgMode}
                options={BG_MODE_OPTIONS}
                onChange={setBackgroundMode}
                ariaLabel="Background fill mode"
                fullWidth
              />

              {project.canvas.background.type === "gradient" && (
                <div
                  role="radiogroup"
                  aria-label="Studio gradient presets"
                  className="grid grid-cols-5 gap-2 pt-1"
                >
                  {GRADIENT_PRESETS.map((preset) => {
                    const selected =
                      project.canvas.background.type === "gradient" &&
                      project.canvas.background.preset === preset.id;
                    return (
                      <button
                        key={preset.id}
                        type="button"
                        role="radio"
                        aria-checked={selected}
                        aria-label={preset.label}
                        title={preset.label}
                        onClick={() => setGradientPreset(preset.id)}
                        className={cn(
                          "group relative h-10 w-full rounded-[8px] p-[2.5px] cursor-pointer pressable focus-ring",
                          "border bg-[var(--well-inset)] transition-[border-color,box-shadow] duration-150",
                          selected
                            ? "border-[var(--tungsten)] shadow-[0_0_0_1px_var(--tungsten)]"
                            : "border-[var(--hairline-default)] hover:border-[var(--hairline-strong)]",
                        )}
                      >
                        <span
                          className="block h-full w-full rounded-[5.5px] border border-[rgba(255,255,255,0.12)] shadow-[inset_0_1px_0_rgba(255,255,255,0.14)]"
                          style={{ background: preset.css }}
                        />
                        {selected && (
                          <span
                            aria-hidden="true"
                            className="absolute bottom-1 right-1 flex h-3.5 w-3.5 items-center justify-center rounded-full bg-[#090A0C] border border-[var(--tungsten)] shadow-xs"
                          >
                            <Check
                              className="h-2.5 w-2.5 text-[var(--tungsten)]"
                              strokeWidth={3}
                            />
                          </span>
                        )}
                      </button>
                    );
                  })}
                </div>
              )}

              {project.canvas.background.type === "solid" && (
                <div className="flex flex-col gap-2.5 pt-1">
                  <div className="grid grid-cols-6 gap-1.5">
                    {SOLID_SWATCHES.map((sw) => {
                      const curHex = rgbaToHex(
                        project.canvas.background.type === "solid"
                          ? project.canvas.background.rgba
                          : [0, 0, 0, 1],
                      );
                      const swHex = rgbaToHex(sw.rgba);
                      const selected = curHex === swHex;
                      return (
                        <button
                          key={sw.label}
                          type="button"
                          aria-label={sw.label}
                          title={sw.label}
                          onClick={() =>
                            onUpdateProject(
                              (p) => ({
                                ...p,
                                canvas: {
                                  ...p.canvas,
                                  background: { type: "solid", rgba: sw.rgba },
                                },
                              }),
                              true,
                            )
                          }
                          className={cn(
                            "relative h-8 w-full rounded-[7px] p-[2px] cursor-pointer pressable focus-ring border bg-[var(--well-inset)]",
                            selected
                              ? "border-[var(--tungsten)] shadow-[0_0_0_1px_var(--tungsten)]"
                              : "border-[var(--hairline-default)] hover:border-[var(--hairline-strong)]",
                          )}
                        >
                          <span
                            className="block h-full w-full rounded-[5px] border border-[rgba(255,255,255,0.12)]"
                            style={{ backgroundColor: rgbaToCss(sw.rgba) }}
                          />
                          {selected && (
                            <span
                              aria-hidden="true"
                              className="absolute bottom-0.5 right-0.5 flex h-3 w-3 items-center justify-center rounded-full bg-[#090A0C] border border-[var(--tungsten)]"
                            >
                              <Check
                                className="h-2 w-2 text-[var(--tungsten)]"
                                strokeWidth={3}
                              />
                            </span>
                          )}
                        </button>
                      );
                    })}
                  </div>

                  <label className="hardware-well flex items-center justify-between gap-2 rounded-[var(--radius-sm)] px-2.5 py-1.5">
                    <span className="text-[11px] font-medium text-[var(--ink-secondary)]">
                      Custom Color
                    </span>
                    <div className="flex items-center gap-2">
                      <span className="tabular-mono text-[11px] text-[var(--ink-primary)]">
                        {rgbaToHex(project.canvas.background.rgba)}
                      </span>
                      <input
                        type="color"
                        aria-label="Custom solid backdrop color"
                        value={rgbaToHex(project.canvas.background.rgba)}
                        onChange={(e) => {
                          const rgba = hexToRgba(e.currentTarget.value);
                          onUpdateProject(
                            (p) => ({
                              ...p,
                              canvas: {
                                ...p.canvas,
                                background: { type: "solid", rgba },
                              },
                            }),
                            false,
                          );
                        }}
                        className="h-6 w-7 cursor-pointer rounded-[4px] border border-[var(--hairline-strong)] bg-transparent p-0"
                      />
                    </div>
                  </label>
                </div>
              )}

              {project.canvas.background.type === "wallpaper" && (
                <div className="flex flex-col gap-2 pt-1">
                  <label className="flex flex-col gap-1">
                    <span className="text-[11px] font-medium text-[var(--ink-muted)]">
                      Wallpaper Image Path (PNG / JPG)
                    </span>
                    <div className="hardware-well flex items-center gap-2 rounded-[var(--radius-sm)] px-2.5 h-8 focus-within:border-[var(--hairline-focus)]">
                      <ImageIcon className="h-3.5 w-3.5 text-[var(--ink-muted)] shrink-0" />
                      <input
                        type="text"
                        value={project.canvas.background.path}
                        placeholder="assets/wallpaper.png"
                        onChange={(e) => {
                          const path = e.currentTarget.value;
                          onUpdateProject(
                            (p) => ({
                              ...p,
                              canvas: {
                                ...p.canvas,
                                background: {
                                  type: "wallpaper",
                                  path,
                                  blur_px:
                                    p.canvas.background.type === "wallpaper"
                                      ? p.canvas.background.blur_px
                                      : 12,
                                },
                              },
                            }),
                            false,
                          );
                        }}
                        className="tabular-mono w-full bg-transparent text-[11px] text-[var(--ink-primary)] outline-none placeholder:text-[var(--ink-disabled)]"
                      />
                    </div>
                  </label>

                  <StudioSlider
                    label="Wallpaper Blur"
                    value={project.canvas.background.blur_px}
                    min={0}
                    max={32}
                    step={1}
                    defaultValue={12}
                    formatValue={(v) => `${Math.round(v)} px`}
                    onChange={(blur_px) =>
                      onUpdateProject(
                        (p) => ({
                          ...p,
                          canvas: {
                            ...p.canvas,
                            background: {
                              type: "wallpaper",
                              path:
                                p.canvas.background.type === "wallpaper"
                                  ? p.canvas.background.path
                                  : "",
                              blur_px,
                            },
                          },
                        }),
                        false,
                      )
                    }
                  />
                </div>
              )}
            </ModuleCard>

            <ModuleCard title="Frame & Shadow">
              <StudioSlider
                label="Padding"
                value={Math.round(project.canvas.padding * 100)}
                min={0}
                max={22}
                step={1}
                defaultValue={8}
                formatValue={(v) => `${Math.round(v)}%`}
                onChange={(pct) =>
                  onUpdateProject(
                    (p) => ({
                      ...p,
                      canvas: { ...p.canvas, padding: pct / 100 },
                    }),
                    false,
                  )
                }
              />

              <StudioSlider
                label="Corner Radius"
                value={project.canvas.corner_radius_px}
                min={0}
                max={40}
                step={1}
                defaultValue={18}
                formatValue={(v) => `${Math.round(v)} px`}
                onChange={(corner_radius_px) =>
                  onUpdateProject(
                    (p) => ({
                      ...p,
                      canvas: { ...p.canvas, corner_radius_px },
                    }),
                    false,
                  )
                }
              />

              <div className="h-px bg-[var(--hairline-subtle)]" />

              <StudioSlider
                label="Shadow Opacity"
                value={Math.round(project.canvas.shadow_opacity * 100)}
                min={0}
                max={100}
                step={1}
                defaultValue={55}
                formatValue={(v) => `${Math.round(v)}%`}
                onChange={(pct) =>
                  onUpdateProject(
                    (p) => ({
                      ...p,
                      canvas: { ...p.canvas, shadow_opacity: pct / 100 },
                    }),
                    false,
                  )
                }
              />

              <StudioSlider
                label="Shadow Blur"
                value={project.canvas.shadow_blur_px}
                min={0}
                max={64}
                step={1}
                defaultValue={42}
                formatValue={(v) => `${Math.round(v)} px`}
                onChange={(shadow_blur_px) =>
                  onUpdateProject(
                    (p) => ({
                      ...p,
                      canvas: { ...p.canvas, shadow_blur_px },
                    }),
                    false,
                  )
                }
              />

              <StudioSlider
                label="Inset Border"
                value={Math.round(project.canvas.inset_border_opacity * 100)}
                min={0}
                max={40}
                step={1}
                defaultValue={14}
                formatValue={(v) => `${Math.round(v)}%`}
                onChange={(pct) =>
                  onUpdateProject(
                    (p) => ({
                      ...p,
                      canvas: { ...p.canvas, inset_border_opacity: pct / 100 },
                    }),
                    false,
                  )
                }
              />
            </ModuleCard>
          </TabsContent>

          {/* ── Tab 2: Zoom ── */}
          <TabsContent value="zoom" className="flex flex-col gap-3">
            {selectedZoomBlock ? (
              <ModuleCard
                title="Selected Zoom Pill"
                trailing={
                  <div className="flex items-center gap-1.5">
                    <span className="tabular-mono text-[10px] font-medium px-1.5 py-0.5 rounded-[var(--radius-xs)] bg-[var(--zoom-pill-bg)] text-[var(--zoom-pill-fg-selected)] border border-[var(--zoom-pill-border)]">
                      {(selectedZoomBlock.start_ns / 1e9).toFixed(1)}s–
                      {(selectedZoomBlock.end_ns / 1e9).toFixed(1)}s
                    </span>
                    <Button
                      variant="ghost"
                      size="icon"
                      onClick={() => onDeleteZoomBlock(selectedZoomBlock.id)}
                      aria-label="Delete selected zoom block"
                      className="text-[var(--ink-muted)] hover:text-[var(--record-crimson-top)]"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </Button>
                  </div>
                }
              >
                <StudioSlider
                  label="Zoom Scale"
                  value={selectedZoomBlock.scale}
                  min={1.2}
                  max={3.0}
                  step={0.05}
                  defaultValue={2.0}
                  formatValue={(v) => `${v.toFixed(2)}×`}
                  onChange={(scale) =>
                    updateSelectedZoom((b) => ({ ...b, scale }), false)
                  }
                />

                <div className="flex flex-col gap-1.5">
                  <span className="text-[12px] font-medium text-[var(--ink-secondary)]">
                    Spring Physics
                  </span>
                  <SegmentedControl
                    value={selectedZoomBlock.preset}
                    options={SPRING_OPTIONS}
                    onChange={(preset) =>
                      updateSelectedZoom((b) => ({ ...b, preset }), true)
                    }
                    ariaLabel="Zoom spring physics preset"
                    fullWidth
                  />
                </div>

                <div className="flex flex-col gap-1.5 pt-0.5">
                  <span className="text-[12px] font-medium text-[var(--ink-secondary)]">
                    Target Mode
                  </span>
                  <SegmentedControl
                    value={selectedZoomBlock.target.mode}
                    options={TARGET_MODE_OPTIONS}
                    onChange={(mode) =>
                      updateSelectedZoom(
                        (b) => ({
                          ...b,
                          target:
                            mode === "auto_cursor"
                              ? { mode: "auto_cursor" }
                              : b.target.mode === "fixed"
                                ? b.target
                                : { mode: "fixed", x: 0.5, y: 0.5 },
                        }),
                        true,
                      )
                    }
                    ariaLabel="Zoom camera target mode"
                    fullWidth
                  />
                </div>

                {selectedZoomBlock.target.mode === "fixed" && (
                  <div className="flex items-center justify-between gap-2 rounded-[var(--radius-sm)] border border-[var(--zoom-pill-border)] bg-[var(--zoom-pill-bg)] px-2.5 py-2">
                    <div className="flex items-center gap-2 min-w-0">
                      <Crosshair className="h-3.5 w-3.5 text-[var(--tungsten)] shrink-0" />
                      <div className="flex flex-col">
                        <span className="text-[11px] font-medium text-[var(--zoom-pill-fg-selected)]">
                          Aperture Point
                        </span>
                        <span className="tabular-mono text-[10px] text-[var(--zoom-pill-fg)]">
                          X {selectedZoomBlock.target.x.toFixed(2)} · Y{" "}
                          {selectedZoomBlock.target.y.toFixed(2)}
                        </span>
                      </div>
                    </div>
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() =>
                        updateSelectedZoom(
                          (b) => ({
                            ...b,
                            target: { mode: "fixed", x: 0.5, y: 0.5 },
                          }),
                          true,
                        )
                      }
                      className="px-2 text-[11px]"
                    >
                      Center
                    </Button>
                  </div>
                )}
              </ModuleCard>
            ) : (
              <div className="hardware-module flex flex-col gap-2.5 p-3.5">
                <div className="flex items-center gap-2 text-[var(--ink-primary)]">
                  <Focus className="h-4 w-4 text-[var(--tungsten)]" />
                  <span className="text-[12px] font-semibold">
                    No Zoom Pill Selected
                  </span>
                </div>
                <p className="text-[11px] text-[var(--ink-muted)] leading-relaxed">
                  Select a zoom pill on the bottom timeline to inspect scale, spring
                  physics, and drag its Tungsten focal reticle on the stage.
                </p>
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={onAddZoomAtPlayhead}
                  className="w-full"
                >
                  <ZoomIn className="h-3.5 w-3.5 text-[var(--tungsten)]" />
                  <span>Add Zoom at Playhead</span>
                </Button>
              </div>
            )}

            <ModuleCard title="Camera & Motion Blur">
              <div className="flex flex-col gap-1.5">
                <span className="text-[12px] font-medium text-[var(--ink-secondary)]">
                  Default Spring
                </span>
                <SegmentedControl
                  value={project.camera.default_preset}
                  options={SPRING_OPTIONS}
                  onChange={(default_preset) =>
                    onUpdateProject(
                      (p) => ({
                        ...p,
                        camera: { ...p.camera, default_preset },
                      }),
                      true,
                    )
                  }
                  ariaLabel="Default camera spring preset"
                  fullWidth
                />
              </div>

              <div className="h-px bg-[var(--hairline-subtle)]" />

              <SwitchRow
                label="Directional Motion Blur"
                description="Velocity-weighted shutter blur on fast pans"
                checked={project.camera.motion_blur.enabled}
                onCheckedChange={(enabled) =>
                  onUpdateProject(
                    (p) => ({
                      ...p,
                      camera: {
                        ...p.camera,
                        motion_blur: { ...p.camera.motion_blur, enabled },
                      },
                    }),
                    true,
                  )
                }
              />

              <StudioSlider
                label="Shutter Angle"
                value={Math.round(project.camera.motion_blur.shutter_angle * 360)}
                min={0}
                max={360}
                step={5}
                defaultValue={180}
                disabled={!project.camera.motion_blur.enabled}
                formatValue={(v) => `${Math.round(v)}°`}
                onChange={(deg) =>
                  onUpdateProject(
                    (p) => ({
                      ...p,
                      camera: {
                        ...p.camera,
                        motion_blur: {
                          ...p.camera.motion_blur,
                          shutter_angle: deg / 360,
                        },
                      },
                    }),
                    false,
                  )
                }
              />

              <Button
                variant="secondary"
                size="md"
                disabled={autoZoomBusy}
                onClick={() => void handleAutoZoomClick()}
                className="w-full mt-0.5"
              >
                <RotateCcw className="h-3.5 w-3.5 text-[var(--tungsten)]" />
                <span>
                  {autoZoomBusy ? "Analyzing Telemetry…" : "Auto-Generate Zooms"}
                </span>
              </Button>
            </ModuleCard>
          </TabsContent>

          {/* ── Tab 3: Cursor ── */}
          <TabsContent value="cursor" className="flex flex-col gap-3">
            <ModuleCard title="Vector Cursor">
              <SwitchRow
                label="Show Cursor"
                description={
                  project.source.cursor_embedded
                    ? "Source has embedded OS cursor"
                    : "Render crisp HiDPI SDF pointer"
                }
                checked={project.cursor.enabled}
                onCheckedChange={(enabled) =>
                  onUpdateProject(
                    (p) => ({
                      ...p,
                      cursor: { ...p.cursor, enabled },
                    }),
                    true,
                  )
                }
              />

              <div className="h-px bg-[var(--hairline-subtle)]" />

              <StudioSlider
                label="Cursor Size"
                value={project.cursor.scale}
                min={0.6}
                max={2.5}
                step={0.05}
                defaultValue={1.35}
                disabled={!project.cursor.enabled}
                formatValue={(v) => `${v.toFixed(2)}×`}
                onChange={(scale) =>
                  onUpdateProject(
                    (p) => ({
                      ...p,
                      cursor: { ...p.cursor, scale },
                    }),
                    false,
                  )
                }
              />

              <div className="flex flex-col gap-1.5">
                <span className="text-[12px] font-medium text-[var(--ink-secondary)]">
                  Smoothing (1€ Filter)
                </span>
                <SegmentedControl
                  value={project.cursor.smoothing}
                  options={SMOOTHING_OPTIONS}
                  onChange={(smoothing) =>
                    onUpdateProject(
                      (p) => ({
                        ...p,
                        cursor: { ...p.cursor, smoothing },
                      }),
                      true,
                    )
                  }
                  ariaLabel="Cursor smoothing preset"
                  fullWidth
                />
              </div>

              <StudioSlider
                label="Idle Auto-Hide"
                value={project.cursor.hide_idle_ms}
                min={0}
                max={5000}
                step={100}
                defaultValue={2500}
                disabled={!project.cursor.enabled}
                formatValue={(v) => (v === 0 ? "Off" : `${Math.round(v)} ms`)}
                onChange={(hide_idle_ms) =>
                  onUpdateProject(
                    (p) => ({
                      ...p,
                      cursor: { ...p.cursor, hide_idle_ms },
                    }),
                    false,
                  )
                }
              />
            </ModuleCard>

            <ModuleCard title="Dynamics & Style">
              <SwitchRow
                label="Click Ripple"
                description="Expanding anti-aliased ring on clicks"
                checked={project.cursor.click_ripple}
                disabled={!project.cursor.enabled}
                onCheckedChange={(click_ripple) =>
                  onUpdateProject(
                    (p) => ({
                      ...p,
                      cursor: { ...p.cursor, click_ripple },
                    }),
                    true,
                  )
                }
              />

              <SwitchRow
                label="Velocity Tilt"
                description="Subtle directional bank during fast sweeps"
                checked={project.cursor.velocity_tilt}
                disabled={!project.cursor.enabled}
                onCheckedChange={(velocity_tilt) =>
                  onUpdateProject(
                    (p) => ({
                      ...p,
                      cursor: { ...p.cursor, velocity_tilt },
                    }),
                    true,
                  )
                }
              />

              <div className="h-px bg-[var(--hairline-subtle)]" />

              <div className="flex flex-col gap-1.5">
                <span className="text-[12px] font-medium text-[var(--ink-secondary)]">
                  Visual Style
                </span>
                <div
                  role="radiogroup"
                  aria-label="Cursor visual style"
                  className="flex flex-col gap-1.5"
                >
                  {CURSOR_STYLE_OPTIONS.map((opt) => {
                    const active = project.cursor.style === opt.value;
                    return (
                      <button
                        key={opt.value}
                        type="button"
                        role="radio"
                        aria-checked={active}
                        disabled={!project.cursor.enabled}
                        onClick={() =>
                          onUpdateProject(
                            (p) => ({
                              ...p,
                              cursor: { ...p.cursor, style: opt.value },
                            }),
                            true,
                          )
                        }
                        className={cn(
                          "flex items-center justify-between px-2.5 h-8 rounded-[var(--radius-sm)] border text-[12px] font-medium cursor-pointer",
                          "pressable focus-ring disabled:opacity-40",
                          active
                            ? "rocker-keycap-active border-[var(--tungsten-border)]"
                            : "hardware-well text-[var(--ink-secondary)] hover:text-[var(--ink-primary)]",
                        )}
                      >
                        <span>{opt.label}</span>
                        <span
                          className={cn(
                            "h-2 w-2 rounded-full transition-colors duration-150",
                            active
                              ? "bg-[var(--tungsten)]"
                              : "bg-[var(--ink-disabled)]",
                          )}
                        />
                      </button>
                    );
                  })}
                </div>
              </div>
            </ModuleCard>
          </TabsContent>

          {/* ── Tab 4: Audio ── */}
          <TabsContent value="audio" className="flex flex-col gap-3">
            <AudioTrackCard
              title="Microphone"
              hasTrack={Boolean(project.source.audio_mic_path)}
              muted={project.audio.mic_muted}
              gainDb={project.audio.mic_gain_db}
              icon={
                project.audio.mic_muted ? (
                  <MicOff className="h-3.5 w-3.5" />
                ) : (
                  <Mic className="h-3.5 w-3.5 text-[var(--tungsten)]" />
                )
              }
              onToggleMute={() =>
                onUpdateProject(
                  (p) => ({
                    ...p,
                    audio: { ...p.audio, mic_muted: !p.audio.mic_muted },
                  }),
                  true,
                )
              }
              onGainChange={(mic_gain_db) =>
                onUpdateProject(
                  (p) => ({
                    ...p,
                    audio: { ...p.audio, mic_gain_db },
                  }),
                  false,
                )
              }
            />

            <AudioTrackCard
              title="System Audio"
              hasTrack={Boolean(project.source.audio_system_path)}
              muted={project.audio.system_muted}
              gainDb={project.audio.system_gain_db}
              icon={
                project.audio.system_muted ? (
                  <VolumeX className="h-3.5 w-3.5" />
                ) : (
                  <Volume2 className="h-3.5 w-3.5 text-[var(--tungsten)]" />
                )
              }
              onToggleMute={() =>
                onUpdateProject(
                  (p) => ({
                    ...p,
                    audio: { ...p.audio, system_muted: !p.audio.system_muted },
                  }),
                  true,
                )
              }
              onGainChange={(system_gain_db) =>
                onUpdateProject(
                  (p) => ({
                    ...p,
                    audio: { ...p.audio, system_gain_db },
                  }),
                  false,
                )
              }
            />

            <p className="text-[11px] text-[var(--ink-muted)] leading-relaxed px-1">
              Isolated PipeWire tracks mix cleanly during hardware export.
              Double-click any gain fader to reset to{" "}
              <span className="tabular-mono text-[var(--ink-secondary)]">0.0 dB</span>.
            </p>
          </TabsContent>
        </div>
      </Tabs>
    </aside>
  );
}

export const InspectorRack = React.memo(InspectorRackImpl);
InspectorRack.displayName = "InspectorRack";

function ModuleCard({
  title,
  trailing,
  children,
}: {
  title: string;
  trailing?: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <section className="hardware-module flex flex-col gap-3 p-3.5">
      <div className="flex items-center justify-between gap-2 pb-2 border-b border-[var(--hairline-subtle)]">
        <h2 className="text-[11px] font-semibold tracking-[0.02em] text-[var(--ink-secondary)]">
          {title}
        </h2>
        {trailing}
      </div>
      {children}
    </section>
  );
}

function SwitchRow({
  label,
  description,
  checked,
  disabled,
  onCheckedChange,
}: {
  label: string;
  description?: string;
  checked: boolean;
  disabled?: boolean;
  onCheckedChange: (checked: boolean) => void;
}) {
  const id = React.useId();
  return (
    <div className="flex items-center justify-between gap-3 py-0.5">
      <label htmlFor={id} className="flex flex-col gap-0.5 cursor-pointer min-w-0">
        <span className="text-[12px] font-medium text-[var(--ink-primary)]">
          {label}
        </span>
        {description && (
          <span className="text-[11px] text-[var(--ink-muted)] truncate">
            {description}
          </span>
        )}
      </label>
      <Switch
        id={id}
        checked={checked}
        disabled={disabled}
        onCheckedChange={onCheckedChange}
      />
    </div>
  );
}

function AudioTrackCard({
  title,
  hasTrack,
  muted,
  gainDb,
  icon,
  onToggleMute,
  onGainChange,
}: {
  title: string;
  hasTrack: boolean;
  muted: boolean;
  gainDb: number;
  icon: React.ReactNode;
  onToggleMute: () => void;
  onGainChange: (gain: number) => void;
}) {
  return (
    <section className="hardware-module flex flex-col gap-2.5 p-3.5">
      <div className="flex items-center justify-between gap-2 pb-2 border-b border-[var(--hairline-subtle)]">
        <div className="flex items-center gap-2 min-w-0">
          <span className="text-[13px] font-semibold text-[var(--ink-primary)]">
            {title}
          </span>
          <span
            className={cn(
              "text-[10px] font-medium px-1.5 py-0.5 rounded-[var(--radius-xs)] border",
              hasTrack
                ? "hardware-well text-[var(--ink-secondary)]"
                : "bg-transparent text-[var(--ink-muted)] border-[var(--hairline-subtle)]",
            )}
          >
            {hasTrack ? "Active" : "No Track"}
          </span>
        </div>

        <Button
          variant={muted ? "subtle" : "secondary"}
          size="sm"
          disabled={!hasTrack}
          onClick={onToggleMute}
          aria-label={`Mute ${title}`}
          aria-pressed={muted}
          className="h-7 px-2 gap-1.5 shrink-0"
        >
          {icon}
          <span>{muted ? "Muted" : "Live"}</span>
        </Button>
      </div>

      <StudioSlider
        label="Gain"
        ariaLabel={`${title} Gain`}
        value={gainDb}
        min={-24}
        max={12}
        step={0.5}
        defaultValue={0}
        disabled={!hasTrack || muted}
        formatValue={(v) => `${v > 0 ? "+" : ""}${v.toFixed(1)} dB`}
        onChange={onGainChange}
        compact
      />
    </section>
  );
}
