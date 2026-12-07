import type React from "react";
import { AbsoluteFill, Sequence, useCurrentFrame } from "remotion";
import { FramelineApertureMark } from "@/components/motion/FramelineApertureMark";
import { SpringReveal } from "@/components/motion/SpringReveal";
import { Drift } from "@/components/remocn/drift";
import { MicroScaleFade } from "@/components/remocn/micro-scale-fade";
import { SoftBlurIn } from "@/components/remocn/soft-blur-in";
import { useSceneExit } from "@/lib/motion";
import { BEATS } from "@/schema";

export interface Beat1HookProps {
  isVertical: boolean;
}

/**
 * Beat 1 — Hook (frames 0..360, 0-6s)
 * Aperture mark settle -> staggered 3-line editorial headline -> quiet mono platform spec strip.
 */
export const Beat1Hook: React.FC<Beat1HookProps> = ({ isVertical }) => {
  const frame = useCurrentFrame();
  const exit = useSceneExit(frame, BEATS.hook.durationInFrames, 18);

  const headlineSize = isVertical ? 76 : 88;
  const subheadSize = isVertical ? 36 : 38;
  const specSize = isVertical ? 20 : 18;

  return (
    <AbsoluteFill
      style={{
        opacity: exit.opacity,
        transform: `translate3d(0, ${exit.translateY}px, 0) scale(${exit.scale})`,
        filter: exit.blur > 0.05 ? `blur(${exit.blur}px)` : undefined,
      }}
    >
      <Drift grow={0.018} durationFrames={BEATS.hook.durationInFrames}>
        <AbsoluteFill
          style={{
            display: "flex",
            flexDirection: "column",
            alignItems: "center",
            justifyContent: "center",
            padding: isVertical ? "0 68px" : "0 120px",
          }}
        >
          {/* Monochrome Frameline aperture mark */}
          <div style={{ marginBottom: isVertical ? 52 : 44 }}>
            <FramelineApertureMark
              size={isVertical ? 58 : 48}
              delayFrames={0}
              framed
            />
          </div>

          {/* 3-line staggered headline */}
          <div
            style={{
              display: "flex",
              flexDirection: "column",
              alignItems: "center",
              gap: isVertical ? 14 : 10,
              maxWidth: isVertical ? 940 : 1560,
            }}
          >
            {/* Line 1: frame 18 */}
            <div style={{ minHeight: Math.round(headlineSize * 1.12) }}>
              <Sequence from={18} layout="none">
                <SoftBlurIn
                  text="Screen Studio polish."
                  inline
                  blur={7}
                  speed={1.35}
                  fontSize={headlineSize}
                  fontWeight={600}
                  letterSpacing="-0.032em"
                  lineHeight={1.06}
                  color="var(--ink-primary)"
                />
              </Sequence>
            </div>

            {/* Line 2: frame 68 */}
            <div style={{ minHeight: Math.round(headlineSize * 1.12) }}>
              <Sequence from={68} layout="none">
                <SoftBlurIn
                  text="Native Rust + wgpu."
                  inline
                  blur={7}
                  speed={1.35}
                  fontSize={headlineSize}
                  fontWeight={600}
                  letterSpacing="-0.032em"
                  lineHeight={1.06}
                  color="var(--ink-primary)"
                />
              </Sequence>
            </div>

            {/* Line 3: frame 128 */}
            <div
              style={{
                marginTop: isVertical ? 22 : 18,
                maxWidth: isVertical ? 820 : 1200,
                minHeight: Math.round(subheadSize * (isVertical ? 2.6 : 1.3)),
                display: "flex",
                alignItems: "flex-start",
                justifyContent: "center",
              }}
            >
              <Sequence from={128} layout="none">
                <MicroScaleFade
                  text="Open source on Linux, Windows & macOS."
                  inline
                  scaleFrom={0.97}
                  speed={1.1}
                  fontSize={subheadSize}
                  fontWeight={500}
                  letterSpacing="-0.02em"
                  lineHeight={1.28}
                  color="var(--ink-secondary)"
                />
              </Sequence>
            </div>
          </div>

          {/* Subtle bottom spec strip: frame 185 */}
          <SpringReveal
            delayFrames={185}
            offsetY={12}
            scaleFrom={0.97}
            style={{
              marginTop: isVertical ? 76 : 64,
            }}
          >
            <div
              style={{
                display: "inline-flex",
                flexDirection: isVertical ? "column" : "row",
                alignItems: "center",
                gap: isVertical ? 8 : 16,
                padding: isVertical ? "16px 28px" : "12px 24px",
                borderRadius: "var(--radius-md)",
                backgroundColor: "var(--rack-surface)",
                border: "1px solid var(--hairline-default)",
                fontFamily: "var(--font-mono)",
                fontVariantNumeric: "tabular-nums",
                fontSize: specSize,
                fontWeight: 500,
                letterSpacing: "-0.01em",
                color: "var(--ink-muted)",
                textAlign: "center",
              }}
            >
              {isVertical ? (
                <>
                  <span>Wayland PipeWire · DXGI</span>
                  <span>ScreenCaptureKit · Zero Electron</span>
                </>
              ) : (
                <span>
                  Wayland PipeWire · DXGI · ScreenCaptureKit · Zero Electron
                </span>
              )}
            </div>
          </SpringReveal>
        </AbsoluteFill>
      </Drift>
    </AbsoluteFill>
  );
};
