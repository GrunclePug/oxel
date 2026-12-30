//! A whole boat: engine, shaft, propeller, leg, rudder, hull, the water that
//! came aboard and its own waves. Nothing here sets a thrust or a speed.
use crate::body::*;
use crate::fin::Fin;
use crate::foil::RHO;
use crate::hull::{Hull, Wet};
use crate::prop::{Inflow, Propeller, Wake};
use crate::tuning::{Engine, Helm, Mount};
use crate::waves::{Among, Patch};
use glam::{DQuat, DVec3};
use oxel_ground::burn::piston::{Made, Make, Motor, Pedal};
use oxel_ground::systems::Air;
use std::sync::Arc;

/// Share of the torque that comes through a gear, by assumption.
pub(crate) const GEARS: f64 = 0.97;

/// Engine, shaft and propeller on a leg that may turn, tilt or stay fixed.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Drive {
    /// Nobody runs it. Its craft says so before every step.
    #[serde(skip)]
    pub off: bool,
    pub make: Arc<Make>,
    /// Turns of the engine per turn of the propeller.
    pub ratio: f64,
    /// Speed of the crank, rad/s, and the engine as it stands. One that the load has
    /// brought to a stop is started again once it is out of gear.
    pub crank: f64,
    pub motor: Motor,
    /// What it made in the last step.
    pub made: Made,
    /// The way in which the dogs of the gear hold crank and shaft together.
    pub dogs: f64,
    /// Inertia of the propeller with its shaft, kg m2.
    pub shaft: f64,
    pub prop: Propeller,
    pub wake: Wake,
    /// Place of the propeller, and of the axis the leg turns about, in axes
    /// of the hull.
    pub hub: DVec3,
    pub pivot: DVec3,
    /// The leg turns with the wheel. Without it the shaft is fixed.
    pub steers: bool,
    /// Share of the ship's speed that the hull takes from the water here.
    pub drag: f64,
    pub fins: Vec<Fin>,
    /// Frontal area of the gearcase, m2.
    pub front: f64,
    /// Plate over the propeller that keeps air out: height over the hub, and
    /// how much further the air has to go round it, m.
    pub plate: [f64; 2],
    /// How the leg hangs, with its weight and drag.
    pub mount: Mount,
    /// How many times as long, wide and high its cowling is as that of 110 kW.
    pub size: f64,
    /// Share of the torque that comes through the gear.
    pub gears: f64,
    /// Drag of the oil on a shaft that nothing drives, N m.
    pub oil: f64,
    /// Of the exhaust in the hub, K.
    pub hot: f64,
    /// How fast the throttle opens and closes, full strokes a second.
    pub rates: [f64; 2],
    /// Half the neutral range of the lever.
    pub neutral: f64,
    /// Speed of the engine below which the gear takes hold, rad/s.
    pub shifts: f64,
    /// Times the speed of blades that turn the wrong way at which the engine takes them.
    pub revs: f64,
    /// Speed of the propeller, rad/s, positive ahead.
    pub spin: f64,
    pub throttle: f64,
    /// 1, 0 or -1.
    pub gear: f64,
    /// Somebody asked for a gear that cannot take hold yet.
    pub waits: bool,
    /// How far the leg swings aft and up about its pivot, rad.
    pub tilt: f64,
    /// How far the ground has kicked the leg up on its pin beyond that, and
    /// how fast, rad and rad/s.
    pub kick: [f64; 2],
    /// What the ground does to the leg and its propeller until somebody says so
    /// anew: force and moment about the pin, N and N m, and the part of that
    /// which brakes the shaft, N m.
    pub struck: [DVec3; 2],
    pub ploughs: f64,
    /// How much more the water resists the blades for each rad/s more, N m s.
    pub stiff: f64,
    /// What the shaft gained in the last step beside that, rad/s2.
    pub gain: f64,
    /// Hold this speed, whatever torque it takes.
    pub fixed: Option<f64>,
    pub thrust: f64,
    pub torque: f64,
}

/// A space inside the hull that holds water.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
pub struct Well {
    /// Area of the scuppers in its floor, m2.
    pub drains: f64,
    pub back: f64,
    pub front: f64,
    pub half: f64,
    pub floor: f64,
    /// Height at which water comes over the side.
    pub rim: f64,
    pub volume: f64,
}
impl Well {
    /// Amount below the lowest rim of an open well. At distances x, z
    /// uphill from the low corner the depth is (height - ax - bz)+.
    fn held(&self, up: DVec3) -> f64 {
        if up.y <= 0. {
            return 0.;
        }
        let h = self.rim - self.floor;
        let area = 2. * self.half * (self.front - self.back);
        let across = 2. * self.half * up.x.abs() / up.y;
        let along = (self.front - self.back) * up.z.abs() / up.y;
        let a = across.max(along);
        let b = across.min(along);
        let depth = if a + b <= h {
            h - 0.5 * (a + b)
        } else if b >= h {
            h.powi(3) / (6. * a * b)
        } else {
            // Integrate triangular strips, clipping the few which span the floor.
            (h * (h - b) + b * b / 3.) / (2. * a)
                - if a < h {
                    (h - a).powi(3) / (6. * a * b)
                } else {
                    0.
                }
        };
        area * depth
    }

