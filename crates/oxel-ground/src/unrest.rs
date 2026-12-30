//! Why a tile is still worked out: for whoever asks what does not come to rest.
use crate::{Domain, Location};

/// What keeps the water of a tile awake.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Stirs {
    /// Something touched it.
    #[default]
    Touch,
    /// It runs as fast as in a wave that shows.
    Wave,
    /// It stands at the turn of a swing and leans enough to go on.
    Turn,
    /// It has no speed there, but its level has moved since it last had any.
    Level,
}

/// A tile that does not rest, see [`Domain::unrest`].
#[derive(Clone, Copy, Debug)]
pub struct Unrest {
    /// The middle of the tile, at the mean level of its water.
    pub at: Location,
    pub why: &'static str,
    /// Its deepest and its fastest water, m and m/s.
    pub depth: f64,
    pub speed: f64,
    /// Steepest fall of the surface between adjacent cells here, m/m.
    pub slope: f64,
    /// Cells of the solver.
    pub cells: usize,
}

impl Domain {
    /// Horizontal kinetic energy in the active water, in J. With a positive
    /// coast time, project each column under quadratic bed drag alone, holding
    /// its present depth and bed friction fixed. No change to the water.
    pub fn current_energy(&self, coast_s: f64) -> f64 {
        self.bed
            .map
            .patches
            .iter()
            .filter(|t| t.active && t.wet)
            .map(|t| {
                let sum = t
                    .data
                    .iter()
                    .map(|c| {
                        let w = &c.env.water;
                        let speed2 = w.vx * w.vx + w.vz * w.vz;
                        if w.depth <= 0. || speed2 == 0. {
                            return 0.;
                        }
                        let scale = if coast_s > 0. {
                            let drag = oxel_hydro::bed_drag(w.depth, c.env.roughness());
                            1. + coast_s * drag * speed2.sqrt() / w.depth
                        } else {
                            1.
                        };
                        w.depth * speed2 / scale.powi(2)
                    })
                    .sum::<f64>();
                0.5 * 1000. * t.area() * sum
            })
            .sum()
    }

    /// The tiles that have not come to rest, each with the first reason that holds. The
    /// water of those beside them runs as well, and for a second after.
    /// [`Diagnostics::dynamic_tiles`](crate::Diagnostics::dynamic_tiles) also counts
    /// those that did so in the last tick.
    pub fn unrest(&self) -> Vec<Unrest> {
        let walls = self.bed.map.site.corners();
        let inside =
            |t: &crate::atlas::Patch, i| walls.is_none_or(|w| crate::dynamics::within(w, t, i));
        let moves = |t: &&crate::atlas::Patch| {
            t.active && (t.awake > 0. || t.jostled || t.thermal || t.conducting || t.draining)
        };
        let of = |t: &crate::atlas::Patch| {
            let why = if t.jostled {
                "something moves in its water"
            } else if t.soil_active {
                "soil slides"
            } else if t.snow_active {
                "snow slides"
            } else if t.awake > 0. {
                match t.pace.stirs {
                    Stirs::Touch => "something touched it",
                    Stirs::Wave => "a wave or a current runs through",
                    Stirs::Turn => "a swing turns",
                    Stirs::Level => "its level moves",
                }
            } else if t.draining {
                "a film runs off"
            } else if t.thermal {
                "it thaws, freezes or soaks"
            } else {
                "snow warms or cools"
            };
            let wet = || t.data.iter().map(|c| &c.env).filter(|e| e.water.depth > 0.);
            let most = |of: fn(&oxel_hydro::Column) -> f64| wet().map(of).fold(0., f64::max);
            let level = wet().map(|e| e.head()).sum::<f64>() / (wet().count() as f64).max(1.);
            let half = 0.5 * crate::atlas::TILE;
            Unrest {
                at: Location::at_cell(t.key[0] * 16, t.key[1] * 16).translated([half, level, half]),
                why,
                depth: most(|e| e.water.depth),
                speed: most(|e| e.water.vx.hypot(e.water.vz)),
                slope: (0..t.data.len())
                    .filter(|&i| t.data[i].env.water.depth > 0. && inside(t, i))
                    .map(|i| crate::dynamics::falls(t, i, inside))
                    .fold(0., f64::max),
                cells: t.data.len(),
            }
        };
        self.bed.map.patches.iter().filter(moves).map(of).collect()
    }
}
