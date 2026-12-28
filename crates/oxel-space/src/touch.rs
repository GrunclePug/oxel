//! Feet and corners on real ground, solved together with the ship they carry.
//!
//! A contact is a stiff spring with a damper, worked out for the end of the
//! step, so no ground is too stiff for it. A strut gives way at its force and
//! stays short. The ground gets the opposite of every impulse through
//! [`Ground::apply`], and sinks by its own laws.
use crate::Stand;
use glam::{DMat3, DVec3};
use oxel_ground::{Location, Plate, THROWS};
use oxel_systems::ground::{Contact, Ground};

/// The ground below a stand.
pub struct Footing<'a> {
    pub ground: &'a mut dyn Ground,
    pub stand: Stand,
    /// Where the ground counts its metres from.
    pub origin: Location,
}

/// A place on the ground below a point.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spot {
    /// Metres from the origin of the ground.
    pub x: f64,
    pub z: f64,
    pub height: f64,
    /// How far the point is above it.
    pub gap: f64,
}

impl Footing<'_> {
    pub fn below(&self, p: DVec3) -> Spot {
        let [x, y, z] = self
            .stand
            .place(p)
            .on(self.origin.chart)
            .relative_to(self.origin);
        let height = self.ground.height(x, z);
        Spot {
            x,
            z,
            height,
            gap: y - height,
        }
    }
    /// The ground under a round sole: how far its middle is above the plane
    /// through four points of it, and which way that plane faces.
    fn under(&self, p: DVec3, radius: f64) -> (Spot, DVec3) {
        let r = 0.7 * radius;
        let [e, w, s, n] =
            [DVec3::X, DVec3::NEG_X, DVec3::Z, DVec3::NEG_Z].map(|d| self.below(p + d * r));
        let rise = |a: Spot, b: Spot| (a.height - b.height) / (2. * r);
        let normal = DVec3::new(-rise(e, w), 1., -rise(s, n)).normalize();
        let mean = |f: fn(&Spot) -> f64| (f(&e) + f(&w) + f(&s) + f(&n)) / 4.;
        (
            Spot {
                x: mean(|a| a.x),
                z: mean(|a| a.z),
                height: mean(|a| a.height),
                gap: mean(|a| a.gap),
            },
            normal,
        )
    }
}

/// How the ship answers an impulse: from its middle, in the axes of the stand.
pub struct Answers {
    pub light: f64,
    pub inverse: DMat3,
}

#[derive(Clone, Copy, Debug)]
pub struct Touch {
    /// The part that touches, and the strut if it is a foot.
    pub part: usize,
    pub leg: Option<usize>,
    /// From the middle of the ship.
    arm: DVec3,
    normal: DVec3,
    sides: [DVec3; 2],
    depth: f64,
    spot: Spot,
    /// m of a square as large as the sole.
    side: f64,
    /// N/m and N s/m.
    stiff: f64,
    damp: f64,
    /// N that it can press before it gives way.
    most: f64,
    /// Share of the load that holds it from sliding, and N that the ground
    /// itself holds before it shears.
    rubs: f64,
    holds: f64,
    /// N that the soil bears where the sole stands now, and N/m that it bears
    /// more for each metre deeper.
    soil: [f64; 2],
    /// N that it bears more at 1 m/s, for the square of the speed.
    throws: f64,
    /// N s in this substep of so many seconds, and in the whole step.
    now: [f64; 3],
    took: f64,
    pub sum: DVec3,
    pressed: f64,
    slid: f64,
    /// Seconds of that whole step.
    lasts: f64,
    /// What the ground said when it was asked last.
    asked: Option<Asked>,
}

