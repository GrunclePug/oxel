//! Where a positional sound is heard from: distance attenuation and stereo panning.

use glam::DVec3;

/// The listener: the camera's position and orientation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listener {
    /// Ear position in the realm.
    pub pos: DVec3,
    /// Unit vector the listener faces.
    pub forward: DVec3,
    /// Unit vector to the listener's right.
    pub right: DVec3,
}

impl Default for Listener {
    /// At the origin facing -Z (+X to the right).
    fn default() -> Self {
        Self {
            pos: DVec3::ZERO,
            forward: DVec3::NEG_Z,
            right: DVec3::X,
        }
    }
}

impl Listener {
    /// A listener at `pos` facing along `yaw` (about +Y, 0 looks down -Z) and
    /// `pitch` (positive looks up), radians, as `oxel_core::CameraState` holds them.
    pub fn from_yaw_pitch(pos: DVec3, yaw: f64, pitch: f64) -> Self {
        let (sy, cy) = (libm::sin(yaw), libm::cos(yaw));
        let (sp, cp) = (libm::sin(pitch), libm::cos(pitch));
        Self {
            pos,
            forward: DVec3::new(-sy * cp, sp, -cy * cp),
            right: DVec3::new(cy, 0.0, -sy),
        }
    }
}

/// How loudness falls with distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Falloff {
    /// Distance in metres at which a sound plays at its full volume; nearer is no louder.
    pub reference: f64,
    /// Distance in metres beyond which a sound is silent. The last fifth of it fades to zero.
    pub max: f64,
    /// Gain left for a sound straight behind the listener (head shadow); 1 for none.
    pub behind: f32,
}

impl Default for Falloff {
    fn default() -> Self {
        Self {
            reference: 1.0,
            max: 80.0,
            behind: 0.7,
        }
    }
}

/// Left and right gains for a sound at `pos`.
///
/// Amplitude falls as `reference / distance` (sound intensity, its square,
/// falls with the inverse square of distance), faded to zero over the last
/// fifth of `max`. Panning is equal-power on the direction's component along
/// the listener's right: a sound in front is `1/sqrt(2)` in each ear, one hard
/// right is 1 right and 0 left. A sound behind loses up to `1 - behind`.
pub fn spatial_gains(listener: &Listener, pos: DVec3, falloff: &Falloff) -> [f32; 2] {
    let rel = pos - listener.pos;
    let dist = rel.length();
    if dist.is_nan() || dist >= falloff.max {
        return [0.0, 0.0];
    }
    let mut gain = falloff.reference / dist.max(falloff.reference);
    let fade_start = falloff.max * 0.8;
    if dist > fade_start {
        gain *= (falloff.max - dist) / (falloff.max - fade_start);
    }
    let (pan, front) = if dist > 1e-6 {
        let dir = rel / dist;
        (
            dir.dot(listener.right).clamp(-1.0, 1.0),
            dir.dot(listener.forward),
        )
    } else {
        (0.0, 1.0)
    };
    // Narrowing to f32: gains and angles need no more than f32 holds.
    let mut gain = gain as f32;
    if front < 0.0 {
        gain *= 1.0 - (1.0 - falloff.behind) * (-front) as f32;
    }
    let angle = (pan as f32 + 1.0) * core::f32::consts::FRAC_PI_4;
    [gain * libm::cosf(angle), gain * libm::sinf(angle)]
}

