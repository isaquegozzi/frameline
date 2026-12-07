import { Easing, interpolate, spring } from "remotion";

/**
 * Critically damped spring physics (zeta ~= 0.997, zero bounce).
 * Matches Frameline optical instrument tactile choreography.
 */
export const SPRING_CRISP = {
  mass: 1,
  stiffness: 170,
  damping: 26,
} as const;

export const SPRING_CLAMPED = {
  mass: 1,
  stiffness: 170,
  damping: 26,
  overshootClamping: true,
} as const;

/** Emil Kowalski strong ease-out curve from DESIGN.md */
export const EASE_OUT = Easing.bezier(0.23, 1, 0.32, 1);

/** Strong ease-in-out curve for deliberate exits */
export const EASE_IN_OUT = Easing.bezier(0.77, 0, 0.175, 1);

export function crispSpring(
  frame: number,
  fps: number,
  delayFrames = 0,
  clamped = false,
): number {
  const local = frame - delayFrames;
  if (local <= 0) return 0;
  return spring({
    frame: local,
    fps,
    config: clamped ? SPRING_CLAMPED : SPRING_CRISP,
  });
}

/**
 * Computes a clean optical scene exit ramp in the final `exitFrames` of a beat.
 * Returns opacity (1 -> 0), scale (1 -> 0.986), blur (0 -> 2.5px), and translateY (0 -> -6px).
 */
export function useSceneExit(
  frame: number,
  durationInFrames: number,
  exitFrames = 18,
): {
  opacity: number;
  scale: number;
  blur: number;
  translateY: number;
  isExiting: boolean;
} {
  const start = durationInFrames - exitFrames;
  if (frame <= start) {
    return {
      opacity: 1,
      scale: 1,
      blur: 0,
      translateY: 0,
      isExiting: false,
    };
  }
  const t = interpolate(frame, [start, durationInFrames - 1], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: EASE_IN_OUT,
  });

  return {
    opacity: 1 - t,
    scale: 1 - 0.014 * t,
    blur: 2.5 * t,
    translateY: -6 * t,
    isExiting: true,
  };
}

/**
 * Formats a performance multiplier ratio cleanly from real benchmark values.
 * Large ratios (>= 20) floor cleanly (49x, 205x); moderate ratios keep 1 decimal (9.6x, 2.6x).
 */
export function formatMultiplier(baseline: number, frameline: number): string {
  if (frameline <= 0) return "—";
  const ratio = baseline / frameline;
  if (ratio >= 20) {
    return `${Math.floor(ratio)}×`;
  }
  return `${ratio.toFixed(1)}×`;
}

export function formatEncoderLabel(encoder: string): string {
  const normalized = encoder.toLowerCase();
  if (normalized.includes("nvenc")) return "NVENC";
  if (normalized.includes("vaapi")) return "VA-API";
  if (normalized.includes("videotoolbox")) return "VideoToolbox";
  if (normalized.includes("qsv")) return "QuickSync";
  if (normalized.includes("amf")) return "AMF";
  return encoder.toUpperCase();
}

export function formatNumberWithSeparators(
  value: number,
  decimals: number,
): string {
  const fixed = value.toFixed(decimals);
  const [intPart, decPart] = fixed.split(".");
  const sign = intPart.startsWith("-") ? "-" : "";
  const digits = sign ? intPart.slice(1) : intPart;
  const grouped = digits.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  return decPart !== undefined ? `${sign}${grouped}.${decPart}` : `${sign}${grouped}`;
}
