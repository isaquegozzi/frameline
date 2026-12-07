#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod hud_overlay;
mod renderer;
#[cfg(test)]
mod tests;
mod uniforms;

pub use renderer::{
    FrameRenderInput, GpuAdapterInfo, RenderError, StudioRenderer, compute_inner_frame_rect,
};
