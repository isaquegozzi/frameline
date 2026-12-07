import type React from "react";
import { Audio, Sequence, staticFile } from "remotion";

export interface SfxCueProps {
  sound: "whoosh" | "click";
  from: number;
  durationInFrames?: number;
  volume?: number;
}

const SOUND_PATHS: Record<SfxCueProps["sound"], string> = {
  whoosh: "sfx/whoosh.wav",
  click: "sfx/click.wav",
};

const DEFAULT_VOLUMES: Record<SfxCueProps["sound"], number> = {
  whoosh: 0.2,
  click: 0.14,
};

/**
 * Restrained studio micro-SFX cue anchored to an exact composition frame.
 */
export const SfxCue: React.FC<SfxCueProps> = ({
  sound,
  from,
  durationInFrames = 45,
  volume,
}) => {
  return (
    <Sequence from={from} durationInFrames={durationInFrames}>
      <Audio
        src={staticFile(SOUND_PATHS[sound])}
        volume={volume ?? DEFAULT_VOLUMES[sound]}
      />
    </Sequence>
  );
};
