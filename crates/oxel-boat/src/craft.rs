//! The boat in a world. It floats on the water of a [`oxel_ground::Domain`],
//! pushes it, and digs itself into its bed.
mod cruise;
#[path = "state.rs"]
pub mod state;

use crate::whitewater::HullContact;
use crate::{
    body::{Body, Six, Water, wrench},
    contact::Contact,
    designs, limbs,
    tuning::{Hull, MOST, Steps, Tuning},
    vessel::{Coat, Vessel},
    waves::Patch,
};
use glam::{DQuat, DVec2, DVec3};
use oxel_ground::{
    CELL, Ground, Guest, Jet, Location,
    foam::broken_under,
    swell,
    systems::{
        params::{Params, Tuned, Walk},
        skin::Skin,
    },
};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering::Relaxed},
};

/// What the player holds, each from -1 to 1.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Controls {
    /// Ahead or astern. At 0 the engines idle out of gear.
    pub throttle: f64,
    /// Turns the bow to port.
    pub wheel: f64,
    /// 1 lifts the propellers out of the water, for a beach.
    pub tilt: f64,
    /// Nobody is there to run the engines.
    pub off: bool,
}

/// Where the boat and its engines are at a moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    /// Centre of mass.
    pub at: Location,
    pub turn: DQuat,
    pub velocity: DVec3,
    pub spin: DVec3,
    /// Centre of mass in axes of the hull, from the keel at the stern.
    pub centre: DVec3,
    /// From port to starboard.
    pub legs: [Option<Leg>; MOST],
}
/// An outboard: how far its leg turns and tilts, and the angle its propeller
/// has turned by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Leg {
    pub steer: f64,
    pub tilt: f64,
    pub shaft: f64,
    /// Its pin and the hub of its propeller with the leg straight down, in axes of
    /// the hull.
    pub pivot: DVec3,
    pub hub: DVec3,
    /// 1 for a propeller that turns clockwise seen from behind, -1 for the other way.
    pub hand: f64,
}
impl Pose {
    /// A point of the hull in the world.
    pub fn place(&self, p: DVec3) -> Location {
        self.at
            .translated((self.turn * (p - self.centre)).to_array())
    }
    /// The pose at a share of the way to `next`, a tick later.
    pub fn between(&self, next: &Self, share: f64) -> Self {
        let mix = |a: DVec3, b: DVec3| a.lerp(b, share);
        let way = DVec3::from(next.at.relative_to(self.at));
        Self {
            at: self.at.translated((way * share).to_array()),
            turn: self.turn.slerp(next.turn, share),
            velocity: mix(self.velocity, next.velocity),
            spin: mix(self.spin, next.spin),
            centre: mix(self.centre, next.centre),
            legs: std::array::from_fn(|i| {
                let b = next.legs[i]?;
                let a = self.legs[i].unwrap_or(b);
                let mix = |a: f64, b: f64| a + (b - a) * share;
                // Shafts turn by more than half a turn in a tick, never by less.
                Some(Leg {
                    steer: mix(a.steer, b.steer),
                    tilt: mix(a.tilt, b.tilt),
                    shaft: mix(a.shaft, b.shaft),
                    ..b
                })
            }),
        }
    }
}

/// For the instruments.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gauges {
    /// Over ground, ahead, m/s.
    pub speed: f64,
    /// Mean of the engines, turns a minute.
    pub rpm: f64,
    /// The most that their controller allows, turns a minute.
    pub limit: f64,
    /// 1 ahead, -1 astern and 0 for out of gear.
    pub gear: f64,
    /// The load stopped an engine. It starts again out of gear.
    pub stalled: bool,
    /// Bow up and port side up, degrees.
    pub trim: f64,
    pub heel: f64,
    pub draught: f64,
    /// Under the keel, or under an engine that hangs lower, m.
    pub clearance: f64,
    /// How far the engines are tilted up, or kicked up by the ground, degrees.
    pub tilt: f64,
    /// Share of the propellers that runs in air.
    pub air: f64,
    /// The bed bears some of the weight.
    pub aground: bool,
    /// Water aboard, m3, and fuel burnt in all, kg.
    pub aboard: f64,
    pub fuel: f64,
}

/// A propeller for whoever follows the water behind it: plain data of the last
/// tick. Before that tick, it stood at `turn - spin * dt` and `hub - velocity * dt`.
#[derive(Clone, Debug)]
pub struct Blades {
    pub hub: Location,
    /// Way of the thrust ahead, and where blade 0 stands at turn 0.
    pub axis: DVec3,
    pub up: DVec3,
    /// Angle and mean speed about the axis, right-handed, rad and rad/s.
    pub turn: f64,
    pub spin: f64,
    /// Seen from behind, blades of hand 1 push ahead when they turn clockwise,
    /// those of -1 the other way.
    pub hand: f64,
    pub count: usize,
    pub radius: f64,
    pub hub_radius: f64,
    /// Of the hub over the ground, m/s.
    pub velocity: DVec3,
    pub sections: Vec<Section>,
    /// Gas that left through the hub, m³ in the tick at the pressure there.
    pub exhaust: f64,
    /// Share of the blades whose back is open to the air.
    pub air: f64,
}
/// A blade at one radius.
#[derive(Clone, Copy, Debug)]
pub struct Section {
    pub r: f64,
    /// Length of blade that it stands for, m.
    pub dr: f64,
    pub chord: f64,
    /// Angle of the chord to the disc, rad.
    pub pitch: f64,
    /// Largest thickness and camber over the chord.
    pub thick: f64,
    pub camber: f64,
    /// How far its middle lies behind the line of the blade, m.
    pub skew: f64,
    /// What the water gave one blade over the tick, N s per metre: along the
    /// axis, and against the turning.
    pub load: [f64; 2],
}

/// A square of waves around the boat. They add to those of the world, which go on
/// where it ends.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Wake {
    /// The wet bottom and the spray leaving it in this same tick.
    pub contact: Arc<HullContact>,
    /// Middle of the lowest cell. The heights are over still water.
    pub at: Location,
    pub cell: f64,
    /// Cells along a side.
    pub side: usize,
    /// The pattern travels along with the boat, m/s.
    pub drift: DVec2,
    /// Height in m, along X first.
    pub cells: Arc<Vec<f32>>,
    /// No two pictures of any boat have the same one.
    pub stamp: u64,
}
static PICTURES: AtomicU64 = AtomicU64::new(0);

