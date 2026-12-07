use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SpringPreset {
    Snappy,
    #[default]
    Smooth,
    Cinematic,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpringParams {
    pub stiffness: f64,
    pub damping: f64,
    pub mass: f64,
}

impl SpringParams {
    pub const fn new(stiffness: f64, damping: f64, mass: f64) -> Self {
        Self {
            stiffness,
            damping,
            mass,
        }
    }

    /// Creates exact critically-damped parameters (`zeta = 1.0`) for the given stiffness and mass.
    pub fn critically_damped(stiffness: f64, mass: f64) -> Self {
        let k = stiffness.max(1e-4);
        let m = mass.max(1e-4);
        let c = 2.0 * (k * m).sqrt();
        Self {
            stiffness: k,
            damping: c,
            mass: m,
        }
    }

    pub fn from_preset(preset: SpringPreset) -> Self {
        match preset {
            SpringPreset::Snappy => Self::critically_damped(280.0, 1.0),
            SpringPreset::Smooth => Self::critically_damped(170.0, 1.0),
            SpringPreset::Cinematic => Self::critically_damped(105.0, 1.0),
        }
    }
}

impl Default for SpringParams {
    fn default() -> Self {
        Self::from_preset(SpringPreset::Smooth)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct SpringState {
    pub value: f64,
    pub velocity: f64,
}

impl SpringState {
    pub const fn new(value: f64) -> Self {
        Self {
            value,
            velocity: 0.0,
        }
    }

    /// Closed-form analytical solution to `m*x'' + c*x' + k*(x - target) = 0`.
    /// Unconditionally stable and frame-rate (`dt`) invariant across 30/60/120/180 Hz.
    pub fn step(&mut self, target: f64, dt_sec: f64, params: SpringParams) -> f64 {
        if !target.is_finite() || !dt_sec.is_finite() || dt_sec <= 0.0 {
            if !self.value.is_finite() {
                self.value = if target.is_finite() { target } else { 0.0 };
                self.velocity = 0.0;
            }
            return self.value;
        }
        if !self.value.is_finite() || !self.velocity.is_finite() {
            self.value = target;
            self.velocity = 0.0;
            return self.value;
        }

        let k = params.stiffness.max(1e-6);
        let m = params.mass.max(1e-6);
        let c = params.damping.max(0.0);

        let omega0 = (k / m).sqrt();
        let zeta = c / (2.0 * (k * m).sqrt());

        let d0 = self.value - target;
        let v0 = self.velocity;

        let (d, v) = if (zeta - 1.0).abs() < 1e-5 {
            // Critically damped
            let exp = (-omega0 * dt_sec).exp();
            let a = d0;
            let b = v0 + omega0 * d0;
            let pos = exp * (a + b * dt_sec);
            let vel = exp * (b - omega0 * (a + b * dt_sec));
            (pos, vel)
        } else if zeta < 1.0 {
            // Underdamped
            let omega_d = omega0 * (1.0 - zeta * zeta).sqrt();
            let exp = (-zeta * omega0 * dt_sec).exp();
            let a = d0;
            let b = (v0 + zeta * omega0 * d0) / omega_d;
            let (sin_wt, cos_wt) = (omega_d * dt_sec).sin_cos();
            let pos = exp * (a * cos_wt + b * sin_wt);
            let vel = exp
                * ((b * omega_d - a * zeta * omega0) * cos_wt
                    - (a * omega_d + b * zeta * omega0) * sin_wt);
            (pos, vel)
        } else {
            // Overdamped
            let root = (zeta * zeta - 1.0).sqrt();
            let r1 = -omega0 * (zeta - root);
            let r2 = -omega0 * (zeta + root);
            let denom = r1 - r2;
            let c1 = (v0 - r2 * d0) / denom;
            let c2 = (r1 * d0 - v0) / denom;
            let e1 = (r1 * dt_sec).exp();
            let e2 = (r2 * dt_sec).exp();
            let pos = c1 * e1 + c2 * e2;
            let vel = c1 * r1 * e1 + c2 * r2 * e2;
            (pos, vel)
        };

        self.value = target + d;
        self.velocity = v;

        if !self.value.is_finite() || !self.velocity.is_finite() {
            self.value = target;
            self.velocity = 0.0;
        }
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converges_monotonically_without_overshoot_for_all_presets() {
        for preset in [
            SpringPreset::Snappy,
            SpringPreset::Smooth,
            SpringPreset::Cinematic,
        ] {
            let params = SpringParams::from_preset(preset);
            let mut s = SpringState::new(1.0);
            let target = 2.2;
            let mut prev = s.value;
            for _ in 0..180 {
                let val = s.step(target, 1.0 / 60.0, params);
                assert!(val.is_finite());
                assert!(val >= prev - 1e-9, "unexpected dip: {val} < {prev}");
                assert!(
                    val <= target + 1e-6,
                    "critically damped preset {preset:?} overshot: {val} > {target}"
                );
                prev = val;
            }
            assert!(
                (s.value - target).abs() < 1e-4,
                "preset {preset:?} failed to converge: {}",
                s.value
            );
        }
    }

    #[test]
    fn analytical_step_is_dt_invariant_across_30_60_120_fps() {
        let params = SpringParams::from_preset(SpringPreset::Smooth);
        let total_sec = 0.5;
        let target = 2.0;

        let mut s30 = SpringState::new(1.0);
        for _ in 0..15 {
            s30.step(target, total_sec / 15.0, params);
        }

        let mut s60 = SpringState::new(1.0);
        for _ in 0..30 {
            s60.step(target, total_sec / 30.0, params);
        }

        let mut s120 = SpringState::new(1.0);
        for _ in 0..60 {
            s120.step(target, total_sec / 60.0, params);
        }

        assert!((s30.value - s60.value).abs() < 1e-10);
        assert!((s60.value - s120.value).abs() < 1e-10);
        assert!((s30.velocity - s120.velocity).abs() < 1e-9);
    }

    #[test]
    fn guards_against_zero_negative_and_non_finite_inputs() {
        let params = SpringParams::default();
        let mut s = SpringState::new(0.5);
        assert_eq!(s.step(1.0, 0.0, params), 0.5);
        assert_eq!(s.step(1.0, -0.1, params), 0.5);
        assert_eq!(s.step(f64::NAN, 0.016, params), 0.5);
        assert_eq!(s.step(1.0, f64::INFINITY, params), 0.5);
        assert!(s.value.is_finite());
        assert!(s.velocity.is_finite());
    }
}
