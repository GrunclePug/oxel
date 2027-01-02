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
}