const SIDE: usize = 128;
/// Cells of its square of waves, which are those of the waves of the world.
const FINE: f64 = swell::CELLS[0];
/// Cells of the ground between two places where its coordinates may begin, so that
/// the cells of both waves lie on each other, and those that a change of the origin
/// takes, so that no wave moves in memory.
const LATTICE: i128 = 5;
const WINDOW: i128 = 1280;
/// Where the names of boats begin among all that the ground meets: "boat".
const DOCK: u64 = 0x626f_6174 << 32;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Default)]
struct Gather {
    edge: crate::whitewater::Strip,
    volume: f64,
    carried: DVec3,
    thick_time: f64,
}

/// A boat in a world. Set `controls` before each tick.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct Boat {
    pub controls: Controls,
    pub vessel: Vessel,
    tuning: Tuned<Tuning>,
    detail: Tuned<cruise::Detail>,
    distance: f64,
    cruising: Option<cruise::Course>,
    /// Gauge reading and time left while the new local wave field forms.
    soundings: Option<(f64, f64)>,
    /// What of it is built into the vessel.
    seen: u64,
    /// Its coordinates count from here.
    origin: Location,
    shafts: Vec<f64>,
    clearance: f64,
    fuel: f64,
    /// Seconds without anything that moves. At rest it costs a look at the
    /// water around it.
    still: f64,
    calm: [f64; 5],
    /// While it rests, the world has all of its waves.
    left: bool,
    pushed: Six,
    /// Impulse that whirls on in deep water, N s.
    deep: DVec3,
    /// Sheets of spray so far.
    thrown: u32,
    /// Times at which it may have thrown some.
    step: u32,
    /// Time since the last of them, s, and what left each station to port and to
    /// starboard since then, m3.
    gathers: f64,
    gathered: Vec<[Gather; 2]>,
    picture: Option<Wake>,
    contact: Contact,
    /// Energy that each line across the hull has torn out of the flow since it last
    /// left foam, J, and how long ago that was, s. Then that of each drive in this
    /// tick.
    torn: Vec<[f64; 2]>,
    /// The same for the water from below the hull that a dry transom lays open.
    bared: [f64; 2],
    lost: Vec<f64>,
    /// Impulse of blades and legs on the water in the last tick.
    race: Vec<(Location, DVec3)>,
    /// Somebody takes it and shows the water behind the drives.
    followed: bool,
    /// Angle and place of each propeller before that tick, how long it took,
    /// what its rings got meanwhile, and the gas that left.
    before: Vec<(f64, Location)>,
    span: f64,
    swept: Vec<Vec<[f64; 2]>>,
    breath: Vec<f64>,
    /// What the ground meets of hull and drives, and the number it knows this boat by.
    #[serde(skip)]
    skins: (Skin, Vec<Skin>),
    name: u64,
    /// The bed comes close to the hull somewhere.
    near: bool,
    /// Counts how often other engines or propellers came on it.
    fit: u64,
    /// Bare mass, centre of mass in hull axes and diagonal inertia before coats.
    bare: (f64, DVec3, DVec3),
}
static NAMES: AtomicU64 = AtomicU64::new(0);
static FITS: AtomicU64 = AtomicU64::new(0);

impl Boat {
    /// The first boat: an aluminium landing craft of 9.6 m with two outboards.
    /// It floats with its middle here, `at.local[1]` being the level of the
    /// water, with the bow along `heading` (0 is +Z, a quarter turn is +X).
    pub fn landing_craft(at: Location, heading: f64) -> Self {
        let tuning = Tuning::default();
        Self::launch(Self::refitted(&tuning), tuning, at, heading)
    }

    pub(crate) fn launch(vessel: Vessel, tuning: Tuning, at: Location, heading: f64) -> Self {
        let bare = (vessel.body.mass, vessel.centre, vessel.body.inertia);
        let skins = limbs::skins(&vessel);
        let mut boat = Self {
            controls: Controls::default(),
            vessel,
            tuning: Tuned::new(tuning),
            detail: Tuned::default(),
            distance: 0.,
            cruising: None,
            soundings: None,
            seen: 0,
            origin: at,
            shafts: vec![],
            clearance: 0.,
            fuel: 0.,
            still: 0.,
            calm: [f64::NAN; 5],
            left: false,
            pushed: [0.; 6],
            deep: DVec3::ZERO,
            thrown: 0,
            step: 0,
            gathers: 0.,
            gathered: vec![],
            picture: None,
            contact: Contact::default(),
            torn: vec![],
            bared: [0.; 2],
            lost: vec![],
            race: vec![],
            followed: false,
            before: vec![],
            span: 0.,
            swept: vec![],
            breath: vec![],
            fit: 0,
            bare,
            skins,
            name: NAMES.fetch_add(1, Relaxed),
            near: false,
        };
        boat.afloat(at, heading);
        boat
    }
    /// Puts it somewhere else, afloat, at rest and dry.
    pub fn place(&mut self, at: Location, heading: f64) {
        let v = &mut self.vessel;
        let gravity = v.body.gravity;
        *v = match &v.skiff {
            Some(s) => s.design.vessel(),
            None => Self::refitted(&self.tuning),
        };
        v.body.gravity = gravity;
        self.afloat(at, heading);
    }

    fn refitted(tuning: &Tuning) -> Vessel {
        let mut vessel = designs::first(false);
        let v = &mut vessel;
        let made = (v.body.mass, v.centre);
        designs::first_hull(v, tuning);
        if (v.body.mass, v.centre) != made {
            // Afloat with the weight that it has now.
            let Hull { pitches, rolls, .. } = tuning.hull;
            let rest = designs::float(&v.hull, v.body.mass, v.centre, [pitches, rolls]);
            (v.body.at, v.body.turn) = (rest.at, rest.turn);
        }
        v.drives = designs::first_drives(tuning);
        vessel
    }

