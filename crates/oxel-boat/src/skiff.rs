//! Load an open boat from a game's JSON. Distances are metres from the keel
//! at the transom, +X to port, +Y up, +Z forward. See `data/skiff.json`.
use crate::{
    Boat,
    body::{Body, Six, add},
    designs,
    fin::Fin,
    shapes::Workboat,
    tuning::Tuning,
    vessel::{Coat, Exchange, Vessel, Well},
};
use glam::{DQuat, DVec3, dvec3};
use oxel_ground::{Location, systems::state::invalid};
use serde::{Deserialize, Serialize};
use std::{
    f64::consts::{FRAC_PI_2, PI},
    io,
};

const STATIONS: usize = 20;

/// A checked plan. A game can read this from its own pack and launch many copies.
#[derive(Clone)]
pub struct Design(Plan);

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    pub lines: Workboat,
    mass: f64,
    centre: [f64; 2],
    gyration: [f64; 2],
    pub floor: f64,
    drains: f64,
    pub seats: Vec<[f64; 2]>,
    rowing_seat: usize,
    rower: f64,
    engine: Engine,
    pub oars: Oars,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Engine {
    mass: f64,
    watts: f64,
    ratio: f64,
    diameter: f64,
    pitch: f64,
    below: f64,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Oars {
    pub lock: DVec3,
    pub inboard: f64,
    pub outboard: f64,
    pub blade: [f64; 2],
    strokes: f64,
    sweep: f64,
    dip: f64,
}

impl Design {
    pub fn parse(json: &str) -> io::Result<Self> {
        if json.len() > 65536 {
            return Err(invalid("skiff plan exceeds 64 KiB"));
        }
        let plan: Plan = serde_json::from_str(json)?;
        plan.check()?;
        Ok(Self(plan))
    }

    pub fn example() -> Self {
        Self::parse(include_str!("../data/skiff.json")).expect("bundled skiff")
    }

    pub fn launch(&self, at: Location, heading: f64) -> Boat {
        Boat::launch(self.0.vessel(), self.0.tuning(), at, heading)
    }
}

impl Plan {
    fn check(&self) -> io::Result<()> {
        let l = self.lines;
        if !(2.5..=6.).contains(&l.length)
            || !(0.9..=2.).contains(&l.beam)
            || !(0.35..=0.8).contains(&l.depth)
            || !(0.4..=1.).contains(&l.stern)
            || !(0.1..=0.9).contains(&l.shoulder)
            || !(0.0..=1.).contains(&l.full)
            || !(0.1..=0.9).contains(&l.forefoot)
            || !(0.0..=l.depth - 0.06).contains(&l.stem)
            || !(0.0..=0.25).contains(&l.flare)
            || !l.deadrise.iter().all(|d| (0.0..=45.).contains(d))
        {
            return Err(invalid("invalid skiff lines"));
        }
        if !(30.0..=400.).contains(&self.mass)
            || !(0.0..=l.depth).contains(&self.centre[0])
            || !(0.3 * l.length..=0.65 * l.length).contains(&self.centre[1])
            || !(0.1 * l.length..=0.5 * l.length).contains(&self.gyration[0])
            || !(0.1 * l.beam..=l.beam).contains(&self.gyration[1])
            || !(0.04..=l.depth - 0.1).contains(&self.floor)
            || !(0.0..=0.04).contains(&self.drains)
            || !(30.0..=160.).contains(&self.rower)
            || self.seats.len() > 8
            || self.rowing_seat >= self.seats.len()
            || !self.seats.iter().all(|[z, y]| {
                (0.15..=l.length - 0.2).contains(z)
                    && (self.floor.max(l.section(*z).side[1][1]) + 0.05..=l.depth).contains(y)
            })
            || !self.seats.windows(2).all(|s| s[1][0] - s[0][0] >= 0.25)
        {
            return Err(invalid("invalid skiff weights, floor or seats"));
        }
        let e = &self.engine;
        if !(8.0..=80.).contains(&e.mass)
            || !(1000.0..=20000.).contains(&e.watts)
            || !(1.0..=4.).contains(&e.ratio)
            || !(0.15..=0.32).contains(&e.diameter)
            || !(0.5..=1.4).contains(&(e.pitch / e.diameter))
            || !(-0.05..=0.15).contains(&e.below)
        {
            return Err(invalid("invalid outboard or screw"));
        }
        let o = &self.oars;
        if !(0.2..=l.length - 0.2).contains(&o.lock.z)
            || !(l.depth..=l.depth + 0.15).contains(&o.lock.y)
            || (o.lock.x - l.section(o.lock.z).side[2][0]).abs() > 0.12
            || !o.lock.is_finite()
            || !(0.3..=o.lock.x).contains(&o.inboard)
            || !(1.0..=2.5).contains(&o.outboard)
            || !(0.2..=0.6 * o.outboard).contains(&o.blade[0])
            || !(0.06..=0.25).contains(&o.blade[1])
            || !(10.0..=45.).contains(&o.strokes)
            || !(10.0..=45.).contains(&o.sweep)
            || !(8.0..=40.).contains(&o.dip)
        {
            return Err(invalid("invalid rowlocks, oars or stroke"));
        }
        let hull = l.hull(STATIONS);
        let mut submerged = Body::new(1., DVec3::ONE);
        submerged.at.y = -l.depth;
        let (volume, _) = hull.afloat(&submerged, DVec3::ZERO);
        if self.mass + self.rower + e.mass >= volume * crate::foil::RHO {
            return Err(invalid("skiff cannot displace its loaded weight"));
        }
        Ok(())
    }

    pub(crate) fn tuning(&self) -> Tuning {
        let e = &self.engine;
        let mut t = Tuning::default();
        t.engine.total = e.watts;
        t.engine.number = 1;
        t.engine.ratio = e.ratio;
        t.engine.oil *= t.engine.strength();
        t.mount.back = 0.;
        t.mount.pin = self.lines.depth;
        t.mount.depth = e.below;
        t.mount.heavier = 0.;
        t.mount.weight = e.mass;
        t.mount.lever = 0.13;
        t.mount.inertia = e.mass * 0.16;
        t.mount.damper = 35.;
        t.propeller.grows = false;
        t.propeller.diameter = e.diameter;
        t.propeller.pitch = e.pitch;
        t.helm.assist = false;
        t
    }

    pub(crate) fn vessel(&self) -> Vessel {
        let crew = Skiff {
            design: self.clone(),
            loads: None,
            orders: Orders::default(),
            riders: Default::default(),
            targets: Default::default(),
            rise: 0.,
            across: 0.,
            phase: [0.; 2],
        };
        let (mass, centre, inertia) = crew.balance();
        let l = self.lines;
        let hull = l.hull(STATIONS).painted();
        let mut body = designs::float(&hull, mass, centre, self.gyration);
        body.inertia = inertia;
        let mut v = Vessel::new(body, hull, centre);
        v.drives = designs::first_drives(&self.tuning());
        // The file gives the actual mass, so only the cowling needs scaling.
        v.drives[0].size = (self.engine.mass / Tuning::default().mount.weight).cbrt();
        v.wind = [l.beam * l.depth, l.length * l.depth];
        v.wells.push(Well {
            back: 0.1,
            front: 0.85 * l.length,
            half: l.beam * 0.5 + l.flare,
            floor: self.floor,
            rim: l.depth,
            volume: 0.,
            drains: self.drains,
        });
        v.skiff = Some(Box::new(crew));
        v
    }
}

/// Held controls. Release the oars to finish the current stroke. Righting
/// means pulling on the gunwale from the water, then bailing.
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub struct Orders {
    /// Port and starboard, independently.
    pub row: [bool; 2],
    pub stand: bool,
    /// Fraction of the way out to the rail, positive to port.
    pub side: f64,
    pub right: bool,
}

/// A game can supply actual masses (kg) instead of the plan's one permanent
/// rower. Only a swimmer holding on can pull. An empty seat carries zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Loads {
    pub rower: f64,
    pub passengers: [f64; 2],
    pub swimmer: f64,
}

