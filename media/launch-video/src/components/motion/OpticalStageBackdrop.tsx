import type React from "react";
import { AbsoluteFill } from "remotion";

export interface OpticalStageBackdropProps {
  isVertical: boolean;
}

/**
 * Pure monochrome darkroom stage (#0B0C0E) with razor-thin 1px optical viewfinder
 * corner registration ticks. Zero neon glows, zero radial blobs, zero gradients.
 */
export const OpticalStageBackdrop: React.FC<OpticalStageBackdropProps> = ({
  isVertical,
}) => {
  const inset = isVertical ? 36 : 40;
  const tick = isVertical ? 14 : 16;
  const stroke = "rgba(255, 255, 255, 0.08)";

  return (
    <AbsoluteFill
      style={{
        backgroundColor: "var(--stage-canvas)",
        pointerEvents: "none",
      }}
    >
      {/* Top-left viewfinder corner */}
      <div
        style={{
          position: "absolute",
          top: inset,
          left: inset,
          width: tick,
          height: tick,
          borderTop: `1px solid ${stroke}`,
          borderLeft: `1px solid ${stroke}`,
        }}
      />
      {/* Top-right viewfinder corner */}
      <div
        style={{
          position: "absolute",
          top: inset,
          right: inset,
          width: tick,
          height: tick,
          borderTop: `1px solid ${stroke}`,
          borderRight: `1px solid ${stroke}`,
        }}
      />
      {/* Bottom-left viewfinder corner */}
      <div
        style={{
          position: "absolute",
          bottom: inset,
          left: inset,
          width: tick,
          height: tick,
          borderBottom: `1px solid ${stroke}`,
          borderLeft: `1px solid ${stroke}`,
        }}
      />
      {/* Bottom-right viewfinder corner */}
      <div
        style={{
          position: "absolute",
          bottom: inset,
          right: inset,
          width: tick,
          height: tick,
          borderBottom: `1px solid ${stroke}`,
          borderRight: `1px solid ${stroke}`,
        }}
      />
    </AbsoluteFill>
  );
};
