import type React from "react";
import {
  AbsoluteFill,
  interpolate,
  OffthreadVideo,
  staticFile,
  useCurrentFrame,
  useVideoConfig,
} from "remotion";
import { FramelineApertureMark } from "@/components/motion/FramelineApertureMark";
import { SpringReveal } from "@/components/motion/SpringReveal";
import { crispSpring, EASE_IN_OUT, EASE_OUT, useSceneExit } from "@/lib/motion";
import { BEATS, FPS } from "@/schema";

export interface Beat4DogfoodDemoProps {
  isVertical: boolean;
}

interface CaptionWindow {
  index: string;
  start: number;
  end: number;
  label: string;
  shortTag: string;
}

/**
 * Exact timed captions inside Beat 4 (global 22-35s -> local frames 0..780 @ 60fps):
 *   22-26s   -> local 0..240
 *   26-30.5s -> local 240..510
 *   30.5-35s -> local 510..780
 */
const CAPTIONS: CaptionWindow[] = [
  {
    index: "01",
    start: 10,
    end: 244,
    label: "Wayland PipeWire + 120 Hz cursor telemetry",
    shortTag: "Capture",
  },
  {
    index: "02",
    start: 238,
    end: 514,
    label: "Critically damped spring zoom · One-Euro smoothing",
    shortTag: "Motion",
  },
  {
    index: "03",
    start: 508,
    end: 778,
    label: "Single wgpu WGSL pipeline · 100% WYSIWYG export",
    shortTag: "Render",
  },
];