    /// Centre of a level pool in the tilted rectangular well.
    pub fn centre(&self, body: &Body) -> DVec3 {
        let up = body.turn.inverse() * DVec3::Y;
        let size = DVec3::new(
            2. * self.half,
            self.rim - self.floor,
            self.front - self.back,
        );
        let middle = DVec3::new(
            0.,
            0.5 * (self.floor + self.rim),
            0.5 * (self.front + self.back),
        );
        let fill = (self.volume / (size.x * size.y * size.z)).clamp(0., 1.);
        if fill == 0. {
            return middle.with_y(self.floor);
        }
        if fill == 1. {
            return middle;
        }

        // Measure from the lowest corner in fractions of each edge. Sort
        // by vertical rise so a horizontal edge never becomes a divisor.
        let rise = up.abs() * size;
        let mut axes = [0, 1, 2];
        axes.sort_unstable_by(|&i, &j| rise[j].total_cmp(&rise[i]));
        let [a, b, c] = axes.map(|i| rise[i]);
        // Above half full, the missing air is the reflected smaller pool.
        let part = fill.min(1. - fill);
        let mut centre = middle;
        let pool = pool_centre(a, b, c, part);
        for (i, distance) in axes.into_iter().zip(pool.to_array()) {
            centre[i] += up[i].signum() * size[i] * (distance - 0.5) * part / fill;
        }
        centre
    }
    /// Depth of the water at its back end. It runs there when the stern lies lower.
    fn astern(&self, body: &Body) -> f64 {
        let up = body.turn.inverse() * DVec3::Y;
        let long = self.front - self.back;
        let deep = self.volume / (2. * self.half * long);
        // How much the water rises towards the bow, over the floor.
        let slope = -up.z / up.y.max(0.1);
        if 0.5 * long * slope.abs() <= deep {
            deep - 0.5 * long * slope
        } else if slope < 0. {
            // A wedge against the transom.
            (2. * deep * long * -slope).sqrt()
        } else {
            0.
        }
    }
}

/// Centroid of the part of a unit box below a plane a*x + b*y + c*z = h.
/// The rises satisfy a >= b >= c >= 0 and the fill is at most half.
fn pool_centre(a: f64, b: f64, c: f64, fill: f64) -> DVec3 {
    let rises = DVec3::new(a, b, c);
    let scale = 6. * a * b * c;
    // A tetrahedron in one corner.
    if c > 0. && scale * fill <= c.powi(3) {
        return DVec3::splat((scale * fill).cbrt() / 4.) / rises;
    }
    // Triangular slices along the shallowest edge. Their legs change
    // linearly with z. Integrate area and first moments over that edge.
    let square = 2. * a * b * fill - c * c / 12.;
    if b > 0. && square <= (b - 0.5 * c).powi(2) {
        let mid = square.sqrt();
        let lever = mid * (square + c * c / 4.) / (6. * a * b * fill);
        return DVec3::new(lever / a, lever / b, 0.5 - mid * c / (12. * a * b * fill));
    }
    // The plane spans both short edges. Integrate its height over the
    // square, clipping a tetrahedron from either end if it crosses a face.
    let mut low = b;
    let mut high = (b + c).min(0.5 * (a + b + c));
    let mut h = a * fill + 0.5 * (b + c);
    if c > 0. && (h < b + c || h > a) {
        for _ in 0..40 {
            h = 0.5 * (low + high);
            let volume = (h - 0.5 * (b + c)) / a
                + ((b + c - h).max(0.).powi(3) - (h - a).max(0.).powi(3)) / scale;
            if volume < fill {
                low = h;
            } else {
                high = h;
            }
        }
    }
    let mean = (h - 0.5 * (b + c)) / a;
    let mut moment = DVec3::new(
        0.5 * mean * mean + (b * b + c * c) / (24. * a * a),
        0.5 * mean - b / (12. * a),
        0.5 * mean - c / (12. * a),
    );
    for (cut, corner) in [(b + c - h, DVec3::new(0., 1., 1.)), (h - a, DVec3::NEG_X)] {
        if cut > 0. && c > 0. {
            moment += (corner - DVec3::splat(cut / 4.) / rises) * (cut.powi(3) / scale);
        }
    }
    moment / fill
}

/// What sticks to a hull, in its axes: kg, first moment in kg m and second moments
/// `xx, yy, zz, xy, yz, zx` in kg m².
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Default)]
pub(crate) struct Coat {
    pub kg: f64,
    pub first: DVec3,
    pub second: [f64; 6],
}

