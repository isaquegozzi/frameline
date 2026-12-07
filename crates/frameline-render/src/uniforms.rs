use bytemuck::{Pod, Zeroable};
use frameline_core::{
    BackgroundStyle, CursorKind, CursorVisualStyle, GradientPreset,
};

use crate::hud_overlay::{HUD_TEX_HEIGHT, HUD_TEX_WIDTH};
use crate::{FrameRenderInput, compute_inner_frame_rect};

/// GPU uniform block matching `StudioUniforms` in `shaders/studio_composite.wgsl`.
/// Every field is `[f32; 4]` (WGSL `vec4<f32>`) for guaranteed 16-byte uniform alignment.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct StudioUniforms {
    /// `(output_w, output_h, src_w, src_h)`
    pub canvas_and_src: [f32; 4],
    /// `(x0, y0, width, height)` in output pixels
    pub frame_rect: [f32; 4],
    /// `(corner_radius_px, shadow_opacity, shadow_blur_px, shadow_offset_y_px)`
    pub frame_style: [f32; 4],
    /// `(inset_border_opacity, bg_angle_rad, bg_mode [0=gradient, 1=solid, 2=wallpaper], wallpaper_blur_px)`
    pub border_and_bg: [f32; 4],
    pub bg_stop_a: [f32; 4],
    pub bg_stop_b: [f32; 4],
    pub bg_stop_c: [f32; 4],
    /// `(center_x, center_y, view_w, view_h)`
    pub cam_current: [f32; 4],
    pub cam_prev: [f32; 4],
    pub cam_next: [f32; 4],
    /// `(enabled, sample_count, velocity_threshold, shutter_angle)`
    pub motion_blur: [f32; 4],
    /// `(cursor_x, cursor_y, cursor_scale, cursor_opacity)`
    pub cursor_pos_scale: [f32; 4],
    /// `(tilt_rad, style_id, res_scale, reserved)`
    pub cursor_params: [f32; 4],
    /// `(click_x, click_y, ripple_progress, ripple_enabled)`
    pub click_ripple: [f32; 4],
    /// `(wallpaper_w, wallpaper_h, reserved, reserved)`
    pub wallpaper_params: [f32; 4],
    /// `(hud_x0, hud_y0, hud_w, hud_h)` in output pixels (`hud_w == 0.0` disables HUD overlay)
    pub hud_rect: [f32; 4],
}

