//! Everything the wheels, the truck and the tools put in the air. The saved
//! anchor stays with each cloud, even if the observer teleports between
//! launch and landing.
//!
//! Matter flies as single pieces, as populations of equal small ones that
//! share a path, or as haze too fine to fall. The ground or the water gets
//! a piece's mass at the moment it lands.
use crate::hull::{Crowd, Shell};
use crate::solid::{Met, Reactions, Sweep};
use crate::{
    Location, Particle,
    atlas::{Atlas, Key, local, tile},
    dynamics::FILM,
    ground::mineral,
    wind::{Breeze, Flow},
};
use oxel_burn::blast::Reach;
use oxel_hydro::{Seam, Sheet, Spray, Wake};
use oxel_soil::{Grain, Ground, TreadRelease, bearing_pressure, collide_all, crush_pressure};
use oxel_systems::math::{add, cross, dot, norm, scale, sub};
use std::collections::BTreeMap;
use std::f64::consts::PI;

mod blown;
mod film;
mod haze;
mod roost;
mod sight;
mod snow;
#[cfg(test)]
mod tests;
mod water;
pub(crate) use blown::{GRAIN_M, LOOSE, Launch, fines};
pub use film::{WETS_M, Wet};
use haze::Haze;
pub(crate) use roost::{DUST, dust_kg_per_m};
use snow::Flakes;
use water::{DropItem, Fall};

const G: f64 = 9.80665;
/// Pieces farther than this from the ground cannot touch it. A cell can be
/// this much higher than the surface drawn through its neighbours.
const CLEAR_M: f64 = 0.02;

/// Stones up to this radius in m find others as large as they are on gravel,
/// and do not roll there. They hop until they are slower than this in m/s. No
/// test gives the speed a hop keeps. Half along the ground and a third upward
/// leave them a few metres from where they came down.
const BED_STONE_M: f64 = 0.0125;
const HOPS_MPS: f64 = 2.5;
const HOP_KEEPS: [f64; 3] = [0.5, 0.3, 0.5];

/// Crumbs that have stayed on the truck and water that has stayed on a tyre for this long
/// run off it, and water on a floor finds a gap below a wall, s.
const RUNS_OFF: f64 = 1.;

/// Identity and age of a grain in flight. A new one starts `birth` seconds
/// into the running tick, while the others were already under way.
#[derive(Clone, Copy)]
struct Tag {
    id: u32,
    age: f64,
    birth: f64,
    rides: Ride,
    free: Vacuum,
}
/// Seconds that something has spent on the truck. After a moment it falls through the
/// next gap, or a ford and every drive in snow would leave more of it there for ever.
#[derive(Clone, Copy, Default)]
struct Ride(f64);
impl Ride {
    /// One more step, that touched the truck or did not. True once it runs off.
    fn on(&mut self, hit: bool, dt: f64) -> bool {
        self.0 = (self.0 + if hit { dt } else { -dt }).max(0.);
        self.0 > RUNS_OFF
    }
}
/// How a lump leaves a wheel: not at once but over so many seconds, while the hub
/// goes on at so many m/s. Its pieces then let go one after the other in the same
/// place of the wheel. What leaves at one moment lies along the lump instead.
#[derive(Clone, Copy, Default)]
struct Leaves {
    over: f64,
    hub: [f64; 3],
}
impl Leaves {
    /// Of a piece that sits this far along the lump, as a share of its length: how
    /// much later than the middle it lets go, and how far the wheel has come by then.
    fn late(self, along: f64) -> (f64, [f64; 3]) {
        let by = -along * self.over;
        (by, scale(self.hub, by))
    }
}
/// The path without air since the launch or the last blow. What separates a
/// body from it is the work of drag.
#[derive(Clone, Copy)]
struct Vacuum {
    at: [f64; 3],
    velocity: [f64; 3],
    /// Where the wind has carried the air by now that was around it at the start.
    air: [f64; 3],
}
impl Vacuum {
    fn new(at: [f64; 3], velocity: [f64; 3]) -> Self {
        Self {
            at,
            velocity,
            air: at,
        }
    }
    fn fall(&mut self, dt: f64, wind: [f64; 3]) {
        self.at = add(
            self.at,
            add(scale(self.velocity, dt), [0., -0.5 * G * dt * dt, 0.]),
        );
        self.velocity[1] -= G * dt;
        self.air = add(self.air, scale(wind, dt));
    }
    /// How far drag has held a body back that is here now. Until drag has done much, one
    /// that it slows k times as much is held back k times as far. But this path goes on
    /// for ever and powder stops after a metre, so nobody is held back farther than it
    /// has flown through the air.
    fn drift(&self, now: [f64; 3]) -> [f64; 3] {
        let held = sub(now, self.at);
        let way = norm(sub(now, self.air));
        scale(held, way / (way + norm(held)).max(f64::MIN_POSITIVE))
    }
    /// The same for a body that far beside it.
    fn beside(self, by: [f64; 3]) -> Self {
        Self {
            at: add(self.at, by),
            air: add(self.air, by),
            ..self
        }
    }
    /// The same for a part of a parcel that leaves its mean path.
    fn part(self, mean: &Spray, part: &Spray) -> Self {
        let velocity = add(self.velocity, sub(part.velocity, mean.velocity));
        Self {
            velocity,
            ..self.beside(sub(part.position, mean.position))
        }
    }
}
/// The air near the truck during one tick. Everything lands within some metres
/// of it, over which the wind hardly changes.
struct Air<'a> {
    breeze: Breeze,
    floor: f64,
    gusts: &'a [Reach],
}
impl<'a> Air<'a> {
    fn of(flow: &Flow, chart: Location, truck: &oxel_vehicle::Vehicle, gusts: &'a [Reach]) -> Self {
        let feet = truck
            .wheels
            .iter()
            .map(|w| w.position[1] - w.mount.tyre.radius);
        Self {
            breeze: flow.over(chart.translated(truck.position)),
            floor: chart.local[1] + feet.fold(f64::INFINITY, f64::min),
            gusts,
        }
    }
    /// At a point in m from `origin`, which has no height of its own.
    fn at(&self, origin: Location, point: [f64; 3]) -> [f64; 3] {
        let breeze = self.breeze.at(point[1] - self.floor);
        if self.gusts.is_empty() {
            return breeze;
        }
        add(breeze, gust(self.gusts, origin.translated(point)))
    }
}
/// What the jets of this tick add to the wind at a place.
fn gust(gusts: &[Reach], at: Location) -> [f64; 3] {
    gusts
        .iter()
        .fold([0.; 3], |sum, jet| add(sum, jet.wind(at)))
}
struct Cloud {
    origin: Location,
    grains: Vec<Grain>,
    tags: Vec<Tag>,
}
/// The part of a population still above the surface its centre has reached.
/// Its mass is booked. What is left to see keeps falling and is hidden by
/// the ground or the water, one body after the other.
struct Tail {
    seen: Particle,
    left: f64,
}
/// A single piece on the ground that has its mass now. It lies there, moves
/// with the surface and is swallowed bit by bit.
struct Laid {
    seen: Particle,
    left: f64,
    bed: f64,
}
#[derive(Default)]
pub struct Debris {
    flakes: Vec<Flakes>,
    pub emission_offset: f64,
    drops: Vec<DropItem>,
    falls: Vec<Fall>,
    clouds: Vec<Cloud>,
    /// Water on the truck.
    film: film::Film,
    pub(crate) haze: Haze,
    pub(crate) flow: Flow,
    /// The jets that blow during this tick.
    pub(crate) gusts: Vec<Reach>,
    /// Of each vehicle, by the number of its first wheel.
    wakes: BTreeMap<usize, haze::Wake>,
    pub(crate) loan: crate::jet::Loan,
    tails: Vec<Tail>,
    laid: Vec<Laid>,
    /// What the wheels hold between two lumps, by their numbers.
    scoops: Vec<roost::Scoop>,
    reactions: Vec<Reactions>,
    /// Where the body of the truck stood at the end of the last tick, and how.
    stood: Option<(Location, [f64; 4])>,
    pub(crate) others: crate::others::Others,
    pub particles: sight::Sight,
    /// All that went up so far.
    pub(crate) aloft: crate::Aloft,
    /// Lumps thrown so far, which numbers them.
    serial: u32,
}

