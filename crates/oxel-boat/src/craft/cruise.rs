//! Open-water motion of the stock launch outside the players' neighbourhood.
use super::*;
use crate::{body::add, data};
use oxel_ground::systems::{GRAVITY, params};
use std::sync::OnceLock;

params! {
    #[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
    pub(super) struct Detail {
        /// Off keeps every boat at full detail.
        pub enabled: bool = true, "vary by distance";
        /// Within this radius the propellers stir a three-dimensional race.
        pub wash: f64 = 40., "propeller wash" [0.0..=2000., "m"];
        /// Beyond this radius, read the towing trials. Return ten percent nearer.
        pub far: f64 = 180., "open water" [10.0..=10000., "m"];
        /// How often the distant boat reads new loads.
        pub rate: f64 = 10., "distant loads" [2.0..=30., "Hz"];
    }
}

type Row = [f64; 11];

/// Neutral, three engaged lever settings and two helm orders at each even speed in m/s.
/// Port and starboard mirror one another on this twin-screw launch.
fn loads(speed: f64, throttle: f64, wheel: f64) -> Row {
    static TRIALS: OnceLock<Vec<Row>> = OnceLock::new();
    let rows = TRIALS.get_or_init(|| {
        data::numbers(include_str!("../../data/cruise.csv"))
            .iter()
            .enumerate()
            .map(|(i, row)| {
                assert_eq!(
                    row[..3],
                    [
                        (i / 8) as f64 * 2.,
                        [0., 0.05, 0.5, 1.][i / 2 % 4],
                        (i % 2) as f64
                    ]
                );
                assert!(row.iter().all(|x| x.is_finite()));
                row[3..].try_into().expect("eleven readings per tow")
            })
            .collect()
    });
    let interpolate = |a: Row, b: Row, t: f64| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
    // Neutral is a freewheeling shaft. Never mix it with an engaged gear.
    let (slow, fraction) = if throttle < 0.05 {
        (0, 0.)
    } else if throttle < 0.5 {
        (1, (throttle - 0.05) / 0.45)
    } else {
        (2, (throttle.min(1.) - 0.5) * 2.)
    };
    let at = |i: usize| {
        let turn = |j| interpolate(rows[j], rows[j + 1], wheel.abs());
        let k = i * 8 + slow * 2;
        interpolate(turn(k), turn(k + 2), fraction)
    };
    let speed = speed.clamp(0., 20.) * 0.5;
    let i = (speed as usize).min(9);
    let mut row = interpolate(at(i), at(i + 1), speed - i as f64);
    for value in &mut row[8..] {
        *value *= wheel.signum();
    }
    row
}

/// The sample and the fraction of its interval still to run travel with a
/// checkpoint. The only position, attitude and velocities live on the vessel.
#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
pub(super) struct Course {
    left: f64,
    loads: Row,
}

fn flat(direction: DVec3) -> DVec3 {
    DVec3::new(direction.x, 0., direction.z)
}

impl Boat {
    /// Supply the positions of all players in simulation coordinates before
    /// each tick, on both server and client. An empty slice means nobody is
    /// nearby. Set `attached` for a rope (even slack) or an external load.
    /// Without this call the boat starts and stays at full detail.
    pub fn observe(&mut self, players: &[Location], attached: bool) {
        let at = self.at();
        self.distance = if attached {
            0.
        } else {
            players
                .iter()
                .filter(|p| p.chart == at.chart)
                .map(|p| DVec3::from(p.relative_to(at)).length())
                .fold(f64::INFINITY, f64::min)
        };
    }
    /// Whether the last tick ran on the open-water table.
    pub fn is_distant(&self) -> bool {
        self.cruising.is_some()
    }
    pub(super) fn outside(&self) -> bool {
        self.detail.enabled
            && self.distance > self.detail.far * if self.is_distant() { 0.9 } else { 1. }
    }
    pub(crate) fn wash(&self) -> bool {
        !self.is_distant() && (!self.detail.enabled || self.distance <= self.detail.wash)
    }