    fn afloat(&mut self, at: Location, heading: f64) {
        self.distance = 0.;
        self.cruising = None;
        self.soundings = None;
        let v = &mut self.vessel;
        self.origin = Location {
            chart: at.chart,
            cell: at.cell.map(|c| c.div_euclid(LATTICE) * LATTICE),
            local: [0.; 3],
        };
        // `designs` floats it on a level of zero.
        let [x, _, z] = at.relative_to(self.origin);
        v.body.at += DVec3::new(x, 0., z);
        v.body.turn = DQuat::from_rotation_y(heading) * v.body.turn;
        let mut fine = Patch::under(&mut v.hull, &v.body, v.centre, SIDE, FINE);
        fine.read(v.hull.lines(&v.body, v.centre));
        v.patch = Some(fine);
        v.body.at.y += at.local[1];
        v.level = at.local[1];
        for d in &mut v.drives {
            d.gear = 0.;
            d.tilt = self.tuning.helm.raised * self.controls.tilt.clamp(0., 1.);
        }
        (self.still, self.left, self.pushed) = (0., false, [0.; 6]);
        self.calm = [f64::NAN; 5];
        self.gathers = 0.;
        self.contact = Contact::default();
        self.gathered.clear();
        self.shafts = vec![0.; self.vessel.drives.len()];
        self.bare = (
            self.vessel.body.mass,
            self.vessel.centre,
            self.vessel.body.inertia,
        );
        self.vessel.coat = Coat::default();
        self.fitted();
        self.draw();
    }
    /// Puts other engines and propellers in while it runs, if somebody turned them.
    fn refit(&mut self) {
        if self.skiff().is_some() || !self.tuning.news(&mut self.seen) {
            return;
        }
        let new = designs::first_drives(&self.tuning);
        let drives = &mut self.vessel.drives;
        let mut old: Vec<_> = drives.drain(..).map(Some).collect();
        // An engine more starts at the speed of the last one.
        let last = old.last().cloned().flatten();
        *drives = new
            .into_iter()
            .enumerate()
            .map(|(i, new)| match old.get_mut(i).and_then(Option::take) {
                Some(old) => new.instead(old),
                None => match &last {
                    Some(last) => new.instead(last.clone()),
                    None => new,
                },
            })
            .collect();
        designs::first_hull(&mut self.vessel, &self.tuning);
        self.bare = (
            self.vessel.body.mass,
            self.vessel.centre,
            self.vessel.body.inertia,
        );
        let Coat { kg, first, second } = self.vessel.coat;
        self.vessel.coat = Coat::default();
        if kg > 0. {
            self.wear(kg, first.to_array(), second);
        }
        self.still = 0.;
        self.fitted();
    }
    /// Add the weight of what sticks to the hull and engines, in hull axes (from the keel
    /// at the transom): kg, first moment in kg m and second moments `xx, yy, zz, xy, yz, zx`
    /// in kg m². Shifts mass, centre of mass, inertia and trim without teleporting the hull.
    pub fn wear(&mut self, kg: f64, first: [f64; 3], second: [f64; 6]) {
        let coat = if kg > 0. {
            Coat {
                kg,
                first: DVec3::from_array(first),
                second,
            }
        } else {
            Coat::default()
        };
        let was = self.vessel.coat;
        let delta_kg = (coat.kg - was.kg).abs();
        let delta_first = (coat.first - was.first).length();
        let delta_second = (0..6)
            .map(|i| (coat.second[i] - was.second[i]).abs())
            .fold(0., f64::max);
        if delta_kg < 1e-6 && delta_first < 1e-6 && delta_second < 1e-6 {
            return;
        }
        self.vessel.coat = coat;
        self.reweigh(delta_kg > 1e-3 || delta_second > 1e-3);
    }
    pub(crate) fn reweigh(&mut self, wake: bool) {
        // A rower moves about, so what an open boat weighs without mud is asked anew.
        let bare = self
            .vessel
            .skiff
            .as_ref()
            .map_or(self.bare, |s| s.balance());
        let (mass, centre, inertia) = self.vessel.coat.on(bare);
        let old = self.vessel.centre;
        let by = self.vessel.body.turn * (centre - old);
        self.vessel.body.at += by;
        self.vessel.body.velocity += self.vessel.body.spin.cross(by);
        if let Some(p) = &mut self.vessel.patch {
            p.shift(by);
        }
        self.vessel.centre = centre;
        self.vessel.body.mass = mass;
        self.vessel.body.inertia = inertia;
        if wake || by.length() > 1e-4 {
            self.still = 0.;
        }
    }
    /// After other parts came on it.
    fn fitted(&mut self) {
        self.skins = limbs::skins(&self.vessel);
        self.fit = FITS.fetch_add(1, Relaxed) + 1;
        let n = self.vessel.drives.len();
        self.shafts.resize(n, 0.);
        self.lost.resize(n, 0.);
        self.before.clear();
        self.swept.clear();
        self.breath.clear();
    }
    /// Another number whenever `look::shapes_of` gives others.
    pub fn fit(&self) -> u64 {
        self.fit
    }
    pub fn tuning(&self) -> &Tuning {
        &self.tuning
    }
    pub fn pose(&self) -> Pose {
        let v = &self.vessel;
        Pose {
            at: self.origin.translated(v.body.at.to_array()),
            turn: v.body.turn,
            velocity: v.body.velocity,
            spin: v.body.spin,
            centre: v.centre,
            legs: std::array::from_fn(|i| {
                let d = v.drives.get(i)?;
                Some(Leg {
                    steer: v.wheel,
                    tilt: d.swung(),
                    shaft: self.shafts[i],
                    pivot: d.pivot,
                    hub: d.hub,
                    hand: d.prop.hand,
                })
            }),
        }
    }
    pub fn gauges(&self) -> Gauges {
        let v = &self.vessel;
        let mean = |f: &dyn Fn(&crate::vessel::Drive) -> f64| {
            v.drives.iter().map(f).sum::<f64>() / v.drives.len().max(1) as f64
        };
        Gauges {
            speed: v.speed(),
            rpm: mean(&|d| d.crank.abs() / designs::RPM),
            limit: self.tuning.engine.limit / designs::RPM,
            gear: v.drives.first().map_or(0., |d| d.gear),
            stalled: v.drives.iter().any(|d| !d.motor.fires),
            trim: v.trim(),
            heel: v.heel(),
            draught: self.soundings.map_or(v.wet.draught, |s| s.0),
            clearance: self.clearance,
            tilt: mean(&|d| (d.tilt + d.kick[0]).to_degrees()),
            air: mean(&|d| d.wake.air),
            aground: v.aground > 0.02,
            aboard: v.wells.iter().map(|w| w.volume).sum(),
            fuel: self.fuel,
        }
    }
    /// All propellers and what the water did to them in the last tick.
    pub fn blades(&self) -> Vec<Blades> {
        let one = |(i, d): (usize, &crate::vessel::Drive)| {
            let now = (self.shafts[i], self.hub(i));
            let (was, from) = self.before.get(i).copied().unwrap_or(now);
            let hub = now.1;
            let per = 1. / self.span.max(1e-9);
            let turn = self.vessel.body.turn * d.lean(self.vessel.wheel);
            Blades {
                hub,
                axis: turn * DVec3::Z,
                up: turn * DVec3::Y,
                turn: self.shafts[i],
                spin: (self.shafts[i] - was) * per,
                hand: d.prop.hand,
                count: d.prop.blades as usize,
                radius: 0.5 * d.prop.diameter,
                hub_radius: d.prop.stations[0].r - 0.5 * d.prop.stations[0].dr,
                velocity: DVec3::from(hub.relative_to(from)) * per,
                sections: d
                    .prop
                    .stations
                    .iter()
                    .enumerate()
                    .map(|(k, s)| Section {
                        r: s.r,
                        dr: s.dr,
                        chord: s.chord,
                        pitch: s.pitch,
                        thick: s.thick,
                        camber: s.camber,
                        skew: d.prop.skew(s.r, s.chord),
                        load: self
                            .swept
                            .get(i)
                            .and_then(|s| s.get(k))
                            .map_or([0.; 2], |l| l.map(|l| l / (d.prop.blades * s.dr))),
                    })
                    .collect(),
                exhaust: self.breath.get(i).copied().unwrap_or(0.),
                air: d.wake.air,
            }
        };
        self.vessel.drives.iter().enumerate().map(one).collect()
    }
    fn hub(&self, i: usize) -> Location {
        let (v, d) = (&self.vessel, &self.vessel.drives[i]);
        let hub = d.pivot + d.lean(v.wheel) * (d.hub - d.pivot);
        self.origin
            .translated((v.body.at + v.body.turn * (hub - v.centre)).to_array())
    }
    /// Takes over what blades and legs gave the water in the last tick: places
    /// and impulses in N s. What nobody takes goes into the current or the deep
    /// at the next tick.
    pub fn take_race(&mut self) -> Vec<(Location, DVec3)> {
        std::mem::take(&mut self.race)
    }
    /// How much higher the water stands at a place than the ground knows, by the
    /// waves that go along with the boat, m. Those of the world add to it.
    pub fn wave(&self, at: Location) -> f64 {
        let [x, _, z] = at.relative_to(self.origin);
        self.vessel.patch.as_ref().map_or(0., |w| w.surface(x, z))
    }
    /// Impulse, contact line and discharge from the last complete tick.
    pub fn contact(&self) -> &HullContact {
        &self.contact.picture
    }
    pub(crate) fn shared_contact(&self) -> Arc<HullContact> {
        self.contact.picture.clone()
    }
    /// The waves around it.
    pub fn wake(&self) -> Option<&Wake> {
        self.picture.as_ref()
    }
    /// Nothing moves, so a tick costs next to nothing.
    pub fn rests(&self) -> bool {
        self.tuning.sleep.enabled && self.still >= self.tuning.sleep.delay
    }
    /// An impulse from whoever stands on it or bumps into it, in N s.
    pub fn push(&mut self, at: Location, impulse: DVec3) {
        let arm = DVec3::from(at.relative_to(self.pose().at));
        self.shove(&wrench(arm, impulse));
    }
    /// The same about its centre of mass, with the moment in N m s.
    pub fn shove(&mut self, push: &Six) {
        if *push == [0.; 6] {
            return;
        }
        crate::body::add(&mut self.pushed, 1., push);
        self.still = 0.;
    }