pub(crate) fn receiver(map: &mut Atlas, p: Location) -> (usize, usize) {
    let k = tile(p.cell);
    if let Some((t, i)) = map.index(p.cell)
        && map.patches[t].active
        && map.patches[t].level == 0
    {
        return (t, i);
    }
    let t = map.ensure(k, 0);
    map.replan = true;
    (t, map.patches[t].index(p.cell))
}

/// The same for what falls into water. A pool takes it in cells as wide as they
/// are, so that no drop makes a tile of the open lake fine.
fn pool(map: &mut Atlas, p: Location) -> (usize, usize) {
    let known = map.index(p.cell).filter(|&(t, _)| map.patches[t].active);
    if let Some((t, i)) = known.filter(|&(t, i)| map.patches[t].data[i].env.water.depth > FILM) {
        return (t, i);
    }
    let (t, i) = receiver(map, p);
    // A tile that nobody computed stays for a moment, for what comes next.
    if known.is_none() {
        map.patches[t].rouse();
    }
    (t, i)
}

/// Read through the exact residual surface during flight. Only a real
/// landing should allocate a disconnected patch or change its resolution.
fn landing(map: &mut Atlas, p: Location, foot: f64, water: bool) -> Option<(usize, usize)> {
    let surface =
        |c: &crate::ground::GroundCell| if water { c.env.head() } else { c.env.water.bed };
    if let Some((t, i)) = map.index(p.cell) {
        let tile = &map.patches[t];
        if tile.active && tile.level == 0 {
            return (foot <= surface(&tile.data[i])).then_some((t, i));
        }
    }
    (foot <= map.read(p.cell, surface)).then(|| {
        if water {
            pool(map, p)
        } else {
            receiver(map, p)
        }
    })
}

impl Tail {
    /// None when the population was too flat to leave anything behind.
    fn of(seen: Particle) -> Option<Self> {
        let half = |v: [f32; 3]| 0.5 * f64::from(v[1]).abs();
        let top = half(seen.strip) + half(seen.arc) + half(seen.fan) + 2. * f64::from(seen.scatter);
        let fall = (-seen.velocity[1]).max(0.);
        let left = 2. * top / (fall + (fall * fall + 2. * G * top).sqrt()).max(1e-9);
        (top > 0.01).then_some(Self { seen, left })
    }
    fn fall(&mut self, dt: f64) -> bool {
        self.left -= dt;
        let p = &mut self.seen;
        p.pace = single(p.velocity);
        p.position = p.position.translated(scale(p.velocity, dt));
        p.velocity[1] -= G * dt;
        p.age_s += dt as f32;
        self.left > 0.
    }
}

impl Laid {
    const LIES_S: f64 = 2.5;
    const SINKS_S: f64 = 1.5;
    /// Fall speed of a wet clod or a stone of 1 to 3 cm in water, and good
    /// enough for one that loses its footing.
    const DROPS_MPS: f64 = 1.;
    fn new(mut seen: Particle) -> Self {
        (seen.velocity, seen.angular_velocity) = ([0.; 3], [0.; 3]);
        // Neighbours that fell together do not go together.
        let part = f64::from(seen.id.wrapping_mul(0x9e37_79b9) >> 16) / 65536.;
        Self {
            seen,
            left: Self::SINKS_S + Self::LIES_S * (0.5 + part),
            bed: f64::NAN,
        }
    }
    fn lie(&mut self, map: &Atlas, dt: f64) {
        let r = f64::from(self.seen.solid_radius);
        let before = self.left;
        self.left -= dt;
        let p = &mut self.seen.position;
        let height = p.local[1];
        // Tyres and tools lower the ground under it now and then.
        if self.bed.is_nan() || (before * 8.).floor() != (self.left * 8.).floor() {
            self.bed = map.height(*p);
        }
        let over = (p.local[1] - self.bed - r).max(0.);
        p.local[1] -= over.min(Self::DROPS_MPS * dt);
        if self.left < Self::SINKS_S {
            p.local[1] -= 2. * r * dt / Self::SINKS_S;
        }
        self.seen.pace = [0., ((p.local[1] - height) / dt) as f32, 0.];
    }
}

fn single(v: [f64; 3]) -> [f32; 3] {
    v.map(|x| x as f32)
}

/// How the renderer sees a grain. The spread of a population comes from the
/// turning of the tyre along its arc, so both belong to the same coordinate.
fn picture(g: &Grain, position: Location, tag: Tag) -> Particle {
    let arc = add(g.source_arc_m(), scale(g.spread_m(), 12_f64.sqrt()));
    Particle {
        position,
        orientation: g.orientation,
        velocity: g.velocity,
        angular_velocity: g.spin,
        drift: single(tag.free.drift(g.position)),
        radius: g.radius() as f32,
        solid_radius: g.solid_radius() as f32,
        solid_count: g.solid_count() as f32,
        mineral_area: g.mineral_area().map(|s| s as f32),
        strip: single(g.source_strip_m()),
        arc: single(arc),
        scatter: g.scatter_m() as f32,
        moisture: g.moisture as f32,
        material: mineral(g.volumes),
        id: tag.id,
        age_s: tag.age as f32,
        ..Default::default()
    }
}

