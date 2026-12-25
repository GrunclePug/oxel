//! Fluid-side pressure coefficient and incident momentum derived from
//! transient trajectories of a guided smooth cylinder (0.28 m diameter) in an SPH tank.
use crate::rig_data::RIG;
use terrain_systems::GRAVITY;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WetLaw {
    pub drag: f64,
    pub entry_fraction: f64,
    pub lag_s: f64,
}

fn lerp(x: f64, y: f64, t: f64) -> f64 {
    x + t * (y - x)
}

/// Drag coefficient of a tyre that runs through a film far faster than any wave
/// in it, 0.70 to 0.75 for one wheel at 20 to 38 m/s in 1 to 2 inches (Slatter and
/// Maltby 1968, ARC R&M 3604). The tank ended at 4.5 times the speed of a wave.
const FILM_DRAG: f64 = 0.72;

fn sample(row: &[[f64; 6]; 4], fr: f64, component: usize) -> f64 {
    let ix = if component == 3 { 1 } else { 2 };
    if fr <= row[0][ix] {
        return row[0][component];
    }
    for p in row.windows(2) {
        let lo = p[0][ix];
        let hi = p[1][ix];
        if fr < hi {
            return lerp(
                p[0][component],
                p[1][component],
                (fr - lo) / (hi - lo) * (hi / fr),
            );
        }
    }
    row[3][component]
}

/// Smooth-cylinder surrogate. The table has separate velocity axes for
/// developed pressure and launch momentum. No spin shear was measured.
pub fn cylinder_law(diameter: f64, immersion: f64, speed: f64) -> WetLaw {
    if diameter <= 0. || immersion <= 0. || !(diameter + immersion + speed).is_finite() {
        return WetLaw::default();
    }
    let h = immersion.min(diameter);
    let frac = h / diameter;
    let fr = speed.abs() / (GRAVITY * h).sqrt();
    let i = (0..2).take_while(|&i| RIG[i + 1][0][0] <= frac).count();
    let a = &RIG[i];
    let b = &RIG[i + 1];
    let t = ((frac - a[0][0]) / (b[0][0] - a[0][0])).clamp(0., 1.);
    let at = |k| lerp(sample(a, fr, k), sample(b, fr, k), t);
    let mut drag = at(3);
    let end = RIG[0][3][1];
    if i == 0 && fr > end {
        // As between two rows, but towards a row that is infinitely fast.
        let film = lerp(FILM_DRAG, RIG[0][3][3], end / fr);
        drag = lerp(film, sample(b, fr, 3), t);
    }
    WetLaw {
        drag,
        entry_fraction: at(4),
        lag_s: at(5) * (diameter / 0.28).sqrt(),
    }
}
