"use client";

import type React from "react";
import { AbsoluteFill, interpolate } from "remotion";
import {
  useSceneConfig,
  useSceneFrame,
  useSceneFrameCount,
} from "@/lib/remocn/frame-rate";
import { useGlide } from "@/lib/remocn/glide";

export interface DriftProps {
  children: React.ReactNode;
  grow?: number;
  /** Optional local sequence duration in composition frames for exact beat-scoped drift. */
  durationFrames?: number;
}

export function Drift({ children, grow = 0.035, durationFrames }: DriftProps) {
  const glide = useGlide();
  const frame = useSceneFrame();
  const toSceneFrames = useSceneFrameCount();
  const { durationInFrames: compositionSceneDuration } = useSceneConfig();
  const targetDuration = durationFrames
    ? toSceneFrames(durationFrames)
    : compositionSceneDuration;
  const scale = interpolate(frame, [0, targetDuration], [1, 1 + grow], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });
  // The drift never rests, so the text under it is always marked as moving.
  return (
    <AbsoluteFill style={{ transform: `scale(${scale})${glide(true)}` }}>
      {children}
    </AbsoluteFill>
  );
}