impl Debris {
    pub(crate) fn number(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }
    /// That of the vehicle on which a wheel is.
    fn wake(&self, wheel: usize) -> haze::Wake {
        let last = self.wakes.range(..=wheel).next_back();
        last.map_or_else(haze::Wake::default, |(_, wake)| *wake)
    }
    pub fn shed_snow(&mut self, anchor: Location, r: oxel_vehicle::Cargo) {
        self.shed_snow_from(anchor, r, Leaves::default());
    }
    fn shed_snow_from(&mut self, mut anchor: Location, mut r: oxel_vehicle::Cargo, leaves: Leaves) {
        r.point[1] += std::mem::take(&mut anchor.local[1]);
        let burst = self.wake(r.wheel).burst((r.wheel & 1) as u32);
        let r = self.grind(anchor, r, burst);
        let id = self.number();
        let before = self.flakes.len();
        Flakes::shatter(
            anchor,
            r,
            id,
            self.emission_offset,
            leaves,
            &mut self.flakes,
        );
        self.aloft.pieces += (self.flakes.len() - before) as u64;
    }
    pub fn airborne_snow(&self) -> f64 {
        let held = self.scoops.iter().map(roost::Scoop::snow_kg).sum::<f64>();
        0.001
            * (self.flakes.iter().map(|f| f.cargo.snow_kg).sum::<f64>()
                + self.haze.snow_kg()
                + held)
    }
    pub fn splash(&mut self, mut origin: Location, mut drop: Spray) -> bool {
        drop.position[1] += std::mem::take(&mut origin.local[1]);
        let id = self.number();
        if drop.drop_diameter() < haze::FINEST_DROP_M {
            self.haze.mist(origin, drop, id, self.emission_offset);
        } else {
            self.drops
                .push(DropItem::new(origin, drop, None, self.emission_offset, id));
        }
        true
    }
    /// Water that a tyre has parted and that is still joined.
    pub fn launch(&mut self, mut origin: Location, mut water: Spray, sheet: Sheet) {
        water.position[1] += std::mem::take(&mut origin.local[1]);
        let id = self.number();
        self.drops.push(DropItem::new(
            origin,
            water,
            Some(sheet),
            self.emission_offset,
            id,
        ));
    }
    /// The same for water that the deep only lends.
    pub fn lend(&mut self, origin: Location, water: Spray, sheet: Sheet) {
        self.launch(origin, water, sheet);
        if let Some(d) = self.drops.last_mut() {
            d.lent = true;
        }
    }
    /// Put one piece or one ready population in flight.
    pub fn throw(&mut self, anchor: Location, g: Grain) {
        self.throw_at(anchor, g, self.emission_offset);
    }
    /// The same `birth` seconds into the tick.
    fn throw_at(&mut self, mut anchor: Location, mut g: Grain, birth: f64) {
        g.position[1] += std::mem::take(&mut anchor.local[1]);
        self.aloft.pieces += 1;
        let mut tag = Tag {
            id: self.number(),
            age: 0.,
            birth,
            rides: Ride::default(),
            free: Vacuum::new(g.position, g.velocity),
        };
        if let Some(c) = self.clouds.iter_mut().find(|c| {
            c.origin
                .cell
                .iter()
                .zip(anchor.cell)
                .all(|(a, b)| a.abs_diff(b) < 4096)
        }) {
            let offset = anchor.relative_to(c.origin);
            g.position = add(g.position, offset);
            tag.free = Vacuum::new(g.position, g.velocity);
            c.grains.push(g);
            c.tags.push(tag);
        } else {
            self.clouds.push(Cloud {
                origin: anchor,
                grains: vec![g],
                tags: vec![tag],
            });
        }
    }
    /// Break a lump that covered `area` m² of a tyre and throw every piece.
    /// What rode on rubber leaves with little random motion, by assumption.
    /// Spread of the speeds with which pieces of one lump leave the rubber.
    /// Each loses its grip at its own moment while the wheel turns on.
    const LETS_GO: f64 = 0.15;
    pub fn tear(&mut self, anchor: Location, lump: Grain, tread: TreadRelease, area: f64) {
        self.burst(anchor, lump, tread, area, Self::LETS_GO, Leaves::default());
    }
    fn burst(
        &mut self,
        anchor: Location,
        lump: Grain,
        tread: TreadRelease,
        area: f64,
        loose: f64,
        leaves: Leaves,
    ) {
        let seed = self.number();
        for mut g in lump.shatter(tread, area, loose, seed) {
            let mut birth = self.emission_offset;
            if leaves.over > 0. && g.solid_count() <= 1. {
                let along = dot(sub(g.position, lump.position), tread.tangent);
                let spot = scale(tread.tangent, along);
                let (by, hub) = leaves.late(along / tread.extent[0]);
                g.position = add(sub(g.position, spot), hub);
                g.velocity = sub(g.velocity, scale(cross(tread.axle, spot), tread.omega));
                birth += by;
            }
            self.throw_at(anchor, g, birth);
        }
    }
    /// The same for a lump that comes loose all at once.
    pub fn blast(
        &mut self,
        anchor: Location,
        lump: Grain,
        tread: TreadRelease,
        area: f64,
        loose: f64,
    ) {
        self.burst(anchor, lump, tread, area, loose, Leaves::default());
    }
    pub fn step(
        &mut self,
        map: &mut Atlas,
        dt: f64,
        chart: Location,
        truck: &mut oxel_vehicle::Vehicle,
        trace: &mut crate::Diagnostics,
    ) {
        self.particles.begin();
        let mut tails = std::mem::take(&mut self.tails);
        tails.retain_mut(|t| t.fall(dt));
        let mut laid = std::mem::take(&mut self.laid);
        // Hundreds of them look at ground that may be far from the finest tiles.
        crate::workers::each(&mut laid, 16, |_, p| p.lie(map, dt));
        laid.retain(|p| p.left > 0.);
        let gusts = std::mem::take(&mut self.gusts);
        let (shell, sweep) = (
            Shell::new(truck, chart, dt).stood(self.stood),
            Sweep::among(truck, self.others.around(chart, dt)),
        );
        self.stood = Some((chart.translated(truck.position), truck.orientation));
        let mut reactions = Reactions::default();
        let sky = haze::Weather {
            flow: self.flow,
            chart,
            truck,
            gusts: &gusts,
            shell: &shell,
            sweep: &sweep,
        };
        self.haze
            .step(map, dt, &sky, &mut reactions, &mut self.particles);
        if !(self.flakes.is_empty()
            && self.drops.is_empty()
            && self.falls.is_empty()
            && self.film.is_empty()
            && self.clouds.is_empty())
        {
            let air = Air::of(&self.flow, chart, truck, &gusts);
            snow::fly(
                &mut self.flakes,
                map,
                dt,
                &air,
                &shell,
                &sweep,
                &mut reactions,
                &mut self.particles,
                &mut tails,
                &mut laid,
            );
            for (i, blow) in self.fly_water(map, dt, &air, &shell, &sweep, truck, trace, &mut tails)
            {
                reactions.give(i, blow);
            }
            for cloud in &mut self.clouds {
                cloud.fly(
                    map,
                    dt,
                    &air,
                    &shell,
                    &sweep,
                    &mut reactions,
                    trace,
                    &mut self.particles,
                    &mut tails,
                    &mut laid,
                );
            }
            self.clouds.retain(|g| !g.grains.is_empty());
        }
        reactions.apply(truck, trace);
        self.others.book(&sweep.others, reactions);
        self.particles.extend(
            tails
                .iter()
                .map(|t| t.seen)
                .chain(laid.iter().map(|p| p.seen)),
        );
        self.tails = tails;
        self.laid = laid;
        self.emission_offset = 0.;
        self.aloft.puffs = self.haze.formed;
    }
    /// A round cloud of dry dirt at rest, `sigma` metres wide.
    pub(crate) fn puff(&mut self, mut origin: Location, kg: f64, diameter: f64, sigma: f64) {
        let at = [0., std::mem::take(&mut origin.local[1]), 0.];
        let id = self.number();
        let minerals = [0., 0., kg / oxel_soil::BULK_DENSITY[2], 0.];
        self.haze.place(haze::Puff {
            sigma,
            diameter,
            minerals,
            ..haze::Puff::new(origin, at, [0.; 3], id)
        });
    }
    pub(crate) fn wet(&self) -> &[film::Wet] {
        &self.film.patches
    }
    /// Water in the air and on the truck, less what lies in the books of the deep, m³.
    pub fn water(&self) -> f64 {
        self.drops
            .iter()
            .map(|d| d.spray.volume * d.copies())
            .chain(self.falls.iter().map(|f| f.spray.volume))
            .sum::<f64>()
            + self.film.water()
            + self.haze.water()
            - self.loan.out
    }
    pub fn minerals(&self) -> [f64; 4] {
        let mut sum = self.haze.minerals();
        for held in &self.scoops {
            for (dst, v) in sum.iter_mut().zip(held.soil()) {
                *dst += v;
            }
        }
        for group in &self.clouds {
            for g in &group.grains {
                for (dst, v) in sum.iter_mut().zip(g.volumes) {
                    *dst += v;
                }
            }
        }
        let loads = self
            .drops
            .iter()
            .map(|d| (d.copies(), &d.spray.cargo))
            .chain(self.falls.iter().map(|f| (1., &f.spray.cargo)))
            .chain(self.film.cargo().map(|c| (1., c)));
        for (n, cargo) in loads {
            for (dst, a) in sum.iter_mut().zip(cargo[4..].as_chunks::<3>().0) {
                *dst += n * a.iter().sum::<f64>();
            }
        }
        sum
    }
}

