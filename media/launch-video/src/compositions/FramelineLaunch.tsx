import type React from "react";
import { AbsoluteFill, Sequence, useVideoConfig } from "remotion";
import { OpticalStageBackdrop } from "@/components/motion/OpticalStageBackdrop";
import { SfxCue } from "@/components/motion/SfxCue";
import { Beat1Hook } from "@/scenes/Beat1Hook";
import { Beat2ElectronBaseline } from "@/scenes/Beat2ElectronBaseline";
import { Beat3FramelineReveal } from "@/scenes/Beat3FramelineReveal";
import { Beat4DogfoodDemo } from "@/scenes/Beat4DogfoodDemo";
import { Beat5Outro } from "@/scenes/Beat5Outro";
import { BEATS, type LaunchProps } from "@/schema";

/**
 * Master Frameline 40-second (2400f @ 60fps) Launch Video Composition.
 * Automatically adapts between dedicated 16:9 widescreen (1920x1080)
 * and dedicated 9:16 vertical (1080x1920) layouts via composition dimensions.
 */
export const FramelineLaunch: React.FC<LaunchProps> = (props) => {
  const { width, height } = useVideoConfig();
  const isVertical = height > width;

  return (
    <AbsoluteFill
      style={{
        backgroundColor: "var(--stage-canvas)",
        color: "var(--ink-primary)",
        fontFamily: "var(--font-sans)",
        overflow: "hidden",
      }}
    >
      {/* Pure darkroom canvas with delicate 1px viewfinder corner ticks */}
      <OpticalStageBackdrop isVertical={isVertical} />

      {/* Beat 1: Hook (0..360, 0-6s) */}
      <Sequence
        name="Beat 1 — Hook"
        from={BEATS.hook.from}
        durationInFrames={BEATS.hook.durationInFrames}
      >
        <Beat1Hook isVertical={isVertical} />
      </Sequence>

      {/* Beat 2: Baseline Electron (360..780, 6-13s) */}
      <Sequence
        name="Beat 2 — Electron Baseline"
        from={BEATS.baseline.from}
        durationInFrames={BEATS.baseline.durationInFrames}
      >
        <Beat2ElectronBaseline
          metrics={props.baseline_electron_openscreen}
          isVertical={isVertical}
        />
      </Sequence>

      {/* Beat 3: Reveal Frameline (780..1320, 13-22s) */}
      <Sequence
        name="Beat 3 — Reveal Frameline"
        from={BEATS.reveal.from}
        durationInFrames={BEATS.reveal.durationInFrames}
      >
        <Beat3FramelineReveal props={props} isVertical={isVertical} />
      </Sequence>

      {/* Beat 4: Real Dogfooded Demo (1320..2100, 22-35s) */}
      <Sequence
        name="Beat 4 — Dogfooded Demo"
        from={BEATS.demo.from}
        durationInFrames={BEATS.demo.durationInFrames}
      >
        <Beat4DogfoodDemo isVertical={isVertical} />
      </Sequence>

      {/* Beat 5: Clean Outro (2100..2400, 35-40s) */}
      <Sequence
        name="Beat 5 — Clean Outro"
        from={BEATS.outro.from}
        durationInFrames={BEATS.outro.durationInFrames}
      >
        <Beat5Outro isVertical={isVertical} />
      </Sequence>

      {/* Tactile studio micro-SFX timeline */}
      {/* Beat 1 entrance */}
      <SfxCue sound="whoosh" from={BEATS.hook.from + 4} volume={0.2} />

      {/* Beat 2 metric card reveals */}
      <SfxCue sound="click" from={BEATS.baseline.from + 36} volume={0.13} />
      <SfxCue sound="click" from={BEATS.baseline.from + 66} volume={0.13} />
      <SfxCue sound="click" from={BEATS.baseline.from + 96} volume={0.13} />
      <SfxCue sound="click" from={BEATS.baseline.from + 126} volume={0.13} />

      {/* Beat 3 transition & Frameline metric reveals */}
      <SfxCue sound="whoosh" from={BEATS.reveal.from + 2} volume={0.18} />
      <SfxCue sound="click" from={BEATS.reveal.from + 28} volume={0.14} />
      <SfxCue sound="click" from={BEATS.reveal.from + 60} volume={0.14} />
      <SfxCue sound="click" from={BEATS.reveal.from + 92} volume={0.14} />
      <SfxCue sound="click" from={BEATS.reveal.from + 124} volume={0.14} />

      {/* Beat 4 transition & caption cues */}
      <SfxCue sound="whoosh" from={BEATS.demo.from + 2} volume={0.2} />
      <SfxCue sound="click" from={BEATS.demo.from + 242} volume={0.11} />
      <SfxCue sound="click" from={BEATS.demo.from + 512} volume={0.11} />

      {/* Beat 5 transition & GitHub pill land */}
      <SfxCue sound="whoosh" from={BEATS.outro.from + 2} volume={0.18} />
      <SfxCue sound="click" from={BEATS.outro.from + 56} volume={0.13} />
    </AbsoluteFill>
  );
};