    /// Adds up what the hull and the blades tear out of the flow, J.
    fn tear(&mut self, h: f64) {
        let v = &self.vessel;
        self.torn
            .resize(v.wet.torn.len().max(self.torn.len()), [0.; 2]);
        self.torn
            .iter_mut()
            .zip(&v.wet.torn)
            .for_each(|(sum, torn)| sum[0] += torn);
        self.bared[0] += v.wet.bared;
        for (lost, d) in self.lost.iter_mut().zip(&v.drives) {
            let hub = v.body.at
                + v.body.turn * (d.pivot + d.lean(v.wheel) * (d.hub - d.pivot) - v.centre);
            let way = v.body.point(hub - v.body.at).dot(v.ahead());
            *lost += (d.torque * d.spin - d.thrust * way).max(0.) * h;
        }
    }
    /// Leaves its foam to the water, along the way of the hull.
    fn froth(&mut self, ground: &mut dyn Ground, shift: DVec3, dt: f64) {
        const WIDE: f64 = 0.35;
        let v = &self.vessel;
        let mut leave = |at: DVec3, time: f64, radius: f64, energy: f64, deep: f64| {
            let [from, to] = [at - v.body.velocity * time, at].map(|p| (p + shift).to_array());
            ground.froth(from, to, radius, broken_under(energy, deep, v.body.gravity));
        };
        // What covers less than a hand waits until the hull is a spot further on.
        let pace = v.body.velocity.length();
        let due = |torn: &mut [f64; 2]| {
            torn[1] += dt;
            let ready = torn[0] >= 6. || torn[1] * pace >= WIDE;
            ready
                .then(|| std::mem::take(torn))
                .filter(|torn| torn[0] > 0.3)
        };
        self.torn.resize(v.wet.torn.len(), [0.; 2]);
        for ((at, half, _), torn) in v.wet.loads.iter().zip(&mut self.torn) {
            let Some([energy, time]) = due(torn) else {
                continue;
            };
            // The jet lands beside the hull.
            for side in [1.15, -1.15] {
                leave(*at + *half * side, time, WIDE, 0.5 * energy, 0.15);
            }
        }
        if let (Some((at, half, _)), Some([energy, time])) =
            (v.wet.loads.first(), due(&mut self.bared))
        {
            // As deep as the friction reached.
            for side in [-0.67, 0., 0.67] {
                leave(
                    *at + *half * side,
                    time,
                    0.4 * half.length(),
                    energy / 3.,
                    0.05,
                );
            }
        }
        // Behind the blades somebody else may follow the water.
        for (i, d) in v.drives.iter().enumerate().filter(|_| !self.followed) {
            if self.lost[i] > 3. {
                let hub = DVec3::from(self.hub(i).relative_to(self.origin));
                leave(
                    hub - v.ahead() * (1.2 * d.thrust.signum()),
                    dt,
                    0.55,
                    self.lost[i],
                    0.4,
                );
            }
        }
        self.lost.fill(0.);
    }
    /// Makes the picture of its waves.
    fn draw(&mut self) {
        let v = &self.vessel;
        self.picture = v.patch.as_ref().map(|patch| {
            let (at, cells) = patch.picture();
            Wake {
                contact: self.shared_contact(),
                at: self.origin.translated([at.x, v.level, at.y]),
                cell: patch.cell,
                side: SIDE,
                drift: DVec2::new(v.body.velocity.x, v.body.velocity.z),
                cells: Arc::new(cells),
                stamp: PICTURES.fetch_add(1, Relaxed),
            }
        });
    }
    /// Divides its waves anew with those of the world. A boat that `rests` leaves all
    /// of them to it.
    fn share(&mut self, ground: &mut dyn Ground, rests: bool) {
        if rests && self.left {
            return;
        }
        let Some(world) = ground.waves() else { return };
        if let Some(patch) = self.vessel.patch.as_mut().filter(|_| world.open()) {
            let origin = self.origin;
            let first = swell::cell(origin).map(|(cell, _)| cell);
            let centre = self.vessel.body.at;
            if rests {
                patch.leave(world, origin.chart, first, centre)
            } else {
                patch.share(world, origin.chart, first, centre)
            }
            self.left = rests;
            if rests {
                self.draw();
            }
        }
    }
}

