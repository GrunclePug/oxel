//! Metres from the lowest soil surface to the highest soil or open water.
//! The rectangle includes both ends. Callers include all contributing cell
//! centres. These bounds apply to the unedited generators, before snow.
use crate::maps::{
    lake as shore,
    noise::{hills, smooth},
};
use oxel_divide::{Divide, Scenario};

fn distance(lo: [f64; 2], hi: [f64; 2], at: [f64; 2]) -> f64 {
    let [x, z] = [0, 1].map(|i| at[i] - at[i].clamp(lo[i], hi[i]));
    x.hypot(z)
}

pub(super) fn lake(lo: [f64; 2], hi: [f64; 2]) -> [f64; 2] {
    if lo.into_iter().chain(hi).any(|v| v.abs() > 1e9) {
        // Avoid relying on sub-metre noise phases at large offsets. Land
        // rises at .012 beyond the hills, the river at only .35/36.
        let [x, z] = [0, 1].map(|i| lo[i].abs().max(hi[i].abs()));
        return [-7., 100. + 0.013 * x.hypot(z)];
    }
    let at = [0, 1].map(|i| (lo[i] + hi[i]) * 0.5);
    let radius = shore::from(at, lo);
    // The round join has gradient a convex blend of the two gradients.
    // Main shore: radial slope 1, angular derivative <= 157(.20+.21+.20).
    // Each noise axis has slope <= 3/size. Wobble and its fade together
    // cost <= 3 sqrt(2)(9/64+3/23+.7/7) + 12.7*1.5/42 < 2.04.
    let r = shore::from(at, [10., 150.]);
    let (s, spread) = if r > radius {
        let slope = 1.15_f64.max(1. + 96. / (r - radius));
        (shore::shore(at), radius * (slope + 2.04))
    } else {
        // At the polar singularity use reach >= 157*.79 and wobble >= -12.7.
        (0., f64::INFINITY)
    };
    let near = (-s - spread).max(0.);
    let far = (-s + spread).min(r + radius - 111.).max(0.);
    // Four octaves, amplitudes .5*.45^i and frequencies 2^i/260.
    let hill = hills(at, 260., 5);
    let rise = |t: f64, h: f64| {
        0.085 * t.min(15.)
            + 0.35 * smooth(12., 30., t)
            + smooth(45., 460., t) * (30. + 62. * h.clamp(-0.872, 0.872)).max(2.)
            + 0.012 * (t - 460.).max(0.)
    };
    // Relief adds [-.22,.22] + 1.1*(.6 ± .872) + fallen roots ± .68.
    let mut low = rise(near, hill - 0.029 * radius) - 1.21;
    if near == 0. {
        low = -6.25; // lake bed and ripples
    }
    // In the lake the first ripples start at two metres, where even the
    // shallow bed is already more than .05 m below the water.
    let mut high = rise(far, hill + 0.029 * radius)
        + 0.22 * smooth(14., 40., far)
        + 1.62 * smooth(20., 70., far)
        + 0.68 * smooth(62., 80., far);
    if lo[0] < -53. && hi[0] > -167. && hi[1] > 30. && lo[1] < 200. {
        high = high.max(0.24); // sandbar
    }
    let island = distance(lo, hi, shore::ISLAND) - 1.8;
    if island < 80. {
        // Both summits decrease with |r|. The rounded maximum adds <= .25.
        let r = island.max(0.);
        let top = 3.6 * (-(r / 22.).powi(2)).exp() + 3.875 * (-(r / 7.5).powi(2)).exp()
            - 0.1 * (r - 19.).max(0.);
        if top > high - 2. {
            high = high.max(top) + 0.25;
        }
    }
    if hi[1] >= 241. {
        // The bank can cut even outside the flood plain. Inside its 95 m
        // reach the floor adds <= .75 + .02*(95-6.5) to the step above.
        low = low.min(0.35 * ((lo[1] - 381.) / 36.).max(0.) - 1.5);
        if lo[0] < 175. && hi[0] > -175. {
            high = high.max(0.35 * ((hi[1] - 381.) / 36. + 2.).max(0.) + 2.52);
        }
    }
    if hi[1] > shore::END - 80. && lo[1] < 6. && lo[0] < 58. && hi[0] > -58. {
        let climb = |z: f64| 0.052 * (-(z.max(shore::END) + 26.)).max(0.);
        low = low.min(shore::QUAY + climb(hi[1]) - 0.26 - 0.095 - 0.32);
        high = high.max(shore::QUAY + climb(lo[1]));
    }
    if lo[0] >= -15.2 && hi[0] <= 15.2 && lo[1] >= -24.6 && hi[1] <= 0.2 {
        [low, high] = [shore::QUAY; 2]; // fully graded yard
    }
    for (centre, reach, bottom, top) in [
        (shore::PAD, 34., 9., 9.),
        (shore::MEADOW, 34., 9., 9.),
        (shore::HOLLOW, shore::DAMP, 1.75, 1.85),
        (shore::CLEARING, 1.8 * shore::OPEN, 1.68, 1.92),
    ] {
        if distance(lo, hi, centre) < reach {
            low = low.min(bottom);
            high = high.max(top);
        }
    }
    if hi[1] >= -0.4 && lo[1] < 34. && hi[0] >= -9. && lo[0] < 22. {
        low = low.min(shore::QUAY - 27. / 8.).min(-1.9);
        high = high.max(shore::QUAY);
    }
    [low - 0.05 - 1e-5, high + 1e-5] // worn paths and roundoff
}