impl Cloud {
    #[expect(
        clippy::too_many_arguments,
        reason = "each one is a different part of the world, and they are lent apart"
    )]
    fn fly(
        &mut self,
        map: &mut Atlas,
        dt: f64,
        air: &Air,
        shell: &Shell,
        sweep: &Sweep,
        reactions: &mut Reactions,
        trace: &mut crate::Diagnostics,
        particles: &mut Vec<Particle>,
        tails: &mut Vec<Tail>,
        laid: &mut Vec<Laid>,
    ) {
        let origin = self.origin;
        // Old grains coexist at t=0. Newly emitted sectors are still
        // attached to their lugs then. Integrate just the time since
        // their actual substep midpoint and meet the others at t=dt.
        let old = self.tags.iter().take_while(|t| t.age > 0.).count();
        // Where each piece was, before those that met move each other apart.
        let mut flown: Vec<Flown> = self
            .tags
            .iter()
            .zip(&self.grains)
            .enumerate()
            .map(|(at, (t, g))| Flown {
                at,
                from: g.position,
                dt: (dt - t.birth).max(0.),
                aloft: None,
            })
            .collect();
        collide_all(&mut self.grains[..old]);
        // Pieces still in the air afterwards touch nothing but the truck and
        // can go side by side. The others change the ground one by one.
        const BATCH: usize = 64;
        let mut sums = vec![(Reactions::default(), [0.; 3]); flown.len().div_ceil(BATCH)];
        let (grains, ground) = (&self.grains, &*map);
        crate::workers::ranges(&mut flown, BATCH, &mut sums, |part| {
            let mut out = (Reactions::default(), [0.; 3]);
            for f in part {
                let mut way = Way {
                    origin,
                    dt: f.dt,
                    air,
                    shell,
                    sweep,
                    reactions: &mut out.0,
                    drag: &mut out.1,
                    struck: false,
                    aside: [0.; 3],
                };
                f.aloft = way
                    .aloft(&grains[f.at], ground)
                    .map(|g| (g, way.struck, way.aside));
            }
            out
        });
        for (r, drag) in sums {
            reactions.merge(r);
            trace.solid_air_ns = add(trace.solid_air_ns, drag);
        }
        let mut kept = 0;
        for f in flown {
            let (mut grain, mut tag) = (self.grains[f.at], self.tags[f.at]);
            let (tick, dt) = (dt, f.dt);
            tag.birth = 0.;
            tag.age += dt.max(f64::MIN_POSITIVE);
            tag.free.fall(dt, air.at(origin, f.from));
            let crumbs = grain.solid_count() > 1.;
            let (mut landed, struck, aside) = if let Some((next, struck, aside)) = f.aloft {
                grain = next;
                (false, struck, aside)
            } else {
                let mut way = Way {
                    origin,
                    dt,
                    air,
                    shell,
                    sweep,
                    reactions,
                    drag: &mut trace.solid_air_ns,
                    struck: false,
                    aside: [0.; 3],
                };
                (
                    if crumbs {
                        way.crumbs(&mut grain, map)
                    } else {
                        way.piece(&mut grain, map)
                    },
                    way.struck,
                    way.aside,
                )
            };
            tag.free = if struck {
                Vacuum::new(grain.position, grain.velocity)
            } else {
                tag.free.beside(aside)
            };
            if crumbs && tag.rides.on(struck, dt) && !landed {
                blown::strew(&mut grain, f.from, origin, map);
                landed = true;
            }
            let position = origin.translated(grain.position);
            // One that is older than the tick has come farther than in it.
            let pace = single(scale(sub(grain.position, f.from), 1. / tick.max(dt)));
            let seen = Particle {
                pace,
                ..picture(&grain, position, tag)
            };
            if landed {
                if crumbs {
                    tails.extend(Tail::of(seen));
                } else if map.read(position.cell, |c| c.env.snow_depth) <= 0. {
                    laid.push(Laid::new(seen));
                }
                continue;
            }
            particles.push(seen);
            (self.grains[kept], self.tags[kept]) = (grain, tag);
            kept += 1;
        }
        self.grains.truncate(kept);
        self.tags.truncate(kept);
    }
}

