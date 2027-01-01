//! The race in a world: it lies on the water of the ground, takes what turning
//! blades and other bodies did to the water in a tick, and hands on what its own
//! cells no longer hold. Nothing in the tick needs to know how the race moves, so it
//! does that beside the ticks, and each hands on what the one before has stirred.
use crate::whitewater::{
    beside::Beside,
    block::Block,
    cells::{AREA, SIDE},
    churn::Churn,
    leap::Thrown,
    race::{Over, Race},
    solid::{Placed, Solid},
    spinner::Spinner,
};
use oxel_ground::{
    CELL, Ground, Location,
    foam::sizes,
    systems::{Froth, ground::Jet},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Instant,
};

/// Force in N under which a push wakes no water, by assumption.
const LEAST: f64 = 6.;

/// Density of water, kg/m³.
pub const RHO: f64 = 1000.;

/// Something with blades, as it stood at the start of the tick.
#[derive(Clone, Debug)]
pub struct Screw {
    pub hub: Location,
    /// Its own `hub` does not count.
    pub blades: Spinner,
    /// Gas that left through the hub in the tick, m³, and the radius of the
    /// opening.
    pub gas: f64,
    pub opening: f64,
}
/// Any other push on the water: an impulse in N s, evenly along a line that
/// moves at this velocity in m/s and stood here at the start of the tick.
#[derive(Clone, Copy, Debug)]
pub struct Push {
    pub from: Location,
    pub to: Location,
    pub velocity: [f64; 3],
    pub impulse: [f64; 3],
}
/// All that stirred the water in a tick, and what stands in its way. Bodies wake no
/// water.
#[derive(Clone, Debug, Default)]
pub struct Work {
    /// Hull pressure and spray already transferred to the water.
    pub contact: Arc<crate::whitewater::HullContact>,
    pub screws: Vec<Screw>,
    pub pushes: Vec<Push>,
    pub solids: Vec<Solid>,
}

/// What a renderer gets: a square of fine water and where it lies.
#[derive(Clone, Debug)]
pub struct Shown {
    /// Middle of its lowest cell, at the height of the water there.
    pub at: Location,
    pub water: Arc<Churn>,
    /// No two pictures have the same one.
    pub stamp: u64,
}
static PICTURES: AtomicU64 = AtomicU64::new(0);

/// What moves beside the ticks.
struct Moving {
    race: Race,
    /// Buffers of pictures, so that no tick has to ask for new ones.
    pictures: Vec<Arc<Churn>>,
    shown: Option<Shown>,
}
/// Stirred water of a world.
pub struct Stirred {
    moving: Beside<Moving>,
    /// Its coordinates count from the corner of this cell.
    origin: Location,
    /// Impulse that whirls on in deep water, N s.
    pub deep: [f64; 3],
    /// Air that went on with it, m³.
    pub air: f64,
    /// Throws so far.
    throws: u32,
    shown: Option<Shown>,
}
impl Default for Stirred {
    fn default() -> Self {
        Self::new()
    }
}