// Survey layout in oxel-divide/data/README.md, with outward-rounded post
// extrema for boxes too large to inspect the individual interpolation stencils.
const DATA: &[u8] = include_bytes!("../../../../../crates/oxel-divide/data/relief.bin");
const GRIDS: [(usize, f64, f64, [f64; 2]); 5] = [
    (769, 1., 0.005, [-15., 56.]),
    (641, 4., 0.0125, [-46., 307.]),
    (513, 16., 0.05, [-85., 739.]),
    (513, 64., 0.075, [-276., 1691.]),
    (513, 256., 0.125, [-550., 2480.]),
];

fn survey(lo: [f64; 2], hi: [f64; 2]) -> [f64; 2] {
    let centre = [0., 16.2];
    let near = distance(lo, hi, centre);
    let [x, z] = [0, 1].map(|i| (lo[i] - centre[i]).abs().max((hi[i] - centre[i]).abs()));
    let far = x.hypot(z);
    let mut start = 0;
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for (n, pitch, unit, entire) in GRIDS {
        let radius = (n / 2) as f64 * pitch;
        if near <= 0.985 * radius {
            let index = |a: f64| (a / pitch + (n / 2) as f64).min((n - 1) as f64) as usize;
            let [xs, zs] = [0, 1].map(|i| {
                index(lo[i] - centre[i]).saturating_sub(1)..(index(hi[i] - centre[i]) + 3).min(n)
            });
            let [mut a, mut b] = entire;
            if xs.len() * zs.len() <= 256 {
                (a, b) = (f64::INFINITY, f64::NEG_INFINITY);
                for z in zs {
                    for x in xs.clone() {
                        let k = start + 2 * (x + z * n);
                        let h = f64::from(i16::from_le_bytes([DATA[k], DATA[k + 1]])) * unit;
                        a = a.min(h);
                        b = b.max(h);
                    }
                }
            }
            // Catmull-Rom's negative end weights sum to -t(1-t)/2.
            // Tensor product negative mass <= 2 * (1/8) * (9/8).
            low = low.min(a - 0.28125 * (b - a));
            high = high.max(b + 0.28125 * (b - a));
            if far < 0.855 * radius {
                return [low, high];
            }
        }
        start += 3 * n * n;
    }
    // Beyond the last ring: 320 ± 640 + [0,1380*1.025] ± (52+21+1.1).
    [low.min(-395.), high.max(2449.)]
}

