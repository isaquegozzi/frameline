import type React from "react";
import { Terminal } from "lucide-react";
import { AbsoluteFill, Sequence } from "remotion";
import { FramelineApertureMark } from "@/components/motion/FramelineApertureMark";
import { SpringReveal } from "@/components/motion/SpringReveal";
import { Drift } from "@/components/remocn/drift";
import { SoftBlurIn } from "@/components/remocn/soft-blur-in";

import { BEATS } from "@/schema";

export interface Beat5OutroProps {
  isVertical: boolean;
}

/**
 * Beat 5 — Clean Outro (frames 2100..2400, 35-40s, 300 frames)
 * Centered monochrome aperture mark + wordmark -> clean monospace GitHub pill -> quiet license/value line.
 */
export const Beat5Outro: React.FC<Beat5OutroProps> = ({ isVertical }) => {
  const wordmarkSize = isVertical ? 82 : 88;

  return (
    <AbsoluteFill>
      <Drift grow={0.016} durationFrames={BEATS.outro.durationInFrames}>
        <AbsoluteFill
          style={{
            display: "flex",
            flexDirection: "column",
            alignItems: "center",
            justifyContent: "center",
            padding: isVertical ? "0 64px" : "0 120px",
          }}
        >
          {/* Centered Aperture Mark */}
          <div style={{ marginBottom: isVertical ? 36 : 32 }}>
            <FramelineApertureMark
              size={isVertical ? 66 : 58}
              delayFrames={4}
              framed
            />
          </div>

          {/* Wordmark */}
          <div
            style={{
              minHeight: Math.round(wordmarkSize * 1.15),
              marginBottom: isVertical ? 40 : 34,
            }}
          >
            <Sequence from={18} layout="none">
              <SoftBlurIn
                text="Frameline"
                inline
                blur={7}
                speed={1.3}
                fontSize={wordmarkSize}
                fontWeight={600}
                letterSpacing="-0.036em"
                lineHeight={1.08}
                color="var(--ink-primary)"
              />
            </Sequence>
          </div>

          {/* Clean Monospace GitHub Pill */}
          <SpringReveal delayFrames={56} offsetY={14} scaleFrom={0.96}>
            <div
              style={{
                display: "inline-flex",
                alignItems: "center",
                gap: isVertical ? 14 : 14,
                padding: isVertical ? "18px 30px" : "16px 32px",
                borderRadius: "var(--radius-pill)",
                backgroundColor: "var(--rack-surface)",
                border: "1px solid var(--hairline-strong)",
                boxShadow: "0 16px 40px -14px rgba(0, 0, 0, 0.72)",
              }}
            >
              <Terminal
                size={isVertical ? 24 : 22}
                strokeWidth={1.75}
                color="var(--zoom-pill-fg-selected)"
              />
              <span
                style={{
                  fontFamily: "var(--font-mono)",
                  fontVariantNumeric: "tabular-nums",
                  fontSize: isVertical ? 26 : 24,
                  fontWeight: 500,
                  letterSpacing: "-0.02em",
                  color: "var(--ink-primary)",
                }}
              >
                github.com/isaquegozzi/frameline
              </span>
            </div>
          </SpringReveal>

          {/* Quiet Bottom Metadata Line */}
          <SpringReveal
            delayFrames={92}
            offsetY={10}
            scaleFrom={0.98}
            style={{
              marginTop: isVertical ? 48 : 42,
            }}
          >
            <div
              style={{
                display: "flex",
                flexDirection: isVertical ? "column" : "row",
                alignItems: "center",
                gap: isVertical ? 8 : 0,
                fontSize: isVertical ? 22 : 20,
                fontWeight: 400,
                letterSpacing: "-0.01em",
                color: "var(--ink-secondary)",
                textAlign: "center",
              }}
            >
              {isVertical ? (
                <>
                  <span>MIT / Apache-2.0 · Local-first</span>
                  <span>Zero Subscription · Zero Watermark</span>
                </>
              ) : (
                <span>
                  MIT / Apache-2.0 · Local-first · Zero Subscription · Zero Watermark
                </span>
              )}
            </div>
          </SpringReveal>
        </AbsoluteFill>
      </Drift>
    </AbsoluteFill>
  );
};
