import type React from "react";
import { interpolate, useCurrentFrame, useVideoConfig } from "remotion";
import { crispSpring } from "@/lib/motion";

export interface SpringRevealProps {
  children: React.ReactNode;
  delayFrames?: number;
  offsetY?: number;
  offsetX?: number;
  scaleFrom?: number;
  blurFrom?: number;
  style?: React.CSSProperties;
  className?: string;
}

/**
 * Critically-damped spring entrance (mass 1, stiffness 170, damping 26).
 * Never animates from scale(0); starts from scaleFrom >= 0.92 with crisp settle.
 */
export const SpringReveal: React.FC<SpringRevealProps> = ({
  children,
  delayFrames = 0,
  offsetY = 14,
  offsetX = 0,
  scaleFrom = 0.96,
  blurFrom = 0,
  style,
  className,
}) => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();

  const progress = crispSpring(frame, fps, delayFrames, false);
  const clamped = Math.min(1, Math.max(0, progress));

  const y = interpolate(clamped, [0, 1], [offsetY, 0]);
  const x = interpolate(clamped, [0, 1], [offsetX, 0]);
  const scale = interpolate(clamped, [0, 1], [scaleFrom, 1]);
  const opacity = interpolate(clamped, [0, 0.72], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });
  const blur = blurFrom > 0 ? interpolate(clamped, [0, 0.85], [blurFrom, 0], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  }) : 0;

  return (
    <div
      className={className}
      style={{
        opacity,
        transform: `translate3d(${x}px, ${y}px, 0) scale(${scale})`,
        filter: blur > 0.05 ? `blur(${blur}px)` : undefined,
        willChange: "transform, opacity",
        ...style,
      }}
    >
      {children}
    </div>
  );
};