/// A sound outside the head always reaches both ears. Narrow the
/// equal-power pan without changing the power received from a patch.
pub(crate) fn ear_gains(listener: &Listener, pos: DVec3, falloff: &Falloff) -> [f32; 2] {
    let [l, r] = spatial_gains(listener, pos, falloff);
    let [a, b] = [l + 0.45 * r, r + 0.45 * l];
    let norm = ((l * l + r * r) / (a * a + b * b).max(f32::MIN_POSITIVE)).sqrt();
    [a * norm, b * norm]
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-6;

    fn near(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < EPS && (a[1] - b[1]).abs() < EPS
    }

    #[test]
    fn distance_attenuates_as_one_over_distance() {
        let l = Listener::default();
        let f = Falloff::default();
        let h = core::f32::consts::FRAC_1_SQRT_2;
        // Straight ahead (-Z): centred, gain reference / distance.
        let cases: &[(f64, f32)] = &[
            (0.0, 1.0),
            (0.5, 1.0),
            (1.0, 1.0),
            (2.0, 0.5),
            (4.0, 0.25),
            (10.0, 0.1),
            (64.0, 1.0 / 64.0),
            // Fade: 64..80 m scales by (80 - d) / 16.
            (72.0, 1.0 / 72.0 * 0.5),
            (80.0, 0.0),
            (500.0, 0.0),
        ];
        for &(d, g) in cases {
            let got = spatial_gains(&l, DVec3::new(0.0, 0.0, -d), &f);
            assert!(near(got, [g * h, g * h]), "{d} m: {got:?}, want {}", g * h);
        }
        // Louder never grows with distance.
        let mut last = f32::INFINITY;
        for i in 0..200 {
            let g = spatial_gains(&l, DVec3::new(0.0, 0.0, -f64::from(i) * 0.5), &f)[0];
            assert!(g <= last, "{i}");
            last = g;
        }
    }

    #[test]
    fn pans_with_direction_relative_to_the_listener() {
        let f = Falloff {
            behind: 1.0,
            ..Falloff::default()
        };
        let l = Listener::default();
        // Hard right, hard left, ahead-right at 45 degrees.
        assert!(near(spatial_gains(&l, DVec3::X, &f), [0.0, 1.0]));
        assert!(near(spatial_gains(&l, DVec3::NEG_X, &f), [1.0, 0.0]));
        let r = spatial_gains(&l, DVec3::new(1.0, 0.0, -1.0) * 10.0, &f);
        assert!(r[1] > r[0]);
        // Equal power: L^2 + R^2 is the same wherever the sound is at a given distance.
        for i in 0..36 {
            let a = f64::from(i) * 10f64.to_radians();
            let g = spatial_gains(&l, DVec3::new(libm::sin(a), 0.0, -libm::cos(a)) * 3.0, &f);
            let p = g[0] * g[0] + g[1] * g[1];
            assert!((p - 1.0 / 9.0).abs() < 1e-6, "{i}: {p}");
        }
        // The pan sweeps smoothly: a source circling from left to right moves
        // the right gain up in small, steady steps.
        let mut prev = spatial_gains(&l, DVec3::new(-3.0, 0.0, -0.001), &f)[1];
        for i in 1..=180 {
            let a = f64::from(i).to_radians() - core::f64::consts::FRAC_PI_2;
            let g = spatial_gains(&l, DVec3::new(libm::sin(a), 0.0, -libm::cos(a)) * 3.0, &f)[1];
            assert!(g >= prev - EPS && g - prev < 0.01, "{i}: {prev} -> {g}");
            prev = g;
        }
        // Turning the listener turns the sound: facing +X, a sound at +X is ahead.
        let turned = Listener::from_yaw_pitch(DVec3::ZERO, -core::f64::consts::FRAC_PI_2, 0.0);
        let g = spatial_gains(&turned, DVec3::X * 2.0, &f);
        assert!((g[0] - g[1]).abs() < EPS, "{g:?}");
        // And moving it moves the sound: from x = 4 the same source is hard left.
        let moved = Listener {
            pos: DVec3::new(4.0, 0.0, 0.0),
            ..l
        };
        let g = spatial_gains(&moved, DVec3::X * 2.0, &f);
        assert!(near(g, [0.5, 0.0]), "{g:?}");
    }

    #[test]
    fn behind_is_quieter() {
        let l = Listener::default();
        let f = Falloff::default();
        let ahead = spatial_gains(&l, DVec3::new(0.0, 0.0, -2.0), &f);
        let behind = spatial_gains(&l, DVec3::new(0.0, 0.0, 2.0), &f);
        assert!(near(
            [behind[0], behind[1]],
            [ahead[0] * 0.7, ahead[1] * 0.7]
        ));
    }

    #[test]
    fn yaw_pitch_matches_the_camera_convention() {
        let l = Listener::from_yaw_pitch(DVec3::ZERO, 0.0, 0.0);
        assert!((l.forward - DVec3::NEG_Z).length() < 1e-12);
        assert!((l.right - DVec3::X).length() < 1e-12);
        let up = Listener::from_yaw_pitch(DVec3::ZERO, 0.3, core::f64::consts::FRAC_PI_2);
        assert!((up.forward - DVec3::Y).length() < 1e-12);
        assert!(up.right.dot(up.forward).abs() < 1e-12);
    }
}