impl Coat {
    /// Mass, centre and diagonal inertia of a hull, given without mud, and this together.
    pub fn on(&self, bare: (f64, DVec3, DVec3)) -> (f64, DVec3, DVec3) {
        if self.kg <= 0. {
            return bare;
        }
        let (m0, c0, i0) = bare;
        let (kg, first) = (self.kg, self.first);
        let mass = m0 + kg;
        let centre = (c0 * m0 + first) / mass;
        let about = |r: DVec3| DVec3::splat(r.length_squared()) - r * r;
        let [xx, yy, zz, ..] = self.second;
        let s =
            (DVec3::new(xx, yy, zz) - 2. * first * centre + kg * centre * centre).max(DVec3::ZERO);
        let coat = DVec3::new(s.y + s.z, s.z + s.x, s.x + s.y);
        (mass, centre, i0 + about(c0 - centre) * m0 + coat)
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct Vessel {
    // Stored alongside the solver in the form `WITH_CREW` of the HULL and BOAT rows.
    #[serde(skip)]
    pub(crate) skiff: Option<Box<crate::skiff::Skiff>>,
    pub(crate) coat: Coat,
    pub body: Body,
    pub hull: Hull,
    /// Centre of mass in axes of the hull.
    pub centre: DVec3,
    pub drives: Vec<Drive>,
    /// Rudders, with the share of the hull's sideways motion that reaches them.
    pub rudders: Vec<(Fin, f64)>,
    pub skegs: Vec<Fin>,
    pub wells: Vec<Well>,
    /// Area times drag coefficient above the water, ahead and abeam, m2.
    pub wind: [f64; 2],
    /// Wheel, radians, positive turns the bow to port.
    pub wheel: f64,
    /// The waves around it.
    pub patch: Option<Patch>,
    pub depth: f64,
    pub wet: Wet,
    /// Impulse handed to water, air, ground and planet since the start, about
    /// the origin of the world.
    pub books: Six,
    /// What the world around still has to take.
    pub exchange: Exchange,
    /// Velocity of the air, m/s.
    pub air: DVec3,
    /// Height of still water, over which its waves count, m.
    pub level: f64,
    /// Share of the weight that the ground bore in the last step.
    pub aground: f64,
    /// What everything but the ground and `given` added to the speed of the hull in
    /// the last step, over its length, m/s2 and rad/s2.
    pub gains: Six,
    /// What the ground does to the hull until somebody says so anew, about its
    /// centre of mass, N and N m.
    pub borne: Six,
    /// The same of whoever stands on it, tows it or bumps into it.
    pub given: Six,
}

/// The other side of what moved the boat: impulses for whoever keeps the water.
/// The ground has booked its own.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct Exchange {
    /// Place and impulse on the water, N s. The waves of the hull have theirs
    /// already.
    pub water: Vec<(DVec3, DVec3)>,
    /// The same for the blades and legs of the drives, for whoever follows the
    /// water behind them.
    pub race: Vec<(DVec3, DVec3)>,
    /// Water that came aboard, m3, with the place it came over the side.
    pub taken: Vec<(DVec3, f64)>,
}
/// The same impulse with its moment about the origin of the world.
fn about_origin(at: DVec3, k: &Six) -> Six {
    let f = DVec3::new(k[0], k[1], k[2]);
    let m = at.cross(f);
    [f.x, f.y, f.z, k[3] + m.x, k[4] + m.y, k[5] + m.z]
}

impl Drive {
    /// Nobody waits for the last turns of an engine that is off.
    pub fn stop(&mut self) {
        (self.off, self.crank, self.motor.fires) = (true, 0., false);
        self.made = Made::default();
    }
    /// It runs by itself, or is off and stands.
    pub(crate) fn settled(&self) -> bool {
        if self.off {
            self.crank == 0.
        } else {
            self.motor.fires
        }
    }
    /// With its engine idling.
    pub fn new(
        make: Arc<Make>,
        ratio: f64,
        shaft: f64,
        prop: Propeller,
        hub: DVec3,
        pivot: DVec3,
    ) -> Self {
        let (engine, helm) = (Engine::default(), Helm::default());
        Self {
            off: false,
            crank: make.idle,
            make,
            ratio,
            motor: Motor::running(Air::default()),
            made: Made::default(),
            dogs: 0.,
            shaft,
            wake: prop.still(),
            prop,
            hub,
            pivot,
            steers: false,
            drag: 0.,
            fins: vec![],
            front: 0.,
            plate: [0.; 2],
            mount: Mount::default(),
            size: 1.,
            gears: GEARS,
            oil: engine.oil,
            hot: engine.exhaust,
            rates: [helm.opens, helm.closes],
            neutral: helm.neutral,
            shifts: helm.shift,
            revs: helm.revs,
            spin: 0.,
            throttle: 0.,
            gear: 1.,
            tilt: 0.,
            kick: [0.; 2],
            struck: [DVec3::ZERO; 2],
            ploughs: 0.,
            stiff: 0.,
            waits: false,
            gain: 0.,
            fixed: None,
            thrust: 0.,
            torque: 0.,
        }
    }
    /// This one in the place of another, which goes on turning as it did.
    pub(crate) fn instead(self, old: Self) -> Self {
        Self {
            make: self.make,
            ratio: self.ratio,
            shaft: self.shaft,
            prop: self.prop,
            hub: self.hub,
            pivot: self.pivot,
            steers: self.steers,
            drag: self.drag,
            fins: self.fins,
            front: self.front,
            plate: self.plate,
            mount: self.mount,
            size: self.size,
            gears: self.gears,
            oil: self.oil,
            hot: self.hot,
            rates: self.rates,
            neutral: self.neutral,
            shifts: self.shifts,
            revs: self.revs,
            // The dogs let go, so that crank and shaft find a speed for both.
            dogs: 0.,
            ..old
        }
    }
    /// Moments about the pin that the leg bears without swinging, the least and the most,
    /// N m. Up it swings once the ground turns it harder than its weight and thrust ahead hold
    /// it. Astern a hook holds it while it is all the way down, and thrust holds one up that
    /// the ground has kicked up: the valves of the shock absorber only open to a blow, by
    /// assumption.
    fn bears(&self, gravity: f64) -> [f64; 2] {
        let arm = (self.pivot - self.hub).y;
        let most = self.mount.weight * gravity * self.mount.lever + self.thrust.max(0.) * arm;
        let least = if self.kick[0] > 0. {
            // Over the pin it holds nothing up.
            most + self.thrust.min(0.) * arm.max(0.)
        } else {
            f64::NEG_INFINITY
        };
        [least, most]
    }
    /// What it bears of a moment about the pin. The rest swings it.
    pub(crate) fn borne(&self, moment: f64, gravity: f64) -> f64 {
        let [least, most] = self.bears(gravity);
        moment.clamp(least, most)
    }
    /// Whether it swings while the ground turns it with this moment, or as soon as the ground
    /// lets go.
    pub(crate) fn swings(&self, moment: f64, gravity: f64) -> bool {
        self.kick != [0.; 2] && [0., moment].iter().any(|m| self.borne(*m, gravity) != *m)
    }
    /// The ground turns the leg on its pin with this moment for `h` seconds.
    pub(crate) fn kicked(&mut self, moment: f64, h: f64, gravity: f64) {
        let turns = moment - self.borne(moment, gravity);
        let mount = &self.mount;
        let rate = (mount.inertia * self.kick[1] + h * turns) / (mount.inertia + h * mount.damper);
        let most = (1.2 - mount.trim - self.tilt).max(0.);
        let angle = (self.kick[0] + rate * h).clamp(0., most);
        self.kick = [angle, (angle - self.kick[0]) / h];
    }
    /// Inertia of the engine behind its gear, at the propeller, kg m2.
    fn engine(&self) -> f64 {
        self.gears * self.make.inertia * self.ratio.powi(2)
    }
    /// Inertia of all that turns with the propeller, at the propeller, kg m2.
    pub fn turning(&self) -> f64 {
        self.shaft + if self.dogs == 0. { 0. } else { self.engine() }
    }
    /// Somebody holds the lever at `wanted`, from full astern at -1 to full ahead
    /// at 1, for `dt` seconds. The gear waits until the blades have come down, and until the
    /// engine is fast enough to take them along, or the water would stall it.
    pub fn lever(&mut self, wanted: f64, dt: f64) {
        let way = if wanted.abs() < self.neutral {
            0.
        } else {
            wanted.signum()
        };
        let blades = self.spin.abs() * self.ratio;
        // The water may turn them the other way.
        let against = self.spin * way < 0.;
        let engine = self.engine();
        let back = if against { blades * self.shaft } else { 0. };
        let along = (self.crank * engine - back) / (self.shaft + engine);
        // Then the engine has to come up to more turns first, or they would stop it.
        let slow = !against || blades < self.shifts;
        let ready = !against || self.crank > (self.revs * blades).min(0.6 * self.make.limit);
        if way == 0. {
            self.gear = 0.;
        } else if self.gear != way {
            let holds = self.motor.fires && self.motor.carries(&self.make, along);
            // Out of the old one at once, whatever the water does with the blades.
            self.gear = if slow && holds && ready { way } else { 0. };
        }
        self.waits = self.gear != way;
        let open = if self.gear == way {
            wanted.abs().min(1.)
        } else if self.motor.fires && slow {
            wanted.abs().min(0.5)
        } else {
            0.
        };
        self.throttle += (open - self.throttle).clamp(-self.rates[1] * dt, self.rates[0] * dt);
    }
    /// Turns crank and shaft on against the torque that the water takes.
    fn turn(&mut self, load: f64, h: f64) {
        let was = self.spin;
        self.shift(load + self.ploughs, h);
        self.gain = (self.spin - was) / h + self.ploughs / self.turning();
    }
    fn shift(&mut self, load: f64, h: f64) {
        if let Some(spin) = self.fixed {
            (self.spin, self.made) = (spin, Made::default());
            return;
        }
        let ratio = self.ratio;
        if self.dogs != self.gear {
            self.dogs = self.gear;
            if self.gear != 0. {
                // Both sides jump to one speed.
                self.spin = (self.engine() * self.crank / ratio * self.gear
                    + self.shaft * self.spin)
                    / self.turning();
            }
        }
        let free = self.dogs == 0.;
        if !free {
            self.crank = self.spin * ratio * self.dogs;
        }
        let pedal = Pedal {
            gas: if free && !self.waits {
                0.
            } else {
                self.throttle
            },
            on: !self.off,
            starter: free && !self.off && !self.motor.carries(&self.make, self.crank),
        };
        let (make, was) = (&self.make, self.crank);
        self.made = self.motor.step(make, pedal, self.motor.air, was, h);
        if free {
            // The shaft alone is so light that the water would throw it to and fro in
            // explicit steps, and it would push the boat with nothing to drive it.
            let water = (load - self.ploughs) / (self.shaft / h + self.stiff);
            let slow = self.spin - water - h / self.shaft * self.ploughs;
            let oil = h / self.shaft * self.oil;
            self.spin = slow - slow.clamp(-oil, oil);
            let crank = self.motor.turn(make, was, |_| 0., h);
            // Friction stops it, and does not turn it back. One that is off stops at its
            // next compression.
            let least = if self.off { 5. } else { 1e-3 };
            self.crank = if crank < least { 0. } else { crank };
        } else {
            // The crank feels the water, and turns the shaft along, behind the gear.
            // Whichever side drives, the gear takes its part.
            let behind = |w: f64| {
                let out = (self.shaft * (w - was) / (ratio * h) + load * self.dogs) / ratio;
                if out > 0. {
                    out / self.gears
                } else {
                    out * self.gears
                }
            };
            self.crank = self.motor.turn(make, was, behind, h);
            self.spin = self.crank / ratio * self.dogs;
        }
    }
    /// Exhaust in m3/s that leaves through the hub, which lies `depth` below the water.
    /// What the opening above the water takes at the pressure of that depth does not.
    pub fn exhaust(&self, depth: f64, gravity: f64) -> f64 {
        let air = &self.motor.air;
        let all = (self.made.air + self.made.fuel) * air.gas * self.hot / air.pressure;
        let dense = air.pressure / (air.gas * self.hot);
        let above = self.mount.relief * (2. * RHO * gravity * depth.max(0.) / dense).sqrt();
        (all - above).max(0.)
    }
    /// The lowest point of the leg, in axes of the hull.
    pub fn lowest(&self, wheel: f64) -> DVec3 {
        let tip = self
            .fins
            .iter()
            .map(|f| f.root + f.span + 0.5 * f.chord)
            .min_by(|a, b| a.y.total_cmp(&b.y));
        self.pivot + self.lean(wheel) * (tip.unwrap_or(self.hub) - self.pivot)
    }
    /// How far the leg is swung out in all, rad.
    pub fn swung(&self) -> f64 {
        self.mount.trim + self.tilt + self.kick[0]
    }
    /// Turn of the leg against the hull.
    pub fn lean(&self, wheel: f64) -> DQuat {
        let steer = if self.steers {
            DQuat::from_rotation_y(-wheel)
        } else {
            DQuat::IDENTITY
        };
        steer * DQuat::from_rotation_x(self.swung())
    }
}

// Signed roll continues past the rail when a skiff capsizes.
fn roll(body: &Body) -> f64 {
    let up = body.turn.inverse() * DVec3::Y;
    up.x.atan2(up.y)
}

impl Vessel {
    pub fn momentum(&self) -> Six {
        let b = &self.body;
        let (p, l) = (b.velocity * b.mass, b.moment());
        about_origin(b.at, &[p.x, p.y, p.z, l.x, l.y, l.z])
    }
    pub fn new(body: Body, hull: Hull, centre: DVec3) -> Self {
        Self {
            skiff: None,
            coat: Coat::default(),
            body,
            hull,
            centre,
            drives: vec![],
            rudders: vec![],
            skegs: vec![],
            wells: vec![],
            wind: [0.; 2],
            wheel: 0.,
            exchange: Exchange::default(),
            air: DVec3::ZERO,
            level: 0.,
            aground: 0.,
            gains: [0.; 6],
            borne: [0.; 6],
            given: [0.; 6],
            patch: None,
            depth: 1e3,
            wet: Wet::default(),
            books: [0.; 6],
        }
    }
    pub fn with_patch(mut self, n: usize) -> Self {
        self.patch = Some(Patch::of(&mut self.hull, &self.body, self.centre, n));
        self
    }
    pub fn mass(&self) -> f64 {
        self.body.mass
    }
    pub fn ahead(&self) -> DVec3 {
        self.body.turn * DVec3::Z
    }
    pub fn speed(&self) -> f64 {
        self.body.velocity.dot(self.ahead())
    }
    /// Degrees, bow up.
    pub fn trim(&self) -> f64 {
        self.ahead().y.asin().to_degrees()
    }
    /// Degrees, port side up.
    pub fn heel(&self) -> f64 {
        if self.skiff.is_some() {
            return roll(&self.body).to_degrees();
        }
        (self.body.turn * DVec3::X).y.asin().to_degrees()
    }
    /// What the ground does to the hull through a leg, about its centre of mass. A
    /// leg gives way on its pin once the ground pushes it harder than its weight
    /// and the thrust hold it, so the hull feels no more than that.
    pub(crate) fn carried(&self, i: usize) -> Six {
        let (d, turn) = (&self.drives[i], self.body.turn);
        let pin = turn * d.lean(self.wheel) * DVec3::X;
        let [force, moment] = d.struck;
        let own = moment.dot(pin);
        let m = if d.steers {
            moment - pin * (own - d.borne(own, self.body.gravity))
        } else {
            moment
        };
        let mut all = wrench(turn * (d.pivot - self.centre), force);
        add(&mut all, 1., &[0., 0., 0., m.x, m.y, m.z]);
        all
    }
    pub fn step(&mut self, sea: &dyn Water, h: f64) {
        self.step_with_oars(sea, h, &|p| Some((sea.level(p.x, p.z), sea.velocity(p))));
    }