/// Share of a push that the current of the engine's water takes, by depth in m.
/// Its cells know one velocity from the bed to the surface. Above deep water a
/// wash whirls near the surface instead and calms down there, so the boat keeps
/// that part of the account.
fn shallow(depth: f64, steps: &Steps) -> f64 {
    let (all, none) = (steps.shallow, steps.deep);
    let t = ((none - depth) / (none - all).max(0.01)).clamp(0., 1.);
    if depth <= 0.02 {
        0.
    } else {
        t * t * (3. - 2. * t)
    }
}

/// Hands a share of an impulse to the current and returns the rest.
fn stir(ground: &mut dyn Ground, at: DVec3, impulse: DVec3, share: f64) -> DVec3 {
    let mut rest = DVec3::new(impulse.x, 0., impulse.z);
    if share > 0. {
        // Over half a metre, so that no single cell has to take it all.
        let part = rest * (0.25 * share);
        for (dx, dz) in [(-0.2, -0.2), (0.2, -0.2), (-0.2, 0.2), (0.2, 0.2)] {
            let p = at + DVec3::new(dx, 0., dz);
            rest -= DVec3::from(ground.stir(p.to_array(), part.to_array()));
        }
    }
    rest
}

/// Water and bed under the boat, read once a tick on a grid along it.
struct Sheet {
    corner: DVec2,
    ahead: DVec2,
    port: DVec2,
    step: [f64; 2],
    spots: Vec<Spot>,
    /// The bed comes close to the hull somewhere.
    near: bool,
}
/// Ground without water carries no boat, however high it lies: over it the
/// level goes on from the nearest water, and sinks below where that ends.
fn dry_out(spots: &mut [Spot]) {
    let mut levels: Vec<Option<f64>> = spots
        .iter()
        .map(|s| (s.depth >= FILM).then_some(s.level))
        .collect();
    if levels.iter().all(Option::is_none) {
        let low = spots.iter().map(|s| s.bed).fold(f64::INFINITY, f64::min);
        spots.iter_mut().for_each(|s| s.level = low - 1.);
        return;
    }
    while levels.iter().any(Option::is_none) {
        let known = levels.clone();
        for (i, level) in levels.iter_mut().enumerate().filter(|(_, l)| l.is_none()) {
            let (x, z) = (i % ACROSS, i / ACROSS);
            let beside = [
                (x > 0).then(|| known[i - 1]).flatten(),
                (x + 1 < ACROSS).then(|| known[i + 1]).flatten(),
                (z > 0).then(|| known[i - ACROSS]).flatten(),
                (z + 1 < ALONG).then(|| known[i + ACROSS]).flatten(),
            ];
            *level = beside.into_iter().flatten().reduce(f64::min);
        }
    }
    for (s, level) in spots.iter_mut().zip(levels) {
        let over = level.unwrap_or(s.level);
        s.level = s.level.min(over) - 3. * (FILM - s.depth).max(0.);
    }
}
#[derive(Clone, Copy, Debug, Default)]
struct Spot {
    /// What a hull floats on, and how deep the water really is there.
    level: f64,
    depth: f64,
    bed: f64,
    flow: DVec2,
}
/// Numbers of the two lips of a hull, beyond those of all wheels.
const LIPS: u32 = 1 << 16;
/// Water shallower than this carries less and less, and a film nothing, m.
const FILM: f64 = 0.1;
const ALONG: usize = 28;
const ACROSS: usize = 5;

impl Sheet {
    /// `shift` leads from the coordinates of the boat to those of the ground.
    fn read(ground: &dyn Ground, shift: DVec3, v: &Vessel, dt: f64) -> Self {
        let flat = |d: DVec3| DVec2::new(d.x, d.z).normalize_or(DVec2::Y);
        let ahead = flat(v.ahead());
        let port = DVec2::new(ahead.y, -ahead.x);
        // It has to hold all that the hull reaches within the tick.
        let goes = DVec2::new(v.body.velocity.x, v.body.velocity.z) * dt;
        let way = goes.dot(ahead);
        // The engines may stand beside and behind it.
        let hubs = v.drives.iter().map(|d| d.hub);
        let wide = hubs.clone().map(|p| p.x.abs()).fold(0., f64::max);
        let back = hubs.map(|p| 0.5 - p.z).fold(1.4, f64::max);
        let half = (0.5 * v.hull.beam()).max(wide) + 0.1 + goes.dot(port).abs();
        let step = [
            (v.hull.length() + 0.4 + back + way.abs()) / (ALONG - 1) as f64,
            2. * half / (ACROSS - 1) as f64,
        ];
        let stern = v.body.at - v.body.turn * v.centre;
        let corner = DVec2::new(stern.x, stern.z) - ahead * (back + (-way).max(0.)) - port * half;
        let keel = v.body.at.y - (v.body.turn * v.centre).y;
        let spots = (0..ALONG * ACROSS).map(|i| {
            let p = corner
                + ahead * (step[0] * (i / ACROSS) as f64)
                + port * (step[1] * (i % ACROSS) as f64);
            let (x, z) = (p.x + shift.x, p.y + shift.z);
            let s = ground.sample(x, z);
            let w = if s.water_depth > 0. {
                ground.wind_wave(x, z)
            } else {
                Default::default()
            };
            Spot {
                level: s.height + s.water_depth + w.height,
                depth: (s.water_depth + w.height).max(0.),
                bed: s.height,
                flow: DVec2::new(
                    s.water_velocity[0] + w.velocity[0],
                    s.water_velocity[1] + w.velocity[2],
                ),
            }
        });
        let mut spots: Vec<Spot> = spots.collect();
        let near = spots.iter().any(|s| s.bed > keel - 0.8);
        if near {
            dry_out(&mut spots);
        }
        Self {
            corner,
            ahead,
            port,
            step,
            spots,
            near,
        }
    }
    fn at<T: std::ops::Add<Output = T> + std::ops::Mul<f64, Output = T>>(
        &self,
        x: f64,
        z: f64,
        of: impl Fn(&Spot) -> T,
    ) -> T {
        let p = DVec2::new(x, z) - self.corner;
        let place = |v: f64, n: usize| {
            let v = v.clamp(0., (n - 1) as f64 - 1e-9);
            (v as usize, v.fract())
        };
        let (i, a) = place(p.dot(self.ahead) / self.step[0], ALONG);
        let (j, b) = place(p.dot(self.port) / self.step[1], ACROSS);
        let v = |i: usize, j: usize| of(&self.spots[i * ACROSS + j]);
        (v(i, j) * (1. - b) + v(i, j + 1) * b) * (1. - a)
            + (v(i + 1, j) * (1. - b) + v(i + 1, j + 1) * b) * a
    }
    /// Mean depth where there is water.
    fn depth(&self) -> f64 {
        let wet = self.spots.iter().map(|s| s.depth).filter(|d| *d > 0.02);
        let (n, sum) = wet.fold((0., 0.), |(n, sum), d| (n + 1., sum + d));
        if n > 0. { sum / n } else { 0. }
    }
}
impl Water for Sheet {
    fn level(&self, x: f64, z: f64) -> f64 {
        self.at(x, z, |s| s.level)
    }
    fn velocity(&self, at: DVec3) -> DVec3 {
        let v = self.at(at.x, at.z, |s| s.flow);
        DVec3::new(v.x, 0., v.y)
    }
}

