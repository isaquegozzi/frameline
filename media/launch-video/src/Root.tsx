import type React from "react";
import { Composition } from "remotion";
import { FramelineLaunch } from "@/compositions/FramelineLaunch";
import {
  DEFAULT_LAUNCH_PROPS,
  FPS,
  LaunchPropsSchema,
  TOTAL_DURATION_FRAMES,
} from "@/schema";

export const RemotionRoot: React.FC = () => {
  return (
    <>
      <Composition
        id="FramelineLaunch16x9"
        component={FramelineLaunch}
        durationInFrames={TOTAL_DURATION_FRAMES}
        fps={FPS}
        width={1920}
        height={1080}
        schema={LaunchPropsSchema}
        defaultProps={DEFAULT_LAUNCH_PROPS}
      />
      <Composition
        id="FramelineLaunch9x16"
        component={FramelineLaunch}
        durationInFrames={TOTAL_DURATION_FRAMES}
        fps={FPS}
        width={1080}
        height={1920}
        schema={LaunchPropsSchema}
        defaultProps={DEFAULT_LAUNCH_PROPS}
      />
    </>
  );
};