impl Stirred {
    pub fn new() -> Self {
        Self {
            // A tile is four cells of the ground wide.
            moving: Beside::new(Moving {
                race: Race::new(0.5 * CELL),
                pictures: vec![],
                shown: None,
            }),
            origin: Location::ZERO,
            deep: [0.; 3],
            air: 0.,
            throws: 0,
            shown: None,
        }
    }
    /// The water as the last tick left it. It waits until all has moved.
    pub fn race(&mut self) -> &Race {
        &self.moving.here().race
    }
    /// How many tiles may stay on after the next step. Surplus tiles
    /// deliver their water, foam and impulse as at any other end.
    pub fn keep(&mut self, tiles: usize) {
        self.moving.here().race.limit = tiles.clamp(1, crate::whitewater::race::MOST);
    }
    /// Where the coordinates of the race count from.
    pub fn origin(&self) -> Location {
        self.origin
    }
    /// The square to draw, if anything moves.
    pub fn shown(&self) -> Option<&Shown> {
        self.shown.as_ref()
    }
    /// Forgets all water, when its owner is put somewhere else.
    pub fn clear(&mut self) {
        *self = Self {
            deep: self.deep,
            air: self.air,
            throws: self.throws,
            ..Self::new()
        };
    }
    /// Close the race when its owner moves out of detail. Give the tiles
    /// back as at their normal end. Spray still waiting here stays in the
    /// water, carrying its horizontal impulse into the deep.
    pub fn finish(&mut self, ground: &mut dyn Ground, base: Location) {
        let race = &mut self.moving.here().race;
        race.water.end(&race.water.map.live.clone());
        for t in race.take_thrown() {
            for k in [0, 2] {
                self.deep[k] += t.velocity[k] * t.volume * RHO;
            }
        }
        let over = race.take_over();
        self.hand_on(over, ground, self.origin.relative_to(base));
        self.clear();
    }
    /// Hands on what the last tick has stirred, and lets the water move on by `dt`
    /// seconds. `ground` counts in metres from `base`, and `wave` tells how much higher
    /// the water stands at a place than the ground and its waves know.
    pub fn follow(
        &mut self,
        ground: &mut dyn Ground,
        base: Location,
        dt: f64,
        wave: &dyn Fn(Location) -> f64,
        work: &Work,
    ) {
        let moving = self.moving.here();
        self.shown = moving.shown.take();
        let (over, rests) = (moving.race.take_over(), moving.race.rests());
        let thrown = moving.race.take_thrown();
        self.hand_on(over, ground, self.origin.relative_to(base));
        self.throw(thrown, ground, base, wave);
        // Still blades and legs wake nobody.
        let turns = |s: &&Screw| {
            s.gas > 0.
                || s.blades
                    .sections
                    .iter()
                    .any(|s| s.force[0].hypot(s.force[1]) > 1e-4)
        };
        let screws: Vec<&Screw> = work.screws.iter().filter(turns).collect();
        let pushes: Vec<&Push> = work
            .pushes
            .iter()
            .filter(|p| p.impulse.iter().any(|j| j.abs() > LEAST * dt))
            .collect();
        if rests {
            let Some(first) = screws
                .iter()
                .map(|s| s.hub)
                .chain(pushes.iter().map(|p| p.from))
                .next()
            else {
                return;
            };
            self.origin = Location {
                local: [0.; 3],
                ..first
            };
        }
        let origin = self.origin;
        let shift = origin.relative_to(base);
        // Height of the water over `base`.
        let level = |at: Location| -> f64 {
            let [x, _, z] = at.relative_to(origin);
            let s = ground.sample(x + shift[0], z + shift[2]);
            let runs = ground.wave(x + shift[0], z + shift[2]).height;
            s.height + s.water_depth + runs + wave(at)
        };
        // A place in the coordinates of the race: up from the water there.
        let from_surface = |at: Location| -> [f64; 3] {
            let [x, _, z] = at.relative_to(origin);
            [x, at.local[1] - base.local[1] - level(at), z]
        };
        let screws: Vec<Screw> = screws
            .into_iter()
            .map(|s| Screw {
                blades: Spinner {
                    hub: from_surface(s.hub),
                    ..s.blades.clone()
                },
                ..*s
            })
            .collect();
        let pushes: Vec<([[f64; 3]; 2], Push)> = pushes
            .into_iter()
            .map(|p| ([p.from, p.to].map(from_surface), *p))
            .collect();
        // All tiles of the tick come now, while their bed can be read.
        let water = &mut self.moving.here().race.water;
        for screw in &screws {
            screw.blades.wake(water, 0., dt);
        }
        for (ends, push) in &pushes {
            for ([x, _, z], t) in ends.iter().flat_map(|end| [(*end, 0.), (*end, dt)]) {
                water.wake(
                    x + push.velocity[0] * t,
                    z + push.velocity[2] * t,
                    2. * water.cell,
                );
            }
        }
        water.dig(&|x, z| ground.sample(x + shift[0], z + shift[2]).water_depth);
        let solids: Vec<Placed<'_>> = work
            .solids
            .iter()
            .map(|s| {
                let [x, _, z] = s.at.relative_to(origin);
                Placed::new([x, s.at.local[1] - base.local[1], z], s)
            })
            .collect();
        let (cell, half) = (water.cell, 0.5 * water.width());
        water.cover(|corner| {
            let middle = corner.map(|v| v + half);
            let near: Vec<_> = solids.iter().filter(|s| s.near(middle, half)).collect();
            if near.is_empty() {
                return None;
            }
            // One level for a tile: over its half metre waves are flat beside a cell.
            let level = level(origin.translated([middle[0], 0., middle[1]]));
            Some(std::array::from_fn::<f64, AREA, _>(|i| {
                let at = [i % SIDE, i / SIDE].map(|i| (i as f64 + 0.5) * cell);
                let at = [corner[0] + at[0], corner[1] + at[1]];
                near.iter()
                    .filter_map(|s| s.low(at))
                    .fold(0., |deep, low| f64::max(deep, level - low))
            }))
        });
        self.moving.send(move |moving| {
            let around: Vec<[f64; 2]> = screws
                .iter()
                .map(|s| s.blades.hub)
                .chain(pushes.iter().map(|p| p.0[1]))
                .map(|[x, _, z]| [x, z])
                .collect();
            moving.race.advance(dt, &around, |block, from, to| {
                screws.iter().for_each(|s| s.stir(block, dt, from, to));
                pushes
                    .iter()
                    .for_each(|(ends, push)| push.stir(*ends, block, dt, from, to));
            });
            let begin = Instant::now();
            moving.picture(origin, &around);
            moving.race.spent[1] += begin.elapsed().as_secs_f64();
        });
    }
    /// What flew off the race goes into the air.
    fn throw(
        &mut self,
        all: Vec<Thrown>,
        ground: &mut dyn Ground,
        base: Location,
        wave: &dyn Fn(Location) -> f64,
    ) {
        /// Thickness of such a sheet, and its length at most, m, by eye.
        const THICK: f64 = 0.012;
        const LONG: f64 = 0.5;
        for t in all {
            let at = self.origin.translated([t.at[0], 0., t.at[1]]);
            let [x, _, z] = at.relative_to(base);
            let s = ground.sample(x, z);
            let runs = ground.wave(x, z).height;
            let place = [
                x,
                s.height + s.water_depth + runs + wave(at) + t.high.max(0.),
                z,
            ];
            let [u, up, w] = t.velocity;
            let (ahead, fast) = (u.hypot(w), u.hypot(w).hypot(up));
            // Its edge lies across the way it goes.
            let edge = if ahead > 1e-3 * fast {
                [-w / ahead * t.wide, 0., u / ahead * t.wide]
            } else {
                [t.wide, 0., 0.]
            };
            let thick = THICK.max(t.volume / (t.wide * LONG));
            self.throws = self.throws.wrapping_add(1);
            let taken = ground.peel(&Jet {
                at: place,
                edge,
                velocity: t.velocity,
                volume: t.volume,
                thick,
                from: place,
                // As long as so much water needs to leave that edge.
                dt: t.volume / (t.wide * thick * fast),
                seed: self.throws,
                ..Jet::default()
            });
            // It gives its momentum back where it lands. The deep has it meanwhile.
            // Its way up came from the pressure, which nobody counts.
            for k in [0, 2] {
                self.deep[k] += t.velocity[k] * t.volume * RHO - taken[k];
            }
        }
    }
    /// Foam and air that the cells gave up lie on the water of the place from now
    /// on. Their impulse goes into the current of the pool, or, above deep water,
    /// stays in the account here.
    fn hand_on(&mut self, all: Vec<Over>, ground: &mut dyn Ground, shift: [f64; 3]) {
        for over in all {
            self.air += over.air.iter().sum::<f64>();
            let at = [over.at[0] + shift[0], 0., over.at[1] + shift[2]];
            let share = shallow(ground.sample(at[0], at[2]).water_depth);
            // The current takes along what it was pushed with, and eddies the rest.
            let swirl = over.swirl.map(|s| s * (1. - share));
            let mut air = sizes(over.air[1]);
            air[0] += over.air[0];
            ground.froth(
                at,
                at,
                0.,
                Froth {
                    foam: over.foam,
                    came: over.came,
                    air,
                    depth: over.depth,
                    swirl,
                },
            );
            if over.impulse == [0.; 3] {
                continue;
            }
            let impulse = over.impulse.map(|j| j * RHO);
            let mut taken = [0.; 3];
            if share > 0. {
                taken = ground.stir(at, [impulse[0] * share, 0., impulse[2] * share]);
            }
            for k in 0..3 {
                self.deep[k] += impulse[k] - taken[k];
            }
        }
    }
}