    pub(crate) fn step_with_oars(
        &mut self,
        sea: &dyn Water,
        h: f64,
        sample: &dyn Fn(DVec3) -> Option<(f64, DVec3)>,
    ) {
        if let Some(s) = &mut self.skiff {
            s.move_crew(&mut self.body, &mut self.centre, &self.coat, h);
        }
        let body = &self.body;
        let gravity = body.gravity;
        if let Some(p) = &mut self.patch
            && p.set_gravity(gravity, body.at, self.depth)
        {
            p.read(self.hull.lines(body, self.centre));
        }
        let water = Among {
            sea,
            patch: self.patch.as_ref(),
        };
        let turn = body.turn;
        let about = |p: DVec3| turn * (p - self.centre);
        // A propeller or fin aft of the transom sees the hollow that the hull
        // leaves there. Under the hull it sees the water beside it.
        let level = |p: DVec3| {
            sea.level(p.x, p.z) + self.patch.as_ref().map_or(0., |w| w.surface(p.x, p.z))
        };
        // Everything but the hull: explicit, in newtons.
        let mut out = [0.; 6];
        if let Some(s) = &mut self.skiff {
            let blade = |p: DVec3| {
                let (surface, flow) = sample(p)?;
                Some((
                    surface + self.patch.as_ref().map_or(0., |w| w.surface(p.x, p.z)),
                    flow,
                ))
            };
            out = s.pull(body, self.centre, blade, &mut self.exchange, h);
            if s.orders.right {
                let heel = roll(body);
                let axis = turn * DVec3::Z;
                // Pull across the beam with at most the rower's weight.
                // Ease off and brake the roll on the way upright.
                let torque = s.righting(body, heel, axis);
                add(&mut out, 1., &[0., 0., 0., torque.x, torque.y, torque.z]);
                if s.aboard() && heel.abs() < 0.35 {
                    let well = &mut self.wells[0];
                    well.volume = (well.volume - 0.005 * h).max(0.);
                }
            }
        }
        let mut jets: Vec<(DVec3, DVec3, f64, usize)> = vec![];
        let given = &mut self.exchange.race;
        for (i, d) in self.drives.iter_mut().enumerate() {
            let lean = d.lean(self.wheel);
            let hub = d.pivot + lean * (d.hub - d.pivot);
            let arm = about(hub);
            let place = body.at + arm;
            let axis = turn * lean * DVec3::Z;
            let (up, side) = (turn * lean * DVec3::Y, turn * lean * DVec3::X);
            let own = body.point(arm) - water.velocity(place);
            let along = own.dot(axis) * (1. - d.drag);
            // The disc's cross axes: up, then to starboard, so that a positive
            // turn from the first to the second is clockwise from behind.
            let depth = level(place) - place.y;
            let inflow = Inflow {
                along,
                across: [-own.dot(up), own.dot(side)],
                depth,
                down: [-up.y, side.y],
                cover: if depth > d.plate[0] { d.plate[1] } else { 0. },
            };
            d.prop.gravity = gravity;
            let load = d.prop.step(&mut d.wake, d.spin, &inflow, h);
            let force = axis * load.thrust + up * load.side[0] - side * load.side[1];
            add(&mut out, 1., &wrench(arm, force));
            // The torque of the shaft turns the hull the other way.
            let m = -axis * (d.prop.hand * load.torque) - side * load.bend[1] + up * load.bend[0];
            add(&mut out, 1., &[0., 0., 0., m.x, m.y, m.z]);
            (d.thrust, d.torque, d.stiff) = (load.thrust, load.torque, load.stiff);
            d.turn(load.torque, h);
            let mut push = force;
            for fin in &d.fins {
                let turned = Fin {
                    root: d.pivot + lean * (fin.root - d.pivot),
                    ..*fin
                };
                let k = turned.load(body, self.centre, lean, level(place), |p| water.velocity(p));
                push += DVec3::new(k[0], k[1], k[2]);
                add(&mut out, 1., &k);
                // The strut throws up spray where it pierces the surface.
                let over = depth - (fin.root - d.hub).y;
                if over < 0. && depth > 0. {
                    let thick = fin.thick * fin.chord.length();
                    let drag =
                        -axis * (0.5 * RHO * d.mount.spray * thick * thick * along * along.abs());
                    push += drag;
                    add(&mut out, 1., &wrench(arm, drag));
                }
            }
            if depth > 0. {
                let drag = -axis * (0.5 * RHO * d.mount.case * d.front * along * along.abs());
                push += drag;
                add(&mut out, 1., &wrench(arm, drag));
            }
            // Where the jet has mixed with the water around it, the pool gets
            // its impulse. Nearer, it is in the wake of the propeller already.
            let behind = if load.thrust < 0. { axis } else { -axis };
            given.push((place + behind * (3. * d.prop.diameter), -push * h));
            jets.push((place, axis, along, i));
        }
        for (fin, share) in &self.rudders {
            let steer = DQuat::from_rotation_y(-self.wheel);
            let arm = about(fin.root);
            let own = body.point(arm);
            // A hull ahead of the rudder drags water sideways along with it.
            let across = turn * DVec3::X;
            let kept = across * (own - water.velocity(body.at + arm)).dot(across) * (1. - share);
            let drives = &self.drives;
            let k = fin.load(body, self.centre, steer, level(body.at + arm), |p| {
                let mut v = water.velocity(p) + kept;
                for (place, axis, along, i) in &jets {
                    let d = &drives[*i];
                    let back = place - p;
                    let x = back.dot(*axis);
                    let off = -(back - *axis * x);
                    let r = off.length();
                    v += *axis * (own.dot(*axis) * d.drag);
                    let [aft, swirl] = d.prop.jet(&d.wake, *along, x, r);
                    v += -*axis * aft + axis.cross(off).normalize_or_zero() * (swirl * d.prop.hand);
                }
                v
            });
            self.exchange
                .water
                .push((body.at + arm, DVec3::new(k[0], k[1], k[2]) * -h));
            add(&mut out, 1., &k);
        }
        for fin in &self.skegs {
            let k = fin.load(
                body,
                self.centre,
                DQuat::IDENTITY,
                level(body.at + about(fin.root)),
                |p| water.velocity(p),
            );
            self.exchange
                .water
                .push((body.at + about(fin.root), DVec3::new(k[0], k[1], k[2]) * -h));
            add(&mut out, 1., &k);
        }
        // Air on what stands above the water.
        let v = body.velocity - self.air;
        let (fore, abeam) = (turn * DVec3::Z, turn * DVec3::X);
        let air = -(fore * v.dot(fore) * v.dot(fore).abs() * self.wind[0]
            + abeam * v.dot(abeam) * v.dot(abeam).abs() * self.wind[1])
            * 0.6;
        add(&mut out, 1., &wrench(turn * DVec3::Y * 0.6, air));
        // Water that came aboard weighs where it lies.
        let mut weight = [0., -body.mass * gravity, 0., 0., 0., 0.];
        for w in &mut self.wells {
            let side = 0.5 * (w.front - w.back);
            for (x, z) in [
                (w.half, w.back + 0.5 * side),
                (w.half, w.front - 0.5 * side),
                (-w.half, w.back + 0.5 * side),
                (-w.half, w.front - 0.5 * side),
            ] {
                let p = body.at + about(DVec3::new(x, w.rim, z));
                let head = level(p) - p.y;
                if head > 0. {
                    let more = 0.385 * (2. * gravity).sqrt() * head.powf(1.5) * side * h;
                    w.volume += more;
                    self.exchange.taken.push((p, more));
                }
            }
            let mut pool = self.skiff.as_ref().map_or(*w, |s| s.pool(*w));
            let deep = pool.astern(body);
            let foot = body.at + about(DVec3::new(0., w.floor, w.back));
            let head = foot.y + deep - level(foot);
            if deep > 0. && head > 0. {
                // A sharp opening lets 0.6 of its area through.
                let off = 0.6 * w.drains * (2. * gravity * head.min(deep)).sqrt() * h;
                w.volume = (w.volume - off).max(0.);
            }
            if w.volume > 1e-6 {
                // A hull that leans holds less, and upside down nothing.
                let holds = (turn * DVec3::Y).y.max(0.);
                if self.skiff.is_some() {
                    // Allow a gravity crossing time for excess water to spill.
                    let excess = (w.volume - pool.held(turn.inverse() * DVec3::Y)).max(0.);
                    let time = (2. * w.half / gravity).sqrt();
                    w.volume -= excess * (h / time).min(1.);
                }
                w.volume = w
                    .volume
                    .min(2. * pool.half * (w.front - w.back) * (w.rim - w.floor) * holds);
                pool.volume = w.volume;
                let arm = about(pool.centre(body));
                add(
                    &mut weight,
                    1.,
                    &wrench(arm, DVec3::NEG_Y * (RHO * gravity * w.volume)),
                );
            }
        }
        let mut struck = self.borne;
        add(&mut struck, 1., &self.given);
        (0..self.drives.len()).for_each(|i| add(&mut struck, 1., &self.carried(i)));
        for d in self.drives.iter_mut().filter(|d| d.steers) {
            let lift = d.struck[1].dot(turn * d.lean(self.wheel) * DVec3::X);
            d.kicked(lift, h, gravity);
        }
        add(&mut out, 1., &struck);
        let mut free = out;
        add(&mut free, 1., &weight);
        free.iter_mut().for_each(|f| *f *= h);
        let free = times(&body.mobility(), &free);
        let wet = self.hull.step(body, self.centre, &free, &water, h);
        let hull = DVec3::new(wet.impulse[0], 0., wet.impulse[2]) - wet.waves;
        let mut all = wet.impulse;
        add(&mut all, h, &out);
        add(&mut all, h, &weight);
        add(&mut self.books, -1., &about_origin(body.at, &all));
        let was = self.body.twist();
        self.body.push(&all);
        let ground = times(&self.body.mobility(), &struck);
        let now = self.body.twist();
        self.gains = std::array::from_fn(|i| (now[i] - was[i]) / h - ground[i]);
        let bears: f64 = self.drives.iter().map(|d| d.struck[0].y).sum();
        self.aground = (self.borne[1] + bears) / (self.body.mass * gravity);
        // Friction and side force stay in the water that the hull leaves.
        let count = wet.loads.len() as f64;
        for (at, ..) in &wet.loads {
            self.exchange.water.push((*at, -hull / count));
        }
        self.wet = wet;
        if let Some(p) = &mut self.patch {
            p.sunk = self.wet.sunk;
            for (at, half, load) in &self.wet.loads {
                p.press(*at, *half, *load);
            }
            let ahead = self.body.turn * DVec3::Z;
            p.point([ahead, ahead + self.body.spin.cross(ahead) * h]);
            p.follow(self.body.at, self.body.velocity, h, self.depth);
        }
        self.body.drift(h);
        if let Some(p) = self.patch.as_mut().filter(|p| p.fresh()) {
            p.read(self.hull.lines(&self.body, self.centre));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::designs;

    /// A hand that goes from ahead to astern passes the middle for a moment only.
    #[test]
    fn a_stalled_engine_starts_however_short_the_lever_is_in_the_middle() {
        let h = 1. / 120.;
        let boats = [
            designs::first(false),
            designs::warrior(),
            designs::predator(1288., 50.),
            designs::predator(1288., 35.),
        ];
        for boat in boats {
            for middle in (1..12).chain([20, 40, 80]) {
                let mut d = boat.drives[0].clone();
                // About what the blades take of it at its rated speed.
                let k = 0.5 * d.prop.diameter.powi(5);
                let water = |spin: f64| k * spin * spin.abs();
                (d.crank, d.gear, d.dogs) = (0., 1., 1.);
                (0..120).for_each(|_| d.turn(0., h));
                assert!(!d.motor.fires);
                let mut runs = 0;
                for n in 0..middle + 6 * 120 {
                    d.lever(if n < middle { 0. } else { -1. }, h);
                    d.turn(water(d.spin), h);
                    runs = if d.motor.fires && d.gear < 0. {
                        runs + 1
                    } else {
                        0
                    };
                }
                let crank = d.crank / designs::RPM;
                assert!(
                    runs > 4 * 120 && crank > 4000.,
                    "{middle} steps in the middle: {runs} astern, {crank} rpm"
                );
            }
        }
    }

    /// The waves of the hull may take energy from it but never give any.
    #[test]
    fn a_nudge_dies_away_in_deep_and_in_shallow_water() {
        for (loaded, depth) in [(false, 1e3), (false, 1.), (true, 1.)] {
            let mut boat = designs::first(loaded);
            let cell = 2.5 * oxel_ground::CELL;
            boat.patch = Some(Patch::under(
                &mut boat.hull,
                &boat.body,
                boat.centre,
                128,
                cell,
            ));
            boat.depth = depth;
            boat.drives.iter_mut().for_each(|d| d.gear = 0.);
            boat.body.push(&wrench(DVec3::Z, DVec3::NEG_Y * 9.));
            let mut heave = [0f64; 6];
            for part in &mut heave {
                for _ in 0..6 * 120 {
                    boat.step(&Sea::default(), 1. / 120.);
                    *part = part.max(boat.body.velocity.y.abs());
                }
            }
            assert!(
                heave[5] < 0.2 * heave[0] && heave[5] < heave[2],
                "loaded {loaded}, {depth} m deep: {heave:.6?} m/s"
            );
        }
    }
}