/// A grain by its place in the cloud, where it was before the tick, and its
/// state after it with the last two of its [`Way`], if it stays clear of the
/// ground.
struct Flown {
    at: usize,
    from: [f64; 3],
    dt: f64,
    aloft: Option<(Grain, bool, [f64; 3])>,
}

/// One tick of flight among the truck and the ground.
struct Way<'a> {
    origin: Location,
    dt: f64,
    air: &'a Air<'a>,
    shell: &'a Shell,
    sweep: &'a Sweep,
    reactions: &'a mut Reactions,
    /// Impulse given to the air.
    drag: &'a mut [f64; 3],
    /// The truck has stopped the piece.
    struck: bool,
    /// How far the middle of a crowd has moved because the truck cut it short.
    aside: [f64; 3],
}

impl Way<'_> {
    /// Fly past everything through air that moves. Drag knows only the speed
    /// against the air. Returns the impulse on it.
    fn glide(&self, grain: &mut Grain) -> [f64; 3] {
        let wind = self.air.at(self.origin, grain.position);
        let way = scale(wind, self.dt);
        grain.velocity = sub(grain.velocity, wind);
        let drag = grain.fly(self.dt);
        grain.velocity = add(grain.velocity, wind);
        grain.position = add(grain.position, way);
        grain.travel = add(grain.travel, way);
        drag
    }
    /// Fly and bounce off the truck. The ground is not looked at.
    fn fly(&mut self, grain: &mut Grain) {
        let previous = grain.position;
        *self.drag = add(*self.drag, self.glide(grain));
        self.strike(grain, previous);
    }
    /// The grain a tick later, or None if it gets near the ground.
    fn aloft(&mut self, grain: &Grain, map: &Atlas) -> Option<Grain> {
        let mut next = *grain;
        let air = self.glide(&mut next);
        let origin = self.origin;
        let clear = |g: &Grain| {
            let s = map.sample(origin.translated(g.position));
            let foot = s.height + s.water + g.solid_radius();
            // One that comes up through water has more than air in its way.
            g.position[1] > foot + CLEAR_M && (s.water <= 0. || grain.position[1] > foot)
        };
        if !clear(&next) {
            return None;
        }
        let before = self.reactions.clone();
        if self.strike(&mut next, grain.position) && !clear(&next) {
            *self.reactions = before;
            self.struck = false;
            return None;
        }
        *self.drag = add(*self.drag, air);
        self.confine(&mut next);
        Some(next)
    }
    /// Keep a population on its side of the truck's panels.
    fn confine(&mut self, grain: &mut Grain) {
        if grain.solid_count() <= 1. {
            return;
        }
        let (sides, scatter) = grain.patch();
        let mut crowd = Crowd { sides, scatter };
        if let Some(by) = self.shell.confine(self.origin, grain.position, &mut crowd) {
            // Between a wheel and its house there is only that much room.
            let to = add(grain.position, by);
            if !self.sweep.presses(self.shell, self.origin, to) {
                grain.position = to;
                grain.travel = add(grain.travel, by);
            }
            grain.squeeze(crowd.sides, crowd.scatter);
            self.aside = by;
        }
    }
    fn strike(&mut self, grain: &mut Grain, previous: [f64; 3]) -> bool {
        let free = grain.position;
        let (mass, radius) = (grain.mass(), grain.solid_radius());
        // Of a crowd the crumbs that bounce meet those that still come. So it comes to
        // lie, and its `Ride` counts on.
        let bounce = if grain.solid_count() > 1. {
            0.
        } else {
            grain.panel_restitution()
        };
        let hit = self.sweep.constrain(
            self.shell,
            self.origin,
            previous,
            &mut grain.position,
            &mut grain.velocity,
            mass,
            radius,
            bounce,
            self.dt,
            self.reactions,
            |_, _| false,
        );
        if hit {
            grain.travel = add(grain.travel, sub(grain.position, free));
            self.struck = true;
        }
        hit
    }
    /// Small crumbs stop where they strike. They are finer than the ground is
    /// rough, so what a stone would bounce and roll is lost between the grains.
    fn crumbs(&mut self, grain: &mut Grain, map: &mut Atlas) -> bool {
        let previous = grain.position;
        let s = map.sample(self.origin.translated(previous));
        if s.water > 0.
            && grain.velocity[1] > 0.
            && previous[1] - grain.solid_radius() < s.height + s.water
        {
            return self.roll(grain, map);
        }
        self.fly(grain);
        self.confine(grain);
        if grain.velocity[1] > 0. {
            return false;
        }
        let foot = grain.position[1] - grain.solid_radius();
        if landing(map, self.origin.translated(grain.position), foot, true).is_none() {
            return false;
        }
        blown::strew(grain, previous, self.origin, map);
        true
    }
    /// A stone or a clod at the ground. Soft ground keeps a stone that comes
    /// in hard enough and any clod, whose corners do not roll on it. Hard
    /// ground flattens a clod or throws it back. Water takes everything.
    fn piece(&mut self, grain: &mut Grain, map: &mut Atlas) -> bool {
        let previous = grain.position;
        let mut next = *grain;
        let air = self.glide(&mut next);
        let r = grain.solid_radius();
        let s = map.sample(self.origin.translated(next.position));
        let blow =
            0.5 * grain.mass() / grain.volume() * next.velocity.iter().map(|v| v * v).sum::<f64>();
        let own = crush_pressure(grain.volumes, grain.moisture);
        let bed = if s.snow > r || s.water > r {
            0.
        } else if s.overburden < r {
            f64::INFINITY
        } else {
            bearing_pressure(s.material, s.moisture, 2. * r)
        };
        if s.material[0] > 0.3
            && s.overburden > 2. * r
            && s.water < r
            && s.snow < r
            && r <= BED_STONE_M
        {
            *grain = next;
            *self.drag = add(*self.drag, air);
            return !self.strike(grain, previous) && self.hop(grain, previous, s.height, map);
        }
        let clod = own.is_finite() && bed.is_finite();
        if next.velocity[1] < 0. && (clod || blow > bed.min(own)) {
            *grain = next;
            *self.drag = add(*self.drag, air);
            if !self.strike(grain, previous) {
                lay(grain, previous, self.origin, map);
                return true;
            }
            return false;
        }
        self.roll(grain, map)
    }
    /// Come down on a bed of stones, and leave it again if fast enough.
    fn hop(&mut self, grain: &mut Grain, previous: [f64; 3], bed: f64, map: &mut Atlas) -> bool {
        let foot = grain.position[1] - grain.solid_radius();
        if foot > bed || grain.velocity[1] > 0. {
            return false;
        }
        let speed = grain.velocity.iter().map(|v| v * v).sum::<f64>().sqrt();
        if speed < HOPS_MPS {
            lay(grain, previous, self.origin, map);
            return true;
        }
        grain.position[1] += bed - foot;
        grain.velocity[1] = -grain.velocity[1].min(-0.2 * speed);
        for (v, k) in grain.velocity.iter_mut().zip(HOP_KEEPS) {
            *v *= k;
        }
        false
    }
    /// Bounce and roll until it lies still, or make way through water.
    fn roll(&mut self, grain: &mut Grain, map: &mut Atlas) -> bool {
        let (origin, dt) = (self.origin, self.dt);
        let previous = grain.position;
        let [x, y, z] = grain.position;
        let at = origin.translated([x + dt * grain.velocity[0], y, z + dt * grain.velocity[2]]);
        let s = map.sample(at);
        let g = Ground {
            height: s.height,
            normal: s.normal,
            moisture: s.moisture,
            water_depth: s.water,
            water_velocity: s.flow,
            soil_depth: s.overburden,
        };
        // All intervals of this contact use one receiving column.
        // Resolve it lazily on the first wet interval, keeping the
        // exact constrained impulse and update order for every kick.
        let (mut contact, mut pushed) = (None, 0.);
        let (mut done, air) = grain.step_atmosphere(g, dt, |impulse| {
            let (t, i, area) = *contact.get_or_insert_with(|| {
                let (t, i) = pool(map, at);
                (t, i, map.patches[t].area())
            });
            let given = map.patches[t].data[i].env.add_impulse(area, impulse);
            pushed += given[0].hypot(given[1]);
            given
        });
        if let Some((t, i, _)) = contact {
            map.replan |= map.patches[t].take_in(map.serial, i, 0., 0., pushed / 1000.);
        }
        *self.drag = add(*self.drag, air);
        if self.strike(grain, previous) {
            grain.rest_time = 0.;
            done = false;
        }
        if done {
            settle(grain, origin.translated(grain.position), map);
        }
        done
    }
}

