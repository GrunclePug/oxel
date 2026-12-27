//! How high free water stands between the middles of four cells.
//!
//! Its level goes on over the ground beside it. The mean of the water and of a wall next
//! to it would climb half that wall, and what is beside a leaf would show the bumps of
//! the bed on the water above them.

/// Depth of a film (m) up to which it does not count at the top of a wall, and from which
/// it does in full.
pub(crate) const FILM: [f64; 2] = [0.002, 0.006];

/// Depth of the water at the foot of a wall (m) from which that begins to count, and from
/// which it does in full.
const FOOT: [f64; 2] = [0.005, 0.02];

/// How far that water lies below a film, over the way there, from which there is a wall
/// between them, and from which there is one without doubt.
const WALL: [f64; 2] = [0.8, 1.6];

/// How far `x` has come from the first to the second, between 0 and 1 and without a kink.
pub(crate) fn ease(x: f64, [from, to]: [f64; 2]) -> f64 {
    let t = ((x - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Depth of a film (m) that is mere wet ground on any bank, and from which it is none.
const DAMP: [f64; 2] = [0., 2e-4];

/// How far the ground has to lie over the water beside it (m) to be a bank without doubt.
const BANK: f64 = 0.002;

/// By what share a film of so many metres is mere wet ground, with water `foot` deep beside
/// it whose level lies `below` its bed, `way` metres from there. If it counted, the surface
/// of that water would climb to reach it.
pub(crate) fn tops_a_wall(film: f64, foot: f64, below: f64, way: f64) -> f64 {
    if film >= FILM[1] || foot <= FOOT[0] || below <= 0. {
        return 0.;
    }
    let bank = (1. - ease(film, DAMP)) * ease(below, [0., BANK]);
    let wall = (1. - ease(film, FILM)) * ease(below / way, WALL);
    ease(foot, FOOT) * bank.max(wall)
}

/// By what share water of one depth counts beside that of another. The first drops in a dry
/// cell change nothing, and a sheet as thin as the other counts in full.
fn weighs(depth: f64, other: f64) -> f64 {
    if depth > 0. && other > 0. {
        ease(depth, [0., other.min(FILM[1])])
    } else {
        0.
    }
}

/// The water in one of the four cells.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Corner {
    /// Top of the ground where the corner lies, m.
    pub bed: f64,
    /// Top of the water over the whole cell. Of no meaning where that is dry.
    pub level: f64,
    pub depth: f64,
}

impl Corner {
    /// By what share this water goes on into that of a place so many metres away. None
    /// where it is dry, or a mere film at the top of a wall with that place at its foot.
    fn joins(&self, place: &Self, way: f64) -> f64 {
        if self.depth <= 0. {
            return 0.;
        }
        1. - tops_a_wall(self.depth, place.depth, self.bed - place.level, way)
    }
}

/// How much water falls from one side of a place to the other, from metre to metre. Each
/// side comes with the way there. One without water of its own measures the height of the
/// bank and not that of the surface, and between a wall and its foot nothing leans. Next to
/// so little water that it hardly counts, the surface hardly leans.
pub(crate) fn falls(here: &Corner, [before, after]: [(Corner, f64); 2]) -> f64 {
    let [a, b] = [&before, &after]
        .map(|(c, way)| weighs(c.depth, here.depth) * c.joins(here, *way) * here.joins(c, *way));
    let across = a * before.1 + b * after.1;
    if across > 0. {
        let fall = a * (before.0.level - here.level) + b * (here.level - after.0.level);
        a.max(b) * fall / across
    } else {
        0.
    }
}

/// Depth of the water at a place, and what each corner says of its surface, so that one
/// can tell its slope. `shares` are those of the corners in the place, one in all, and
/// `pitch` is the way from one to the next, m.
pub(crate) fn level_between(
    corners: &[Corner; 4],
    shares: [f64; 4],
    pitch: f64,
) -> (f64, [f64; 4]) {
    if corners.iter().all(|c| c.depth <= 0.) {
        return (0., corners.map(|c| c.bed));
    }
    let counts = corners.map(|c| {
        let joins = |foot: &Corner| c.joins(foot, pitch);
        corners.iter().map(joins).fold(1., f64::min)
    });
    let deepest = corners.iter().fold(0., |d: f64, c| d.max(c.depth));
    let (mut wet, mut near, mut any, mut all) = (0., 0., 0., 0.);
    for ((c, share), count) in corners.iter().zip(shares).zip(counts) {
        let weight = count * weighs(c.depth, deepest);
        if weight > 0. {
            wet += weight * share;
            near += weight * share * c.level;
            any += weight;
            all += weight * c.level;
        }
    }
    if any == 0. {
        return (0., corners.map(|c| c.bed));
    }
    let level = if wet > 0. { near / wet } else { all / any };
    let tops = std::array::from_fn(|k| {
        let (c, count) = (&corners[k], counts[k]);
        if count == 1. {
            return c.level;
        }
        // On lower ground that is still dry the water thins out.
        let without = c.bed.min(level);
        if count > 0. {
            without + count * (c.level - without)
        } else {
            without
        }
    });
    let mean = |v: [f64; 4]| v.iter().zip(shares).map(|(v, s)| v * s).sum::<f64>();
    // Of the differences, so that a level far above the datum keeps its last digits.
    let deep = mean(std::array::from_fn(|k| tops[k] - corners[k].bed));
    (if wet > 0. { deep.max(0.) } else { 0. }, tops)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WALL: [Corner; 4] = {
        let pool = Corner {
            bed: -2.,
            level: 0.,
            depth: 2.,
        };
        let wall = Corner {
            bed: 1.,
            level: 1.,
            depth: 0.,
        };
        [pool, wall, pool, wall]
    };
    fn shares(x: f64) -> [f64; 4] {
        [0.5 * (1. - x), 0.5 * x, 0.5 * (1. - x), 0.5 * x]
    }

    #[test]
    fn water_does_not_climb_a_wall() {
        for i in 0..=20 {
            let x = f64::from(i) / 20.;
            let (deep, tops) = level_between(&WALL, shares(x), 0.14);
            let ground = -2. + 3. * x;
            assert!((deep - (-ground).max(0.)).abs() < 1e-12, "{deep} m at {x}");
            assert_eq!(tops, [0.; 4]);
        }
    }
    /// Rain on top of the wall does not lift the water at its foot, and as it gets deeper
    /// than a film nothing leaps.
    #[test]
    fn water_does_not_climb_to_a_film_on_a_wall() {
        let at = |film: f64, x: f64| {
            let mut wall = WALL;
            for c in wall.iter_mut().filter(|c| c.depth == 0.) {
                (c.level, c.depth) = (1. + film, film);
            }
            level_between(&wall, shares(x), 0.14).0
        };
        for x in (0..=20).map(|i| f64::from(i) / 20.) {
            let dry = (2. - 3. * x).max(0.);
            assert!(
                (at(2e-4, x) - dry).abs() < 1e-12,
                "{} m at {x}",
                at(2e-4, x)
            );
            let depths = (0..=60).map(|i| at(1e-4 * f64::from(i), x));
            let depths: Vec<_> = depths.collect();
            assert!(
                depths.windows(2).all(|d| (d[1] - d[0]).abs() < 0.08),
                "{x}: {depths:.3?}"
            );
        }
    }
    /// However thin it is: a few atoms of water on the wall once tilted the lake below.
    #[test]
    fn a_film_on_a_wall_does_not_tilt_the_water_below() {
        let [lake, wall] = [WALL[0], WALL[1]];
        let film = |depth: f64| Corner {
            level: wall.bed + depth,
            depth,
            ..wall
        };
        for depth in [0., 1e-11, 1e-3] {
            for sides in [[lake, film(depth)], [film(depth), lake]] {
                assert_eq!(falls(&lake, sides.map(|c| (c, 0.14))), 0., "{depth} m");
                // Nor does the lake tilt the film.
                assert_eq!(falls(&film(depth), sides.map(|c| (c, 0.14))), 0.);
            }
        }
        // Water that runs over the wall is one with that at its foot.
        assert!(falls(&lake, [(film(0.1), 0.14), (lake, 0.14)]) > 3.);
        let up = |level: f64| Corner {
            bed: -1.,
            level,
            depth: 1. + level,
        };
        let sides = [(up(0.02), 0.14), (up(-0.04), 0.28)];
        assert!((falls(&up(0.), sides) - 0.06 / 0.42).abs() < 1e-12);
    }
    /// A few atoms of water on a gentle bank change nothing either, and more of it comes to
    /// count without a leap.
    #[test]
    fn a_damp_bank_does_not_lift_the_lake() {
        let at = |film: f64| {
            let lake = Corner {
                bed: -0.1,
                level: 0.,
                depth: 0.1,
            };
            let bank = Corner {
                bed: 0.05,
                level: 0.05 + film,
                depth: film,
            };
            level_between(&[lake, bank, lake, bank], shares(0.5), 0.14).0
        };
        assert!((at(0.) - 0.025).abs() < 1e-12);
        assert!((at(1e-9) - at(0.)).abs() < 1e-6, "{} m", at(1e-9));
        let grows: Vec<_> = (0..=40).map(|i| at(1e-5 * f64::from(i))).collect();
        assert!(
            grows.windows(2).all(|d| (d[1] - d[0]).abs() < 0.003),
            "{grows:.4?}"
        );
    }
    /// Nor do the first drops on low ground pull down the water between a pool and a wall.
    #[test]
    fn the_first_drops_beside_a_pool_change_nothing() {
        let floor = |depth: f64| Corner {
            bed: 0.,
            level: depth,
            depth,
        };
        let wall = Corner {
            bed: 1.,
            level: 1.,
            depth: 0.,
        };
        let at = |film: f64| {
            let corners = [floor(film), floor(0.5), wall, floor(0.5)];
            level_between(&corners, [0.25; 4], 0.14).0
        };
        assert!((at(1e-12) - at(0.)).abs() < 1e-9, "{} m", at(1e-12));
        let grows: Vec<_> = (0..=100).map(|i| at(1e-4 * f64::from(i))).collect();
        assert!(
            grows.windows(2).all(|d| (d[1] - d[0]).abs() < 0.002),
            "{grows:.4?}"
        );
        let leans = |film: f64| falls(&floor(0.1), [film, 0.].map(|d| (floor(d), 0.14)));
        assert!(leans(1e-9).abs() < 1e-6, "{}", leans(1e-9));
        // A sheet that runs down a slope leans as much as that, however thin it is.
        let sheet = |bed: f64| Corner {
            bed,
            level: bed + 1e-3,
            depth: 1e-3,
        };
        let down = falls(&sheet(0.), [0.028, -0.028].map(|bed| (sheet(bed), 0.14)));
        assert!((down - 0.2).abs() < 1e-12, "{down}");
    }
    #[test]
    fn a_front_thins_out_over_dry_ground() {
        let mut film = WALL;
        for c in &mut film {
            c.depth = c.depth.min(0.1);
            (c.bed, c.level) = (0., c.depth);
        }
        for i in 0..=20 {
            let x = f64::from(i) / 20.;
            assert!((level_between(&film, shares(x), 0.14).0 - 0.1 * (1. - x)).abs() < 1e-12);
        }
    }
    #[test]
    fn a_slope_of_water_goes_on_from_cell_to_cell() {
        let corners = [0., 0.01, 0.02, 0.03].map(|level| Corner {
            bed: -1.,
            level,
            depth: 1. + level,
        });
        let (deep, tops) = level_between(&corners, [0.25; 4], 0.14);
        assert!((deep - 1.015).abs() < 1e-12);
        assert_eq!(tops, corners.map(|c| c.level));
    }
}