impl Screw {
    /// What it does from one share of a tick to another. The hub of its blades counts.
    fn stir(&self, block: &mut Block, dt: f64, from: f64, to: f64) {
        let blades = &self.blades;
        blades.lay(block, from * dt, to * dt);
        let at = |t: f64| -> [f64; 3] {
            std::array::from_fn(|k| {
                blades.hub[k] + blades.velocity[k] * t * dt - blades.axis[k] * 2. * self.opening
            })
        };
        // Above the water it goes into the air.
        if self.gas > 0. && at(0.5 * (from + to))[1] < 0. {
            block.vent(at(from), at(to), self.opening, 0, self.gas * (to - from));
        }
    }
}
impl Push {
    /// The same for a push between these ends.
    fn stir(&self, [a, b]: [[f64; 3]; 2], block: &mut Block, dt: f64, from: f64, to: f64) {
        let length = |v: [f64; 3]| v.iter().map(|v| v * v).sum::<f64>().sqrt();
        let parts = |long: f64| (long / (0.5 * block.cell)).ceil().max(1.);
        let across = parts(length(std::array::from_fn(|k| b[k] - a[k])));
        let along = parts(length(self.velocity) * (to - from) * dt);
        let at = |s: f64, t: f64| -> [f64; 3] {
            let t = (from + (to - from) * t) * dt;
            std::array::from_fn(|k| a[k] + (b[k] - a[k]) * s + self.velocity[k] * t)
        };
        let each = self
            .impulse
            .map(|j| j / RHO * (to - from) / (across * along));
        let points =
            (0..(across * along) as usize).map(|i| (i % across as usize, i / across as usize));
        let all: Vec<_> = points
            .map(|(i, j)| {
                (
                    at((i as f64 + 0.5) / across, (j as f64 + 0.5) / along),
                    each,
                )
            })
            .collect();
        block.push(&all);
    }
}

