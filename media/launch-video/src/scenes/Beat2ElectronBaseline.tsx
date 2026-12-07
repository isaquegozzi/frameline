import type React from "react";
import { Clock, Cpu, Film, HardDrive, Layers } from "lucide-react";
import { AbsoluteFill, useCurrentFrame } from "remotion";
import { ProgressBar } from "@/components/motion/ProgressBar";
import { RollingCounter } from "@/components/motion/RollingCounter";
import { SpringReveal } from "@/components/motion/SpringReveal";
import { useSceneExit } from "@/lib/motion";
import { BEATS, type LaunchProps } from "@/schema";

export interface Beat2ElectronBaselineProps {
  metrics: LaunchProps["baseline_electron_openscreen"];
  isVertical: boolean;
}

interface BaselineMetricCard {
  id: string;
  label: string;
  value: number;
  decimals: number;
  unit: string;
  detail: string;
  delay: number;
  Icon: React.ComponentType<{ size?: number; strokeWidth?: number; color?: string }>;
}

/**
 * Beat 2 — Baseline Electron (frames 360..780, 6-13s)
 * Monochrome hairline 4-metric grid with staggered rolling tabular counters
 * driven strictly by props.baseline_electron_openscreen.
 */
export const Beat2ElectronBaseline: React.FC<Beat2ElectronBaselineProps> = ({
  metrics,
  isVertical,
}) => {
  const frame = useCurrentFrame();
  const exit = useSceneExit(frame, BEATS.baseline.durationInFrames, 18);

  const cards: BaselineMetricCard[] = [
    {
      id: "idle-ram",
      label: "Idle RAM",
      value: metrics.idle_ram_mb,
      decimals: 0,
      unit: "MB",
      detail: "Chromium renderer + Node.js runtime",
      delay: 36,
      Icon: Cpu,
    },
    {
      id: "cold-start",
      label: "Cold Start",
      value: metrics.cold_start_ms,
      decimals: 0,
      unit: "ms",
      detail: "Launch to interactive window",
      delay: 66,
      Icon: Clock,
    },
    {
      id: "binary-size",
      label: "Binary Size",
      value: metrics.desktop_binary_mb,
      decimals: 0,
      unit: "MB",
      detail: "Bundled Chromium + V8 AppImage",
      delay: 96,
      Icon: HardDrive,
    },
    {
      id: "export-speed",
      label: "1080p60 Export (5s)",
      value: metrics.export_1080p60_5s_sec,
      decimals: 1,
      unit: "s",
      detail: `${metrics.export_1080p60_fps.toFixed(1)} fps throughput`,
      delay: 126,
      Icon: Film,
    },
  ];

  // Gentle glide left on 16:9 (or up on 9:16) as Beat 2 hands off to Beat 3 comparison
  const exitSlideX = !isVertical && exit.isExiting ? -22 * (1 - exit.opacity) : 0;
  const exitSlideY = isVertical && exit.isExiting ? -22 * (1 - exit.opacity) : exit.translateY;

  return (
    <AbsoluteFill
      style={{
        display: "flex",
        flexDirection: "column",
        justifyContent: "center",
        alignItems: "center",
        padding: isVertical ? "96px 64px" : "72px 128px",
        opacity: exit.opacity,
        transform: `translate3d(${exitSlideX}px, ${exitSlideY}px, 0) scale(${exit.scale})`,
        filter: exit.blur > 0.05 ? `blur(${exit.blur}px)` : undefined,
      }}
    >
      <div
        style={{
          width: "100%",
          maxWidth: isVertical ? 952 : 1480,
          display: "flex",
          flexDirection: "column",
          gap: isVertical ? 44 : 42,
        }}
      >
        {/* Clean Section Kicker + Subtitle */}
        <div
          style={{
            display: "flex",
            flexDirection: "column",
            alignItems: isVertical ? "flex-start" : "flex-start",
            gap: isVertical ? 14 : 12,
          }}
        >
          <SpringReveal delayFrames={4} offsetY={10} scaleFrom={0.97}>
            <div
              style={{
                display: "inline-flex",
                alignItems: "center",
                gap: 10,
                padding: isVertical ? "9px 18px" : "7px 14px",
                borderRadius: "var(--radius-sm)",
                backgroundColor: "var(--rack-surface)",
                border: "1px solid var(--hairline-default)",
                color: "var(--ink-secondary)",
                fontSize: isVertical ? 20 : 16,
                fontWeight: 500,
                letterSpacing: "-0.01em",
              }}
            >
              <Layers size={isVertical ? 19 : 16} strokeWidth={1.75} color="var(--ink-muted)" />
              <span>The Electron Baseline</span>
            </div>
          </SpringReveal>

          <SpringReveal delayFrames={14} offsetY={12} scaleFrom={0.97}>
            <div
              style={{
                display: "flex",
                flexDirection: isVertical ? "column" : "row",
                alignItems: isVertical ? "flex-start" : "baseline",
                justifyContent: "space-between",
                width: "100%",
                gap: isVertical ? 8 : 24,
              }}
            >
              <h2
                style={{
                  margin: 0,
                  fontSize: isVertical ? 48 : 54,
                  fontWeight: 600,
                  letterSpacing: "-0.03em",
                  lineHeight: 1.1,
                  color: "var(--ink-primary)",
                }}
              >
                OpenScreen / Chromium Studio{" "}
                <span
                  style={{
                    color: "var(--ink-muted)",
                    fontWeight: 500,
                    fontSize: isVertical ? 32 : 42,
                    whiteSpace: "nowrap",
                    display: isVertical ? "block" : "inline",
                    marginTop: isVertical ? 8 : 0,
                  }}
                >
                  (Linux x64)
                </span>
              </h2>
            </div>
          </SpringReveal>
        </div>

        {/* 4-Metric Monochrome Hairline Grid */}
        <div
          style={{
            display: "grid",
            gridTemplateColumns: isVertical ? "1fr" : "repeat(2, minmax(0, 1fr))",
            gap: isVertical ? 24 : 24,
          }}
        >
          {cards.map((card) => {
            const IconComponent = card.Icon;
            return (
              <SpringReveal
                key={card.id}
                delayFrames={card.delay}
                offsetY={16}
                scaleFrom={0.96}
              >
                <div
                  style={{
                    backgroundColor: "var(--rack-surface)",
                    border: "1px solid var(--hairline-default)",
                    borderRadius: "var(--radius-lg)",
                    padding: isVertical ? "32px 34px" : "36px 40px",
                    display: "flex",
                    flexDirection: "column",
                    gap: isVertical ? 20 : 22,
                  }}
                >
                  {/* Card label row */}
                  <div
                    style={{
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                    }}
                  >
                    <div
                      style={{
                        display: "inline-flex",
                        alignItems: "center",
                        gap: 10,
                        color: "var(--ink-secondary)",
                        fontSize: isVertical ? 24 : 21,
                        fontWeight: 500,
                        letterSpacing: "-0.01em",
                      }}
                    >
                      <IconComponent
                        size={isVertical ? 22 : 19}
                        strokeWidth={1.75}
                        color="var(--ink-muted)"
                      />
                      <span>{card.label}</span>
                    </div>

                    <span
                      style={{
                        fontFamily: "var(--font-mono)",
                        fontVariantNumeric: "tabular-nums",
                        fontSize: isVertical ? 18 : 15,
                        color: "var(--ink-muted)",
                      }}
                    >
                      1.0× ref
                    </span>
                  </div>

                  {/* Rolling tabular value */}
                  <div
                    style={{
                      display: "flex",
                      alignItems: "baseline",
                      justifyContent: "space-between",
                      gap: 16,
                    }}
                  >
                    <RollingCounter
                      value={card.value}
                      decimals={card.decimals}
                      delayFrames={card.delay + 6}
                      durationFrames={48}
                      suffix={card.unit}
                      fontSize={isVertical ? 64 : 68}
                      fontWeight={600}
                      color="var(--ink-primary)"
                      unitColor="var(--ink-secondary)"
                    />

                    {card.id === "export-speed" ? (
                      <span
                        style={{
                          fontFamily: "var(--font-mono)",
                          fontVariantNumeric: "tabular-nums",
                          fontSize: isVertical ? 24 : 22,
                          fontWeight: 500,
                          color: "var(--ink-secondary)",
                          padding: isVertical ? "7px 14px" : "6px 12px",
                          borderRadius: "var(--radius-sm)",
                          backgroundColor: "var(--control-surface)",
                          border: "1px solid var(--hairline-default)",
                        }}
                      >
                        {metrics.export_1080p60_fps.toFixed(1)} fps
                      </span>
                    ) : null}
                  </div>

                  {/* Reference bar + muted detail */}
                  <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
                    <ProgressBar
                      ratio={1}
                      delayFrames={card.delay + 12}
                      fillColor="#3A404D"
                      trackColor="var(--control-inset)"
                      height={isVertical ? 8 : 7}
                    />
                    <span
                      style={{
                        fontSize: isVertical ? 19 : 16,
                        color: "var(--ink-muted)",
                        fontWeight: 400,
                      }}
                    >
                      {card.detail}
                    </span>
                  </div>
                </div>
              </SpringReveal>
            );
          })}
        </div>

        {/* Quiet baseline context line */}
        <SpringReveal delayFrames={164} offsetY={10} scaleFrom={0.98}>
          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              paddingTop: 4,
              fontFamily: "var(--font-mono)",
              fontVariantNumeric: "tabular-nums",
              fontSize: isVertical ? 18 : 15,
              color: "var(--ink-muted)",
            }}
          >
            <span>{metrics.stack}</span>
            <span>Idle CPU: {metrics.idle_cpu_percent.toFixed(1)}%</span>
          </div>
        </SpringReveal>
      </div>
    </AbsoluteFill>
  );
};
