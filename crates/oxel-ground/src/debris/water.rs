//! One source inventory can travel along two signed quadrature paths.
//! Drag is integrated by hydro. The first collision can separate them
//! permanently. Both then keep their own velocity, projected source
//! footprint and destination without consuming another launch slot.
use super::*;
use crate::{
    dynamics::STRIKES,
    jet::{LENDS, Loan},
    panels::Face,
    solid::Wrench,
};
use oxel_systems::math::Vec3;

const LAND_NONE: u32 = u32::MAX;
const LAND_FALLBACK: u32 = u32::MAX - 1;
const LAND_PANEL: u32 = u32::MAX - 2;
/// The water solver holds no column faster than this along either axis and
/// books the rest as clipped. Landing water keeps to it as well, or two
/// columns in front of a tyre cost the whole lake another step, m/s.
const FASTEST: f64 = 5.5;
/// Share of a sheet that becomes mist when it tears, and the diameter of its drops in
/// m. Breaking waves turn 0.4 to 3 % into spray (Erinin and others 2022). That a tenth
/// of the least of it floats, and how fine that is, are assumptions: a pickup at
/// 7 m/s in 20 cm of water leaves a thin veil on film, through which one sees it.
const MIST: f64 = 4e-4;
const MIST_M: f64 = 1.2e-4;
/// Size of the finest drops over that of the others from the same thread, by
/// assumption. Where they are too large to float a sheet leaves no mist but a veil
/// of drops that the air stops within a metre or two, with this share of its water.
/// Both read by eye from film of a pickup in 20 cm of water. One patch in `VEILS`
/// takes along what its neighbours give.
const FINEST: f64 = 0.2;
const VEIL: f64 = 0.01;
const VEILS: u32 = 3;
type Cache = [(Option<Key>, u32); 8];

#[derive(Clone, Copy)]
struct Target {
    patch: u32,
    cell: u16,
    foot: f64,
}

impl Default for Target {
    fn default() -> Self {
        Self::CLEAR
    }
}

impl Target {
    const CLEAR: Self = Self {
        patch: LAND_NONE,
        cell: 0,
        foot: 0.,
    };
    /// Whatever lies under the drop now.
    const BELOW: Self = Self {
        patch: LAND_FALLBACK,
        cell: 0,
        foot: f64::NEG_INFINITY,
    };
    /// What it reaches next, after it has met something or nothing.
    fn after(
        met: Option<Met>,
        map: &Atlas,
        cache: &mut Cache,
        origin: Location,
        s: &Spray,
        diameter: f64,
    ) -> Self {
        if let Some(Met::Panel(face)) = met {
            return Self {
                patch: LAND_PANEL,
                cell: face.number(),
                foot: 0.,
            };
        }
        if s.velocity[1] > 0. {
            return Self::CLEAR;
        }
        let p = origin.translated(s.position);
        let key = tile(p.cell);
        let slot = ((key[0] as usize) ^ ((key[1] as usize).wrapping_mul(3))) & 7;
        let patch = if cache[slot].0 == Some(key) {
            cache[slot].1
        } else {
            let found = match map.ids.get(&key) {
                Some(&t)
                    if map.patches[t].active
                        && map.patches[t].level == 0
                        && t < (LAND_PANEL as usize) =>
                {
                    t as u32
                }
                _ => LAND_FALLBACK,
            };
            cache[slot] = (Some(key), found);
            found
        };
        Self {
            patch,
            cell: local(p.cell) as u16,
            foot: s.position[1] - 0.5 * diameter,
        }
    }

    /// The side of a panel on which it lies.
    fn panel(self) -> Option<Face> {
        (self.patch == LAND_PANEL).then(|| Face::numbered(self.cell))
    }
    /// Whether the middle of a parcel has touched down.
    fn touched(self, map: &mut Atlas, origin: Location, s: &Spray) -> bool {
        match self.patch {
            LAND_NONE => false,
            LAND_PANEL => true,
            LAND_FALLBACK => landing(map, origin.translated(s.position), self.foot, true).is_some(),
            t => self.foot <= map.patches[t as usize].data[self.cell as usize].env.head(),
        }
    }
}