impl Moving {
    /// Draws the square around all water, with what stirs it inside.
    fn picture(&mut self, origin: Location, around: &[[f64; 2]]) {
        if self.race.rests() {
            return;
        }
        let water = &self.race.water;
        let places: Vec<[f64; 2]> = water
            .map
            .live
            .iter()
            .map(|&p| water.middle(p))
            .chain(around.iter().copied())
            .collect();
        // What stirs it stays clear of the rim, where the square fades.
        let half = 0.5 * crate::whitewater::churn::ACROSS as f64 * 0.25 * water.cell - 1.;
        let middle = std::array::from_fn(|k| {
            let ends = places
                .iter()
                .map(|p| p[k])
                .fold([f64::MAX, f64::MIN], |a, v| [a[0].min(v), a[1].max(v)]);
            around.iter().fold(0.5 * (ends[0] + ends[1]), |m, a| {
                m.clamp(a[k] - half, a[k] + half)
            })
        });
        // A buffer that no frame looks at any more.
        let free = self
            .pictures
            .iter()
            .position(|b| Arc::strong_count(b) == 1)
            .unwrap_or_else(|| {
                self.pictures.push(Arc::default());
                self.pictures.len() - 1
            });
        let mut water = self.pictures.swap_remove(free);
        let churn = Arc::get_mut(&mut water).expect("nobody else has it");
        self.race.draw(middle, churn);
        let [x, z] = churn.corner.map(|c| (c as f64 + 0.5) * churn.cell);
        self.pictures.push(water.clone());
        self.shown = Some(Shown {
            at: origin.translated([x, 0., z]),
            water,
            stamp: PICTURES.fetch_add(1, Relaxed),
        });
    }
}

/// Share of a push that the current of the pool takes, by depth in m. Its cells
/// know one velocity from the bed to the surface, and above deep water a race
/// whirls near the surface instead. No measurement stands behind the two depths
/// (1 m and 2.5 m); they are chosen as typical draft-scale depths.
fn shallow(depth: f64) -> f64 {
    let t = ((2.5 - depth) / (2.5 - 1.)).clamp(0., 1.);
    if depth <= 0.02 {
        0.
    } else {
        t * t * (3. - 2. * t)
    }
}
