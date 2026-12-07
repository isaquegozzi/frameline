use crate::cursor_smooth::{SmoothedCursorSample, sample_cursor_at};
use crate::project::{Project, ZoomBlock, ZoomTarget};
use crate::spring::{SpringParams, SpringState};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraState {
    pub center_x: f32,
    pub center_y: f32,
    pub zoom: f32,
    pub view_w: f32,
    pub view_h: f32,
}

impl Default for CameraState {
    fn default() -> Self {
        Self {
            center_x: 0.5,
            center_y: 0.5,
            zoom: 1.0,
            view_w: 1.0,
            view_h: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraFrameSample {
    pub current: CameraState,
    pub prev_shutter: CameraState,
    pub next_shutter: CameraState,
}

/// Computes normalized visible source width & height for a given source/frame aspect ratio
/// and zoom scale `zoom >= 1.0`. Guarantees `0 < view_w <= 1.0` and `0 < view_h <= 1.0`.
pub fn visible_viewport_fraction(src_aspect: f32, frame_aspect: f32, zoom: f32) -> (f32, f32) {
    let z = zoom.clamp(1.0, 8.0);
    let src_ar = if src_aspect.is_finite() && src_aspect > 0.05 {
        src_aspect
    } else {
        16.0 / 9.0
    };
    let frm_ar = if frame_aspect.is_finite() && frame_aspect > 0.05 {
        frame_aspect
    } else {
        src_ar
    };

    // Cover-crop ratios when aspect ratios differ (e.g. 16:9 source -> 9:16 vertical export)
    let (base_w, base_h) = if frm_ar < src_ar {
        ((frm_ar / src_ar).clamp(0.1, 1.0), 1.0)
    } else if frm_ar > src_ar {
        (1.0, (src_ar / frm_ar).clamp(0.1, 1.0))
    } else {
        (1.0, 1.0)
    };

    ((base_w / z).clamp(0.05, 1.0), (base_h / z).clamp(0.05, 1.0))
}

/// Strict boundary clamping invariant: keeps `[cx - view_w/2, cx + view_w/2]` strictly inside `[0, 1]`
/// so the virtual camera NEVER shows out-of-bounds pixels.
pub fn clamp_camera_center(cx: f32, cy: f32, view_w: f32, view_h: f32) -> (f32, f32) {
    let hw = (view_w * 0.5).clamp(0.0, 0.5);
    let hh = (view_h * 0.5).clamp(0.0, 0.5);
    let clamped_x = if cx.is_finite() {
        cx.clamp(hw, 1.0 - hw)
    } else {
        0.5
    };
    let clamped_y = if cy.is_finite() {
        cy.clamp(hh, 1.0 - hh)
    } else {
        0.5
    };
    (clamped_x, clamped_y)
}

/// Pre-simulates deterministic critically-damped camera motion at 120 Hz across the project
/// timeline, supporting O(log N) arbitrary timestamp queries and exact shutter-window sampling.
#[derive(Debug, Clone)]
pub struct CameraTrackEvaluator {
    step_ns: u64,
    states: Vec<CameraState>,
}

impl CameraTrackEvaluator {
    pub fn build(
        project: &Project,
        smoothed_cursor: &[SmoothedCursorSample],
        inner_frame_aspect: f32,
    ) -> Self {
        let duration_ns = project.source.duration_ns.max(1);
        let sim_fps = 120.0_f64;
        let dt_sec = 1.0 / sim_fps;
        let step_ns = (dt_sec * 1e9).round() as u64;
        let total_steps = ((duration_ns / step_ns.max(1)) as usize).saturating_add(2);

        let src_aspect = if project.source.height > 0 {
            project.source.width as f32 / project.source.height as f32
        } else {
            16.0 / 9.0
        };

        let mut zoom_spring = SpringState::new(1.0);
        let mut cx_spring = SpringState::new(0.5);
        let mut cy_spring = SpringState::new(0.5);

        let mut follow_target_x = 0.5_f32;
        let mut follow_target_y = 0.5_f32;
        let dead_zone = project.camera.dead_zone_ratio.clamp(0.0, 0.8);

        let mut states = Vec::with_capacity(total_steps);

        for i in 0..total_steps {
            let t_ns = (i as u64).saturating_mul(step_ns).min(duration_ns);
            let active_block = active_zoom_block(&project.timeline.zoom_blocks, t_ns);
            let cursor = sample_cursor_at(smoothed_cursor, t_ns);

            let (target_zoom, spring_params, desired_tx, desired_ty) = match active_block {
                Some(blk) => {
                    let params = SpringParams::from_preset(blk.preset);
                    let scale = blk.scale.clamp(1.0, 4.0);
                    let (vw_t, vh_t) = visible_viewport_fraction(src_aspect, inner_frame_aspect, scale);
                    match blk.target {
                        ZoomTarget::Fixed { x, y } => {
                            follow_target_x = x;
                            follow_target_y = y;
                            (f64::from(scale), params, x, y)
                        }
                        ZoomTarget::AutoCursor => {
                            if cursor.visible {
                                // Dead-zone box: only shift target if cursor leaves central box
                                let dz_hx = dead_zone * 0.5 * vw_t;
                                let dz_hy = dead_zone * 0.5 * vh_t;
                                let dx = cursor.x - follow_target_x;
                                let dy = cursor.y - follow_target_y;
                                if dx.abs() > dz_hx {
                                    follow_target_x += dx - dx.signum() * dz_hx;
                                }
                                if dy.abs() > dz_hy {
                                    follow_target_y += dy - dy.signum() * dz_hy;
                                }
                            }
                            (f64::from(scale), params, follow_target_x, follow_target_y)
                        }
                    }
                }
                None => {
                    let params = SpringParams::from_preset(project.camera.default_preset);
                    let (vw_1, vh_1) =
                        visible_viewport_fraction(src_aspect, inner_frame_aspect, 1.0);
                    // For 9:16 vertical exports when unzoomed, smoothly follow cursor horizontally.
                    if vw_1 < 0.99 && cursor.visible {
                        let dz_hx = dead_zone * 0.5 * vw_1;
                        let dx = cursor.x - follow_target_x;
                        if dx.abs() > dz_hx {
                            follow_target_x += dx - dx.signum() * dz_hx;
                        }
                        (1.0, params, follow_target_x, 0.5)
                    } else if vh_1 < 0.99 && cursor.visible {
                        let dz_hy = dead_zone * 0.5 * vh_1;
                        let dy = cursor.y - follow_target_y;
                        if dy.abs() > dz_hy {
                            follow_target_y += dy - dy.signum() * dz_hy;
                        }
                        (1.0, params, 0.5, follow_target_y)
                    } else {
                        follow_target_x = 0.5;
                        follow_target_y = 0.5;
                        (1.0, params, 0.5, 0.5)
                    }
                }
            };

            let (vw_target, vh_target) =
                visible_viewport_fraction(src_aspect, inner_frame_aspect, target_zoom as f32);
            let (clamped_tx, clamped_ty) =
                clamp_camera_center(desired_tx, desired_ty, vw_target, vh_target);

            let zoom_now = zoom_spring
                .step(target_zoom, dt_sec, spring_params)
                .clamp(1.0, 4.0) as f32;
            let raw_cx = cx_spring.step(f64::from(clamped_tx), dt_sec, spring_params) as f32;
            let raw_cy = cy_spring.step(f64::from(clamped_ty), dt_sec, spring_params) as f32;

            let (view_w, view_h) = visible_viewport_fraction(src_aspect, inner_frame_aspect, zoom_now);
            let (center_x, center_y) = clamp_camera_center(raw_cx, raw_cy, view_w, view_h);

            states.push(CameraState {
                center_x,
                center_y,
                zoom: zoom_now,
                view_w,
                view_h,
            });
        }

        Self { step_ns, states }
    }

    pub fn sample_at(&self, t_ns: u64) -> CameraState {
        if self.states.is_empty() {
            return CameraState::default();
        }
        let step = self.step_ns.max(1);
        let idx = (t_ns / step) as usize;
        if idx + 1 >= self.states.len() {
            return self.states[self.states.len() - 1];
        }
        let f = (t_ns % step) as f32 / step as f32;
        let a = self.states[idx];
        let b = self.states[idx + 1];
        let lerp = |u: f32, v: f32| u + (v - u) * f;
        let zoom = lerp(a.zoom, b.zoom);
        let view_w = lerp(a.view_w, b.view_w);
        let view_h = lerp(a.view_h, b.view_h);
        let (center_x, center_y) = clamp_camera_center(
            lerp(a.center_x, b.center_x),
            lerp(a.center_y, b.center_y),
            view_w,
            view_h,
        );
        CameraState {
            center_x,
            center_y,
            zoom,
            view_w,
            view_h,
        }
    }

    pub fn sample_frame(&self, t_ns: u64, frame_duration_ns: u64, shutter_angle: f32) -> CameraFrameSample {
        let half_shutter =
            ((frame_duration_ns as f64) * 0.5 * f64::from(shutter_angle.clamp(0.0, 1.0))) as u64;
        CameraFrameSample {
            current: self.sample_at(t_ns),
            prev_shutter: self.sample_at(t_ns.saturating_sub(half_shutter)),
            next_shutter: self.sample_at(t_ns.saturating_add(half_shutter)),
        }
    }
}

fn active_zoom_block(blocks: &[ZoomBlock], t_ns: u64) -> Option<&ZoomBlock> {
    blocks
        .iter()
        .find(|b| t_ns >= b.start_ns && t_ns <= b.end_ns)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{SourceMedia, ZoomSource};
    use crate::spring::SpringPreset;
    use uuid::Uuid;

    #[test]
    fn corner_clicks_never_violate_viewport_clamping_invariant() {
        let source = SourceMedia {
            video_path: "media/screen.mkv".into(),
            width: 1920,
            height: 1080,
            fps_num: 60,
            fps_den: 1,
            duration_ns: 4_000_000_000,
            cursor_embedded: false,
            audio_system_path: None,
            audio_mic_path: None,
            webcam_path: None,
        };
        let mut project = Project::new("corner-test", source);
        project.timeline.zoom_blocks.push(ZoomBlock {
            id: Uuid::new_v4(),
            start_ns: 500_000_000,
            end_ns: 2_500_000_000,
            scale: 2.5,
            target: ZoomTarget::Fixed { x: 0.99, y: 0.01 },
            preset: SpringPreset::Snappy,
            source: ZoomSource::Manual,
        });

        for aspect in [16.0 / 9.0, 1.0, 4.0 / 3.0, 9.0 / 16.0] {
            let eval = CameraTrackEvaluator::build(&project, &[], aspect);
            for ms in (0..=4000).step_by(16) {
                let st = eval.sample_at(ms * 1_000_000);
                let left = st.center_x - st.view_w * 0.5;
                let right = st.center_x + st.view_w * 0.5;
                let top = st.center_y - st.view_h * 0.5;
                let bottom = st.center_y + st.view_h * 0.5;
                assert!(left >= -1e-5, "left OOB: {left}");
                assert!(right <= 1.0 + 1e-5, "right OOB: {right}");
                assert!(top >= -1e-5, "top OOB: {top}");
                assert!(bottom <= 1.0 + 1e-5, "bottom OOB: {bottom}");
            }
        }
    }
}