/// Water that comes down. Its lowest drops have touched the ground, and the highest
/// are still on their way.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(super) struct Fall {
    origin: Location,
    /// What is not down yet.
    pub(super) spray: Spray,
    fan: Vec3,
    lent: bool,
    /// Seconds until all of it is down.
    left: f64,
    seed: u32,
}
impl Fall {
    fn new(origin: Location, spray: Spray, fan: Vec3, lent: bool, seed: u32) -> Self {
        let edges = [spray.spray_strip, spray.spray_arc, fan];
        let high = edges.iter().map(|e| e[1].abs()).sum::<f64>() + 4. * spray.scatter_m;
        let fall = (-spray.velocity[1]).max(0.);
        let left = 2. * high / (fall + (fall * fall + 2. * G * high).sqrt()).max(1e-9);
        Self {
            origin,
            spray,
            fan,
            lent,
            left,
            seed,
        }
    }
    /// Give the columns under it what lands in one step. It falls on all the ground
    /// that it covers: a patch of a side wave would stand on a single column as a
    /// spike. False once nothing is left.
    fn land(&mut self, map: &mut Atlas, dt: f64, loan: &mut Loan, clipped: &mut f64) -> bool {
        let Self {
            origin, fan, lent, ..
        } = *self;
        let share = if self.left <= dt { 1. } else { dt / self.left };
        let s = &mut self.spray;
        let mut now = Spray {
            volume: share * s.volume,
            cargo: s.cargo.map(|c| share * c),
            ..*s
        };
        s.volume -= now.volume;
        for (c, gone) in s.cargo.iter_mut().zip(now.cargo) {
            *c -= gone;
        }
        for k in [0, 2] {
            s.position[k] += s.velocity[k] * dt;
        }
        self.left -= dt;
        self.seed = self.seed.wrapping_mul(0x9e37_79b9).rotate_left(11) ^ 0x51f1_5e51;
        let Some(middle) = landing(
            map,
            origin.translated(now.position),
            f64::NEG_INFINITY,
            true,
        ) else {
            unreachable!("ground lies under every place");
        };
        let foot = Footprint::of(&now, fan, map.patches[middle.0].area(), self.seed);
        let head = map.patches[middle.0].data[middle.1].env.head();
        let share = 1. / f64::from(foot.count);
        now.volume *= share;
        now.cargo = now.cargo.map(|c| share * c);
        for k in 0..foot.count {
            let at = add(now.position, foot.spot(k));
            // What lies far above or below it does not catch it now.
            let (t, i) = landing(map, origin.translated(at), f64::NEG_INFINITY, true)
                .filter(|&(t, i)| (map.patches[t].data[i].env.head() - head).abs() < foot.high)
                .unwrap_or(middle);
            let tile = &mut map.patches[t];
            let area = tile.area();
            if lent {
                if tile.data[i].env.water.depth >= LENDS {
                    loan.out -= now.volume;
                    continue;
                }
                loan.owed += now.volume;
            }
            let (env, mut part) = (&mut tile.data[i].env, now);
            let away = [
                part.velocity[0] - env.water.vx,
                part.velocity[2] - env.water.vz,
            ];
            let mut push = part.volume * away[0].hypot(away[1]);
            if env.water.depth + part.volume / area < STRIKES {
                // The ground stops what stays as a film in its hollows.
                *clipped += 1000. * push;
                push = 0.;
                (part.velocity[0], part.velocity[2]) = (env.water.vx, env.water.vz);
            }
            env.land(area, part);
            let w = &mut env.water;
            let [vx, vz] = [w.vx, w.vz].map(|v| v.clamp(-FASTEST, FASTEST));
            *clipped += 1000. * w.depth * area * (w.vx - vx).hypot(w.vz - vz);
            (w.vx, w.vz) = (vx, vz);
            let silt = part.cargo[4..].iter().sum();
            map.replan |= tile.take_in(map.serial, i, part.volume, silt, push);
        }
        self.left > 0.
    }
}