    /// Keep the full race wherever it could touch a player. Beyond it the
    /// area a patch covers in a player's view falls as inverse distance squared.
    /// Hand the outer tiles to the lake sooner, leaving full cells at the screws.
    pub(crate) fn wash_tiles(&self) -> usize {
        use crate::whitewater::race::{MOST, REACH};
        if !self.detail.enabled {
            return MOST;
        }
        let radius = f64::from(REACH)
            + self
                .vessel
                .drives
                .iter()
                .map(|d| (d.pivot - self.vessel.centre).length() + (d.hub - d.pivot).length())
                .fold(0., f64::max);
        let share = radius / self.distance.max(radius);
        ((MOST as f64 * share * share).ceil() as usize)
            .max(4 * self.vessel.drives.len())
            .min(MOST)
    }

    /// Only the launch in the towing trials. Retain the coupled solver with
    /// cargo, flooding, unusual motion or a force from another body.
    pub(super) fn free(&self) -> bool {
        self.pushed == [0.; 6] && self.can_cruise()
    }

    /// Stop collecting drops before deciding whether forces from another
    /// body require the full hull. Otherwise the launch can hold itself in
    /// full detail by continually running into its own spray.
    pub fn can_cruise(&self) -> bool {
        let v = &self.vessel;
        v.skiff.is_none()
            && self.outside()
            && self.controls.tilt == 0.
            && !self.controls.off
            && self.controls.throttle >= 0.
            && v.aground == 0.
            && v.body.gravity == GRAVITY
            && v.body.free == [1.; 6]
            && v.body.velocity.y.abs() < 1.
            && v.body.spin.length() < 1.5
            && (v.body.turn * DVec3::Y).y > 0.9
            && v.wells.iter().all(|w| w.volume == 0.)
            && v.drives.len() == 2
            && v.drives
                .iter()
                .all(|d| d.fixed.is_none() && d.motor.fires && d.tilt == 0. && d.kick == [0.; 2])
            && *self.tuning == *self.tuning.made()
            && (v.body.mass, v.centre, v.body.inertia) == self.tuning.weighs()
    }

    /// Return the waves while the shared surface is open. The lake keeps
    /// them where they were left, including on a change of detail mid-tick.
    fn leave(&mut self, ground: &mut dyn Ground) -> bool {
        self.share(ground, true);
        if !self.left && self.vessel.patch.is_some() && ground.waves().is_some() {
            return false;
        }
        // A partial sheet has not left the lake. Its momentum is already
        // booked there. Only a call to peel would transfer it into the air.
        self.gathers = 0.;
        self.gathered.clear();
        let v = &mut self.vessel;
        v.patch = None;
        if let Some((draught, _)) = self.soundings.take() {
            v.wet.draught = draught;
        }
        v.hull.forget();
        v.wet = crate::hull::Wet {
            draught: v.wet.draught,
            ..Default::default()
        };
        v.given = [0.; 6];
        for d in &mut v.drives {
            d.wake = d.prop.still();
        }
        self.before.clear();
        self.swept.clear();
        self.breath.clear();
        self.contact = Contact::default();
        self.picture = None;
        self.torn.clear();
        self.bared = [0.; 2];
        self.still = 0.;
        self.cruising = Some(Course::default());
        true
    }

    pub(super) fn resume(&mut self) {
        if self.cruising.take().is_none() {
            return;
        }
        let v = &mut self.vessel;
        self.still = 0.;
        self.soundings = Some((v.wet.draught, 0.25));
        let mut waterline = v.body;
        waterline.at.y -= v.level;
        v.patch = Some(Patch::under(&mut v.hull, &waterline, v.centre, SIDE, FINE));
        self.left = false;
    }

