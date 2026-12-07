import type React from "react";
import { useCurrentFrame, useVideoConfig } from "remotion";
import { crispSpring } from "@/lib/motion";

export interface ProgressBarProps {
  /** Normalized fill ratio in [0, 1] */
  ratio: number;
  delayFrames?: number;
  fillColor?: string;
  trackColor?: string;
  height?: number;
  minVisibleRatio?: number;
}

/**
 * Hairline inset metric comparison bar animated purely on transform scaleX.
 */
export const ProgressBar: React.FC<ProgressBarProps> = ({
  ratio,
  delayFrames = 0,
  fillColor = "var(--slider-fill)",
  trackColor = "var(--control-inset)",
  height = 8,
  minVisibleRatio = 0.025,
}) => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const progress = crispSpring(frame, fps, delayFrames, true);
  const target = Math.min(1, Math.max(minVisibleRatio, ratio));
  const scaleX = target * progress;

  return (
    <div
      style={{
        width: "100%",
        height,
        borderRadius: "var(--radius-pill)",
        backgroundColor: trackColor,
        border: "1px solid var(--hairline-subtle)",
        overflow: "hidden",
      }}
    >
      <div
        style={{
          width: "100%",
          height: "100%",
          borderRadius: "var(--radius-pill)",
          backgroundColor: fillColor,
          transformOrigin: "left center",
          transform: `scaleX(${scaleX})`,
        }}
      />
    </div>
  );
};