/// The ground that a parcel covers when it comes down, as spots of equal share.
struct Footprint {
    edges: [Vec3; 3],
    scatter: f64,
    count: u32,
    /// Metres up and down over which it touches the ground at once.
    high: f64,
    seed: u32,
}
impl Footprint {
    /// Spots along each side of a column, and the most in all.
    const DENSE: f64 = 2.;
    const MOST: f64 = 32.;
    /// Thinner than this in m it makes no wave, wherever it falls.
    const THIN_M: f64 = 1e-4;
    fn of(s: &Spray, fan: Vec3, area: f64, seed: u32) -> Self {
        let edges = [s.spray_strip, s.spray_arc, fan];
        let flat = edges.map(|e| e[0].hypot(e[2]));
        let scatter = s.scatter_m;
        // Along the longest edge, and across it.
        let long = flat.into_iter().fold(0., f64::max);
        let wide = (flat.iter().sum::<f64>() - long) + 3. * scatter;
        let spots = |m: f64| (Self::DENSE * m / area.sqrt()).ceil().max(1.);
        let count = (spots(long + 3. * scatter) * spots(wide)).min(Self::MOST);
        let count = count.min((s.volume / (area * Self::THIN_M)).ceil()).max(1.);
        let high = 0.5 * edges.iter().map(|e| e[1].abs()).sum::<f64>() + 2. * scatter + area.sqrt();
        Self {
            edges,
            scatter,
            count: count as u32,
            high,
            seed,
        }
    }
    /// Where spot `k` lies from the middle. They fill the parcel evenly, however
    /// many there are (Roberts 2018).
    fn spot(&self, k: u32) -> Vec3 {
        if self.count == 1 {
            return [0.; 3];
        }
        const STEPS: [f64; 5] = [0.881_271, 0.776_639, 0.684_430, 0.603_169, 0.531_555];
        let place = |n: usize| {
            let first = f64::from(
                self.seed
                    .wrapping_mul(0x9e37_79b9)
                    .rotate_left(7 * n as u32)
                    >> 8,
            );
            (first / 16_777_216. + f64::from(k) * STEPS[n]).fract() - 0.5
        };
        let edges = [0, 1, 2].map(|n| scale(self.edges[n], place(n)));
        // The sum of two dice is close to a bell with this deviation.
        let bell = |n: usize| {
            let t = 2. * (place(n) + 0.5);
            6_f64.sqrt()
                * self.scatter
                * if t < 1. {
                    t.sqrt() - 1.
                } else {
                    1. - (2. - t).sqrt()
                }
        };
        let loose = [bell(3), 0., bell(4)];
        edges.into_iter().fold(loose, add)
    }
}