/// Hand a resting piece to the ground under it.
fn settle(grain: &mut Grain, at: Location, map: &mut Atlas) {
    receiver(map, at);
    let Some(crate::atlas::leaf::Spot { sheet, cell: i }) = map.open(at) else {
        unreachable!("a receiver is there")
    };
    let serial = map.serial;
    let tile = map.sheet_mut(sheet);
    let area = tile.area();
    let delta = tile.point(i).relative_to(at);
    grain.travel[0] += delta[0];
    grain.travel[2] += delta[2];
    let (before, ran) = (tile.data[i].layer.depth(), tile.rubble_speed(i));
    tile.data[i].layer.settle(grain, area);
    tile.data[i].sync();
    tile.touch_cell(serial, i);
    tile.awake = 2.;
    tile.disturb(i);
    tile.heap(i, tile.data[i].layer.depth() - before);
    // It gives its momentum to the whole column. A trace of rubble that lay there
    // can't have all of it and run off at a thousand kilometres a second.
    tile.slow_rubble(i, ran.max(1.));
    map.close(sheet);
    map.replan = true;
}

/// Stop where the path from `previous` met the surface.
fn lay(grain: &mut Grain, previous: [f64; 3], origin: Location, map: &mut Atlas) {
    let radius = grain.solid_radius();
    let foot = grain.position[1] - radius;
    let head = map.read(origin.translated(grain.position).cell, |c| c.env.head());
    let drop = previous[1] - grain.position[1];
    let back = if drop > 0. {
        ((head - foot) / drop).clamp(0., 1.)
    } else {
        0.
    };
    let step = scale(sub(previous, grain.position), back);
    grain.position = add(grain.position, step);
    grain.travel = add(grain.travel, step);
    let at = origin.translated(grain.position);
    let (t, i) = pool(map, at);
    let tile = &mut map.patches[t];
    let area = tile.area();
    let cell = &mut tile.data[i];
    let depth = cell.env.water.depth;
    let suspended = depth > 0.004 && radius < 0.001;
    if depth > radius.max(0.004) {
        // What stops in water leaves its momentum there, and grains of sand
        // and finer stay in it.
        let given = cell.env.add_impulse(
            area,
            [grain.velocity[0], grain.velocity[2]].map(|v| v * grain.mass()),
        );
        if suspended {
            for (k, v) in grain.volumes.into_iter().enumerate() {
                cell.env.suspend(k, v / area);
            }
        }
        let silt = if suspended {
            grain.volumes.iter().sum()
        } else {
            0.
        };
        map.replan |= tile.take_in(map.serial, i, 0., silt, given[0].hypot(given[1]) / 1000.);
    }
    if !suspended {
        let mut rest = *grain;
        rest.velocity = [0.; 3];
        settle(&mut rest, at, map);
        grain.travel = rest.travel;
    }
}

#[cfg(test)]
mod windscreen_tests {
    use crate::Controls;
    use crate::divide::Scenario;
    use oxel_hydro::Spray;

    #[test]
    fn unbroken_windscreen_stops_a_packet() {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let p = w.truck.position;
        // A glancing jet aimed at the windscreen from just above the hood.
        let s = Spray {
            position: [p[0], p[1] + 0.73, p[2] + 0.90],
            velocity: [0., 0., -32.],
            volume: 1.0e-5,
            diameter: 0.003,
            ..Default::default()
        };
        assert!(w.bed.debris.splash(w.bed.origin, s));
        w.step(1. / 60., Controls::default());
        // All of it runs down in front of the glass.
        let on: Vec<_> = w.bed.debris.film.sides().collect();
        let [(face, volume)] = on[..] else {
            panic!("{on:?}")
        };
        assert!((volume - s.volume).abs() < 1e-9, "{volume} m3");
        assert!(
            face.axis() == 2 && face.up && (0.59..0.6).contains(&face.end(2, true)),
            "jet entered the cabin, it is on {face:?}"
        );
        assert!(!w.particles().iter().any(|p| p.water));
    }
}

#[cfg(test)]
mod address_tests {
    use super::*;
    use crate::divide::Scenario;
    use crate::{CELL, site::Site};

    #[test]
    fn a_cached_but_inactive_receiver_is_promoted_by_a_real_impact_only() {
        let mut map = Atlas::new(Site::divide(Scenario::Rollover, 42));
        let p = Location::new(0.2, 0., -8.);
        map.activate(Location::at_cell(1 << 90, -(1 << 90)), p);
        let key = tile(p.cell);
        for water in [false, true] {
            assert!(!map.patches[map.ids[&key]].active);
            assert!(landing(&mut map, p, 5., water).is_none());
            assert!(!map.patches[map.ids[&key]].active);
        }
        let (t, _) = landing(&mut map, p, 0., true).unwrap();
        assert!(map.patches[t].active && map.replan);
    }