pub(super) fn divide(lo: [f64; 2], hi: [f64; 2]) -> [f64; 2] {
    let [mut low, mut high] = survey(lo, hi);
    // The default graded road can reach 1.92 + .31 + 11 m from its
    // projection. Include four posts for each possible cubic segment.
    if lo[1] < 135. && hi[1] > -135. {
        let map = Divide::new(Scenario::ProvingGround, 42);
        let start = ((lo[1].max(-135.) - 13.23) / 8.).floor() as i32 - 1;
        let end = ((hi[1].min(135.) + 13.23) / 8.).floor() as i32 + 2;
        let (mut a, mut b) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut left, mut right) = (f64::INFINITY, f64::NEG_INFINITY);
        for i in start..=end {
            let [x, y] = map
                .track_at(f64::from(i) * 8.)
                .expect("interior track post");
            a = a.min(y);
            b = b.max(y);
            left = left.min(x - 0.27);
            right = right.max(x + 0.27);
        }
        // Undo sway at the posts and allow it again after interpolation.
        let reach = 13.23 + 0.27 + (right - left) / 8.;
        // The cut falls by at most .38 and the crown rises .06. The
        // rounded min and max err outwards by at most .025 each.
        if lo[0] <= right + reach && hi[0] >= left - reach {
            low = low.min(a - (b - a) / 8. - 0.38) - 0.025;
            high = high.max(b + (b - a) / 8. + 0.06) + 0.025;
        }
    }
    if lo[0] < 42. && hi[0] > -42. && lo[1] < 38. && hi[1] > -6. {
        // Terrace <= stage + .12 + .22 + .06 + .03. The shore clips
        // towards stage, the sill reaches .896 and the cutbank drops .61.
        low = low.min(0.455) - 0.61 - 0.083 - 0.038;
        high = high.max(0.896) + 0.03 + 0.083 + 0.038;
    }
    // Gravel height <= .012*(1.92+1.23) in the survey and .6 of that
    // on the road. Ungraded wheel paths can also remove .082 m.
    [low - 0.144, high + 0.062]
}

#[test]
fn survey_posts_fit_the_large_box_limits() {
    let mut start = 0;
    for (n, _, unit, [low, high]) in GRIDS {
        for &p in DATA[start..start + 2 * n * n].as_chunks::<2>().0 {
            let h = f64::from(i16::from_le_bytes(p)) * unit;
            assert!((low..=high).contains(&h));
        }
        start += 3 * n * n;
    }
    assert_eq!(start, DATA.len());
}

#[test]
fn bounds_enclose_generated_columns() {
    use oxel_ground::{CELL, Geology};
    let map = Divide::new(Scenario::ProvingGround, 42);
    // Cross the harbour cuts, island, sandbar, road, ford and pool sills,
    // then both ends of every chart fade and the procedural exterior.
    let sites = [
        [0., 0.],
        [56.5 * CELL, 16.2 + 2.53],
        shore::ISLAND,
        [-134., 122.],
        shore::MEADOW,
        shore::HOLLOW,
        shore::CLEARING,
        [shore::way(shore::END), shore::END],
        [-10., 381.],
        [6., 417.],
        [-48., 72.],
        [-20., -128.],
    ];
    let fades = GRIDS
        .into_iter()
        .flat_map(|(n, pitch, _, _)| [0.855, 0.985].map(|f| [f * (n / 2) as f64 * pitch, 16.2]));
    for site in sites.into_iter().chain(fades) {
        for i in 0..128 {
            let size = 1_i128 << (i % 11);
            let origin = [0, 1].map(|k| {
                let offset = if i < 11 {
                    0.
                } else {
                    (i * [37, 73][k] % 127) as f64 - 63.
                };
                ((site[k] + offset) / CELL).floor() as i128 - size / 2
            });
            let lo = origin.map(|v| (v as f64 + 0.5) * CELL);
            let hi = origin.map(|v| ((v + size - 1) as f64 + 0.5) * CELL);
            let ranges = [lake(lo, hi), divide(lo, hi)];
            for j in 0_i128..12 {
                let cell = [0, 1].map(|k| {
                    let part = if j < 4 {
                        10 * ((j >> k) & 1)
                    } else {
                        (j * [7, 5][k]) % 11
                    };
                    origin[k] + (size - 1) * part / 10
                });
                let at = cell.map(|v| (v as f64 + 0.5) * CELL);
                for ([low, high], c) in ranges
                    .into_iter()
                    .zip([shore::column(at), map.column(cell)])
                {
                    let top = c.height.max(c.water_level.unwrap_or(c.height));
                    assert!(
                        low <= c.height && top <= high,
                        "{at:?} in {lo:?}..{hi:?}: {}..{top} outside {low}..{high}",
                        c.height
                    );
                }
            }
        }
    }
}