impl Boat {
    /// Hands the other side of all loads to the water.
    fn pay(&mut self, ground: &mut dyn Ground, sheet: &Sheet, shift: DVec3, dt: f64) {
        let exchange = std::mem::take(&mut self.vessel.exchange);
        for (at, impulse) in exchange.water {
            let p = at + shift;
            let depth = if self.skiff().is_some() {
                ground.sample(p.x, p.z).water_depth
            } else {
                sheet.at(at.x, at.z, |s| s.depth)
            };
            self.deep += stir(ground, p, impulse, shallow(depth, &self.tuning.steps));
        }
        self.race = exchange
            .race
            .iter()
            .map(|(at, j)| (self.origin.translated(at.to_array()), *j))
            .collect();
        self.throw(ground, shift, dt);
        self.froth(ground, shift, dt);
    }
    /// Lets the ground push hull, legs and propellers for a tick, and gives way to
    /// them. While nothing moves, it answers as the last time and at no cost.
    fn dig(&mut self, ground: &mut dyn Ground, dt: f64) {
        let v = &mut self.vessel;
        let (hull, drives) = &self.skins;
        let name = |part: u64| DOCK | self.name << 8 | part;
        if self.near {
            let bodies = [v.hull_body(self.origin, dt)];
            let slip = &self.tuning.slip;
            let push = if slip.enabled {
                ground.slide(name(0), hull, &bodies, &[], dt, slip.sliding())
            } else {
                ground.press(name(0), hull, &bodies, &[], dt)
            };
            v.borne = push[0].six.map(|j| j / dt);
        } else {
            v.borne = [0.; 6];
        }
        for (i, skin) in drives.iter().enumerate() {
            let pushes = if self.near {
                let bodies = v.drive_bodies(i, self.origin, self.shafts[i], dt);
                ground.press(name(1 + i as u64), skin, &bodies, &[], dt)
            } else {
                vec![]
            };
            v.struck(i, &pushes, dt);
        }
    }
    /// Feed exactly the discharge seen by the renderer to the ground. Short
    /// ticks share a sheet. Hold its volume and momentum, even across a dry tick.
    fn throw(&mut self, ground: &mut dyn Ground, shift: DVec3, dt: f64) {
        const SHEET: f64 = 1. / 60.;
        let v = &self.vessel;
        let pose = self.pose();
        self.gathers += dt;
        self.gathered.resize(v.hull.count(), [Gather::default(); 2]);
        for s in self.contact.picture.strips.iter().filter(|s| s.flow > 0.) {
            let sum = &mut self.gathered[s.station][usize::from(s.side < 0)];
            let volume = s.flow * dt;
            sum.volume += volume;
            sum.carried += DVec3::from(s.velocity) * volume;
            sum.thick_time += s.thick * dt;
            sum.edge = *s;
            [sum.edge.inner, sum.edge.root] = self.contact.source(s).map(|p| pose.place(p));
        }
        if self.gathers >= SHEET - 1e-6 {
            self.release(ground, shift);
        }
    }
    fn release(&mut self, ground: &mut dyn Ground, shift: DVec3) {
        let v = &self.vessel;
        let dt = std::mem::take(&mut self.gathers);
        self.step = self.step.wrapping_add(1);
        for pair in &self.gathered {
            for sum in pair.iter().filter(|g| g.volume > 0.) {
                let s = &sum.edge;
                let velocity = sum.carried / sum.volume;
                let beside = |i| {
                    let pair: &[Gather; 2] = self.gathered.get(i)?;
                    let g = &pair[usize::from(s.side < 0)];
                    (g.volume > 0.).then(|| g.carried / g.volume)
                };
                let change = match (beside(s.station + 1), beside(s.station.wrapping_sub(1))) {
                    (Some(a), Some(b)) => 0.5 * (a - b),
                    (Some(a), None) => a - velocity,
                    (None, Some(b)) => velocity - b,
                    _ => DVec3::ZERO,
                };
                let across = DVec3::from(s.root.relative_to(s.inner));
                let from = DVec3::from(s.inner.relative_to(self.origin)) + 0.5 * across;
                let at = DVec3::from(s.chine.relative_to(self.origin));
                self.thrown = self.thrown.wrapping_add(1);
                let gone = ground.peel(&Jet {
                    at: (at + shift).to_array(),
                    edge: (v.ahead() * s.width).to_array(),
                    edge_velocity: v.body.point(at - v.body.at).to_array(),
                    velocity: velocity.to_array(),
                    change: change.to_array(),
                    volume: sum.volume,
                    thick: sum.thick_time / dt,
                    from: (from + shift).to_array(),
                    across: across.to_array(),
                    dt,
                    seed: self.thrown,
                    lip: LIPS + u32::from(s.side > 0),
                    station: s.station as u32,
                    step: self.step,
                });
                self.deep -= DVec3::new(gone[0], 0., gone[2]);
            }
        }
        self.gathered.clear();
    }
    /// Finish the last fraction of a drift exactly once. Like an ordinary hull
    /// step, book the opposite impulse about the origin and pay the water its share.
    fn settle(&mut self, ground: &mut dyn Ground, shift: DVec3) {
        let v = &mut self.vessel;
        let momentum = v.momentum();
        crate::body::add(&mut v.books, 1., &momentum);
        let at = v.body.at + shift;
        let afloat = (1. - v.aground).clamp(0., 1.);
        if afloat > 0. && v.wet.volume > 0. {
            let depth = ground.sample(at.x, at.z).water_depth;
            self.deep += stir(
                ground,
                at,
                v.body.velocity * (afloat * v.body.mass),
                shallow(depth, &self.tuning.steps),
            );
        }
        v.body.velocity = DVec3::ZERO;
        v.body.spin = DVec3::ZERO;
        for drive in &mut v.drives {
            drive.spin = 0.;
        }
        self.before.clear();
        self.breath.clear();
        self.swept.iter_mut().for_each(Vec::clear);
    }
    /// Whether the boat has come to rest and nothing around it stirs.
    fn sleep(&mut self, ground: &dyn Ground, shift: DVec3, dt: f64) -> bool {
        let cfg = &self.tuning.sleep;
        if !cfg.enabled {
            return false;
        }
        let v = &self.vessel;
        let c = v.body.at + shift;
        let s = ground.sample(c.x, c.z);
        // A change of immersion also catches a hull lifted out of the water.
        let now = [
            s.height + s.water_depth - c.y,
            s.water_velocity[0],
            s.water_velocity[1],
            s.height,
            v.wells.iter().map(|w| w.volume).sum(),
        ];
        let near = |a: f64, b: f64, by: f64| (a - b).abs() <= by;
        // Waves of somebody else lift it, but for one that lies on the ground.
        let lies = v.aground > cfg.ashore;
        let wave = ground.wave(c.x, c.z);
        let same = (lies || wave.height.abs() < cfg.wave)
            && near(now[0], self.calm[0], cfg.level)
            && near(now[1], self.calm[1], cfg.current)
            && near(now[2], self.calm[2], cfg.current)
            && near(now[3], self.calm[3], cfg.level)
            && now[4] == self.calm[4];
        let tilt = self.tuning.helm.raised * self.controls.tilt.clamp(0., 1.);
        let pace = v.body.pace().min(1.);
        let idle = self.controls.throttle.abs() < self.tuning.helm.neutral
            && near(
                v.wheel,
                self.tuning.helm.most(v) * self.controls.wheel.clamp(-1., 1.),
                1e-3,
            )
            && v.drives
                .iter()
                .all(|d| d.settled() && d.spin.abs() < cfg.shaft && near(d.tilt, tilt, 1e-3))
            && v.body.velocity.length() < cfg.speed * pace
            && v.body.spin.length() < cfg.spin * pace;
        if !same || !idle || self.pushed != [0.; 6] {
            self.still = 0.;
            self.calm = now;
        } else if self.rests() {
            return true;
        } else if lies
            || v.wet.volume == 0.
            || v.patch.as_ref().is_none_or(|p| p.roughest() < cfg.wake)
        {
            self.still += dt * pace;
        } else {
            self.still = 0.;
        }
        self.rests()
    }
}

