import type React from "react";
import { Activity, Check, Cpu, ShieldCheck } from "lucide-react";
import { AbsoluteFill, useCurrentFrame } from "remotion";
import { FramelineApertureMark } from "@/components/motion/FramelineApertureMark";
import { ProgressBar } from "@/components/motion/ProgressBar";
import { RollingCounter } from "@/components/motion/RollingCounter";
import { SpringReveal } from "@/components/motion/SpringReveal";
import {
  formatEncoderLabel,
  formatMultiplier,
  formatNumberWithSeparators,
  useSceneExit,
} from "@/lib/motion";
import { BEATS, type LaunchProps } from "@/schema";

export interface Beat3FramelineRevealProps {
  props: LaunchProps;
  isVertical: boolean;
}

interface ComparisonRowData {
  id: string;
  label: string;
  baselineDisplay: string;
  baselineSub?: string;
  framelineValue: number;
  framelineDecimals: number;
  framelineUnit: string;
  framelineSub?: string;
  ratio: number;
  deltaLabel: string;
  delay: number;
}

/**
 * Beat 3 — Reveal Frameline (frames 780..1320, 13-22s)
 * Side-by-side comparison on 16:9 and stacked comparison cards on 9:16,
 * computed 100% deterministically from LaunchProps.
 */