/// An answer of the ground. It holds for a sole that has hardly moved since.
#[derive(Clone, Copy, Debug)]
struct Asked {
    at: [f64; 2],
    /// How deep the ground had sunk, and for how much deeper it was asked, m.
    deep: f64,
    far: f64,
    load: f64,
    /// Seconds since.
    age: f64,
    /// Where the soil ends, m.
    end: f64,
    /// Its law and its friction, unless it is as hard as rock.
    plate: Option<(Plate, f64)>,
    holds: f64,
}
/// A sole that slid less than this, m, whose load changed by less than this share and
/// that asked within so many seconds need not ask again.
const SAME: f64 = 0.03;
const ALIKE: f64 = 0.05;
const FRESH: f64 = 0.25;

/// What a foot or a corner is like.
#[derive(Clone, Copy, Debug)]
pub struct Sole {
    pub part: usize,
    pub leg: Option<usize>,
    /// Its middle, in the stand.
    pub at: DVec3,
    pub radius: f64,
    pub stiff: f64,
    pub damp: f64,
    pub most: f64,
}

/// Metal on hard ground and on snow. No measurement for a foot of a lander was
/// found: 0.5 lies in the range of steel on concrete, 0.3 is a guess.
const RUBS: [f64; 2] = [0.5, 0.3];
/// Crushed metal and pressed soil do not spring back: nothing is pushed out of
/// the ground faster than this, m/s.
const OUT: f64 = 1.;
/// A hull that is pressed in this far is twice as stiff, m. Folded walls lie on
/// each other. Set so that a crash at 200 m/s goes about 2 m deep.
const FOLDS: f64 = 0.1;
/// Soil that is thrown aside weighs this much, kg/m³ (loose dry sand and
/// regolith, 1500 to 1700).
const LOOSE: f64 = 1600.;
/// The highest pressure at which a foot asks the ground, Pa. What a tenth of the soil
/// is left to at that is rock to it.
const HARD: f64 = 5e6;

