import type React from "react";
import { interpolate, useCurrentFrame, useVideoConfig } from "remotion";
import { crispSpring, EASE_OUT } from "@/lib/motion";

export interface FramelineApertureMarkProps {
  size?: number;
  delayFrames?: number;
  color?: string;
  dotColor?: string;
  framed?: boolean;
  style?: React.CSSProperties;
}

const FRAME_PERIMETER = 66;
const BRACKET_LENGTH = 5;

/**
 * Monochrome Frameline optical aperture mark (matching apps/desktop/src/components/FramelineMark.tsx)
 * with deterministic SVG draw-on and critically-damped spring settle (scale 0.94 -> 1, opacity 0 -> 1).
 */
export const FramelineApertureMark: React.FC<FramelineApertureMarkProps> = ({
  size = 56,
  delayFrames = 0,
  color = "var(--ink-primary)",
  dotColor = "var(--zoom-pill-fg-selected)",
  framed = true,
  style,
}) => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const local = frame - delayFrames;

  const settle = crispSpring(frame, fps, delayFrames, false);
  const scale = interpolate(settle, [0, 1], [0.94, 1]);
  const opacity = interpolate(local, [0, 16], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: EASE_OUT,
  });

  const frameDraw = interpolate(local, [0, 28], [FRAME_PERIMETER, 0], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: EASE_OUT,
  });

  const bracketDraw = interpolate(local, [10, 30], [BRACKET_LENGTH, 0], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: EASE_OUT,
  });

  const dotProgress = crispSpring(frame, fps, delayFrames + 14, true);
  const dotScale = interpolate(dotProgress, [0, 1], [0.5, 1]);

  const svg = (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      aria-hidden="true"
    >
      <rect
        x="2.5"
        y="4"
        width="19"
        height="16"
        rx="3.5"
        stroke={color}
        strokeWidth="1.65"
        strokeDasharray={FRAME_PERIMETER}
        strokeDashoffset={frameDraw}
      />
      <path
        d="M8.25 10.75V8.75H10.25"
        stroke={color}
        strokeWidth="1.65"
        strokeLinecap="round"
        strokeLinejoin="round"
        strokeDasharray={BRACKET_LENGTH}
        strokeDashoffset={bracketDraw}
      />
      <path
        d="M15.75 13.25V15.25H13.75"
        stroke={color}
        strokeWidth="1.65"
        strokeLinecap="round"
        strokeLinejoin="round"
        strokeDasharray={BRACKET_LENGTH}
        strokeDashoffset={bracketDraw}
      />
      <circle
        cx="12"
        cy="12"
        r="1.45"
        fill={dotColor}
        style={{
          transformOrigin: "12px 12px",
          transform: `scale(${dotScale})`,
          opacity: dotProgress,
        }}
      />
    </svg>
  );

  if (!framed) {
    return (
      <div
        style={{
          display: "inline-flex",
          alignItems: "center",
          justifyContent: "center",
          opacity,
          transform: `scale(${scale})`,
          ...style,
        }}
      >
        {svg}
      </div>
    );
  }

  const boxSize = Math.round(size * 1.56);
  const radius = Math.round(boxSize * 0.24);

  return (
    <div
      style={{
        width: boxSize,
        height: boxSize,
        borderRadius: radius,
        backgroundColor: "var(--rack-surface)",
        border: "1px solid var(--hairline-strong)",
        boxShadow: "0 14px 36px -12px rgba(0, 0, 0, 0.72)",
        display: "inline-flex",
        alignItems: "center",
        justifyContent: "center",
        opacity,
        transform: `scale(${scale})`,
        ...style,
      }}
    >
      {svg}
    </div>
  );
};