fn clearance(v: &Vessel, bed: impl Fn(DVec3) -> f64) -> f64 {
    let above = |p: DVec3| {
        let p = v.body.at + v.body.turn * (p - v.centre);
        p.y - bed(p)
    };
    // The keel at the stern and the middle, and the skegs of the engines.
    let legs = v.drives.iter().map(|d| {
        let foot = d.hub - DVec3::Y * (limbs::SKEG * d.prop.diameter);
        d.pivot + d.lean(v.wheel) * (foot - d.pivot)
    });
    [DVec3::ZERO, DVec3::Z * v.centre.z]
        .into_iter()
        .chain(legs)
        .map(above)
        .fold(f64::MAX, f64::min)
}

impl Params for Boat {
    fn params(&mut self, to: &mut Walk<'_>) {
        if self.skiff().is_none() {
            self.tuning.params(to);
        }
        to.group("distance", |to| self.detail.params(to));
    }
}
impl Guest for Boat {
    fn at(&self) -> Location {
        self.pose().at
    }
    fn supports(&self, hold: &mut dyn FnMut(Location)) {
        if !self.is_distant() || !self.outside() {
            hold(self.at());
        }
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        let gravity = ground.gravity();
        if gravity != self.vessel.body.gravity {
            if self.rests() && self.near {
                // The bed predicts contact from the last tick's loads. At rest
                // weight, buoyancy and support all change in the same ratio.
                let v = &mut self.vessel;
                let ratio = gravity / v.body.gravity;
                v.gains = v.gains.map(|a| a * ratio);
                v.borne = v.borne.map(|f| f * ratio);
                for drive in &mut v.drives {
                    drive.struck = drive.struck.map(|f| f * ratio);
                }
            }
            self.still = 0.;
            self.vessel.body.gravity = gravity;
        }
        self.refit();
        for d in &mut self.vessel.drives {
            d.off = self.controls.off;
        }
        if self.skiff().is_some_and(crate::skiff::Skiff::active) {
            self.still = 0.;
        }
        let shift = DVec3::from(self.origin.relative_to(origin));
        self.followed = self.span > 0. && self.race.is_empty();
        for (at, impulse) in self.take_race() {
            let at = DVec3::from(at.relative_to(origin));
            let s = ground.sample(at.x, at.z);
            self.deep += stir(
                ground,
                at,
                impulse,
                shallow(s.water_depth, &self.tuning.steps),
            );
        }
        self.span = 0.;
        let free = self.free();
        if !free {
            self.resume();
        }
        let asleep = self.rests();
        if self.sleep(ground, shift, dt) {
            // The ground forgets whoever does not stand on it any more.
            let was = self.vessel.borne[1];
            if self.near {
                self.dig(ground, dt);
            }
            if (self.vessel.borne[1] - was).abs() < self.tuning.sleep.support * self.weight() {
                if !asleep {
                    if self.gathers > 0. {
                        self.release(ground, shift);
                    }
                    self.settle(ground, shift);
                }
                // Sleeping stops the exchange, but the hull is still wet.
                if !asleep || self.contact.picture.dt != dt {
                    self.contact.rest(dt);
                    if let Some(wake) = &mut self.picture {
                        wake.contact = self.contact.picture.clone();
                    }
                }
                self.share(ground, true);
                return;
            }
            self.still = 0.;
        }
        if free && self.cruise(ground, shift, dt) {
            self.rebase();
            return;
        }
        self.share(ground, false);
        self.picture = None;
        self.contact.begin(self.vessel.hull.count());
        let sheet = Sheet::read(ground, shift, &self.vessel, dt);
        let rate = self.tuning.steps.rate * self.vessel.body.pace().max(1.);
        let n = (dt * rate).round().max(1.);
        let h = dt / n;
        let v = &mut self.vessel;
        // Steps of a tenth, so that the waves plan their speeds anew only
        // where the lake really gets deeper.
        let depth = sheet.depth().clamp(0.1, 1e3);
        v.depth = (depth.ln() * 10.).round().mul_add(0.1, 0.).exp();
        v.given = std::mem::take(&mut self.pushed).map(|j| j / dt);
        self.near = sheet.near;
        self.dig(ground, dt);
        self.span = dt;
        self.before.clear();
        for i in 0..self.shafts.len() {
            self.before.push((self.shafts[i], self.hub(i)));
        }
        self.swept.resize(self.shafts.len(), vec![]);
        for (sums, d) in self.swept.iter_mut().zip(&self.vessel.drives) {
            sums.clear();
            sums.resize(d.prop.stations.len(), [0.; 2]);
        }
        self.breath.clear();
        self.breath.resize(self.shafts.len(), 0.);
        let centre = self.vessel.centre;
        for _ in 0..n as usize {
            self.tuning.steer(&mut self.vessel, self.controls, h);
            // Oars reach well beyond the hull's sheet. A blade over the
            // bank must not see the water beside the boat.
            self.vessel.step_with_oars(&sheet, h, &|at| {
                let p = at + shift;
                let s = ground.sample(p.x, p.z);
                (s.water_depth > 0. && p.y >= s.height).then(|| {
                    let [x, z] = s.water_velocity;
                    (s.height + s.water_depth, DVec3::new(x, 0., z))
                })
            });
            self.tear(h);
            self.contact.read(&self.vessel, h);
            let v = &self.vessel;
            for (angle, d) in self.shafts.iter_mut().zip(&v.drives) {
                *angle += d.spin * h * d.prop.hand;
            }
            for (i, d) in v.drives.iter().enumerate() {
                for (sum, ring) in self.swept[i].iter_mut().zip(&d.wake.rings) {
                    *sum = [sum[0] + ring[0] * h, sum[1] + ring[1] * h];
                }
                let hub = v.body.at
                    + v.body.turn * (d.pivot + d.lean(v.wheel) * (d.hub - d.pivot) - v.centre);
                self.breath[i] += d.exhaust(sheet.level(hub.x, hub.z) - hub.y, gravity) * h;
            }
            self.fuel += v.drives.iter().map(|d| d.made.fuel).sum::<f64>() * h;
        }
        let v = &self.vessel;
        if centre != v.centre {
            self.skins = limbs::skins(v);
        }
        self.clearance = clearance(v, |p| sheet.at(p.x, p.z, |s| s.bed));
        // A freshly rebuilt wave patch starts with the depression of a
        // stationary hull. Blend the gauge until the travelling wave takes
        // its place. Contact and lift always use the actual wet sections.
        if let Some((reading, left)) = self.soundings {
            self.soundings = (left > dt)
                .then_some((reading + (v.wet.draught - reading) * (dt / left), left - dt));
        }
        self.contact
            .finish(&self.pose(), dt, v.wet.keel, v.hull.spacing());
        self.pay(ground, &sheet, shift, dt);
        self.rebase();
        self.draw();
    }
}

