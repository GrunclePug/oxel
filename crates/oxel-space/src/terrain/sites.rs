//! Windows on the model that are measured as real ones were: a mountain range,
//! the mouth of a river, the edge of a shelf and the margin of a desert, found
//! by what made them.
use crate::terrain::fine;
use crate::terrain::globe::*;
use crate::terrain::measure::{self, Rows};
use crate::terrain::sphere::*;
use crate::terrain::store::Globe;
use crate::terrain::tile::{self, SIDE, World};
use rayon::prelude::*;

/// Cells along an edge of a window.
pub const WINDOW: usize = 1024;
/// Levels on the way from the globe to a window with cells of 38 m, and one more.
pub const LEVELS: [u8; 5] = [12, 14, 16, 18, 19];

/// One window of a level, row by row from the north.
pub struct View {
    pub level: u8,
    pub mean: Vec<f32>,
    pub flow: Vec<Flow>,
    corner: Id,
}
impl View {
    /// The place of a cell.
    pub fn place(&self, g: &Globe, k: usize) -> V3 {
        g.sphere.centre(Id {
            i: self.corner.i + (k % WINDOW) as i32,
            j: self.corner.j + (WINDOW - 1 - k / WINDOW) as i32,
            ..self.corner
        })
    }
}

/// The window of a level around a place.
pub fn view(w: &World, at: V3, level: u8) -> View {
    let size = WINDOW;
    let c = w.globe.sphere.cell(at, level);
    let side = SIDE as i32;
    let from = [c.i - size as i32 / 2, c.j - size as i32 / 2].map(|v| v.div_euclid(side) * side);
    let across = size.div_ceil(SIDE);
    let keys: Vec<tile::Key> = (0..across * across)
        .map(|k| {
            (
                level,
                c.face,
                from[0] / side + (k % across) as i32,
                from[1] / side + (k / across) as i32,
            )
        })
        .collect();
    w.ready(
        keys.iter().copied(),
        std::thread::available_parallelism().map_or(1, usize::from),
    );
    let tiles: Vec<_> = keys.iter().map(|k| w.tile(k.0, k.1, k.2, k.3)).collect();
    let mut z = vec![0.; size * size];
    let mut f = vec![Flow::default(); size * size];
    for y in 0..size {
        for x in 0..size {
            // Rows from the top, so that +j is up.
            let j = size - 1 - y;
            let t = &tiles[j / SIDE * across + x / SIDE];
            let k = j % SIDE * SIDE + x % SIDE;
            (z[y * size + x], f[y * size + x]) = (t.mean[k], t.flow[k]);
        }
    }
    View {
        level,
        mean: z,
        flow: f,
        corner: Id {
            i: from[0],
            j: from[1],
            ..c
        },
    }
}