impl StudioUniforms {
    pub fn from_input(
        output_width: u32,
        output_height: u32,
        input: &FrameRenderInput<'_>,
        wallpaper_dims: Option<(u32, u32)>,
        hud_enabled: bool,
    ) -> Self {
        let out_w = output_width.max(1) as f32;
        let out_h = output_height.max(1) as f32;
        let src_w = input.src_width.max(1) as f32;
        let src_h = input.src_height.max(1) as f32;

        let frame_rect = compute_inner_frame_rect(
            output_width,
            output_height,
            input.src_width,
            input.src_height,
            input.canvas.padding,
        );

        // Scale pixel-based canvas styling proportionally when previewing at a smaller resolution
        // than `canvas.output_height`, preserving 100% WYSIWYG proportions across preview & export.
        let style_scale = if input.canvas.output_height > 0 {
            (out_h / input.canvas.output_height as f32).clamp(0.25, 4.0)
        } else {
            1.0
        };

        let corner_radius = sanitize_nonneg(input.canvas.corner_radius_px) * style_scale;
        let shadow_opacity = sanitize_unit(input.canvas.shadow_opacity);
        let shadow_blur = sanitize_nonneg(input.canvas.shadow_blur_px) * style_scale;
        let shadow_offset_y = sanitize_finite(input.canvas.shadow_offset_y_px) * style_scale;
        let inset_border_opacity = sanitize_unit(input.canvas.inset_border_opacity);

        let (bg_mode, bg_angle, stop_a, stop_b, stop_c, wallpaper_blur_px, wallpaper_size) =
            match &input.canvas.background {
                BackgroundStyle::Gradient { preset } => {
                    let spec = preset.spec();
                    (
                        0.0,
                        spec.angle_rad,
                        spec.stop_a,
                        spec.stop_b,
                        spec.stop_c,
                        0.0,
                        [1.0, 1.0],
                    )
                }
                BackgroundStyle::Solid { rgba } => (1.0, 0.0, *rgba, *rgba, *rgba, 0.0, [1.0, 1.0]),
                BackgroundStyle::Wallpaper { blur_px, .. } => {
                    if let Some((wp_w, wp_h)) = wallpaper_dims {
                        let scaled_blur = sanitize_nonneg(*blur_px).min(120.0) * style_scale;
                        (
                            2.0,
                            0.0,
                            [0.0; 4],
                            [0.0; 4],
                            [0.0; 4],
                            scaled_blur,
                            [wp_w.max(1) as f32, wp_h.max(1) as f32],
                        )
                    } else {
                        let spec = GradientPreset::ObsidianMist.spec();
                        (
                            0.0,
                            spec.angle_rad,
                            spec.stop_a,
                            spec.stop_b,
                            spec.stop_c,
                            0.0,
                            [1.0, 1.0],
                        )
                    }
                }
            };

        let cam_cur = [
            sanitize_finite_or(input.camera.current.center_x, 0.5),
            sanitize_finite_or(input.camera.current.center_y, 0.5),
            sanitize_positive(input.camera.current.view_w, 1.0),
            sanitize_positive(input.camera.current.view_h, 1.0),
        ];
        let cam_prev = [
            sanitize_finite_or(input.camera.prev_shutter.center_x, cam_cur[0]),
            sanitize_finite_or(input.camera.prev_shutter.center_y, cam_cur[1]),
            sanitize_positive(input.camera.prev_shutter.view_w, cam_cur[2]),
            sanitize_positive(input.camera.prev_shutter.view_h, cam_cur[3]),
        ];
        let cam_next = [
            sanitize_finite_or(input.camera.next_shutter.center_x, cam_cur[0]),
            sanitize_finite_or(input.camera.next_shutter.center_y, cam_cur[1]),
            sanitize_positive(input.camera.next_shutter.view_w, cam_cur[2]),
            sanitize_positive(input.camera.next_shutter.view_h, cam_cur[3]),
        ];

        let shutter_angle = sanitize_unit(input.motion_blur.shutter_angle);
        let mb_enabled = if input.motion_blur.enabled && shutter_angle > 0.0 {
            1.0
        } else {
            0.0
        };
        let mb_samples = if input.is_export {
            input.motion_blur.export_samples
        } else {
            input.motion_blur.preview_samples
        }
        .clamp(2, 32) as f32;
        let velocity_threshold = if input.motion_blur.velocity_threshold.is_finite() {
            input.motion_blur.velocity_threshold.max(1e-5)
        } else {
            0.002
        };

        let cursor_visible = input.cursor_config.enabled
            && input.cursor.visible
            && input.cursor.kind != CursorKind::Hidden;
        let cursor_opacity = if cursor_visible {
            sanitize_unit(input.cursor.opacity)
        } else {
            0.0
        };
        let cursor_scale = if input.cursor.scale.is_finite() && input.cursor.scale > 0.0 {
            input.cursor.scale.clamp(0.25, 4.0)
        } else if input.cursor_config.scale.is_finite() && input.cursor_config.scale > 0.0 {
            input.cursor_config.scale.clamp(0.25, 4.0)
        } else {
            1.0
        };
        let cursor_tilt = if input.cursor_config.velocity_tilt && input.cursor.tilt_rad.is_finite()
        {
            input.cursor.tilt_rad.clamp(-0.5, 0.5)
        } else {
            0.0
        };
        let cursor_style_id = match input.cursor_config.style {
            CursorVisualStyle::StudioCrisp => 0.0,
            CursorVisualStyle::HighContrast => 1.0,
            CursorVisualStyle::MinimalDot => 2.0,
        };
        let cursor_res_scale = (out_h / 1080.0).clamp(0.55, 4.0);

        let ripple_progress = if input.cursor_config.enabled && input.cursor_config.click_ripple {
            sanitize_unit(input.cursor.click_ripple_progress)
        } else {
            0.0
        };
        let ripple_enabled = if ripple_progress > 0.0 { 1.0 } else { 0.0 };

        let hud_rect = if hud_enabled {
            let hud_scale = if out_w < HUD_TEX_WIDTH as f32 + 28.0 {
                (out_w / (HUD_TEX_WIDTH as f32 + 28.0)).clamp(0.35, 1.0)
            } else if out_h > 1440.0 {
                (out_h / 1080.0).clamp(1.0, 2.0)
            } else {
                1.0
            };
            let hud_w = HUD_TEX_WIDTH as f32 * hud_scale;
            let hud_h = HUD_TEX_HEIGHT as f32 * hud_scale;
            let center_x = out_w * 0.5;
            let center_y = (out_h - 54.0 * hud_scale).max(hud_h * 0.5);
            let x0 = (center_x - hud_w * 0.5).round();
            let y0 = (center_y - hud_h * 0.5).round();
            [x0, y0, hud_w, hud_h]
        } else {
            [0.0, 0.0, 0.0, 0.0]
        };

        Self {
            canvas_and_src: [out_w, out_h, src_w, src_h],
            frame_rect,
            frame_style: [corner_radius, shadow_opacity, shadow_blur, shadow_offset_y],
            border_and_bg: [inset_border_opacity, bg_angle, bg_mode, wallpaper_blur_px],
            bg_stop_a: stop_a,
            bg_stop_b: stop_b,
            bg_stop_c: stop_c,
            cam_current: cam_cur,
            cam_prev,
            cam_next,
            motion_blur: [mb_enabled, mb_samples, velocity_threshold, shutter_angle],
            cursor_pos_scale: [
                sanitize_finite_or(input.cursor.x, 0.5),
                sanitize_finite_or(input.cursor.y, 0.5),
                cursor_scale,
                cursor_opacity,
            ],
            cursor_params: [cursor_tilt, cursor_style_id, cursor_res_scale, 0.0],
            click_ripple: [
                sanitize_finite_or(input.cursor.click_x, 0.5),
                sanitize_finite_or(input.cursor.click_y, 0.5),
                ripple_progress,
                ripple_enabled,
            ],
            wallpaper_params: [wallpaper_size[0], wallpaper_size[1], 0.0, 0.0],
            hud_rect,
        }
    }
}

fn sanitize_finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

fn sanitize_finite_or(v: f32, default: f32) -> f32 {
    if v.is_finite() { v } else { default }
}

fn sanitize_nonneg(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

fn sanitize_unit(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn sanitize_positive(v: f32, default: f32) -> f32 {
    if v.is_finite() && v > 1e-5 {
        v
    } else {
        default
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_uniforms_matches_wgsl_16_byte_alignment() {
        assert_eq!(std::mem::size_of::<StudioUniforms>(), 16 * 16);
        assert_eq!(std::mem::size_of::<StudioUniforms>() % 16, 0);
    }
}