    #[test]
    fn first_impact_uses_a_fine_slot_even_after_a_remote_departure() {
        let mut map = Atlas::new(Site::divide(Scenario::ProvingGround, 42));
        let key = [-((1_i128 << 92) + 17), 1_i128 << 104];
        let p = Location::at_cell(key[0] * 16 + 3, key[1] * 16 + 15);
        for start in [None, Some(2), Some(3)] {
            if let Some(level) = start {
                map.ensure(key, level);
            }
            map.replan = false;
            let (t, i) = receiver(&mut map, p);
            assert_eq!(map.patches[t].area(), CELL * CELL);
            assert_eq!(i, 243);
            assert!(map.replan);
        }
    }
}

#[cfg(test)]
mod solid_tests {
    use super::*;
    use crate::divide::Scenario;
    use crate::{Controls, Medium, TyreKind};
    use oxel_systems::math::*;
    use oxel_vehicle::rigid::HULL_BOXES;

    fn inside(p: Vec3) -> f64 {
        HULL_BOXES
            .iter()
            .map(|[a, b]| {
                (0..3)
                    .map(|j| (p[j] - a[j]).min(b[j] - p[j]))
                    .fold(f64::INFINITY, f64::min)
            })
            .fold(0., f64::max)
    }
    fn strike(wheel: bool) {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let hub = w.truck.wheels[1].position;
        let p = w.truck.position;
        let (start, v) = if wheel {
            (add(hub, [0.42, 0.22, 0.]), [-28., 0., 0.])
        } else {
            (add(p, [0., 0.73, 0.90]), [0., 0., -32.])
        };
        let g = Grain::new(start, v, [0., 0.00002, 0., 0.]);
        w.bed.debris.throw(w.bed.origin, g);
        let (p0, _) = w.truck.momenta();
        let bed = &mut w.bed;
        bed.debris.step(
            &mut bed.map,
            1. / 60.,
            bed.origin,
            &mut w.truck,
            &mut bed.trace,
        );
        let particle = &bed.debris.particles[0];
        let endpoint = particle.position.relative_to(bed.origin);
        let offset = if wheel {
            endpoint[0] - hub[0]
        } else {
            endpoint[2] - p[2]
        };
        assert!(
            offset > if wheel { 0.16 } else { 0.59 },
            "endpoint = {endpoint:?} v = {:?}",
            particle.velocity
        );
        assert_eq!(bed.trace.solid_hits, 1);
        assert_eq!(bed.trace.wheel_hits, u64::from(wheel));
        let j = bed.trace.solid_impulse_ns;
        assert!(norm(j) > 0.1);
        assert!(norm(sub(sub(w.truck.momenta().0, p0), j)) < 1e-8);
        let k = if wheel { 0 } else { 2 };
        assert!(
            ((v[k] - particle.velocity[k]) * g.mass() - j[k] - bed.trace.solid_air_ns[k]).abs()
                < 1e-9
        );
        assert_eq!(bed.debris.minerals(), g.volumes);
    }
    #[test]
    fn windscreen_blocks_a_fast_solid() {
        strike(false)
    }
    #[test]
    fn steered_hub_receives_solid_momentum() {
        strike(true)
    }

    #[test]
    fn an_off_axis_panel_strike_only_deflects_the_intercepted_water() {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let body = w.truck.position;
        let s = Spray {
            position: add(body, [0.64, 0.83, 0.704]),
            velocity: [0., -10., 0.],
            volume: 1.2e-5,
            diameter: 0.002,
            spray_spread: [0., 0.157, 0.],
            spray_velocity_spread: [0., 0.6, 0.],
            spray_arc: [0., 0.02, 0.],
            ..Default::default()
        };
        let mut free = s;
        free.step(1. / 60.);
        let [lower, upper] = free.flight_nodes();
        assert!(free.position[1] - body[1] > 0.60 && inside(sub(lower.position, body)) > 0.03);
        let p0 = w.truck.momenta().0;
        let b = &mut w.bed;
        assert!(b.debris.splash(b.origin, s));
        b.debris
            .step(&mut b.map, 1. / 60., b.origin, &mut w.truck, &mut b.trace);
        assert_eq!(b.trace.spray_hits, 1);
        assert!((b.debris.water() + b.debris.haze.vapour_m3 - s.volume).abs() < 1e-16);
        // One path has ended on the door, and the other flies on.
        let on: Vec<_> = b.debris.film.sides().collect();
        let [(face, volume)] = on[..] else {
            panic!("{on:?}")
        };
        assert!((volume - lower.volume).abs() < 1e-10);
        assert!(
            face.axis() == 1 && face.up && face.end(1, true) == 0.60,
            "{face:?}"
        );
        let [miss] = &b.debris.particles[..] else {
            panic!("both paths have ended")
        };
        assert!(norm(sub(miss.position.relative_to(b.origin), upper.position)) < 1e-10);
        assert!(norm(sub(miss.velocity, upper.velocity)) < 1e-10);
        // The film has its weight on it from the first tick.
        let kg = lower.volume * oxel_hydro::WATER_DENSITY;
        let j = scale(sub(lower.velocity, [0., G / 60., 0.]), kg);
        let given = b.trace.spray_impulse_ns;
        // It keeps what little the wind gives it.
        assert!(
            norm(sub(given, j)) < 1e-4 * norm(j),
            "{given:?} N s and not {j:?}"
        );
        assert!(norm(sub(sub(w.truck.momenta().0, p0), given)) < 1e-9);
    }

    #[test]
    fn first_water_landing_leaves_the_other_path_in_flight() {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let p = Location::new(0.07, 0., -19.7);
        let b = &mut w.bed;
        let old = b.map.full(p.cell).env;
        let mut s = Spray {
            position: [0., old.head() + 0.075, 0.],
            velocity: [0., -1., 0.],
            volume: 1.2e-5,
            diameter: 0.002,
            spray_spread: [0., 0.07, 0.],
            ..Default::default()
        };
        s.cargo[4] = 1.2e-7;
        assert!(b.debris.splash(p, s));
        for k in 0..12 {
            b.debris
                .step(&mut b.map, 1. / 60., b.origin, &mut w.truck, &mut b.trace);
            let bed = b.map.full(p.cell).env.water;
            let landed = (bed.depth - old.water.depth) * crate::CELL.powi(2);
            let mineral = (bed.cargo[4] - old.water.cargo[4]) * crate::CELL.powi(2);
            assert!((b.debris.water() + landed - s.volume).abs() < 1e-14);
            assert!((b.debris.minerals()[0] + mineral - s.cargo[4]).abs() < 1e-15);
            if k == 0 {
                // The lowest drops of the first path are down, the highest still on their way.
                let [half, falling] = [s.volume * 0.5, b.debris.water() - s.volume * 0.5];
                assert_eq!((b.debris.drops.len(), b.debris.falls.len()), (1, 1));
                assert_eq!(b.debris.drops[0].spray.volume, half);
                assert!(
                    0. < falling && falling < half,
                    "{falling} m³ of {half} are falling"
                );
            }
        }
        assert_eq!(b.debris.water(), 0.);
    }