/// The two nodes have equal initial volume, diameter, emission period and
/// composition. Only the flight state differs after striking a surface.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Path {
    position: Vec3,
    velocity: Vec3,
    strip: Vec3,
    arc: Vec3,
    scatter: [f64; 2],
}
impl Path {
    fn new(s: &Spray) -> Self {
        Self {
            position: s.position,
            velocity: s.velocity,
            strip: s.spray_strip,
            arc: s.spray_arc,
            scatter: [s.scatter_mps, s.scatter_m],
        }
    }
    fn as_spray(self, base: Spray) -> Spray {
        Spray {
            position: self.position,
            velocity: self.velocity,
            spray_strip: self.strip,
            spray_arc: self.arc,
            scatter_mps: self.scatter[0],
            scatter_m: self.scatter[1],
            ..base
        }
    }
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(super) struct DropItem {
    origin: Location,
    pub(super) spray: Spray,
    /// The deep still has this water in its books.
    pub(super) lent: bool,
    /// Set while this is a patch of joined water. It is drawn as the drops it
    /// is about to tear into, so nothing changes in the picture when it does.
    sheet: Option<Sheet>,
    /// Its place in the splash, until a blow takes it out of there.
    seam: Seam,
    /// How well it hung together at the start of the tick.
    #[serde(skip)]
    held: f64,
    /// The air that its drops take along, while they are dense.
    wake: Option<Wake>,
    /// Set in the tick in which the sheet has torn.
    #[serde(skip)]
    torn: bool,
    birth: f64,
    id: u32,
    age: f64,
    diameter: f64,
    /// Volume-equivalent radius of one node.
    radius: f32,
    suspension: [f32; 3],
    partner: Option<Path>,
    /// Full range of launch speeds each node stands for, as a length. The
    /// two meet halfway until something turns one of them aside.
    fans: [Vec3; 2],
    /// Second half of the drops, once the first has landed.
    upper: bool,
    arc_deviation: Vec3,
    /// Patch indices only last from advance to landing in one tick.
    #[serde(skip)]
    targets: [Target; 2],
    /// Where each node was at the start of the tick.
    #[serde(skip)]
    was: [Vec3; 2],
    rides: [Ride; 2],
    /// Path of each node without air. Both share the first while they fly as
    /// one.
    free: [Vacuum; 2],
}

impl DropItem {
    pub(super) fn new(
        origin: Location,
        spray: Spray,
        sheet: Option<Sheet>,
        birth: f64,
        id: u32,
    ) -> Self {
        let mut out = Self {
            origin,
            spray,
            lent: false,
            sheet,
            seam: sheet.map_or(Seam::default(), |s| s.seam),
            held: sheet.map_or(0., |s| s.joined()),
            wake: sheet.map(|_| Wake::default()),
            torn: false,
            birth: birth - sheet.map_or(0., |s| s.flown),
            id,
            age: 0.,
            diameter: spray.drop_diameter(),
            radius: radius(spray.volume),
            suspension: spray.suspension().map(|v| v as f32),
            partner: None,
            fans: [[0.; 3]; 2],
            upper: false,
            arc_deviation: [0.; 3],
            targets: [Target::CLEAR; 2],
            was: [spray.position; 2],
            rides: Default::default(),
            free: [Vacuum::new(spray.position, spray.velocity); 2],
        };
        if out.combined() {
            out.radius = radius(0.5 * spray.volume);
        }
        out
    }
    pub(super) fn copies(&self) -> f64 {
        if self.partner.is_some() { 2. } else { 1. }
    }