impl Loads {
    fn fits(self, skiff: &Skiff) -> bool {
        [
            self.rower,
            self.swimmer,
            self.passengers[0],
            self.passengers[1],
        ]
        .into_iter()
        .all(|m| (0.0..=400.).contains(&m))
            && (self.rower == 0. || self.swimmer == 0.)
            && self
                .passengers
                .iter()
                .enumerate()
                .all(|(i, kg)| *kg == 0. || skiff.passenger(i).is_some())
    }
}

/// The positions of the people and blades between strokes. Occupancy and
/// controls live with the people. A viewer needs only their current motion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    phase: [f64; 2],
    rower: Stance,
    riders: [Stance; 2],
    centre: [f64; 3],
    water: f64,
    wheel: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Stance {
    rise: f64,
    across: f64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Skiff {
    pub(crate) design: Plan,
    #[serde(skip)]
    pub(crate) loads: Option<Loads>,
    pub(crate) orders: Orders,
    #[serde(skip)]
    riders: [Stance; 2],
    #[serde(skip)]
    targets: [Stance; 2],
    pub(crate) rise: f64,
    across: f64,
    phase: [f64; 2],
}

impl Boat {
    pub fn skiff(&self) -> Option<&Skiff> {
        self.vessel.skiff.as_deref()
    }

    /// Change who is on board without moving the hull or changing its point
    /// velocities. Pass None to go back to the weight in the plan.
    pub fn load_crew(&mut self, loads: Option<Loads>) -> io::Result<()> {
        let Some(s) = &mut self.vessel.skiff else {
            return Err(invalid("no skiff seats"));
        };
        if loads.is_some_and(|l| !l.fits(s)) {
            return Err(invalid("invalid skiff loads"));
        }
        let changed = s.loads != loads;
        if changed {
            s.loads = loads;
            for i in 0..2 {
                if loads.is_none_or(|l| l.passengers[i] == 0.) {
                    s.riders[i] = Stance::default();
                    s.targets[i] = Stance::default();
                }
            }
            if !s.aboard() {
                s.rise = 0.;
                s.across = 0.;
                s.phase = [0.; 2];
                s.orders = Orders::default();
            }
        }
        // Guest saves keep the place but release the controls. On return
        // a seated passenger can weigh the same as one who stood up.
        if changed || loads.is_some_and(|l| l.passengers.iter().any(|&kg| kg > 0.)) {
            self.reweigh(changed);
        }
        Ok(())
    }

    /// Each passenger can stand or lean independently of the helm.
    pub fn passengers(&mut self, orders: [Orders; 2]) {
        let Some(s) = &mut self.vessel.skiff else {
            return;
        };
        for (i, order) in orders.into_iter().enumerate() {
            if s.loads.is_some_and(|l| l.passengers[i] > 0.) {
                s.targets[i] = Stance {
                    rise: f64::from(order.stand),
                    across: if order.side.is_finite() {
                        order.side.clamp(-1., 1.)
                    } else {
                        0.
                    },
                };
            }
        }
    }

    pub fn stroke(&self) -> Option<Stroke> {
        let s = self.skiff()?;
        Some(Stroke {
            phase: s.phase,
            rower: Stance {
                rise: s.rise,
                across: s.across,
            },
            riders: s.riders,
            centre: self.vessel.centre.to_array(),
            water: self.vessel.wells[0].volume,
            wheel: self.vessel.wheel,
        })
    }

    /// Place a display model's oars and seats relative to the observed
    /// centre of mass. The display model does not advance the simulation.
    pub fn show_stroke(&mut self, stroke: Stroke) {
        if let Some(s) = &mut self.vessel.skiff {
            s.phase = stroke.phase;
            s.rise = stroke.rower.rise;
            s.across = stroke.rower.across;
            s.riders = stroke.riders;
            self.vessel.centre = stroke.centre.into();
            self.vessel.wells[0].volume = stroke.water;
            self.vessel.wheel = stroke.wheel;
        }
    }

    pub fn crew(&mut self, mut orders: Orders) {
        if let Some(s) = &mut self.vessel.skiff {
            orders.side = if orders.side.is_finite() {
                orders.side.clamp(-1., 1.)
            } else {
                0.
            };
            if !s.aboard() {
                orders = Orders {
                    right: orders.right && s.loads.is_some_and(|l| l.swimmer > 0.),
                    ..Orders::default()
                };
            }
            s.orders = orders;
        }
    }
}

impl Skiff {
    pub fn lines(&self) -> Workboat {
        self.design.lines
    }
    /// Water enters over the full gunwale. The floodable rectangle
    /// between the buoyant sides is limited by the forward chine.
    pub(crate) fn pool(&self, mut well: Well) -> Well {
        well.half = self.lines().chine_half_width(well.front).min(well.half);
        well
    }
    pub fn seats(&self) -> &[[f64; 2]] {
        &self.design.seats
    }
    pub fn floor(&self) -> f64 {
        self.design.floor
    }
    pub fn rise(&self) -> f64 {
        self.rise
    }
    pub fn grip(&self, side: f64) -> DVec3 {
        let (pin, turn) = self.oar(side);
        pin - turn * DVec3::X * self.design.oars.inboard
    }
    pub fn rail(&self, side: f64) -> DVec3 {
        self.rail_at(side, self.hip().z)
    }
    pub fn rail_at(&self, side: f64, z: f64) -> DVec3 {
        let [x, y] = self.lines().section(z).side[2];
        dvec3(side * x, y, z)
    }
    /// First two spare thwarts, from stern to bow. Leave the centre free
    /// for the tiller on the aft one and for feet on the other.
    pub fn passenger(&self, i: usize) -> Option<DVec3> {
        let d = &self.design;
        let offset: f64 = *[0.18, -0.10].get(i)?;
        let [z, y] = *d.seats.get(i + usize::from(i >= d.rowing_seat))?;
        let half = (d.lines.section(z).side[1][0] - 0.18).max(0.);
        let Stance { rise, across } = self.riders[i];
        let rail = d.lines.section(z).side[2][0] - 0.08;
        // Stand beside the thwart, one foot ahead of the other.
        let sit = offset.clamp(-half, half);
        let x = sit + (rail * across - sit * across.abs());
        Some(dvec3(
            x,
            y + 0.09 + rise * (d.floor + 0.9 - y - 0.09),
            z + rise * 0.19,
        ))
    }
    pub(crate) fn aboard(&self) -> bool {
        self.loads.is_none_or(|l| l.rower > 0.)
    }
    pub fn hip(&self) -> DVec3 {
        let d = &self.design;
        let [z, seat] = d.seats[d.rowing_seat];
        let y = seat + 0.09;
        dvec3(
            self.across * (d.lines.beam * 0.5 + d.lines.flare - 0.08),
            y + self.rise * (d.floor + 0.9 - y),
            z,
        )
    }

    /// Mass, centre and inertia of hull, engine and rower as they sit now, without mud.
    pub(crate) fn balance(&self) -> (f64, DVec3, DVec3) {
        let d = &self.design;
        let hull = dvec3(0., d.centre[0], d.centre[1]);
        let motor = dvec3(0., d.lines.depth, -designs::PIN - 0.13);
        let person = self.hip() + DVec3::Y * (0.17 - 0.07 * self.rise);
        let loads = self.loads.unwrap_or(Loads {
            rower: d.rower,
            ..Loads::default()
        });
        let mut weights = [
            (hull, d.mass),
            (motor, d.engine.mass),
            (person, loads.rower),
            (DVec3::ZERO, 0.),
            (DVec3::ZERO, 0.),
        ];
        for (i, kg) in loads.passengers.into_iter().enumerate() {
            if kg > 0. {
                weights[i + 3] = (
                    self.passenger(i).expect("checked seat")
                        + DVec3::Y * (0.17 - 0.07 * self.riders[i].rise),
                    kg,
                );
            }
        }
        let mass: f64 = weights.iter().map(|w| w.1).sum();
        let centre = weights.iter().map(|(at, kg)| *at * *kg).sum::<DVec3>() / mass;
        let [pitch, roll] = d.gyration;
        let mut inertia = dvec3(pitch * pitch, pitch * pitch, roll * roll) * d.mass;
        for (at, kg) in weights {
            let r = at - centre;
            inertia += (DVec3::splat(r.length_squared()) - r * r) * kg;
        }
        (mass, centre, inertia)
    }

    pub(crate) fn check(&self, v: &Vessel) -> io::Result<()> {
        self.design.check()?;
        if self.loads.is_some_and(|l| !l.fits(self))
            || v.drives.len() != 1
            || v.wells.len() != 1
            || v.hull.count() != STATIONS
            || v.hull.spacing() != self.design.lines.length / STATIONS as f64
            || !v.wells[0].volume.is_finite()
            || v.wells[0].volume < 0.
            || !(-1.0..=1.).contains(&self.orders.side)
            || !(-1.0..=1.).contains(&self.across)
            || !(0.0..=1.).contains(&self.rise)
            || !self.phase.iter().all(|p| (0.0..1.).contains(p))
        {
            return Err(invalid("inconsistent skiff or crew"));
        }
        Ok(())
    }

    pub(crate) fn righting(&self, body: &Body, heel: f64, axis: DVec3) -> DVec3 {
        // Brace an oar across the gunwale and hang from its outboard end.
        let lever = self.design.oars.outboard;
        // Once seated they can still brace on the oar while bailing.
        let strength = self
            .loads
            .map_or(self.design.rower, |l| l.swimmer + l.rower)
            * body.gravity
            * lever;
        -axis * strength * (3. * heel + 0.65 * body.spin.dot(axis)).clamp(-1., 1.)
    }

    fn target(&self) -> (f64, f64) {
        if self.orders.right {
            (0., 0.)
        } else {
            (f64::from(self.orders.stand), self.orders.side)
        }
    }

    pub(crate) fn active(&self) -> bool {
        self.orders.right
            || self.orders.row.contains(&true)
            || self.phase != [0.; 2]
            || self.riders != self.targets
            || self.target() != (self.rise, self.across)
    }

    pub(crate) fn move_crew(&mut self, body: &mut Body, centre: &mut DVec3, coat: &Coat, h: f64) {
        let (rise, across) = self.target();
        if (rise, across) == (self.rise, self.across) && self.riders == self.targets {
            return;
        }
        self.rise += (rise - self.rise).clamp(-h * 1.4, h * 1.4);
        self.across += (across - self.across).clamp(-h * 1.6, h * 1.6);
        for (r, target) in self.riders.iter_mut().zip(self.targets) {
            r.rise += (target.rise - r.rise).clamp(-h * 1.4, h * 1.4);
            r.across += (target.across - r.across).clamp(-h * 1.6, h * 1.6);
        }
        // An internal move shifts the hull under the common centre of mass.
        // It changes neither linear nor angular momentum of the assembly.
        let moment = body.moment();
        (_, *centre, body.inertia) = coat.on(self.balance());
        body.spin = body.turn * (body.turn.inverse() * moment / body.inertia);
    }

    /// The same moving frame carries the blade strips and the visible oar.
    pub fn oar(&self, side: f64) -> (DVec3, DQuat) {
        let o = &self.design.oars;
        let p = self.phase[usize::from(side < 0.)];
        // Square and immerse at the catch, pull, extract, feather and return.
        let ease = |x: f64| 0.5 - 0.5 * (PI * x.clamp(0., 1.)).cos();
        let wet = ease(p / 0.1) - ease((p - 0.43) / 0.11);
        let sweep = o.sweep.to_radians()
            * (1. - 2. * ease((p - 0.06) / 0.42) + 2. * ease((p - 0.54) / 0.46));
        let yaw = if side > 0. { -sweep } else { PI + sweep };
        let dip = 0.06 + (o.dip.to_radians() - 0.06) * wet;
        let q = DQuat::from_rotation_y(yaw)
            * DQuat::from_rotation_z(-dip)
            * DQuat::from_rotation_x((1. - wet) * FRAC_PI_2);
        (dvec3(side * o.lock.x, o.lock.y, o.lock.z), q)
    }

    pub(crate) fn pull(
        &mut self,
        body: &Body,
        centre: DVec3,
        water: impl Fn(DVec3) -> Option<(f64, DVec3)>,
        exchange: &mut Exchange,
        h: f64,
    ) -> Six {
        let mut out = [0.; 6];
        let o = &self.design.oars;
        for (i, side) in [1., -1.].into_iter().enumerate() {
            let (lock, old) = self.oar(side);
            let rowing =
                self.orders.row[i] && self.rise == 0. && self.across == 0. && !self.orders.right;
            if self.phase[i] != 0. || rowing {
                let more = self.phase[i] + h * o.strokes / 60.;
                self.phase[i] = if more >= 1. && !rowing {
                    0.
                } else {
                    more.fract()
                };
            }
            let (_, q) = self.oar(side);
            let [length, width] = o.blade;
            let fin = Fin {
                root: lock + q * (DVec3::X * (o.outboard - length)),
                span: DVec3::X * length,
                chord: DVec3::Y * width,
                thick: 0.08,
                aspect: length / width,
            };
            let pivot = body.at + body.turn * (lock - centre);
            let omega = body.turn * (q * old.inverse()).to_scaled_axis() / h;
            let load = fin.strips(
                body,
                centre,
                q,
                |p| {
                    let (level, flow) = water(p)?;
                    Some((level, flow - omega.cross(p - pivot)))
                },
                |p, force| exchange.water.push((p, -h * force)),
            );
            add(&mut out, 1., &load);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_seats_preserves_the_keel_and_counts_the_coat_once() -> io::Result<()> {
        use crate::state::{decode, decode_vessel, encode, encode_vessel};
        let mut boat = Design::example().launch(Location::ZERO, 1.);
        boat.vessel.body.spin = dvec3(0.7, -0.1, 0.5);
        boat.wear(3., [0.; 3], [0.; 6]);
        let keel = |b: &Boat| {
            let p = b.pose();
            (p.place(DVec3::ZERO), b.body().point(p.turn * -p.centre))
        };
        let old = keel(&boat);
        let loaded = Loads {
            rower: 73.,
            passengers: [95., 65.],
            swimmer: 0.,
        };
        boat.load_crew(Some(loaded))?;
        let new = keel(&boat);
        assert!(DVec3::from(new.0.relative_to(old.0)).length() < 1e-12);
        assert!(new.1.distance(old.1) < 1e-12);
        assert_eq!(boat.body().mass, 354.);
        let restored = decode(&encode(&boat)?)?;
        assert_eq!(restored.skiff().unwrap().loads, Some(loaded));
        let v = decode_vessel(&encode_vessel(&boat.vessel)?)?;
        assert_eq!(v.skiff.unwrap().loads, Some(loaded));
        assert!(
            boat.load_crew(Some(Loads {
                swimmer: 85.,
                ..loaded
            }))
            .is_err()
        );
        assert!(
            boat.load_crew(Some(Loads {
                rower: f64::NAN,
                ..loaded
            }))
            .is_err()
        );
        boat.load_crew(None)?;
        assert_eq!(boat.body().mass, 203.);
        assert_eq!(decode(&encode(&boat)?)?.skiff().unwrap().loads, None);
        Ok(())
    }

    #[test]
    fn a_stroke_needs_water_and_returns_its_impulse() {
        let mut v = Design::example().0.vessel();
        let s = v.skiff.as_mut().unwrap();
        s.orders.row = [true; 2];
        let h = 1. / 120.;
        let mut forward = 0.;
        let dry = |_| Some((-10., DVec3::ZERO));
        let wet = |_| Some((0., DVec3::ZERO));
        let (body, c, exchange) = (&v.body, v.centre, &mut v.exchange);
        for _ in 0..260 {
            assert_eq!(s.clone().pull(body, c, dry, exchange, h), [0.; 6]);
            assert!(exchange.water.is_empty());
            let k = s.pull(body, c, wet, exchange, h);
            let given = exchange.water.drain(..).map(|(_, j)| j).sum::<DVec3>();
            assert!((given + h * dvec3(k[0], k[1], k[2])).length() < 1e-10);
            forward += h * k[2];
        }
        assert!(forward > 50.);
    }

    #[test]
    fn two_passengers_can_move_without_adding_momentum() -> io::Result<()> {
        let mut b = Design::example().launch(Location::ZERO, 0.);
        b.load_crew(Some(Loads {
            rower: 80.,
            passengers: [91., 65.],
            swimmer: 0.,
        }))?;
        b.passengers([
            Orders {
                stand: true,
                side: 0.5,
                ..Default::default()
            },
            Orders {
                side: -0.2,
                ..Default::default()
            },
        ]);
        let v = &mut b.vessel;
        v.body.spin = dvec3(0.1, -0.2, 0.3);
        v.body.velocity = dvec3(-2., 1., 3.);
        let before = v.momentum();
        let s = v.skiff.as_mut().unwrap();
        let aft = s.passenger(0).unwrap();
        let rower = s.hip();
        for _ in 0..100 {
            s.move_crew(&mut v.body, &mut v.centre, &v.coat, 0.01);
        }
        assert_eq!(s.hip(), rower);
        assert!(s.passenger(0).unwrap().y > aft.y + 0.45);
        assert!(s.passenger(1).unwrap().x < -0.15);
        for (now, then) in v.momentum().into_iter().zip(before) {
            assert!((now - then).abs() < 1e-9);
        }
        let mut model = Design::example().launch(Location::ZERO, 0.);
        model.show_stroke(b.stroke().unwrap());
        assert_eq!(model.stroke(), b.stroke());
        let mut back = crate::state::decode(&crate::state::encode(&b)?)?;
        let loads = b.skiff().unwrap().loads;
        back.load_crew(loads)?;
        let mut seated = Design::example().launch(Location::ZERO, 0.);
        seated.load_crew(loads)?;
        assert_eq!(back.vessel.centre, seated.vessel.centre);
        assert_eq!(back.body().inertia, seated.body().inertia);
        Ok(())
    }

    #[test]
    fn moving_in_the_boat_preserves_momentum() {
        let mut v = Design::example().0.vessel();
        v.body.spin = dvec3(0.1, -0.2, 0.3);
        v.body.velocity = dvec3(-2., 1., 3.);
        let before = v.momentum();
        let s = v.skiff.as_mut().unwrap();
        s.orders.stand = true;
        s.orders.side = -1.;
        for _ in 0..100 {
            s.move_crew(&mut v.body, &mut v.centre, &v.coat, 0.01);
        }
        assert!(v.centre.x < -0.25 && v.centre.y > 0.6);
        for (a, b) in v.momentum().into_iter().zip(before) {
            assert!((a - b).abs() < 1e-9);
        }
    }
}