function formatTimecode(frame: number, fps: number): string {
  const clamped = Math.max(0, frame);
  const totalSeconds = clamped / fps;
  const mins = Math.floor(totalSeconds / 60);
  const secs = Math.floor(totalSeconds % 60);
  const hundredths = Math.floor((totalSeconds % 1) * 100);
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}.${String(hundredths).padStart(2, "0")}`;
}

/**
 * Beat 4 — Real Dogfooded Demo (frames 1320..2100, 22-35s, 780 frames = 13.0s)
 * Full-stage framed playback of public/dogfood-demo.mp4 inside an optical hairline bezel
 * with subtle top telemetry pill and 3 non-overlapping timed captions below the frame.
 */
export const Beat4DogfoodDemo: React.FC<Beat4DogfoodDemoProps> = ({
  isVertical,
}) => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const exit = useSceneExit(frame, BEATS.demo.durationInFrames, 18);

  const bezelSpring = crispSpring(frame, fps, 4, false);
  const bezelScale = interpolate(bezelSpring, [0, 1], [0.965, 1]);
  const bezelY = interpolate(bezelSpring, [0, 1], [18, 0]);
  const bezelOpacity = interpolate(frame, [0, 16], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: EASE_OUT,
  });

  // Deterministic sinusoidal breath for the crimson telemetry dot
  const dotOpacity = 0.68 + 0.32 * (0.5 + 0.5 * Math.sin(frame / 14));

  const progressRatio = Math.min(
    1,
    Math.max(0, frame / BEATS.demo.durationInFrames),
  );
  const currentTime = formatTimecode(frame, fps);
  const totalTime = formatTimecode(BEATS.demo.durationInFrames, FPS);

  const activeCaptionIndex = CAPTIONS.findIndex(
    (c) => frame >= c.start - 4 && frame <= c.end,
  );

  // Strict 16:9 optical bezel dimensions tailored per aspect ratio
  const videoWidth = isVertical ? 984 : 1504;
  const videoHeight = Math.round((videoWidth * 9) / 16);

  return (
    <AbsoluteFill
      style={{
        display: "flex",
        flexDirection: "column",
        alignItems: "center",
        justifyContent: isVertical ? "center" : "space-between",
        padding: isVertical ? "92px 48px" : "32px 88px 34px",
        gap: isVertical ? 44 : 16,
        opacity: exit.opacity,
        transform: `translate3d(0, ${exit.translateY}px, 0) scale(${exit.scale})`,
        filter: exit.blur > 0.05 ? `blur(${exit.blur}px)` : undefined,
      }}
    >
      {/* Top live-telemetry pill (cleanly above the video bezel) */}
      <div
        style={{
          display: "flex",
          flexDirection: "column",
          alignItems: "center",
          gap: isVertical ? 22 : 0,
          width: "100%",
        }}
      >
        {isVertical ? (
          <SpringReveal delayFrames={0} offsetY={10} scaleFrom={0.97}>
            <div
              style={{
                display: "flex",
                flexDirection: "column",
                alignItems: "center",
                gap: 16,
              }}
            >
              <FramelineApertureMark size={30} delayFrames={0} framed={false} />
              <h2
                style={{
                  margin: 0,
                  fontSize: 44,
                  fontWeight: 600,
                  letterSpacing: "-0.03em",
                  lineHeight: 1.1,
                  color: "var(--ink-primary)",
                  textAlign: "center",
                }}
              >
                Dogfooded in real time.
              </h2>
            </div>
          </SpringReveal>
        ) : null}

        <SpringReveal delayFrames={6} offsetY={8} scaleFrom={0.97}>
          <div
            style={{
              display: "inline-flex",
              alignItems: "center",
              gap: isVertical ? 12 : 10,
              padding: isVertical ? "11px 22px" : "8px 18px",
              borderRadius: "var(--radius-pill)",
              backgroundColor: "var(--rack-surface)",
              border: "1px solid var(--hairline-strong)",
              boxShadow: "0 12px 32px -12px rgba(0, 0, 0, 0.65)",
            }}
          >
            <span
              style={{
                width: isVertical ? 10 : 8,
                height: isVertical ? 10 : 8,
                borderRadius: "var(--radius-pill)",
                backgroundColor: "var(--record-crimson)",
                opacity: dotOpacity,
                flexShrink: 0,
              }}
            />
            <span
              style={{
                fontSize: isVertical ? 19 : 15,
                fontWeight: 500,
                letterSpacing: "-0.01em",
                color: "var(--ink-primary)",
              }}
            >
              Captured &amp; rendered with Frameline on Linux Wayland
            </span>
          </div>
        </SpringReveal>
      </div>

      {/* Optical hairline video bezel */}
      <div
        style={{
          display: "flex",
          flexDirection: "column",
          alignItems: "center",
          gap: isVertical ? 18 : 0,
          opacity: bezelOpacity,
          transform: `translate3d(0, ${bezelY}px, 0) scale(${bezelScale})`,
        }}
      >
        <div
          style={{
            width: videoWidth + 12,
            padding: 6,
            borderRadius: 16,
            backgroundColor: "var(--rack-surface)",
            border: "1px solid var(--hairline-strong)",
            boxShadow: "0 28px 72px -18px rgba(0, 0, 0, 0.85)",
          }}
        >
          <div
            style={{
              width: videoWidth,
              height: videoHeight,
              borderRadius: 11,
              overflow: "hidden",
              backgroundColor: "var(--stage-canvas)",
              position: "relative",
            }}
          >
            <OffthreadVideo
              src={staticFile("dogfood-demo.mp4")}
              muted
              style={{
                width: "100%",
                height: "100%",
                objectFit: "cover",
                display: "block",
              }}
            />
          </div>
        </div>

        {/* Dedicated 9:16 transport scrub strip right under the optical frame */}
        {isVertical ? (
          <div
            style={{
              width: videoWidth + 12,
              display: "flex",
              flexDirection: "column",
              gap: 10,
            }}
          >
            <div
              style={{
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                fontFamily: "var(--font-mono)",
                fontVariantNumeric: "tabular-nums",
                fontSize: 17,
                color: "var(--ink-muted)",
                padding: "0 4px",
              }}
            >
              <span>wgpu · 1080p60 · WYSIWYG</span>
              <span>
                {currentTime} / {totalTime}
              </span>
            </div>
            <div
              style={{
                width: "100%",
                height: 3,
                borderRadius: "var(--radius-pill)",
                backgroundColor: "var(--control-surface)",
                overflow: "hidden",
              }}
            >
              <div
                style={{
                  width: "100%",
                  height: "100%",
                  backgroundColor: "var(--slider-fill)",
                  transformOrigin: "left center",
                  transform: `scaleX(${progressRatio})`,
                }}
              />
            </div>
          </div>
        ) : null}
      </div>

      {/* Bottom Timed Caption Pill Slot (strictly below the bezel — zero overlap) */}
      {isVertical ? (
        <div
          style={{
            width: videoWidth + 12,
            minHeight: 176,
            position: "relative",
            display: "flex",
            alignItems: "center",
            justifyContent: "center",
          }}
        >
          {CAPTIONS.map((caption) => {
            const enter = crispSpring(frame, fps, caption.start, false);
            const exitT = interpolate(
              frame,
              [caption.end - 12, caption.end],
              [0, 1],
              {
                extrapolateLeft: "clamp",
                extrapolateRight: "clamp",
                easing: EASE_IN_OUT,
              },
            );
            const enterOpacity = interpolate(enter, [0, 0.7], [0, 1], {
              extrapolateLeft: "clamp",
              extrapolateRight: "clamp",
            });
            const opacity = enterOpacity * (1 - exitT);

            if (opacity <= 0.005) {
              return null;
            }

            const translateY =
              interpolate(enter, [0, 1], [10, 0]) - 6 * exitT;
            const blur = 2.2 * exitT;

            return (
              <div
                key={caption.index}
                style={{
                  position: "absolute",
                  inset: 0,
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "center",
                  opacity,
                  transform: `translate3d(0, ${translateY}px, 0)`,
                  filter: blur > 0.05 ? `blur(${blur}px)` : undefined,
                }}
              >
                <div
                  style={{
                    width: "100%",
                    padding: "28px 32px",
                    borderRadius: "var(--radius-lg)",
                    backgroundColor: "var(--rack-surface)",
                    border: "1px solid var(--hairline-default)",
                    display: "flex",
                    flexDirection: "column",
                    gap: 14,
                  }}
                >
                  <div
                    style={{
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                      fontFamily: "var(--font-mono)",
                      fontVariantNumeric: "tabular-nums",
                      fontSize: 18,
                      color: "var(--zoom-pill-fg-selected)",
                    }}
                  >
                    <span>
                      {caption.index} / 03 · {caption.shortTag}
                    </span>
                    <div style={{ display: "flex", gap: 8 }}>
                      {CAPTIONS.map((dot, idx) => (
                        <span
                          key={dot.index}
                          style={{
                            width: idx === activeCaptionIndex ? 22 : 8,
                            height: 6,
                            borderRadius: "var(--radius-pill)",
                            backgroundColor:
                              idx === activeCaptionIndex
                                ? "var(--slider-fill)"
                                : "var(--slider-track)",
                          }}
                        />
                      ))}
                    </div>
                  </div>
                  <div
                    style={{
                      fontSize: 30,
                      fontWeight: 500,
                      letterSpacing: "-0.02em",
                      lineHeight: 1.25,
                      color: "var(--ink-primary)",
                    }}
                  >
                    {caption.label}
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      ) : (
        <div
          style={{
            width: videoWidth + 12,
            minHeight: 62,
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 24,
          }}
        >
          {/* Left slot: smoothly crossfading timed caption pills */}
          <div
            style={{
              position: "relative",
              flex: 1,
              height: 54,
              display: "flex",
              alignItems: "center",
            }}
          >
            {CAPTIONS.map((caption) => {
              const enter = crispSpring(frame, fps, caption.start, false);
              const exitT = interpolate(
                frame,
                [caption.end - 12, caption.end],
                [0, 1],
                {
                  extrapolateLeft: "clamp",
                  extrapolateRight: "clamp",
                  easing: EASE_IN_OUT,
                },
              );
              const enterOpacity = interpolate(enter, [0, 0.7], [0, 1], {
                extrapolateLeft: "clamp",
                extrapolateRight: "clamp",
              });
              const opacity = enterOpacity * (1 - exitT);

              if (opacity <= 0.005) {
                return null;
              }

              const translateY =
                interpolate(enter, [0, 1], [10, 0]) - 6 * exitT;
              const blur = 2.2 * exitT;

              return (
                <div
                  key={caption.index}
                  style={{
                    position: "absolute",
                    left: 0,
                    top: 0,
                    bottom: 0,
                    display: "flex",
                    alignItems: "center",
                    opacity,
                    transform: `translate3d(0, ${translateY}px, 0)`,
                    filter: blur > 0.05 ? `blur(${blur}px)` : undefined,
                  }}
                >
                  <div
                    style={{
                      display: "inline-flex",
                      alignItems: "center",
                      gap: 14,
                      padding: "11px 22px",
                      borderRadius: "var(--radius-md)",
                      backgroundColor: "var(--rack-surface)",
                      border: "1px solid var(--hairline-default)",
                    }}
                  >
                    <span
                      style={{
                        fontFamily: "var(--font-mono)",
                        fontVariantNumeric: "tabular-nums",
                        fontSize: 14,
                        fontWeight: 600,
                        color: "var(--zoom-pill-fg-selected)",
                        padding: "3px 8px",
                        borderRadius: "var(--radius-xs)",
                        backgroundColor: "var(--zoom-pill-bg)",
                        border: "1px solid var(--zoom-pill-border)",
                      }}
                    >
                      {caption.index} / 03
                    </span>
                    <span
                      style={{
                        fontSize: 19,
                        fontWeight: 500,
                        letterSpacing: "-0.015em",
                        color: "var(--ink-primary)",
                        whiteSpace: "nowrap",
                      }}
                    >
                      {caption.label}
                    </span>
                  </div>
                </div>
              );
            })}
          </div>

          {/* Persistent right-side live playback scrub & timecode */}
          <SpringReveal delayFrames={8} offsetY={6} scaleFrom={0.98}>
            <div
              style={{
                display: "flex",
                alignItems: "center",
                gap: 16,
              }}
            >
              <div
                style={{
                  width: 180,
                  height: 3,
                  borderRadius: "var(--radius-pill)",
                  backgroundColor: "var(--control-surface)",
                  overflow: "hidden",
                }}
              >
                <div
                  style={{
                    width: "100%",
                    height: "100%",
                    backgroundColor: "var(--slider-fill)",
                    transformOrigin: "left center",
                    transform: `scaleX(${progressRatio})`,
                  }}
                />
              </div>
              <span
                style={{
                  fontFamily: "var(--font-mono)",
                  fontVariantNumeric: "tabular-nums",
                  fontSize: 15,
                  color: "var(--ink-muted)",
                  minWidth: 138,
                  textAlign: "right",
                }}
              >
                {currentTime} / {totalTime}
              </span>
            </div>
          </SpringReveal>
        </div>
      )}
    </AbsoluteFill>
  );
};