/// Places worth a look, found by their causes.
fn starts(g: &Globe) -> [(&'static str, V3); 4] {
    let best = |score: &(dyn Fn(usize) -> f64 + Sync)| {
        let k = (0..g.len())
            .into_par_iter()
            .map(|k| (score(k), k))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .expect("a globe has cells")
            .1;
        g.sphere.centre(id_of(g.level, k))
    };
    let mountain = best(&|k| {
        let c = g.cause(k);
        if c.lift > 0.8 && (800. ..2500.).contains(&g.flow(k).z) {
            (c.rain * c.lift.min(2.)) as f64
        } else {
            0.
        }
    });
    // Moderate rivers on quiet, temperate coasts.
    let quiet = |k: usize| {
        g.cause(k).lift < 0.05
            && g.cause(k).warm > 5.
            && g.sphere.centre(id_of(g.level, k))[2].abs() < 0.8
    };
    let mouth = best(&|k| {
        let f = g.flow(k);
        let down = if f.to < 8 {
            g.sphere
                .neighbour(id_of(g.level, k), f.to as usize)
                .map_or(0., |m| g.flow(index(m)).z)
        } else {
            0.
        };
        if quiet(k) && f.z > 0. && down < 0. && f.area < 6e11 {
            f.area as f64
        } else {
            0.
        }
    });
    // Broad: 40 of 120 cells within 150 km lie on the shelf.
    let broad = |k: usize| {
        let on = |d: u8| {
            let line = std::iter::successors(Some(id_of(g.level, k)), move |&c| {
                g.sphere.neighbour(c, d as usize)
            });
            line.skip(1)
                .take(15)
                .filter(|&c| (-200. ..0.).contains(&g.flow(index(c)).z))
                .count()
        };
        (0..8).map(on).sum::<usize>() >= 40
    };
    let shelf = best(&|k| {
        let f = g.flow(k);
        if quiet(k) && (-1500. ..-140.).contains(&f.z) && f.area < 6e11 && broad(k) {
            f.area as f64
        } else {
            0.
        }
    });
    let desert = best(&|k| {
        let c = g.cause(k);
        if c.rain < 0.16 && c.inland > 500. && c.warm > 14. && (200. ..1500.).contains(&g.flow(k).z)
        {
            (c.fold * (1. - c.fold)) as f64 + 0.2 * (c.lift as f64).min(1.)
        } else {
            0.
        }
    });
    [
        ("mountain", mountain),
        ("mouth", mouth),
        ("shelf", shelf),
        ("desert", desert),
    ]
}

/// The windows of a site, coarse to fine, and the place in the middle of the last.
pub struct Site {
    pub name: &'static str,
    pub at: V3,
    pub views: Vec<View>,
}

/// Goes to a site: each window shows where the next one is worth it.
pub fn sites<'a>(w: &'a World, pick: &'a [&str]) -> impl Iterator<Item = Site> + 'a {
    let g = &*w.globe;
    starts(g)
        .into_iter()
        .filter(move |s| pick.is_empty() || pick.contains(&s.0))
        .map(move |(name, mut at)| {
            let views = LEVELS.map(|level| {
                let v = view(w, at, level);
                let sand = |k: usize| {
                    let p = v.place(g, k);
                    fine::blown(g.seed, p, g.cause(index(g.sphere.cell(p, g.level))).rain) as f32
                };
                if let Some(k) = aim(name, &v.mean, &v.flow, level, &sand) {
                    at = v.place(g, k);
                }
                v
            });
            Site {
                name,
                at,
                views: views.into(),
            }
        })
}

/// Measures a site as real sites were measured: a window of 39 km with cells
/// of 38 m, and one of 2 km with cells of 1 m.
pub fn rows(w: &World, site: &Site) -> Rows {
    let name = site.name;
    let wide = &site.views[3].mean[..];
    let side = 2000;
    let fine: Vec<f32> = fine::look(w, site.at, 1., side)
        .iter()
        .map(|s| s.column.height as f32)
        .collect();
    let fine = &fine[..];
    let h = pitch(18);
    let mut rows = measure::drainage(wide, WINDOW, h);
    let mut row = |n: &str, v: f64| rows.push((n.into(), v));
    let (slope, flat) = measure::slopes(wide, WINDOW, h);
    row("slope_median_30m", slope);
    row("flat_share_2deg_90m", flat);
    row("relief_5km_median", measure::relief(wide, WINDOW, h));
    // The nearest whole number of cells, brought to the wanted length.
    let dz = |z: &[f32], n: usize, h: f64, far: f64| {
        let lag = (far / h).round().max(1.) as usize;
        measure::base(z, n, h, lag).1 * (far / h / lag as f64).powf(0.7)
    };
    let [a, b, c, d, e] = [60., 240., 480., 960., 3840.].map(|l| dz(wide, WINDOW, h, l));
    row("rms_dz_L480m", c);
    row("rms_dz_L1920m", dz(wide, WINDOW, h, 1920.));
    row("hurst_60_240m", (b / a).log2() / 2.);
    row("hurst_1_4km", (e / d).log2() / 2.);
    let [one, eight, ten, many, most] =
        [1, 8, 16, 64, 128].map(|l| measure::base(fine, side, 1., l));
    row("slope_median_L1m", one.0);
    row("slope_median_L128m", most.0);
    row("rms_dz_L1m", one.1);
    row("rms_dz_L16m", ten.1);
    row("rms_dz_L128m", most.1);
    row("hurst_1_8m", (eight.1 / one.1).log2() / 3.);
    row("hurst_8_64m", (many.1 / eight.1).log2() / 3.);
    row("slope_keep_128_over_1", most.0 / one.0);
    row(
        "curvature_spread_L16m",
        measure::curvature(fine, side, 1., 16),
    );
    rows.into_iter()
        .map(|(n, v)| (format!("{name}/{n}"), v))
        .collect()
}

/// The next place to look at inside a view of 1024 cells, or None.
fn aim(name: &str, z: &[f32], f: &[Flow], level: u8, sand: &dyn Fn(usize) -> f32) -> Option<usize> {
    let near = match name {
        "mountain" if level < 16 => 300..724,
        "shelf" | "mouth" if level < 16 => 150..864,
        "desert" if level < 14 => 100..924,
        _ => 400..624,
    };
    let all = || {
        (0..1024 * 1024usize).filter(|k| near.contains(&(k % 1024)) && near.contains(&(k / 1024)))
    };
    let own = (pitch(level) as f32).powi(2);
    match name {
        // The most rugged square of 20 km near by,
        "mountain" if level < 16 => {
            let reach = (1e4 / pitch(level)) as usize;
            let relief = |k: usize| {
                let v = (0..81).map(|c| {
                    z[k - 4 * (reach / 4) * 1025
                        + (c / 9) * (reach / 4) * 1024
                        + (c % 9) * (reach / 4)]
                });
                let (lo, hi) = v.fold((f32::MAX, f32::MIN), |t, z| (t.0.min(z), t.1.max(z)));
                if lo > 0. { hi - lo } else { 0. }
            };
            all()
                .filter(|k| k % 4 == 0 && k / 1024 % 4 == 0)
                .max_by(|&a, &b| relief(a).total_cmp(&relief(b)))
        }
        // and there a middling valley half way up,
        "mountain" => {
            let (lo, hi) = all()
                .filter(|&k| z[k] > 0.)
                .fold((f32::MAX, f32::MIN), |t, k| (t.0.min(z[k]), t.1.max(z[k])));
            all()
                .filter(|&k| z[k] > 0. && f[k].area > 100. * own)
                .min_by(|&a, &b| {
                    (z[a] - 0.5 * (lo + hi))
                        .abs()
                        .total_cmp(&(z[b] - 0.5 * (lo + hi)).abs())
                })
        }
        // the largest river where its water meets the sea,
        "mouth" => {
            let sea = |k: usize| {
                let d = DIRS[f[k].to as usize & 7];
                f[k].to < 8 && z[k] > 0. && z[(k as i32 + d[0] - 1024 * d[1]) as usize] <= 0.
            };
            all()
                .filter(|&k| sea(k))
                .max_by(|&a, &b| f[a].area.total_cmp(&f[b].area))
        }
        // the shelf where it breaks off,
        "shelf" => all()
            .filter(|&k| (-600. ..-250.).contains(&z[k]))
            .max_by(|&a, &b| f[a].area.total_cmp(&f[b].area)),
        // or the place where mountains end and their rivers spread out: rough
        // on one side, smooth and sandy on the other, and all of it dry.
        _ => {
            let margin = |k: usize| -> f32 {
                let at =
                    |c: usize| (k / 1024 - 64 + 8 * (c / 16)) * 1024 + k % 1024 - 64 + 8 * (c % 16);
                let wet = (0..256)
                    .filter(|&c| f[at(c)].water > 0.05 * f[at(c)].area)
                    .count();
                if wet > 64 || (0..256).any(|c| z[at(c)] < 20.) {
                    return 0.;
                }
                let mut half = [[0f32; 2]; 4];
                for c in 0..256 {
                    let r = (z[at(c)] - z[at(c) + 4]).abs();
                    let blown = if c % 5 == 0 {
                        sand(at(c)) * 5. / 128.
                    } else {
                        0.
                    };
                    for side in [(c % 16 < 8) as usize, 2 + (c / 16 < 8) as usize] {
                        half[side] = [half[side][0] + r, half[side][1] + blown];
                    }
                }
                [(0, 1), (1, 0), (2, 3), (3, 2)]
                    .map(|(a, b)| (half[a][0] - 4. * half[b][0]).max(0.) * (0.1 + half[b][1]))
                    .into_iter()
                    .fold(0., f32::max)
            };
            all()
                .filter(|k| k % 8 == 0 && k / 1024 % 8 == 0)
                .map(|k| (k, margin(k)))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map(|v| v.0)
        }
    }
}