    fn combined(&self) -> bool {
        self.spray.spray_spread != [0.; 3] || self.spray.spray_velocity_spread != [0.; 3]
    }
    fn nodes(&self) -> [Spray; 2] {
        let [mut a, mut b] = self.spray.flight_nodes();
        a.spray_arc = sub(a.spray_arc, self.arc_deviation);
        b.spray_arc = add(b.spray_arc, self.arc_deviation);
        [a, b]
    }
    fn picture(&self, s: &Spray, node: usize, dt: f64) -> Particle {
        let joined = self.sheet.map_or(0., |s| s.joined());
        Particle {
            position: self.origin.translated(s.position),
            velocity: s.velocity,
            pace: single(scale(sub(s.position, self.was[node]), 1. / dt)),
            radius: self.radius,
            drop_diameter: self.diameter as f32,
            suspension: self.suspension,
            air: (s.cargo[0] / s.volume.max(1e-12)).min(1.) as f32,
            joined: joined as f32,
            parts: ((self.held - joined) / dt) as f32,
            seam: self.seam,
            strip: single(s.spray_strip),
            arc: single(s.spray_arc),
            fan: single(self.fans[node]),
            drift: single(if self.partner.is_some() || !self.combined() {
                self.free[node].drift(s.position)
            } else {
                self.free[0].drift(self.spray.position)
            }),
            scatter: s.scatter_m as f32,
            orientation: [0., 0., 0., 1.],
            id: self
                .id
                .wrapping_mul(2)
                .wrapping_add((node == 1 || self.upper) as u32),
            age_s: self.age as f32,
            water: true,
            moisture: 1.,
            ..Default::default()
        }
    }
    fn advance(&mut self, ctx: &Flight, cache: &mut Cache, out: &mut Reactions) {
        let dt = (ctx.dt - std::mem::take(&mut self.birth)).max(0.);
        self.age += dt;
        self.was = self.flying().map(|s| s.position);
        self.held = self.sheet.map_or(0., |s| s.joined());
        let origin = self.origin;
        let d = self.diameter;
        let before = self.spray.position;
        let step = |s: &mut Spray,
                    wake: &mut Option<Wake>,
                    free: &mut Vacuum,
                    out: &mut Reactions,
                    cache: &mut Cache| {
            let p = s.position;
            free.fall(dt, ctx.glide(origin, s, wake, dt));
            let met = ctx.sweep.splash(ctx.shell, origin, p, s, d, dt, out);
            if met.is_some() {
                *free = Vacuum::new(s.position, s.velocity);
                *wake = None;
            }
            (
                Target::after(met, ctx.map, cache, origin, s, d),
                met.is_some(),
            )
        };
        if let Some(sheet) = &mut self.sheet {
            let s = &mut self.spray;
            let wind = ctx.air.at(origin, s.position);
            let whole = sheet.fly(s, wind, dt);
            self.free[0].fall(dt, wind);
            let met = ctx.sweep.splash(ctx.shell, origin, before, s, d, dt, out);
            let hit = met.is_some();
            if hit {
                self.free[0] = Vacuum::new(s.position, s.velocity);
                sheet.burst(s);
            }
            if hit || !whole {
                self.sheet = None;
                self.torn = true;
            }
            if hit {
                self.wake = None;
            }
            self.diameter = s.drop_diameter();
            self.targets[0] = Target::after(met, ctx.map, cache, origin, s, self.diameter);
            self.ride([hit, false], dt);
            return;
        }
        if let Some(other) = self.partner {
            let mut b = other.as_spray(self.spray);
            let [one, two] = &mut self.free;
            let (first, second) = (
                step(&mut self.spray, &mut None, one, out, cache),
                step(&mut b, &mut None, two, out, cache),
            );
            self.targets = [first.0, second.0];
            self.partner = Some(Path::new(&b));
            self.ride([first.1, second.1], dt);
            return;
        }
        if !self.combined() {
            let (target, hit) = step(
                &mut self.spray,
                &mut self.wake,
                &mut self.free[0],
                out,
                cache,
            );
            self.targets = [target, Target::CLEAR];
            self.ride([hit, false], dt);
            return;
        }
        let offset = self.spray.spray_spread;
        let sigma_v = self.spray.spray_velocity_spread;
        let wind = ctx.glide(self.origin, &mut self.spray, &mut None, dt);
        self.free[0].fall(dt, wind);
        self.arc_deviation = add(
            self.arc_deviation,
            scale(
                sub(sigma_v, self.spray.spray_velocity_spread),
                self.spray.emission_s,
            ),
        );
        self.fans = [scale(self.spray.spray_spread, 3_f64.sqrt()); 2];
        let [mut a, mut b] = self.nodes();
        // Both paths use the same rigid pose. Each reaction uses only
        // that node's mass, including when they strike different panels.
        let one = ctx
            .sweep
            .splash(ctx.shell, origin, sub(before, offset), &mut a, d, dt, out);
        let two = ctx
            .sweep
            .splash(ctx.shell, origin, add(before, offset), &mut b, d, dt, out);
        self.targets = [
            Target::after(one, ctx.map, cache, origin, &a, d),
            Target::after(two, ctx.map, cache, origin, &b, d),
        ];
        let [one, two] = [one, two].map(|met| met.is_some());
        for (hit, fan) in [one, two].into_iter().zip(&mut self.fans) {
            if hit {
                *fan = [0.; 3];
            }
        }
        if one || two {
            let whole = self.free[0];
            self.free = [(&a, one), (&b, two)].map(|(s, hit)| match hit {
                true => Vacuum::new(s.position, s.velocity),
                false => whole.part(&self.spray, s),
            });
            self.spray = a;
            self.partner = Some(Path::new(&b));
        }
        self.ride([one, two], dt);
    }
    /// Slide on a tyre for a moment and then run off. What is on a panel stays there.
    fn ride(&mut self, hits: [bool; 2], dt: f64) {
        if hits != [false; 2] {
            self.seam = Seam::default();
        }
        for (k, hit) in hits.into_iter().enumerate().take(self.count()) {
            if self.rides[k].on(hit, dt) && self.targets[k].panel().is_none() {
                self.targets[k] = Target::BELOW;
            }
        }
    }

