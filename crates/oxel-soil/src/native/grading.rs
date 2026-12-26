//! Physical inputs for the native site, independent of scene or camera.
//!
//! Keep three sampling frames separate. The sieves are dry *mass* from a
//! road, the gravel patches are line-by-number surface armour, and the Lune
//! cast has area-by-count widths and a separate 587-clast shape survey.
//! Road sieves interpolate linearly in dry mass; surface armour scales
//! linearly between fields with a smooth cubic closure above the coarsest
//! road; clast widths use clamped log-linear count quantiles and fixed
//! Zingg class ratios matching the reported means.
use super::{measured::QUARTZ_DENSITY, total, weighted, BULK_DENSITY, PACKING};
use std::f64::consts::PI;

const BEAR_COARSE_MASS: f64 = 1. - 0.509;
const CB: f64 = 0.51;

#[inline]
fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// Custer County, Gravel Surfacing Guidelines for South Dakota (2017),
/// Table 23. Interpolate dry mass passing the No. 4 and No. 200 sieves
/// between STAAP and Bear Mountain, then toward the crusher-fines windrow.
/// Return normalized loose volumes G/S/D/M. Both coordinates are 0..1.
#[inline]
pub fn road(bear: f64, windrow: f64) -> [f64; 4] {
    let b = bear.clamp(0., 1.);
    let w = windrow.clamp(0., 1.);
    let pass4 = mix(mix(0.613, 0.509, b), 0.561, w);
    let pass200 = mix(mix(0.133, 0.137, b), 0.125, w);
    let mass = [1. - pass4, pass4 - pass200, pass200, 0.];
    let loose = std::array::from_fn(|i| mass[i] / BULK_DENSITY[i]);
    let sum = total(loose);
    loose.map(|h| h / sum)
}

/// Exposed intermediate widths and RMS elevation in metres. Form roughness
/// goes into the resolved ground. Grain roughness describes the residual.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gravel {
    pub d50: f64,
    pub d84: f64,
    pub d90: f64,
    pub grain_rms: f64,
    pub form_rms: f64,
}

/// Bertin et al. 2017, Table 1, Field 1 to Field 2, DOI 10.1002/2016WR020205.
/// relief is a signed sorting coordinate, -1 in hollows, +1 at a crest.
/// Interpolate the two sides around the neutral diameter so the ratio
/// of D84s equals the field value and their arithmetic mean is unchanged.
#[inline]
pub fn gravel(coarse: f64, relief: f64) -> Gravel {
    let t = coarse.clamp(0., 1.);
    let ratio = mix(1.28, 1.47, t);
    let scale = 1. + relief.clamp(-1., 1.) * (ratio - 1.) / (ratio + 1.);
    Gravel {
        d50: scale * mix(0.0187, 0.0472, t),
        d84: scale * mix(0.025, 0.089, t),
        d90: scale * mix(0.0273, 0.1047, t),
        grain_rms: scale * mix(0.004, 0.0142, t),
        form_rms: mix(0.0041, 0.012, t),
    }
}

/// Effective armour from the four transported dry stocks. This is a
/// closure, not a separately transported size distribution. Above the
/// coarsest sampled road the exposed clasts approach the coarse patch.
/// The bounded cubic has no abrupt derivative at the grading break.
#[inline]
pub fn surface(loose: [f64; 4]) -> Gravel {
    let mass = weighted(loose, BULK_DENSITY);
    let g = if mass > 0. {
        loose[0] * BULK_DENSITY[0] / mass
    } else {
        0.
    };
    let x = ((g - BEAR_COARSE_MASS) / (1. - BEAR_COARSE_MASS)).clamp(0., 1.);
    gravel(x * x * (3. - 2. * x), 0.)
}

/// Additional RMS height in metres of clasts above an otherwise smooth
/// bed. A monolayer of ellipsoids of thickness c projects 3/(2 rho c)
/// square metres per kg. Random overlap gives one minus Poisson void
/// probability. Thick patches saturate at the transported gravel share.
/// For independent areas add height variance, not height amplitude.
#[inline]
pub fn roughness(patch: Gravel, loose: [f64; 4], compaction: f64) -> f64 {
    if loose[0] <= 0. || patch.d50 <= 0. {
        return 0.;
    }
    let h = total(loose);
    let tau = 1.5 * h * BULK_DENSITY[0] / (QUARTZ_DENSITY * CB * patch.d50);
    let cover = (loose[0] / h) * (-(-tau).exp_m1());
    patch.grain_rms * (1. - PACKING[0] * compaction.clamp(0., 1.)) * cover.sqrt()
}

/// Full principal diameters of an equivalent ellipsoid in metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clast {
    pub length: f64,
    pub width: f64,
    pub thickness: f64,
}

impl Clast {
    pub fn volume(self) -> f64 {
        self.projected_area() * (2. / 3.) * self.thickness
    }
    pub fn projected_area(self) -> f64 {
        PI * 0.25 * self.length * self.width
    }
}

// Within each Zingg class use the same fractional position in each
// interval. Its unique value follows from the reported means and counts.
fn shape(width: f64, q: f64) -> Clast {
    let (wide, thick) = if q < 0.525 {
        (true, false)
    } else if q < 0.636 {
        (true, true)
    } else if q < 0.888 {
        (false, false)
    } else {
        (false, true)
    };
    let axis = |mean: f64, upper: f64, high: bool| {
        let cut = 2. / 3.;
        let rank = (mean - cut * upper) / (cut * (1. - upper) + (1. - cut) * upper);
        if high {
            mix(cut, 1., rank)
        } else {
            cut * rank
        }
    };
    Clast {
        length: width / axis(0.70, 0.636, wide),
        width,
        thickness: width * axis(CB, 0.223, thick),
    }
}

// Log-linear interpolation within the measured count interval. Winsorize
// outside it, rather than extending an unobserved tail to arbitrarily big
// obstacles. The ranks apply to counts, never to volumes.
fn quantile(q: f64, points: &[(f64, f64)]) -> f64 {
    for pair in points.windows(2) {
        let [(p, a), (r, b)] = [pair[0], pair[1]];
        if q <= p {
            return a;
        }
        if q < r {
            return a * (b / a).powf((q - p) / (r - p));
        }
    }
    points[points.len() - 1].1
}

/// River Lune, Buffin-Bélanger et al. 2006 Table 1, DOI 10.1029/2005WR004070.
/// Supply two independent uniform ranks. Each call represents one clast.
pub fn lune(size_q: f64, shape_q: f64) -> Clast {
    let b = quantile(
        size_q,
        &[
            (0.05, 0.008),
            (0.16, 0.010),
            (0.5, 0.017),
            (0.84, 0.033),
            (0.95, 0.057),
        ],
    );
    shape(b, shape_q)
}

impl Gravel {
    /// Local surface widths with the Lune shape prior. Only D50, D84
    /// and D90 were reported on these patches. Use the Lune lower tail
    /// relative to D50 and hold the coarsest tenth at D90.
    pub fn clast(self, size_q: f64, shape_q: f64) -> Clast {
        let b = quantile(
            size_q,
            &[
                (0.05, self.d50 * 8. / 17.),
                (0.16, self.d50 * 10. / 17.),
                (0.5, self.d50),
                (0.84, self.d84),
                (0.90, self.d90),
            ],
        );
        shape(b, shape_q)
    }
}
