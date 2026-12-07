use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use crate::project::CursorConfig;
use crate::telemetry::{CursorKind, TelemetryEvent, TelemetryKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CursorSmoothingPreset {
    Off,
    Crisp,
    #[default]
    Smooth,
    Cinematic,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OneEuroParams {
    pub min_cutoff: f64,
    pub beta: f64,
    pub d_cutoff: f64,
}

impl OneEuroParams {
    pub fn from_preset(preset: CursorSmoothingPreset) -> Option<Self> {
        match preset {
            CursorSmoothingPreset::Off => None,
            CursorSmoothingPreset::Crisp => Some(Self {
                min_cutoff: 2.4,
                beta: 4.0,
                d_cutoff: 1.5,
            }),
            CursorSmoothingPreset::Smooth => Some(Self {
                min_cutoff: 1.2,
                beta: 2.2,
                d_cutoff: 1.0,
            }),
            CursorSmoothingPreset::Cinematic => Some(Self {
                min_cutoff: 0.7,
                beta: 1.2,
                d_cutoff: 1.0,
            }),
        }
    }
}

fn smoothing_factor(dt: f64, cutoff: f64) -> f64 {
    let r = 2.0 * PI * cutoff.max(1e-4) * dt.max(1e-6);
    r / (r + 1.0)
}

#[derive(Debug, Clone, Copy)]
pub struct OneEuroFilter1D {
    params: OneEuroParams,
    x_prev: Option<f64>,
    dx_prev: f64,
}

impl OneEuroFilter1D {
    pub const fn new(params: OneEuroParams) -> Self {
        Self {
            params,
            x_prev: None,
            dx_prev: 0.0,
        }
    }

    pub fn filter(&mut self, value: f64, dt_sec: f64) -> f64 {
        if !value.is_finite() {
            return self.x_prev.unwrap_or(0.0);
        }
        let Some(prev) = self.x_prev else {
            self.x_prev = Some(value);
            self.dx_prev = 0.0;
            return value;
        };

        let dt = if dt_sec.is_finite() && dt_sec > 1e-6 {
            dt_sec
        } else {
            1.0 / 120.0
        };

        let a_d = smoothing_factor(dt, self.params.d_cutoff);
        let dx = (value - prev) / dt;
        let dx_hat = a_d * dx + (1.0 - a_d) * self.dx_prev;
        let cutoff = self.params.min_cutoff + self.params.beta * dx_hat.abs();
        let a = smoothing_factor(dt, cutoff);
        let x_hat = a * value + (1.0 - a) * prev;

        self.x_prev = Some(x_hat);
        self.dx_prev = dx_hat;
        x_hat
    }
}

#[derive(Debug, Clone, Copy)]
pub struct OneEuroFilter2D {
    fx: OneEuroFilter1D,
    fy: OneEuroFilter1D,
}

impl OneEuroFilter2D {
    pub const fn new(params: OneEuroParams) -> Self {
        Self {
            fx: OneEuroFilter1D::new(params),
            fy: OneEuroFilter1D::new(params),
        }
    }

    pub fn filter(&mut self, x: f64, y: f64, dt_sec: f64) -> (f64, f64) {
        (self.fx.filter(x, dt_sec), self.fy.filter(y, dt_sec))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmoothedCursorSample {
    pub t_ns: u64,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub visible: bool,
    pub opacity: f32,
    pub scale: f32,
    /// `0.0` when idle, `(0.0, 1.0]` during click ripple expansion.
    pub click_ripple_progress: f32,
    pub click_x: f32,
    pub click_y: f32,
    pub tilt_rad: f32,
    pub kind: CursorKind,
}

impl Default for SmoothedCursorSample {
    fn default() -> Self {
        Self {
            t_ns: 0,
            x: 0.5,
            y: 0.5,
            vx: 0.0,
            vy: 0.0,
            visible: false,
            opacity: 0.0,
            scale: 1.0,
            click_ripple_progress: 0.0,
            click_x: 0.5,
            click_y: 0.5,
            tilt_rad: 0.0,
            kind: CursorKind::Default,
        }
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Resamples raw telemetry at uniform `sample_fps` (e.g. 120 Hz), applies the 1€ Filter,
/// idle auto-hide, click scale rebound, ripple ring, and velocity tilt.
pub fn smooth_telemetry_track(
    events: &[TelemetryEvent],
    config: &CursorConfig,
    sample_fps: f64,
    duration_ns: u64,
) -> Vec<SmoothedCursorSample> {
    if !config.enabled || events.is_empty() || duration_ns == 0 {
        return Vec::new();
    }

    let fps = sample_fps.clamp(30.0, 240.0);
    let dt_sec = 1.0 / fps;
    let dt_ns = (dt_sec * 1e9).round() as u64;
    let steps = ((duration_ns / dt_ns.max(1)) as usize).saturating_add(1);

    let mut filter = OneEuroParams::from_preset(config.smoothing).map(OneEuroFilter2D::new);
    let mut out = Vec::with_capacity(steps);

    let mut ev_idx = 0usize;
    let mut raw_x = f64::from(events[0].x);
    let mut raw_y = f64::from(events[0].y);
    let mut visible = events[0].visible;
    let mut kind = events[0].cursor_kind;

    let mut last_active_ns: u64 = 0;
    let mut last_active_x = raw_x;
    let mut last_active_y = raw_y;
    let mut last_click_ns: Option<u64> = None;
    let mut last_click_pos = (raw_x as f32, raw_y as f32);

    let mut prev_sx = raw_x;
    let mut prev_sy = raw_y;
    let mut tilt_smooth = 0.0_f32;

    for i in 0..steps {
        let t_ns = (i as u64).saturating_mul(dt_ns).min(duration_ns);
        while ev_idx < events.len() && events[ev_idx].t_ns <= t_ns {
            let ev = &events[ev_idx];
            raw_x = f64::from(ev.x);
            raw_y = f64::from(ev.y);
            visible = ev.visible;
            kind = ev.cursor_kind;
            if matches!(ev.kind, TelemetryKind::MouseDown { .. }) {
                last_click_ns = Some(ev.t_ns);
                last_click_pos = (ev.x, ev.y);
                last_active_ns = ev.t_ns;
                last_active_x = raw_x;
                last_active_y = raw_y;
            }
            ev_idx += 1;
        }

        let (sx, sy) = match filter.as_mut() {
            Some(f) => f.filter(raw_x, raw_y, dt_sec),
            None => (raw_x, raw_y),
        };
        let sx = sx.clamp(0.0, 1.0);
        let sy = sy.clamp(0.0, 1.0);

        let moved = ((raw_x - last_active_x).hypot(raw_y - last_active_y)) > 0.002;
        if moved {
            last_active_ns = t_ns;
            last_active_x = raw_x;
            last_active_y = raw_y;
        }

        let idle_ms = t_ns.saturating_sub(last_active_ns) / 1_000_000;
        let idle_opacity = if !visible || kind == CursorKind::Hidden {
            0.0
        } else if config.hide_idle_ms > 0 && idle_ms > config.hide_idle_ms {
            let fade = (idle_ms - config.hide_idle_ms) as f32 / 250.0;
            1.0 - smoothstep(0.0, 1.0, fade)
        } else {
            1.0
        };

        let vx = ((sx - prev_sx) / dt_sec) as f32;
        let vy = ((sy - prev_sy) / dt_sec) as f32;
        prev_sx = sx;
        prev_sy = sy;

        let target_tilt = if config.velocity_tilt {
            (vx * 0.14).clamp(-0.21, 0.21)
        } else {
            0.0
        };
        tilt_smooth += (target_tilt - tilt_smooth) * 0.18;

        let (click_scale, ripple) = match last_click_ns {
            Some(c_ns) if t_ns >= c_ns => {
                let elapsed_ms = (t_ns - c_ns) as f32 / 1_000_000.0;
                let press_dip = if elapsed_ms < 180.0 {
                    let phase = (elapsed_ms / 180.0) * std::f32::consts::PI;
                    1.0 - 0.14 * phase.sin()
                } else {
                    1.0
                };
                let ripple_prog = if config.click_ripple && elapsed_ms < 340.0 {
                    (elapsed_ms / 340.0).clamp(0.001, 1.0)
                } else {
                    0.0
                };
                (press_dip, ripple_prog)
            }
            _ => (1.0, 0.0),
        };

        out.push(SmoothedCursorSample {
            t_ns,
            x: sx as f32,
            y: sy as f32,
            vx,
            vy,
            visible: idle_opacity > 0.001,
            opacity: idle_opacity,
            scale: config.scale * click_scale,
            click_ripple_progress: ripple,
            click_x: last_click_pos.0,
            click_y: last_click_pos.1,
            tilt_rad: tilt_smooth,
            kind,
        });
    }

    out
}

pub fn sample_cursor_at(samples: &[SmoothedCursorSample], t_ns: u64) -> SmoothedCursorSample {
    if samples.is_empty() {
        return SmoothedCursorSample::default();
    }
    let idx = samples.partition_point(|s| s.t_ns < t_ns);
    if idx == 0 {
        return samples[0];
    }
    if idx >= samples.len() {
        return samples[samples.len() - 1];
    }
    let a = samples[idx - 1];
    let b = samples[idx];
    let span = b.t_ns.saturating_sub(a.t_ns);
    if span == 0 {
        return b;
    }
    let f = (t_ns.saturating_sub(a.t_ns) as f32 / span as f32).clamp(0.0, 1.0);
    let lerp = |u: f32, v: f32| u + (v - u) * f;
    SmoothedCursorSample {
        t_ns,
        x: lerp(a.x, b.x),
        y: lerp(a.y, b.y),
        vx: lerp(a.vx, b.vx),
        vy: lerp(a.vy, b.vy),
        visible: a.visible || b.visible,
        opacity: lerp(a.opacity, b.opacity),
        scale: lerp(a.scale, b.scale),
        click_ripple_progress: if b.click_ripple_progress > 0.0 {
            lerp(a.click_ripple_progress, b.click_ripple_progress)
        } else {
            0.0
        },
        click_x: b.click_x,
        click_y: b.click_y,
        tilt_rad: lerp(a.tilt_rad, b.tilt_rad),
        kind: b.kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_euro_attenuates_slow_jitter_while_tracking_fast_jump() {
        let params = OneEuroParams::from_preset(CursorSmoothingPreset::Smooth).unwrap();
        let mut filter = OneEuroFilter1D::new(params);
        let dt = 1.0 / 120.0;

        // 1. Slow jitter around 0.25 (+/- 0.008 alternating noise)
        let mut raw_var = 0.0;
        let mut filt_var = 0.0;
        for i in 0..120 {
            let noise = if i % 2 == 0 { 0.008 } else { -0.008 };
            let raw = 0.25 + noise;
            let filt = filter.filter(raw, dt);
            if i >= 20 {
                raw_var += (raw - 0.25).powi(2);
                filt_var += (filt - 0.25).powi(2);
            }
        }
        assert!(
            filt_var < raw_var * 0.15,
            "expected strong jitter reduction: raw={raw_var}, filt={filt_var}"
        );

        // 2. Fast jump from 0.25 -> 0.85 should reach within 5% in < 120ms (14 samples @ 120Hz)
        let mut last = 0.25;
        for _ in 0..14 {
            last = filter.filter(0.85, dt);
        }
        assert!(
            (last - 0.85).abs() < 0.06,
            "expected low lag on fast jump, got {last}"
        );
    }
}
