"use client";

import type React from "react";
import { Easing, interpolate } from "remotion";
import { useSceneConfig, useSceneFrame } from "@/lib/remocn/frame-rate";
import { useGlide } from "@/lib/remocn/glide";
import { type Timing, useTimeline } from "@/lib/remocn/timeline";
import { type SoftBlurInElementId, softBlurInTimeline } from "./timeline";

export interface SoftBlurInProps {
  text: string;
  blur?: number;
  fontSize?: number;
  color?: string;
  fontWeight?: number;
  letterSpacing?: string;
  lineHeight?: number;
  fontFamily?: string;
  textAlign?: React.CSSProperties["textAlign"];
  inline?: boolean;
  speed?: number;
  className?: string;
  /**
   * Moves, trims or stretches single letters, by the ids in `./timeline`.
   * Frames on the scene timeline, after `speed`.
   */
  timing?: Timing<SoftBlurInElementId>;
}

/**
 * Adapted from @remocn/soft-blur-in (MIT) with word-safe wrapping,
 * offline Inter Variable font support, and optional inline layout mode.
 */
export function SoftBlurIn(props: SoftBlurInProps) {
  const {
    text,
    blur = 8,
    fontSize = 72,
    color = "var(--ink-primary)",
    fontWeight = 600,
    letterSpacing = "-0.03em",
    lineHeight = 1.08,
    fontFamily = "var(--font-sans)",
    textAlign = "center",
    inline = false,
    speed = 1,
    className,
    timing,
  } = props;
  const frame = useSceneFrame() * speed;
  const { durationInFrames } = useSceneConfig();
  const tl = useTimeline(
    softBlurInTimeline,
    props,
    durationInFrames * speed,
    timing,
  );
  const glide = useGlide();

  const chars = Array.from(text);

  // Group characters into words and spaces so multi-line text wraps strictly at word boundaries.
  const tokens: Array<{ chars: Array<{ char: string; index: number }>; isSpace: boolean }> = [];
  for (let i = 0; i < chars.length; i++) {
    const char = chars[i];
    const isSpace = char === " ";
    const prev = tokens[tokens.length - 1];
    if (!prev || prev.isSpace !== isSpace) {
      tokens.push({ chars: [{ char, index: i }], isSpace });
    } else {
      prev.chars.push({ char, index: i });
    }
  }

  const easing = Easing.bezier(0.22, 1, 0.36, 1);

  const content = (
    <span
      className={className}
      style={{
        display: inline ? "inline-block" : "block",
        fontSize,
        fontWeight,
        color,
        letterSpacing,
        lineHeight,
        fontFamily,
        textAlign,
      }}
    >
      {tokens.map((token, tokenIdx) => (
        <span
          key={tokenIdx}
          style={{
            display: "inline-block",
            whiteSpace: token.isSpace ? "pre" : "nowrap",
          }}
        >
          {token.chars.map(({ char, index }) => {
            const item = tl.get(`char:${index}`);
            const local = frame - item.start;
            const charDurationFrames = item.length;
            const charTravelFrames = item.beat("travel");
            const opacity = interpolate(local, [0, charDurationFrames], [0, 1], {
              extrapolateLeft: "clamp",
              extrapolateRight: "clamp",
              easing,
            });
            const y = interpolate(local, [0, charTravelFrames], [14, 0], {
              extrapolateLeft: "clamp",
              extrapolateRight: "clamp",
              easing,
            });
            const blurAmount = interpolate(
              local,
              [0, charDurationFrames],
              [blur, 0],
              { extrapolateLeft: "clamp", extrapolateRight: "clamp", easing },
            );
            return (
              <span
                key={index}
                style={{
                  display: "inline-block",
                  whiteSpace: "pre",
                  backfaceVisibility: "hidden",
                  transformOrigin: "50% 55%",
                  opacity,
                  transform: `translateY(${y}px)${glide(local > 0 && local < charTravelFrames)}`,
                  filter: blurAmount > 0.05 ? `blur(${blurAmount}px)` : "none",
                }}
              >
                {char}
              </span>
            );
          })}
        </span>
      ))}
    </span>
  );

  if (inline) {
    return content;
  }

  return (
    <div
      style={{
        position: "absolute",
        inset: 0,
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        background: "transparent",
      }}
    >
      {content}
    </div>
  );
}