impl Touch {
    /// Looks at the ground below a sole. `None` while it is in the air.
    /// It counts over a step of `lasts` seconds.
    pub fn new(sole: Sole, middle: DVec3, feet: &Footing, lasts: f64) -> Option<Self> {
        let first = feet.below(sole.at);
        // Further away than any slope under the sole could reach.
        if first.gap > 2. * sole.radius + 0.05 {
            return None;
        }
        let (spot, normal) = feet.under(sole.at, sole.radius);
        let depth = -spot.gap * normal.y;
        if depth <= 0. {
            return None;
        }
        let side = sole.radius * std::f64::consts::PI.sqrt();
        let a = normal.cross(DVec3::Z).normalize();
        Some(Self {
            part: sole.part,
            leg: sole.leg,
            arm: sole.at - middle,
            normal,
            sides: [a, a.cross(normal)],
            depth,
            spot,
            side,
            stiff: sole.stiff,
            damp: sole.damp,
            most: sole.most,
            rubs: RUBS[0],
            holds: f64::INFINITY,
            soil: [f64::INFINITY, 0.],
            throws: 0.,
            now: [0.; 3],
            took: 0.,
            sum: DVec3::ZERO,
            pressed: 0.,
            slid: 0.,
            lasts,
            asked: None,
        })
    }
    /// Asks what the ground bears here, once a tick at most, because it costs more
    /// than all the rest. `last` is the same sole a step ago, whose answer may still
    /// hold. The sole sinks by up to `far` metres until it asks again.
    pub fn ask(&mut self, load: f64, far: f64, feet: &Footing, last: Option<&Self>) {
        let area = self.side * self.side;
        let (x, z) = (self.spot.x, self.spot.z);
        // The ground sinks under a pressure until its own law bears that. So it
        // is this law, read the other way round, that slows a sole down.
        let r = 0.35 * self.side;
        let deep = || {
            [[r, 0.], [-r, 0.], [0., r], [0., -r]]
                .iter()
                .map(|d| feet.ground.rut(x + d[0], z + d[1]))
                .sum::<f64>()
                / 4.
        };
        let far = far.clamp(0.005, 0.1);
        if let Some(old) = last.and_then(|l| {
            l.asked.map(|a| Asked {
                age: a.age + l.lasts,
                ..a
            })
        }) && old.age < FRESH
            && (x - old.at[0]).hypot(z - old.at[1]) < SAME
            && (load - old.load).abs() < ALIKE * old.load
        {
            let deep = deep();
            if (deep - old.deep).abs() < old.far {
                (self.asked, self.holds) = (Some(old), old.holds);
                return self.sink(old.plate.filter(|_| deep + far < old.end), deep, far);
            }
        }
        let Some(s) = feet.ground.strength(x, z, load / area, self.side) else {
            let snow = feet.ground.sample(x, z).snow_depth > 0.004;
            self.rubs = RUBS[usize::from(snow)];
            return;
        };
        self.holds = s.shear_pa * area;
        let deep = deep();
        let end = deep + feet.ground.sample(x, z).soil_depth;
        let under = |pressure: f64| {
            feet.ground
                .strength(x, z, pressure, self.side)
                .unwrap_or_default()
        };
        let plate = Plate::of(HARD, end, |p| under(p).sinkage)
            .map(|ground| (ground, under(ground.most).shear_pa / ground.most));
        self.asked = Some(Asked {
            at: [x, z],
            deep,
            far,
            load,
            age: 0.,
            end,
            plate,
            holds: self.holds,
        });
        self.sink(plate.filter(|_| deep + far < end), deep, far);
    }
    /// What soil of this law and friction bears from this depth on.
    fn sink(&mut self, plate: Option<(Plate, f64)>, deep: f64, far: f64) {
        let area = self.side * self.side;
        (self.soil, self.throws) = plate.map_or(([f64::INFINITY, 0.], 0.), |(ground, grip)| {
            let [now, then] = [deep, deep + far].map(|z| ground.pressure(z) * area);
            ([now, (then - now) / far], THROWS * grip * LOOSE * area)
        });
    }
    /// The same place a moment later.
    pub fn follow(&mut self, sole: Sole, middle: DVec3, feet: &Footing) {
        let (spot, normal) = feet.under(sole.at, sole.radius);
        let a = normal.cross(DVec3::Z).normalize();
        (self.spot, self.normal, self.sides) = (spot, normal, [a, a.cross(normal)]);
        (self.arm, self.depth, self.most) = (sole.at - middle, -spot.gap * normal.y, sole.most);
        if self.depth <= 0. {
            self.now = [0.; 3];
        }
    }
    fn way(&self, k: usize) -> DVec3 {
        if k == 0 {
            self.normal
        } else {
            self.sides[k - 1]
        }
    }
    /// How fast the ship closes in on the ground here after the last solve.
    pub fn closing(&self, v: DVec3, w: DVec3) -> f64 {
        -(v + w.cross(self.arm)).dot(self.normal)
    }
    /// It presses as hard as its strut can.
    pub fn gives_way(&self, h: f64) -> bool {
        self.now[0] > 0. && self.now[0] >= self.most * h * (1. - 1e-9)
    }
    pub fn steep(&self) -> f64 {
        self.normal.y
    }
    /// N that it pressed with in its step, whatever step comes now.
    pub fn load(&self) -> f64 {
        self.pressed / self.lasts
    }
    /// N s that the ship got here in the last substep.
    pub fn impulse(&self) -> DVec3 {
        if self.depth <= 0. {
            return DVec3::ZERO;
        }
        self.way(0) * self.now[0] + self.way(1) * self.now[1] + self.way(2) * self.now[2]
    }
    pub fn arm(&self) -> DVec3 {
        self.arm
    }
    pub fn apart(&self, arm: DVec3) -> f64 {
        self.arm.distance_squared(arm)
    }
    /// Starts from the answer that the same foot had a step ago.
    pub fn remember(&mut self, last: &Self) {
        if self.depth > 0. {
            (self.now, self.took) = (last.now, last.took);
        }
    }
}