    #[test]
    fn sidewall_stops_a_jet_and_desaturates_its_normal_spread() {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let hub = w.truck.wheels[1].position;
        let s = Spray {
            position: add(hub, [0.44, 0.17, 0.]),
            velocity: [-27., 0., 0.],
            volume: 1.2e-5,
            diameter: 0.002,
            spray_spread: [0.014, 0., 0.],
            spray_velocity_spread: [1.2, 0., 0.],
            spray_arc: [0.002, 0., 0.],
            ..Default::default()
        };
        let mut free = s;
        free.step(1. / 60.);
        assert!(free.position[0] - hub[0] < 0.12);
        let p0 = w.truck.momenta().0;
        let bed = &mut w.bed;
        assert!(bed.debris.splash(bed.origin, s));
        bed.debris.step(
            &mut bed.map,
            1. / 60.,
            bed.origin,
            &mut w.truck,
            &mut bed.trace,
        );
        let axis = rotate(w.truck.wheels[1].orientation, [1., 0., 0.]);
        let [a, b] = &bed.debris.particles[..] else {
            panic!("expected two paths")
        };
        for p in [a, b] {
            let local = p.position.relative_to(bed.origin);
            let (dist, normal) = oxel_vehicle::rigid::tyre_distance(axis, sub(local, hub));
            assert!(
                dist >= s.drop_diameter() * 0.5 - 1e-8,
                "inside wheel by {} m",
                -dist
            );
            for span in [p.fan, p.arc, p.strip] {
                assert!(
                    dot(span.map(f64::from), normal).abs() < 1e-4,
                    "{span:?} along {normal:?}"
                );
            }
        }
        assert_eq!(bed.trace.spray_hits, 2);
        let mean = scale(add(a.velocity, b.velocity), 0.5);
        let expected = scale(
            sub(free.velocity, mean),
            s.volume * oxel_hydro::WATER_DENSITY,
        );
        assert!(expected[0] < -0.1);
        assert!(norm(sub(bed.trace.spray_impulse_ns, expected)) < 1e-12);
        assert!(norm(sub(sub(w.truck.momenta().0, p0), expected)) < 1e-9);
        assert_eq!(bed.debris.water(), s.volume);
    }

    /// Drives off with this much pedal, turns and brakes. Stones that were in a tyre
    /// over all that flew, one count for each tick, and how deep the deepest was, m.
    fn stones_in_tyres(pedal: f64) -> ([usize; 2], f64) {
        let mut w = crate::divide::open(Scenario::ProvingGround, 42);
        let mut deep = [0.0_f64; 2];
        let mut count = [0; 2];
        let mut checked = [0; 2];
        let mut worst = [0; 2];
        let mut rubber = [0; 2];
        let mut depth = [0.0_f64; 2];
        let mut at = [0; 2];
        let mut path_count = 0;
        let mut path_hits = 0;
        let mut path_max = 0_f64;
        for tick in 0..360 {
            w.step(
                1. / 60.,
                Controls {
                    tyre: TyreKind::OffRoad,
                    throttle: if tick < 165 {
                        pedal
                    } else if tick < 195 {
                        0.4
                    } else {
                        0.
                    },
                    steer: if (165..195).contains(&tick) { 0.2 } else { 0. },
                    brake: tick >= 195,
                    ..Default::default()
                },
            );
            let sweep = Sweep::new(&w.truck);
            // Haze goes round the body, and what has landed is below it.
            let airborne = w
                .particles()
                .iter()
                .filter(|p| p.within == Medium::Air)
                .count();
            let flying = airborne - w.bed.debris.tails.len() - w.bed.debris.laid.len();
            for p in w.particles()[..flying].iter().filter(|p| !p.haze) {
                let rel = p.position.relative_to(w.bed.origin);
                if p.water {
                    let local = inverse(w.truck.orientation, sub(rel, w.truck.position));
                    let gap = inside(local).max(-sweep.tyre_gap(rel));
                    path_count += 1;
                    path_hits += usize::from(gap > 1e-8);
                    path_max = path_max.max(gap);
                }
                let k = usize::from(p.water);
                checked[k] += 1;
                let penetration = -sweep.tyre_gap(rel);
                if penetration > depth[k] {
                    depth[k] = penetration;
                    at[k] = tick + 1;
                }
                // A stone that touches the ground is pinched under a tyre that digs, by
                // less than its own width.
                let wide = 2. * f64::from(p.radius);
                let lies = || {
                    rel[1] - oxel_systems::ground::Ground::sample(&w.bed, rel[0], rel[2]).height
                        < 0.6 * wide
                };
                rubber[k] += usize::from(
                    penetration
                        > if p.water {
                            1e-8
                        } else if lies() {
                            wide
                        } else {
                            2e-3
                        },
                );
                let dist = inside(inverse(w.truck.orientation, sub(rel, w.truck.position)));
                if dist > deep[k] {
                    deep[k] = dist;
                    worst[k] = tick + 1;
                }
                count[k] += usize::from(dist > 1e-8);
            }
        }
        let d = w.diagnostics();
        eprintln!("swept water paths {path_count}, inside {path_hits}, max {path_max} m");
        assert_eq!(path_hits, 0);
        eprintln!(
            "field solid/water points {checked:?} inside {count:?}, deepest {deep:?} at {worst:?}, hits {} (wheel {}) and {}",
            d.solid_hits, d.wheel_hits, d.spray_hits
        );
        assert!(checked.iter().all(|&n| n > 0));
        assert_eq!(count, [0, 0]);
        eprintln!("inside wheels {rubber:?} deepest {depth:?} at {at:?}");
        assert_eq!(rubber[1], 0);
        assert!(d.is_finite());
        ([rubber[0], checked[0]], depth[0])
    }
    #[test]
    fn full_field_trajectory_respects_union() {
        use rayon::prelude::*;
        let starts: Vec<_> = (0..8)
            .into_par_iter()
            .map(|i| stones_in_tyres(1. - 0.005 * f64::from(i)))
            .collect();
        let [inside, flew] = [0, 1].map(|k| starts.iter().map(|(n, _)| n[k]).sum::<usize>());
        let deepest = starts.iter().map(|s| s.1).fold(0., f64::max);
        eprintln!("{inside} of {flew} stones in a tyre, {deepest} m deep");
        // Ideally none are inside a tyre; a tiny fraction (up to 25 mm deep) still
        // occur across starts, and which ones they are changes with the last bit of a law.
        assert!(inside * 100_000 <= flew, "{starts:?}");
        assert!(deepest < 0.03, "{starts:?}");
    }
}