    /// The finest drops of a sheet that has just torn: mist, or a veil if they fall.
    /// They leave with their share of all the water carries.
    fn fines(&mut self) -> Option<Spray> {
        if !std::mem::take(&mut self.torn) {
            return None;
        }
        let s = &mut self.spray;
        let fine = FINEST * s.drop_diameter();
        let (share, diameter) = if fine <= super::haze::FINEST_DROP_M {
            (MIST, MIST_M)
        } else if self.id.is_multiple_of(VEILS) {
            (VEIL * f64::from(VEILS), fine)
        } else {
            return None;
        };
        let part = Spray {
            volume: share * s.volume,
            cargo: s.cargo.map(|c| share * c),
            diameter,
            ..*s
        };
        s.volume -= part.volume;
        for (c, m) in s.cargo.iter_mut().zip(part.cargo) {
            *c -= m;
        }
        self.radius = radius(s.volume);
        Some(part)
    }
    /// Hand over what has touched the ground, the water or the truck. False once nothing
    /// is left in the air.
    fn land(&mut self, map: &mut Atlas, dt: f64, ends: &mut Ends) -> bool {
        if self.targets.iter().all(|t| t.patch == LAND_NONE) {
            return true;
        }
        let mean = self.spray;
        let nodes = self.flying();
        let count = self.count();
        let mut aloft = [false; 2];
        for (k, s) in nodes.iter().enumerate().take(count) {
            aloft[k] = !self.targets[k].touched(map, self.origin, s);
            if let Some(face) = self.targets[k].panel() {
                ends.film
                    .take(ends.shell, face, self.origin, s, self.fans[k]);
                // It will come down elsewhere, or never.
                ends.loan.owed += if self.lent { s.volume } else { 0. };
            } else if !aloft[k] {
                let seed = self.id.wrapping_mul(2).wrapping_add(k as u32);
                ends.falls
                    .push(Fall::new(self.origin, *s, self.fans[k], self.lent, seed));
                ends.tails.extend(Tail::of(self.picture(s, k, dt)));
            }
        }
        if count == 2 && aloft[0] != aloft[1] {
            let k = usize::from(aloft[1]);
            self.spray = nodes[k];
            self.fans[0] = self.fans[k];
            self.was[0] = self.was[k];
            self.rides[0] = self.rides[k];
            self.free[0] = if self.partner.is_some() {
                self.free[k]
            } else {
                self.free[0].part(&mean, &nodes[k])
            };
            self.upper = k == 1;
            self.partner = None;
        }
        aloft[0] || aloft[1]
    }
    /// Nodes in the air.
    fn count(&self) -> usize {
        if self.partner.is_some() || self.combined() {
            2
        } else {
            1
        }
    }
    fn flying(&self) -> [Spray; 2] {
        match self.partner {
            Some(b) => [self.spray, b.as_spray(self.spray)],
            None if self.combined() => self.nodes(),
            None => [self.spray; 2],
        }
    }
}

/// Where water goes that flies no more.
struct Ends<'a> {
    shell: &'a Shell,
    film: &'a mut film::Film,
    falls: &'a mut Vec<Fall>,
    tails: &'a mut Vec<Tail>,
    loan: &'a mut Loan,
}

fn radius(volume: f64) -> f32 {
    (volume * 0.75 / PI).cbrt() as f32
}

struct Flight<'a> {
    air: &'a Air<'a>,
    shell: &'a Shell,
    sweep: &'a Sweep,
    map: &'a Atlas,
    dt: f64,
}

impl Flight<'_> {
    /// Fly past everything through air that moves. Drag knows only the speed
    /// against the air, and dense spray has a `wake` of its own. Returns the wind.
    fn glide(&self, origin: Location, s: &mut Spray, wake: &mut Option<Wake>, dt: f64) -> Vec3 {
        let wind = self.air.at(origin, s.position);
        s.velocity = sub(s.velocity, wind);
        if let Some(own) = wake {
            if !own.step(s, dt) {
                *wake = None;
            }
        } else {
            s.step(dt);
        }
        s.velocity = add(s.velocity, wind);
        s.position = add(s.position, scale(wind, dt));
        wind
    }
}