export const Beat3FramelineReveal: React.FC<Beat3FramelineRevealProps> = ({
  props,
  isVertical,
}) => {
  const frame = useCurrentFrame();
  const exit = useSceneExit(frame, BEATS.reveal.durationInFrames, 18);

  const { frameline, baseline_electron_openscreen: baseline, host } = props;
  const encoderTag = formatEncoderLabel(frameline.encoder);

  const rows: ComparisonRowData[] = [
    {
      id: "ram",
      label: "Idle RAM",
      baselineDisplay: `${formatNumberWithSeparators(baseline.idle_ram_mb, 0)} MB`,
      framelineValue: frameline.idle_ram_mb,
      framelineDecimals: 1,
      framelineUnit: "MB",
      framelineSub: `${frameline.idle_private_heap_mb.toFixed(1)} MB private heap`,
      ratio: frameline.idle_ram_mb / baseline.idle_ram_mb,
      deltaLabel: `${formatMultiplier(baseline.idle_ram_mb, frameline.idle_ram_mb)} lower`,
      delay: 28,
    },
    {
      id: "cold-start",
      label: "Cold Start",
      baselineDisplay: `${formatNumberWithSeparators(baseline.cold_start_ms, 0)} ms`,
      framelineValue: frameline.cold_start_ms,
      framelineDecimals: 1,
      framelineUnit: "ms",
      ratio: frameline.cold_start_ms / baseline.cold_start_ms,
      deltaLabel: `${formatMultiplier(baseline.cold_start_ms, frameline.cold_start_ms)} faster`,
      delay: 60,
    },
    {
      id: "binary",
      label: "Desktop Binary",
      baselineDisplay: `${formatNumberWithSeparators(baseline.desktop_binary_mb, 0)} MB`,
      framelineValue: frameline.desktop_binary_mb,
      framelineDecimals: 1,
      framelineUnit: "MB",
      ratio: frameline.desktop_binary_mb / baseline.desktop_binary_mb,
      deltaLabel: `${formatMultiplier(baseline.desktop_binary_mb, frameline.desktop_binary_mb)} smaller`,
      delay: 92,
    },
    {
      id: "export",
      label: "1080p60 Export",
      baselineDisplay: `${baseline.export_1080p60_5s_sec.toFixed(1)} s`,
      baselineSub: `${baseline.export_1080p60_fps.toFixed(1)} fps`,
      framelineValue: frameline.export_1080p60_5s_sec,
      framelineDecimals: 2,
      framelineUnit: "s",
      framelineSub: `${frameline.export_1080p60_fps.toFixed(1)} fps ${encoderTag}`,
      ratio: frameline.export_1080p60_5s_sec / baseline.export_1080p60_5s_sec,
      deltaLabel: `${formatMultiplier(baseline.export_1080p60_5s_sec, frameline.export_1080p60_5s_sec)} faster`,
      delay: 124,
    },
  ];

  const verifiedBadges = [
    {
      id: "gpu-fps",
      Icon: Activity,
      text: `${Math.round(frameline.gpu_preview_720p_fps)} fps GPU compositor (${frameline.gpu_preview_720p_ms.toFixed(2)} ms/frame)`,
    },
    {
      id: "idle-cpu",
      Icon: Cpu,
      text: `${frameline.idle_cpu_percent.toFixed(1)}% idle CPU`,
    },
    {
      id: "leak-check",
      Icon: ShieldCheck,
      text: `${frameline.gpu_stress_600f_rss_delta_mb.toFixed(2)} MB 600-frame leak check`,
    },
  ];

  return (
    <AbsoluteFill
      style={{
        display: "flex",
        flexDirection: "column",
        justifyContent: "center",
        alignItems: "center",
        padding: isVertical ? "72px 56px" : "56px 104px",
        opacity: exit.opacity,
        transform: `translate3d(0, ${exit.translateY}px, 0) scale(${exit.scale})`,
        filter: exit.blur > 0.05 ? `blur(${exit.blur}px)` : undefined,
      }}
    >
      <div
        style={{
          width: "100%",
          maxWidth: isVertical ? 968 : 1620,
          display: "flex",
          flexDirection: "column",
          gap: isVertical ? 26 : 24,
        }}
      >
        {/* Header bar */}
        <SpringReveal delayFrames={4} offsetY={12} scaleFrom={0.97}>
          <div
            style={{
              display: "flex",
              flexDirection: isVertical ? "column" : "row",
              alignItems: isVertical ? "flex-start" : "flex-end",
              justifyContent: "space-between",
              gap: isVertical ? 14 : 24,
            }}
          >
            <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
              <div
                style={{
                  display: "inline-flex",
                  alignItems: "center",
                  gap: 10,
                }}
              >
                <FramelineApertureMark
                  size={isVertical ? 24 : 22}
                  delayFrames={4}
                  framed={false}
                />
                <span
                  style={{
                    fontSize: isVertical ? 20 : 17,
                    fontWeight: 500,
                    color: "var(--zoom-pill-fg-selected)",
                    letterSpacing: "-0.01em",
                  }}
                >
                  Frameline · Rust + wgpu
                </span>
              </div>

              <h2
                style={{
                  margin: 0,
                  fontSize: isVertical ? 48 : 50,
                  fontWeight: 600,
                  letterSpacing: "-0.03em",
                  lineHeight: 1.08,
                  color: "var(--ink-primary)",
                }}
              >
                Native speed, measured.
              </h2>
            </div>

            {/* Compact legend */}
            <div
              style={{
                display: "inline-flex",
                alignItems: "center",
                gap: isVertical ? 22 : 24,
                padding: isVertical ? "10px 18px" : "9px 16px",
                borderRadius: "var(--radius-sm)",
                backgroundColor: "var(--rack-surface)",
                border: "1px solid var(--hairline-default)",
                fontSize: isVertical ? 18 : 15,
                fontWeight: 500,
              }}
            >
              <span
                style={{
                  display: "inline-flex",
                  alignItems: "center",
                  gap: 8,
                  color: "var(--ink-muted)",
                }}
              >
                <span
                  style={{
                    width: 10,
                    height: 10,
                    borderRadius: 3,
                    backgroundColor: "#3A404D",
                  }}
                />
                Electron Baseline
              </span>
              <span
                style={{
                  display: "inline-flex",
                  alignItems: "center",
                  gap: 8,
                  color: "var(--ink-primary)",
                }}
              >
                <span
                  style={{
                    width: 10,
                    height: 10,
                    borderRadius: 3,
                    backgroundColor: "var(--slider-fill)",
                  }}
                />
                Frameline · Rust + wgpu
              </span>
            </div>
          </div>
        </SpringReveal>

        {/* Comparison Table (16:9 side-by-side) OR Stacked Cards (9:16 vertical) */}
        {!isVertical ? (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            {/* Column headers */}
            <SpringReveal delayFrames={14} offsetY={8} scaleFrom={0.99}>
              <div
                style={{
                  display: "grid",
                  gridTemplateColumns: "230px 300px minmax(0, 1fr) 210px",
                  alignItems: "center",
                  padding: "0 30px",
                  gap: 28,
                  fontSize: 15,
                  fontWeight: 500,
                  color: "var(--ink-muted)",
                }}
              >
                <span>Metric</span>
                <span>Electron Baseline</span>
                <span style={{ color: "var(--ink-secondary)" }}>
                  Frameline · Rust + wgpu
                </span>
                <span style={{ textAlign: "right" }}>Delta</span>
              </div>
            </SpringReveal>

            {rows.map((row) => (
              <SpringReveal
                key={row.id}
                delayFrames={row.delay}
                offsetY={14}
                scaleFrom={0.97}
              >
                <div
                  style={{
                    display: "grid",
                    gridTemplateColumns: "230px 300px minmax(0, 1fr) 210px",
                    alignItems: "center",
                    gap: 28,
                    padding: "24px 30px",
                    borderRadius: "var(--radius-lg)",
                    backgroundColor: "var(--rack-surface)",
                    border: "1px solid var(--hairline-default)",
                  }}
                >
                  {/* Metric Name */}
                  <div
                    style={{
                      fontSize: 22,
                      fontWeight: 600,
                      letterSpacing: "-0.02em",
                      color: "var(--ink-primary)",
                    }}
                  >
                    {row.label}
                  </div>

                  {/* Electron Baseline (muted left column) */}
                  <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                    <div
                      style={{
                        display: "flex",
                        alignItems: "baseline",
                        gap: 10,
                        fontFamily: "var(--font-mono)",
                        fontVariantNumeric: "tabular-nums",
                      }}
                    >
                      <span
                        style={{
                          fontSize: 27,
                          fontWeight: 500,
                          color: "var(--ink-muted)",
                        }}
                      >
                        {row.baselineDisplay}
                      </span>
                      {row.baselineSub ? (
                        <span
                          style={{
                            fontSize: 15,
                            color: "var(--ink-muted)",
                          }}
                        >
                          ({row.baselineSub})
                        </span>
                      ) : null}
                    </div>
                    <ProgressBar
                      ratio={1}
                      delayFrames={row.delay + 6}
                      fillColor="#3A404D"
                      trackColor="var(--control-inset)"
                      height={6}
                    />
                  </div>

                  {/* Frameline (crisp right column) */}
                  <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                    <div
                      style={{
                        display: "flex",
                        alignItems: "baseline",
                        gap: 14,
                        flexWrap: "wrap",
                      }}
                    >
                      <RollingCounter
                        value={row.framelineValue}
                        decimals={row.framelineDecimals}
                        delayFrames={row.delay + 6}
                        durationFrames={44}
                        suffix={row.framelineUnit}
                        fontSize={38}
                        fontWeight={600}
                        color="var(--ink-primary)"
                        unitColor="var(--ink-secondary)"
                      />
                      {row.framelineSub ? (
                        <span
                          style={{
                            fontFamily: "var(--font-mono)",
                            fontVariantNumeric: "tabular-nums",
                            fontSize: 16,
                            fontWeight: 500,
                            color: "var(--ink-secondary)",
                            padding: "4px 10px",
                            borderRadius: "var(--radius-xs)",
                            backgroundColor: "var(--control-surface)",
                            border: "1px solid var(--hairline-default)",
                          }}
                        >
                          {row.framelineSub}
                        </span>
                      ) : null}
                    </div>
                    <ProgressBar
                      ratio={row.ratio}
                      delayFrames={row.delay + 14}
                      fillColor="var(--slider-fill)"
                      trackColor="var(--control-inset)"
                      height={7}
                      minVisibleRatio={0.028}
                    />
                  </div>

                  {/* Exact computed delta pill */}
                  <div style={{ display: "flex", justifyContent: "flex-end" }}>
                    <SpringReveal
                      delayFrames={row.delay + 20}
                      offsetY={6}
                      scaleFrom={0.94}
                    >
                      <div
                        style={{
                          display: "inline-flex",
                          alignItems: "center",
                          justifyContent: "center",
                          padding: "10px 18px",
                          borderRadius: "var(--radius-md)",
                          backgroundColor: "var(--zoom-pill-bg)",
                          border: "1px solid var(--zoom-pill-border)",
                          fontFamily: "var(--font-mono)",
                          fontVariantNumeric: "tabular-nums",
                          fontSize: 22,
                          fontWeight: 600,
                          letterSpacing: "-0.02em",
                          color: "var(--zoom-pill-fg-selected)",
                          whiteSpace: "nowrap",
                        }}
                      >
                        {row.deltaLabel}
                      </div>
                    </SpringReveal>
                  </div>
                </div>
              </SpringReveal>
            ))}
          </div>
        ) : (
          /* Dedicated 9:16 Stacked Comparison Cards */
          <div style={{ display: "flex", flexDirection: "column", gap: 20 }}>
            {rows.map((row) => (
              <SpringReveal
                key={row.id}
                delayFrames={row.delay}
                offsetY={16}
                scaleFrom={0.96}
              >
                <div
                  style={{
                    padding: "26px 28px",
                    borderRadius: "var(--radius-lg)",
                    backgroundColor: "var(--rack-surface)",
                    border: "1px solid var(--hairline-default)",
                    display: "flex",
                    flexDirection: "column",
                    gap: 16,
                  }}
                >
                  {/* Row title + computed delta chip */}
                  <div
                    style={{
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                      gap: 16,
                    }}
                  >
                    <span
                      style={{
                        fontSize: 26,
                        fontWeight: 600,
                        letterSpacing: "-0.02em",
                        color: "var(--ink-primary)",
                      }}
                    >
                      {row.label}
                    </span>

                    <SpringReveal
                      delayFrames={row.delay + 18}
                      offsetY={6}
                      scaleFrom={0.94}
                    >
                      <span
                        style={{
                          display: "inline-flex",
                          alignItems: "center",
                          padding: "7px 16px",
                          borderRadius: "var(--radius-sm)",
                          backgroundColor: "var(--zoom-pill-bg)",
                          border: "1px solid var(--zoom-pill-border)",
                          fontFamily: "var(--font-mono)",
                          fontVariantNumeric: "tabular-nums",
                          fontSize: 22,
                          fontWeight: 600,
                          color: "var(--zoom-pill-fg-selected)",
                        }}
                      >
                        {row.deltaLabel}
                      </span>
                    </SpringReveal>
                  </div>

                  {/* Electron muted baseline bar */}
                  <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                    <div
                      style={{
                        display: "flex",
                        alignItems: "baseline",
                        justifyContent: "space-between",
                        fontSize: 19,
                        color: "var(--ink-muted)",
                      }}
                    >
                      <span>Electron Baseline</span>
                      <span
                        style={{
                          fontFamily: "var(--font-mono)",
                          fontVariantNumeric: "tabular-nums",
                          fontSize: 22,
                          fontWeight: 500,
                        }}
                      >
                        {row.baselineDisplay}
                        {row.baselineSub ? ` (${row.baselineSub})` : ""}
                      </span>
                    </div>
                    <ProgressBar
                      ratio={1}
                      delayFrames={row.delay + 6}
                      fillColor="#3A404D"
                      trackColor="var(--control-inset)"
                      height={7}
                    />
                  </div>

                  {/* Frameline crisp bar */}
                  <div style={{ display: "flex", flexDirection: "column", gap: 7 }}>
                    <div
                      style={{
                        display: "flex",
                        alignItems: "baseline",
                        justifyContent: "space-between",
                        gap: 12,
                      }}
                    >
                      <div style={{ display: "flex", alignItems: "baseline", gap: 10 }}>
                        <span
                          style={{
                            fontSize: 20,
                            fontWeight: 600,
                            color: "var(--zoom-pill-fg-selected)",
                          }}
                        >
                          Frameline
                        </span>
                        {row.framelineSub ? (
                          <span
                            style={{
                              fontFamily: "var(--font-mono)",
                              fontVariantNumeric: "tabular-nums",
                              fontSize: 17,
                              color: "var(--ink-secondary)",
                            }}
                          >
                            · {row.framelineSub}
                          </span>
                        ) : null}
                      </div>

                      <RollingCounter
                        value={row.framelineValue}
                        decimals={row.framelineDecimals}
                        delayFrames={row.delay + 8}
                        durationFrames={44}
                        suffix={row.framelineUnit}
                        fontSize={36}
                        fontWeight={600}
                        color="var(--ink-primary)"
                        unitColor="var(--ink-secondary)"
                      />
                    </div>
                    <ProgressBar
                      ratio={row.ratio}
                      delayFrames={row.delay + 14}
                      fillColor="var(--slider-fill)"
                      trackColor="var(--control-inset)"
                      height={8}
                      minVisibleRatio={0.03}
                    />
                  </div>
                </div>
              </SpringReveal>
            ))}
          </div>
        )}

        {/* Bottom Verified Telemetry Strip */}
        <SpringReveal delayFrames={176} offsetY={12} scaleFrom={0.97}>
          <div
            style={{
              display: "flex",
              flexDirection: isVertical ? "column" : "row",
              alignItems: isVertical ? "flex-start" : "center",
              justifyContent: "space-between",
              gap: isVertical ? 12 : 20,
              padding: isVertical ? "20px 24px" : "16px 26px",
              borderRadius: "var(--radius-md)",
              backgroundColor: "var(--rack-surface)",
              border: "1px solid var(--hairline-strong)",
            }}
          >
            {verifiedBadges.map((badge, idx) => {
              const IconComp = badge.Icon;
              return (
                <div
                  key={badge.id}
                  style={{
                    display: "flex",
                    alignItems: "center",
                    gap: 10,
                    paddingLeft: !isVertical && idx > 0 ? 20 : 0,
                    borderLeft:
                      !isVertical && idx > 0
                        ? "1px solid var(--hairline-default)"
                        : "none",
                    fontFamily: "var(--font-mono)",
                    fontVariantNumeric: "tabular-nums",
                    fontSize: isVertical ? 19 : 16,
                    fontWeight: 500,
                    color: "var(--ink-primary)",
                  }}
                >
                  <IconComp
                    size={isVertical ? 19 : 17}
                    strokeWidth={1.8}
                    color="var(--zoom-pill-fg-selected)"
                  />
                  <span>{badge.text}</span>
                </div>
              );
            })}
          </div>
        </SpringReveal>

        {/* Clean Host Footnote */}
        <SpringReveal delayFrames={202} offsetY={8} scaleFrom={0.99}>
          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              gap: 16,
              fontFamily: "var(--font-mono)",
              fontVariantNumeric: "tabular-nums",
              fontSize: isVertical ? 16 : 14,
              color: "var(--ink-muted)",
            }}
          >
            <span style={{ display: "inline-flex", alignItems: "center", gap: 8 }}>
              <Check size={14} strokeWidth={2} color="var(--ink-secondary)" />
              Measured on {host.os} · {host.session} · {host.gpu}
            </span>
            {!isVertical ? <span>{frameline.stack}</span> : null}
          </div>
        </SpringReveal>
      </div>
    </AbsoluteFill>
  );
};
