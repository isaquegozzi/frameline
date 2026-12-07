import type React from "react";
import { Easing, interpolate, useCurrentFrame } from "remotion";
import { formatNumberWithSeparators } from "@/lib/motion";
import { useGlide } from "@/lib/remocn/glide";

export interface RollingCounterProps {
  value: number;
  decimals?: number;
  delayFrames?: number;
  durationFrames?: number;
  prefix?: string;
  suffix?: string;
  fontSize?: number;
  fontWeight?: number;
  color?: string;
  unitColor?: string;
  unitFontSize?: number;
  style?: React.CSSProperties;
}

const DIGIT_STRIP = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 0] as const;
const ROLL_EASING = Easing.out(Easing.poly(4));

/**
 * Deterministic tabular-nums vertical rolling odometer supporting integers,
 * decimals, thousands separators, and prefixes/suffixes without layout shift.
 */
export const RollingCounter: React.FC<RollingCounterProps> = ({
  value,
  decimals = 0,
  delayFrames = 0,
  durationFrames = 46,
  prefix = "",
  suffix = "",
  fontSize = 52,
  fontWeight = 600,
  color = "var(--ink-primary)",
  unitColor = "var(--ink-secondary)",
  unitFontSize,
  style,
}) => {
  const frame = useCurrentFrame();
  const glide = useGlide();
  const local = frame - delayFrames;

  const progress = interpolate(local, [0, durationFrames], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: ROLL_EASING,
  });

  const formatted = formatNumberWithSeparators(value, decimals);
  const chars = Array.from(formatted);
  const cellHeight = Math.round(fontSize * 1.14);
  const settled = progress >= 0.9995;

  // Assign decimal-place rank right-to-left for digit characters so right-hand digits roll slightly further.
  let digitRank = 0;
  const digitRanks = new Array<number>(chars.length).fill(-1);
  for (let i = chars.length - 1; i >= 0; i--) {
    if (chars[i] >= "0" && chars[i] <= "9") {
      digitRanks[i] = digitRank;
      digitRank += 1;
    }
  }

  const fadeMask =
    "linear-gradient(to bottom, transparent 0%, black 12%, black 88%, transparent 100%)";

  return (
    <span
      style={{
        display: "inline-flex",
        alignItems: "baseline",
        fontFamily: "var(--font-mono)",
        fontVariantNumeric: "tabular-nums",
        fontSize,
        fontWeight,
        color,
        letterSpacing: "-0.03em",
        lineHeight: `${cellHeight}px`,
        ...style,
      }}
    >
      {prefix ? (
        <span
          style={{
            color: unitColor,
            fontSize: unitFontSize ?? Math.round(fontSize * 0.56),
            fontWeight: 500,
            marginRight: "0.08em",
          }}
        >
          {prefix}
        </span>
      ) : null}

      <span
        style={{
          display: "inline-flex",
          alignItems: "center",
          WebkitMaskImage: settled ? undefined : fadeMask,
          maskImage: settled ? undefined : fadeMask,
        }}
      >
        {chars.map((char, idx) => {
          const rank = digitRanks[idx];
          if (rank === -1) {
            return (
              <span
                key={idx}
                style={{
                  display: "inline-block",
                  height: cellHeight,
                  lineHeight: `${cellHeight}px`,
                  opacity: interpolate(progress, [0, 0.25], [0.35, 1], {
                    extrapolateLeft: "clamp",
                    extrapolateRight: "clamp",
                  }),
                }}
              >
                {char}
              </span>
            );
          }

          const targetDigit = Number(char);
          // Subtle, controlled turns (1 full turn on lower places, 0 on highest places)
          const extraTurns = rank === 0 ? 1 : rank === 1 ? 1 : 0;
          const totalTravel = extraTurns * 10 + targetDigit;
          const currentStep = settled ? targetDigit : totalTravel * progress;
          const wrappedPos = settled ? targetDigit : currentStep % 10;
          const isMoving = !settled && local > 0 && local < durationFrames;

          return (
            <span
              key={idx}
              style={{
                display: "inline-block",
                overflow: "hidden",
                height: cellHeight,
                width: "0.61em",
                textAlign: "center",
                verticalAlign: "top",
              }}
            >
              <span
                style={{
                  display: "flex",
                  flexDirection: "column",
                  transform: `translateY(${-wrappedPos * cellHeight}px)${glide(isMoving)}`,
                  willChange: "transform",
                }}
              >
                {DIGIT_STRIP.map((digit, stripIdx) => (
                  <span
                    key={stripIdx}
                    style={{
                      display: "block",
                      height: cellHeight,
                      lineHeight: `${cellHeight}px`,
                    }}
                  >
                    {digit}
                  </span>
                ))}
              </span>
            </span>
          );
        })}
      </span>

      {suffix ? (
        <span
          style={{
            color: unitColor,
            fontSize: unitFontSize ?? Math.round(fontSize * 0.46),
            fontWeight: 500,
            marginLeft: "0.34em",
            letterSpacing: "-0.01em",
          }}
        >
          {suffix}
        </span>
      ) : null}
    </span>
  );
};