/// Impulses for one substep of `h` seconds on a ship that moves with `v` and
/// `w`. Many rounds over all contacts, starting from the last answer.
pub fn solve(touches: &mut [Touch], ship: &Answers, v: &mut DVec3, w: &mut DVec3, h: f64) {
    let give = |v: &mut DVec3, w: &mut DVec3, arm: DVec3, j: DVec3| {
        *v += j * ship.light;
        *w += ship.inverse * arm.cross(j);
    };
    let light = |t: &Touch, k: usize| {
        let turn = t.arm.cross(t.way(k));
        ship.light + turn.dot(ship.inverse * turn)
    };
    // Before anything holds it.
    let throws: Vec<f64> = touches
        .iter()
        .map(|t| t.throws * t.closing(*v, *w).max(0.).powi(2))
        .collect();
    for t in touches.iter_mut().filter(|t| t.depth > 0.) {
        // The same force for another time.
        if t.took > 0. {
            t.now = t.now.map(|j| j * h / t.took);
        }
        t.took = h;
        give(v, w, t.arm, t.impulse());
    }
    for _ in 0..12 {
        for (t, throws) in touches
            .iter_mut()
            .zip(&throws)
            .filter(|(t, _)| t.depth > 0.)
        {
            let (arm, ways) = (t.arm, [t.way(0), t.way(1), t.way(2)]);
            let speed = |v: DVec3, w: DVec3, k: usize| (v + w.cross(arm)).dot(ways[k]);
            let stiff = if t.leg.is_none() {
                t.stiff * (1. + t.depth / FOLDS)
            } else {
                t.stiff
            };
            let firm = h * (h * stiff + t.damp);
            let miss = speed(*v, *w, 0) - stiff * h * t.depth / firm + t.now[0] / firm;
            let lift = light(t, 0);
            let [bears, more] = t.soil;
            let sinks = if bears.is_finite() {
                let deeper = t.depth - h * (speed(*v, *w, 0) - lift * t.now[0]);
                (h * (bears + throws + more * deeper) / (1. + more * h * h * lift)).max(0.)
            } else {
                f64::INFINITY
            };
            let slow = (t.now[0] + (OUT - speed(*v, *w, 0)) / lift).max(0.);
            let next =
                (t.now[0] - miss / (lift + 1. / firm)).clamp(0., (t.most * h).min(sinks).min(slow));
            give(v, w, t.arm, t.way(0) * (next - t.now[0]));
            t.now[0] = next;
            let old = [t.now[1], t.now[2]];
            let mut side = old;
            for (k, s) in side.iter_mut().enumerate() {
                *s -= speed(*v, *w, k + 1) / light(t, k + 1);
            }
            let (long, most) = (side[0].hypot(side[1]), (t.rubs * next).min(t.holds * h));
            if long > most {
                side = side.map(|s| s * most / long);
            }
            give(
                v,
                w,
                t.arm,
                t.way(1) * (side[0] - old[0]) + t.way(2) * (side[1] - old[1]),
            );
            (t.now[1], t.now[2]) = (side[0], side[1]);
        }
    }
    for t in touches.iter_mut().filter(|t| t.depth > 0.) {
        t.sum += t.impulse();
        t.pressed += t.now[0];
        let u = *v + w.cross(t.arm);
        t.slid += (u - t.normal * u.dot(t.normal)).length() * h;
    }
}

impl Touch {
    /// Hands the ground what it bore in its step.
    pub fn book(&self, feet: &mut Footing) {
        if self.pressed <= 0. {
            return;
        }
        let (load, dt) = (self.load(), self.lasts);
        let forward = self.sides[1];
        feet.ground.apply(Contact {
            point: [self.spot.x, self.spot.height, self.spot.z],
            normal: self.normal.to_array(),
            forward: forward.to_array(),
            impulse: (-self.sum).to_array(),
            normal_load: load,
            pressure: load / (self.side * self.side),
            length: self.side,
            width: self.side,
            hub_speed: self.slid / dt,
            dt,
            ..Contact::default()
        });
    }
}