impl Boat {
    /// Moves the origin along, by whole windows of its waves.
    fn rebase(&mut self) {
        let window = WINDOW as f64 * CELL;
        let at = self.vessel.body.at;
        let [x, z] = [at.x, at.z].map(|v| {
            if v.abs() > window {
                (v / window).round()
            } else {
                0.
            }
        });
        if (x, z) == (0., 0.) {
            return;
        }
        let by = DVec3::new(x, 0., z) * window;
        self.origin.cell[0] += x as i128 * WINDOW;
        self.origin.cell[1] += z as i128 * WINDOW;
        self.vessel.body.at -= by;
        if let Some(p) = &mut self.vessel.patch {
            p.rebase(by);
        }
    }
    /// Horizontal impulse that it handed to deep water so far, N s. The
    /// shallows have theirs in the current of the world.
    pub fn deep(&self) -> DVec3 {
        self.deep
    }
    /// Weight that keeps it down, N.
    pub fn weight(&self) -> f64 {
        self.vessel.mass() * self.vessel.body.gravity
    }
    pub fn body(&self) -> &Body {
        &self.vessel.body
    }
}

#[cfg(test)]
mod coat_tests {
    use super::*;
    use crate::{
        body::Sea,
        skiff::{Design, Orders},
    };

    /// Mud and the rower move the same centre of mass. Neither may forget the other.
    #[test]
    fn a_rower_leans_in_a_muddy_boat() {
        let mut boat = Design::example().launch(Location::ZERO, 0.);
        let mud = |kg: f64| {
            let p = DVec3::new(0., 0.3, 3.6);
            let second = [0., p.y * p.y, p.z * p.z, 0., p.y * p.z, 0.].map(|s| kg * s);
            (kg, (p * kg).to_array(), second)
        };
        let (kg, first, second) = mud(30.);
        boat.wear(kg, first, second);
        let middle = boat.vessel.centre;
        boat.crew(Orders {
            side: 1.,
            ..Orders::default()
        });
        for _ in 0..90 {
            boat.vessel.step(&Sea::default(), 1. / 60.);
        }
        let leaning = boat.vessel.centre;
        let rower = boat.skiff().expect("a skiff").balance();
        let both = boat.vessel.coat.on(rower);
        assert!(leaning.x > middle.x + 0.05, "{middle} to {leaning}");
        assert!(
            (leaning - both.1).length() < 1e-9,
            "{leaning}, not {}",
            both.1
        );
        assert!(
            (leaning.z - middle.z).abs() < 1e-9,
            "the mud came off the bow"
        );
        // A handful more must not put the rower back on the seat.
        let (kg, first, second) = mud(30.1);
        boat.wear(kg, first, second);
        assert!((boat.vessel.centre - leaning).length() < 2e-3);
        assert!((boat.vessel.body.mass - rower.0 - kg).abs() < 1e-9);
    }

    #[test]
    fn bow_coat_shifts_mass_centre_inertia_and_trim() {
        let mut clean = Boat::landing_craft(Location::ZERO, 0.);
        let mut muddy = Boat::landing_craft(Location::ZERO, 0.);
        let bare_mass = muddy.vessel.body.mass;
        let bare_centre = muddy.vessel.centre;
        let bare_inertia = muddy.vessel.body.inertia;

        // 600 kg of wet mud plastered at the bow (0, 0.5, 8.5) in hull axes.
        let kg = 600.;
        let p = [0., 0.5, 8.5];
        muddy.wear(
            kg,
            [kg * p[0], kg * p[1], kg * p[2]],
            [
                0.,
                kg * p[1] * p[1],
                kg * p[2] * p[2],
                0.,
                kg * p[1] * p[2],
                0.,
            ],
        );

        assert!((muddy.vessel.body.mass - (bare_mass + kg)).abs() < 1e-6);
        assert!(muddy.vessel.centre.z > bare_centre.z + 0.4);
        assert!(muddy.vessel.body.inertia.x > bare_inertia.x);

        let sea = Sea::default();
        for _ in 0..600 {
            clean.vessel.step(&sea, 1. / 60.);
            muddy.vessel.step(&sea, 1. / 60.);
        }
        assert!(
            muddy.vessel.trim() < clean.vessel.trim() - 1.,
            "bow mud should trim bow down: clean={}, muddy={}",
            clean.vessel.trim(),
            muddy.vessel.trim()
        );
        assert!(
            muddy.vessel.wet.volume > clean.vessel.wet.volume + 0.5,
            "muddy hull should displace more water: clean={}, muddy={}",
            clean.vessel.wet.volume,
            muddy.vessel.wet.volume
        );
    }
}
