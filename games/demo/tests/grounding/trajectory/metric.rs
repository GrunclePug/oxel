//! Build-time reach-surface derivatives. Playback looks up a motion metric;
//! it does not evaluate a knee position, a rig, or a bone transform.
use super::*;

const STEP: f64 = 0.025;
const PITCH_MIN: f64 = -1.55;
const LATERAL_MIN: f64 = -0.6;
const PITCH_COUNT: usize = 125;
const LATERAL_COUNT: usize = 49;

pub(super) struct Atlas {
    basis: Vec<[DVec3; 6]>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Motion {
    pub root: DVec3,
    pub angles: [f64; 3],
    pub authored_axis: DVec3,
    // Baked difference from the forward plane when IK is not applied.
    pub inactive_bias: DVec3,
    pub upper: f64,
}

impl Atlas {
    // Called before playback, alongside the rig's geometry bake.
    pub fn bake() -> Self {
        let axes = |pitch: f64, lateral: f64| {
            let d = direction(pitch, lateral);
            let b = (-DVec3::Z + d * d.z).normalize();
            [d, b]
        };
        let mut basis = Vec::with_capacity(PITCH_COUNT * LATERAL_COUNT);
        for i in 0..PITCH_COUNT {
            let pitch = PITCH_MIN + f64::from(u32::try_from(i).unwrap()) * STEP;
            for j in 0..LATERAL_COUNT {
                let lateral = LATERAL_MIN + f64::from(u32::try_from(j).unwrap()) * STEP;
                let [d, b] = axes(pitch, lateral);
                let [dp, bp] = axes(pitch + 1e-6, lateral);
                let [dm, bm] = axes(pitch - 1e-6, lateral);
                let [dl, bl] = axes(pitch, lateral + 1e-6);
                let [dr, br] = axes(pitch, lateral - 1e-6);
                basis.push([
                    d,
                    b,
                    (dp - dm) / 2e-6,
                    (bp - bm) / 2e-6,
                    (dl - dr) / 2e-6,
                    (bl - br) / 2e-6,
                ]);
            }
        }
        Self { basis }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "Table coordinates are checked before converting to indices"
    )]
    fn jacobian(&self, q: [f64; 3]) -> Option<[DVec3; 3]> {
        let x = (q[0] - PITCH_MIN) / STEP;
        let y = (q[1] - LATERAL_MIN) / STEP;
        if !(0.0..=(PITCH_COUNT - 1) as f64).contains(&x)
            || !(0.0..=(LATERAL_COUNT - 1) as f64).contains(&y)
        {
            return None;
        }
        let i = (x as usize).min(PITCH_COUNT - 2);
        let j = (y as usize).min(LATERAL_COUNT - 2);
        let a = x - i as f64;
        let b = y - j as f64;
        let lookup = |i: usize, j: usize| self.basis[i * LATERAL_COUNT + j];
        let basis: [DVec3; 6] = std::array::from_fn(|k| {
            lookup(i, j)[k]
                .lerp(lookup(i + 1, j)[k], a)
                .lerp(lookup(i, j + 1)[k].lerp(lookup(i + 1, j + 1)[k], a), b)
        });
        let cosine = libm::cos(q[2]);
        let sine = libm::sin(q[2]);
        Some([
            basis[2] * cosine + basis[3] * sine,
            basis[4] * cosine + basis[5] * sine,
            -basis[0] * sine + basis[1] * cosine,
        ])
    }

    // A scalar quadratic metric, integrated with two Gauss points. Its
    // accuracy is checked against the composed rig before controller use.
    pub fn distance(&self, old: Motion, new: Motion) -> Option<f64> {
        let delta: [f64; 3] = std::array::from_fn(|i| new.angles[i] - old.angles[i]);
        let middle: [f64; 3] = std::array::from_fn(|i| (new.angles[i] + old.angles[i]) * 0.5);
        let offset = 0.5 / libm::sqrt(3.0);
        let first = self.jacobian(std::array::from_fn(|i| middle[i] - delta[i] * offset))?;
        let second = self.jacobian(std::array::from_fn(|i| middle[i] + delta[i] * offset))?;
        let j: [DVec3; 3] = std::array::from_fn(|i| (first[i] + second[i]) * 0.5);
        let a = new.upper;
        let base = new.root - old.root - a * (new.authored_axis - old.authored_axis)
            + a * (new.inactive_bias - old.inactive_bias);
        let mut squared = base.length_squared();
        for i in 0..3 {
            squared += 2.0 * a * base.dot(j[i]) * delta[i];
            for k in 0..3 {
                squared += a * a * j[i].dot(j[k]) * delta[i] * delta[k];
            }
        }
        Some(libm::sqrt(squared.max(0.0)) + (new.upper - old.upper).abs())
    }
}