impl Debris {
    #[expect(
        clippy::too_many_arguments,
        reason = "each one is a different part of the world, and they are lent apart"
    )]
    pub(super) fn fly_water(
        &mut self,
        map: &mut Atlas,
        dt: f64,
        air: &Air,
        shell: &Shell,
        sweep: &Sweep,
        truck: &mut oxel_vehicle::Vehicle,
        trace: &mut crate::Diagnostics,
        tails: &mut Vec<Tail>,
    ) -> Vec<(u32, Wrench)> {
        if self.drops.is_empty() && self.falls.is_empty() && self.film.is_empty() {
            return vec![];
        }
        const BATCH: usize = 128;
        let n = self.drops.len();
        self.reactions
            .resize(n.div_ceil(BATCH), Reactions::default());
        let ctx = Flight {
            air,
            shell,
            sweep,
            map,
            dt,
        };
        crate::workers::ranges(&mut self.drops, BATCH, &mut self.reactions, |drops| {
            let mut out = Reactions::default();
            let mut cache = [(None, LAND_FALLBACK); 8];
            for item in drops {
                item.advance(&ctx, &mut cache, &mut out);
            }
            out
        });
        let mut recoil = Reactions::default();
        for r in self.reactions.drain(..) {
            recoil.merge(r);
        }
        recoil.apply_spray(truck, trace);
        // Landings are ordered. Earlier arrivals change the receiving
        // head, including when both paths land in the same column.
        let mut veils = Vec::new();
        let mut write = 0;
        let mut run_start = 0;
        for i in 0..n {
            if let Some(fine) = self.drops[i].fines() {
                let DropItem {
                    origin,
                    lent,
                    id,
                    seam,
                    ..
                } = self.drops[i];
                if fine.diameter > super::haze::FINEST_DROP_M {
                    veils.push(DropItem {
                        lent,
                        seam,
                        ..DropItem::new(origin, fine, None, 0., id ^ 0x5bd1_e995)
                    });
                } else {
                    if lent {
                        self.loan.owed += fine.volume;
                    }
                    self.haze.mist(origin, fine, id, 0.);
                }
            }
            let Self {
                film, falls, loan, ..
            } = self;
            if !self.drops[i].land(
                map,
                dt,
                &mut Ends {
                    shell,
                    film,
                    falls,
                    tails,
                    loan,
                },
            ) {
                if run_start < i {
                    if write != run_start {
                        self.drops.copy_within(run_start..i, write);
                    }
                    write += i - run_start;
                }
                run_start = i + 1;
            }
        }
        if run_start < n {
            if write != run_start {
                self.drops.copy_within(run_start..n, write);
            }
            write += n - run_start;
        }
        self.drops.truncate(write);
        self.drops.append(&mut veils);
        let loan = &mut self.loan;
        self.falls
            .retain_mut(|f| f.land(map, dt, loan, &mut trace.clipped_ns));
        let Self {
            film,
            runoff,
            drops,
            serial,
            ..
        } = self;
        let dried = film.step(shell, sweep, air, dt, truck, trace, |mut s| {
            runoff.add_spray(shell.origin, &s);
            *serial = serial.wrapping_add(1);
            let mut origin = shell.origin;
            s.position[1] += std::mem::take(&mut origin.local[1]);
            drops.push(DropItem::new(origin, s, None, 0., *serial));
        });
        self.haze.vapour_m3 += dried;
        let nodes: usize = self.drops.iter().map(DropItem::count).sum();
        let first = self.particles.len();
        self.particles.resize(first + nodes, Particle::default());
        let mut room = &mut self.particles[first..];
        let mut jobs = Vec::with_capacity(self.drops.len().div_ceil(BATCH));
        for drops in self.drops.chunks(BATCH) {
            let (here, rest) = room.split_at_mut(drops.iter().map(DropItem::count).sum());
            jobs.push((drops, here));
            room = rest;
        }
        crate::workers::each(&mut jobs, 1, |_, (drops, room)| {
            let mut slots = room.iter_mut();
            for d in drops.iter() {
                for (k, (s, slot)) in d
                    .flying()
                    .iter()
                    .zip(slots.by_ref().take(d.count()))
                    .enumerate()
                {
                    *slot = d.picture(s, k, dt);
                }
            }
        });
        recoil.others
    }
}