    pub(super) fn cruise(&mut self, ground: &mut dyn Ground, shift: DVec3, dt: f64) -> bool {
        let v = &self.vessel;
        let at = v.body.at + shift;
        let water = ground.sample(at.x, at.z);
        let flow = DVec3::new(water.water_velocity[0], 0., water.water_velocity[1]);
        let level = water.height + water.water_depth;
        let ahead = flat(v.ahead()).normalize();
        let speed = (v.body.velocity - flow).dot(ahead);
        // Look beyond the bow and both legs, including the distance about
        // to be covered. Let the full solver deal with land and rough water.
        let side = DVec3::Y.cross(ahead) * (0.5 * v.hull.beam());
        let stern = at - ahead * (v.centre.z + 1.5);
        let bow = at + ahead * (v.hull.length() - v.centre.z) + v.body.velocity * dt;
        let clear = |p: DVec3| {
            let s = ground.sample(p.x, p.z);
            s.water_depth > 2.5 && (s.height + s.water_depth - level).abs() < 0.2
        };
        if !(-0.1..=20.).contains(&speed)
            || !(0.05..0.95).contains(&(v.body.at.y - level))
            || ground.wave(at.x, at.z).height.abs() > 0.25
            || ![at, stern, bow]
                .into_iter()
                .all(|p| clear(p) && clear(p - side) && clear(p + side))
        {
            self.resume();
            return false;
        }
        if !self.is_distant() && !self.leave(ground) {
            return false;
        }

        let v = &mut self.vessel;
        v.level = level;
        v.depth = water.water_depth;

        let course = self.cruising.as_mut().expect("at sea");
        let was = v.momentum();
        let period = self.detail.rate.recip();
        let mut remaining = dt;
        while remaining > 1e-12 {
            if course.left < 1e-12 || course.left > period {
                let speed = (v.body.velocity - flow).dot(flat(v.ahead()).normalize());
                let lever = if self.controls.throttle < self.tuning.helm.neutral {
                    0.
                } else {
                    self.controls.throttle
                };
                course.loads = loads(speed, lever, self.controls.wheel.clamp(-1., 1.));
                course.left = period;
            }
            let h = course.left.min(remaining);
            course.left -= h;
            remaining -= h;
            self.tuning.steer(v, self.controls, h);
            let [thrust, _, _, _, _, crank, spin, fuel, ..] = course.loads;
            advance(v, flow, course.loads, h);
            self.fuel += fuel * h;
            for (d, angle) in v.drives.iter_mut().zip(&mut self.shafts) {
                d.crank = crank;
                d.dogs = d.gear;
                d.spin = if d.dogs == 0. { spin } else { crank / d.ratio };
                d.thrust = 0.5 * thrust;
                *angle += d.spin * h * d.prop.hand;
            }
        }
        self.clearance = clearance(v, |p| ground.sample(p.x + shift.x, p.z + shift.z).height);
        let mut given = was;
        add(&mut given, -1., &v.momentum());
        add(&mut v.books, 1., &given);
        self.deep += DVec3::new(given[0], 0., given[2]);
        true
    }
}

/// Integrate between load samples. The time constant of the approach to
/// steady heave, bank and turn is in seconds, independent of the tick rate.
fn advance(v: &mut Vessel, flow: DVec3, row: Row, h: f64) {
    let [
        thrust,
        drag,
        height,
        trim,
        draught,
        _,
        _,
        _,
        heel,
        yaw,
        sway,
    ] = row;
    let response = 1. - (-h / 0.4).exp();
    let ahead = flat(v.ahead()).normalize();
    let relative = v.body.velocity - flow;
    let speed = (relative.dot(ahead) + (thrust - drag) * h / v.mass()).max(0.);
    let slip = relative.dot(DVec3::Y.cross(ahead));
    // The vertical component of spin also includes the roll of a raised
    // bow. Counting that as yaw each tick makes the radius depend on dt.
    let heading_rate = |bow: DVec3, spin: DVec3| {
        let change = spin.cross(bow);
        (bow.z * change.x - bow.x * change.z) / flat(bow).length_squared()
    };
    let old = heading_rate(v.ahead(), v.body.spin);
    let rate = old + response * (yaw - old);
    let heading = ahead.x.atan2(ahead.z) + yaw * h + (old - yaw) * 0.4 * response;
    let pitch = (v.trim() + response * (trim - v.trim())).to_radians();
    let bank = (v.heel() + response * (heel - v.heel())).to_radians();
    let b = &mut v.body;
    let turn = DQuat::from_rotation_y(heading)
        * DQuat::from_rotation_x(-pitch)
        * DQuat::from_rotation_z((bank.sin() / pitch.cos()).clamp(-1., 1.).asin());
    b.spin = (turn * b.turn.inverse()).to_scaled_axis() / h;
    b.spin.y += rate - heading_rate(turn * DVec3::Z, b.spin);
    b.turn = turn;
    let forward = DVec3::new(heading.sin(), 0., heading.cos());
    let mut velocity =
        flow + speed * forward + (slip + response * (sway - slip)) * DVec3::Y.cross(forward);
    velocity.y = response * (v.level + height - b.at.y) / h;
    b.at += (b.velocity + velocity) * (0.5 * h);
    b.velocity = velocity;
    v.wet.draught += response * (draught - v.wet.draught);
}
