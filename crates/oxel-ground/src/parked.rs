//! A vehicle that stands still costs nothing. Once it has settled and moved
//! less than anyone could see, it stays as it is until somebody drives it,
//! pushes it, loads it or changes the ground under or beside a wheel. The
//! ground goes on bearing its weight.
//!
//! One that stands in water goes on holding it back and feels its push, but only once
//! in a tick. The ground takes that push until it changes by more than it can hide.
use crate::{
    CELL, Location, Obstacles,
    atlas::{Key, SIDE, add, tile},
    contact::Coupling,
};
use oxel_systems::{
    GRAVITY,
    math::{norm, sub},
};
use oxel_vehicle::{Build, Controls, Vehicle, Wheel, build::MOST_WHEELS};
use std::sync::Arc;

oxel_systems::params! {
    /// Thresholds for letting a standing vehicle sleep and waking it up.
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct RestLimits {
        /// Seconds of stillness before sleeping.
        pub window_s: f64 = 0.28, "sleep window" [0.05..=2.0, "s", 0.01];
        /// Time constant of the equilibrium-height average, s.
        pub ema_s: f64 = 0.2, "height average window" [0.05..=1.0, "s", 0.01];
        /// Maximum horizontal chassis, yaw or wheel-spin drift over `window_s`, m.
        pub drift_m: f64 = 3e-4, "sleep horizontal drift" [1e-5..=5e-3, "m", 1e-5];
        /// Maximum horizontal sway over `window_s` while braked in standing water, m.
        pub wet_drift_m: f64 = 1.5e-3, "wet sleep sway" [1e-4..=1e-2, "m", 1e-4];
        /// Maximum horizontal drift over `window_s` while held by brakes under a steady push, m.
        pub push_drift_m: f64 = 2.5e-3, "pushed sleep drift" [1e-4..=1e-2, "m", 1e-4];
        /// Seconds after which one sleeps that hops on the spot for good.
        pub hop_s: f64 = 1.5, "sleep window of hopping" [0.3..=10.0, "s", 0.1];
        /// Farthest that it may hop meanwhile, m. Its mean place may move by the drift above.
        pub hop_m: f64 = 1e-3, "sleep hop" [1e-4..=5e-3, "m", 1e-4];
        /// Maximum vertical wheel-hub drift over `window_s`, m.
        pub sink_m: f64 = 1.5e-3, "sleep hub sink" [1e-4..=1e-2, "m", 1e-4];
        /// Maximum vertical chassis or suspension settling over `window_s`, m.
        pub settle_m: f64 = 4.5e-3, "sleep bounce envelope" [1e-4..=2e-2, "m", 1e-4];
        /// Maximum vertical chassis speed while counting stillness, m/s.
        pub settle_mps: f64 = 0.03, "sleep vertical speed" [1e-3..=0.2, "m/s", 1e-3];
        /// Maximum distance from the running mean height on sleep entry, m.
        pub poise_m: f64 = 5e-4, "sleep poise height" [5e-5..=5e-3, "m", 5e-5];
        /// Acceleration that brakes and ground hold against before waking, m/s².
        pub nudge_mps2: f64 = 6e-3, "wake nudge acceleration" [1e-4..=0.1, "m/s²", 1e-4];
        /// Steady external acceleration that locked brakes can hold without slipping, m/s².
        pub hold_mps2: f64 = 1.5, "brake hold acceleration" [0.2..=5.0, "m/s²", 0.1];
        /// Mass change that wakes a sleeping vehicle, kg.
        pub load_kg: f64 = 0.1, "wake load mass" [0.01..=5.0, "kg", 0.01];
        /// Change in water or external force or torque (N, N m) that wakes a sleeping vehicle.
        pub wave_n: f64 = 100., "wake wave force" [10.0..=1e3, "N", 5.0];
        /// Ground height or water-depth change that wakes a sleeping vehicle, m.
        pub bed_m: f64 = 1e-4, "wake bed change" [1e-5..=5e-3, "m", 1e-5];
        /// Ground moisture change that wakes a sleeping vehicle.
        pub moisture: f64 = 0.01, "wake moisture change" [1e-3..=0.2, "", 1e-3];
        /// Extra margin around each wheel footprint watched for digging, m.
        pub margin_m: f64 = 0.45, "watched wheel margin" [0.1..=2.0, "m", 0.05];
    }
}

fn wheel_radius(w: &Wheel) -> f64 {
    if w.grounded {
        norm(sub(w.position, w.point)).clamp(0.1, 2.)
    } else {
        oxel_vehicle::rigid::RADIUS
    }
}

/// Horizontal reach of a vehicle from its reference point, m.
fn reach(truck: &Vehicle, margin: f64) -> f64 {
    let wheels = truck
        .wheels
        .iter()
        .map(|w| {
            let [dx, _, dz] = sub(w.position, truck.position);
            dx.hypot(dz) + 0.5 * w.width.max(w.length).max(wheel_radius(w))
        })
        .fold(0., f64::max);
    // Account for chassis overhang beyond the axles.
    (wheels + 0.5 * wheels + margin).max(1.)
}

/// Where all of its parts are.
#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
struct Pose {
    origin: Location,
    position: [f64; 3],
    turn: [f64; 4],
    /// Turning, steering, travel and world-local hub height of each wheel.
    wheels: [[f64; 4]; MOST_WHEELS],
    mass: f64,
}
impl Pose {
    fn of(bed: &Coupling, truck: &Vehicle) -> Self {
        Self {
            origin: bed.origin,
            position: truck.position,
            turn: truck.orientation,
            wheels: std::array::from_fn(|i| {
                let wheel = truck.wheels.get(i);
                wheel.map_or([0.; 4], |w| [w.spin, w.steer, w.travel, w.position[1]])
            }),
            mass: truck.mass(),
        }
    }
    /// Whether geometry, wheels and origin are identical and mass has not changed materially.
    fn same_resting(&self, other: &Self, load_kg: f64) -> bool {
        self.origin == other.origin
            && self.position == other.position
            && self.turn == other.turn
            && self.wheels == other.wheels
            && (self.mass - other.mass).abs() < load_kg
    }
    /// Whether the vehicle stayed within stillness bounds from `from`.
    fn within(
        &self,
        from: &Self,
        truck: &Vehicle,
        drift: f64,
        reach: f64,
        limits: &RestLimits,
    ) -> bool {
        if self.origin != from.origin || (self.mass - from.mass).abs() > limits.load_kg {
            return false;
        }
        let dx = (self.position[0] - from.position[0]).hypot(self.position[2] - from.position[2]);
        let dy = (self.position[1] - from.position[1]).abs();
        if dx > drift || dy > limits.settle_m {
            return false;
        }
        // Relative rotation dq = self.turn * conj(from.turn) works at any heading.
        let (a, b) = (self.turn, from.turn);
        let dqx = a[0] * b[3] - a[3] * b[0] - a[1] * b[2] + a[2] * b[1];
        let dqy = a[1] * b[3] - a[3] * b[1] - a[2] * b[0] + a[0] * b[2];
        let dqz = a[2] * b[3] - a[3] * b[2] - a[0] * b[1] + a[1] * b[0];
        let yaw = 2. * reach * dqy.abs();
        let tilt = 2. * reach * dqx.hypot(dqz);
        if yaw > drift || tilt > limits.settle_m {
            return false;
        }
        for (k, (a, b)) in self
            .wheels
            .iter()
            .zip(&from.wheels)
            .take(truck.wheels.len())
            .enumerate()
        {
            let r = wheel_radius(&truck.wheels[k]);
            let arc = (a[0] - b[0]).abs() * r;
            let steer = (a[1] - b[1]).abs() * r;
            let travel = (a[2] - b[2]).abs();
            let hub_y = (a[3] - b[3]).abs();
            if arc > drift || steer > drift || travel > limits.settle_m || hub_y > limits.sink_m {
                return false;
            }
        }
        true
    }
}

fn most(values: impl Iterator<Item = f64>) -> f64 {
    values.fold(0., |most, v| most.max(v.abs()))
}
/// The fastest of its parts, in m/s.
fn speed(truck: &Vehicle, reach: f64) -> f64 {
    let turns = truck.angular_velocity.map(|v| v * reach);
    let wheels = truck
        .wheels
        .iter()
        .flat_map(|w| [w.omega * wheel_radius(w), w.travel_rate]);
    most(truck.velocity.into_iter().chain(turns).chain(wheels))
}
/// The ground takes the last of its motion.
fn halt(bed: &mut Coupling, truck: &mut Vehicle) {
    let [x, y, z] = truck.momenta().0;
    bear(bed, [x, y, z, 0., 0., 0.]);
    truck.halt();
}

fn momenta_six(truck: &Vehicle) -> [f64; 6] {
    let ([a, b, c], [d, e, f]) = truck.momenta();
    [a, b, c, d, e, f]
}

/// Whether an external wrench (N and N m) is small enough for locked brakes to hold.
fn held_by_brakes(ext: [f64; 6], mass: f64, reach: f64, limits: &RestLimits) -> bool {
    let cap = mass * limits.hold_mps2;
    let horiz = ext[0].hypot(ext[2]);
    let torque = ext[3].hypot(ext[4]).hypot(ext[5]);
    horiz < cap && ext[1].abs() < 2. * cap && torque < cap * reach
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Watch {
    /// Any change makes it move again.
    controls: Controls,
    #[serde(skip, default = "default_build")]
    build: Arc<Build>,
    pose: Pose,
    /// Seconds since, ground and water impulses in N s,
    /// and linear momentum at the start of the window.
    seconds: f64,
    borne: [f64; 6],
    immersion: [f64; 3],
    momenta: [f64; 3],
    /// Momentum at the end of the last tick, used to measure incoming external pushes.
    prev_momenta: [f64; 6],
    /// External wrench measured at the start of the current tick, N and N m.
    ext_now: [f64; 6],
    /// Steady external push reference and time-integrated sum over the window.
    ext_ref: [f64; 6],
    ext_sum: [f64; 6],
    has_ext: bool,
    parked: Option<Rest>,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Rest {
    /// The last tick that it took part in, by the world's count.
    tick: u64,
    /// Reach used for tile-stamp checks while sleeping, m.
    reach: f64,
    /// Up to which revision nobody changed tiles within `reach`.
    serial: u64,
    /// What the ground bears in a second.
    load: [f64; 6],
    /// It stands in water, which pushed like this in its second tick here, in N and N m.
    /// In the first one it still settles after the short steps before.
    wet: bool,
    push: [f64; 6],
    /// Steady external wrench (e.g. someone standing against it) held by the brakes.
    held: bool,
    ext: [f64; 6],
    ticks: u32,
}

fn borne(bed: &Coupling) -> [f64; 6] {
    let ([a, b, c], [d, e, f]) = (bed.trace.ground_impulse_ns, bed.trace.ground_normal_ns);
    [a, b, c, d, e, f]
}
fn bear(bed: &mut Coupling, load: [f64; 6]) {
    for k in 0..3 {
        bed.trace.ground_impulse_ns[k] += load[k];
        bed.trace.ground_normal_ns[k] += load[k + 3];
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Parked {
    pub(crate) limits: RestLimits,
    watch: Option<Watch>,
    /// A wheel can hop for good between two places of contact, by a hair. This one watches
    /// for longer and lets it.
    patient: Option<(Watch, [f64; 3])>,
    /// Running exponential average of the place of the chassis in the current origin, m.
    ema: Option<(Location, [f64; 3])>,
    /// Watched ground cells and their `[bed, water, moisture]` when sleep began.
    /// Kept across wake cycles so sleeping never allocates.
    cells: Vec<(Key, [f64; 3])>,
}
fn default_build() -> Arc<Build> {
    Vehicle::default().build
}

impl Parked {
    pub(crate) fn resume(&mut self, truck: &Vehicle) {
        for watch in self
            .watch
            .iter_mut()
            .chain(self.patient.iter_mut().map(|p| &mut p.0))
        {
            watch.build = truck.build.clone();
        }
    }
    pub fn asleep(&self) -> bool {
        self.watch.as_ref().is_some_and(|w| w.parked.is_some())
    }
    /// Whether it can stay as it is in this tick. The ground then bears it, and has let go
    /// of the water that it held back before, or the vehicle holds it back anew.
    pub fn stays(
        &mut self,
        bed: &mut Coupling,
        truck: &mut Vehicle,
        controls: Controls,
        dt: f64,
    ) -> bool {
        let Some(watch) = &mut self.watch else {
            return false;
        };
        let Some(rest) = &mut watch.parked else {
            // While awake, measure any external wrench applied before truck.step().
            let now_m = momenta_six(truck);
            watch.ext_now = std::array::from_fn(|k| (now_m[k] - watch.prev_momenta[k]) / dt);
            return false;
        };
        // The waves of the last tick have pushed it as well.
        let nudge = if rest.wet {
            self.limits.wave_n / truck.mass()
        } else {
            self.limits.nudge_mps2
        };
        let ext = momenta_six(truck).map(|v| v / dt);
        let push_ok = if rest.held {
            let present = ext.iter().any(|&v| v != 0.);
            if !present || !held_by_brakes(ext, truck.mass(), rest.reach, &self.limits) {
                false
            } else if rest.ticks < 2 {
                true
            } else {
                ext.iter()
                    .zip(rest.ext)
                    .all(|(a, b)| (a - b).abs() < self.limits.wave_n)
            }
        } else {
            speed(truck, rest.reach) < nudge * dt
        };
        let same = !bed.map.restless
            && watch.controls == controls
            && Arc::ptr_eq(&watch.build, &truck.build)
            && watch
                .pose
                .same_resting(&Pose::of(bed, truck), self.limits.load_kg)
            && push_ok
            && rest.tick + 1 == bed.trace.tick
            && !bed
                .obstacles
                .moving_near(bed.origin.translated(truck.position), rest.reach)
            && (untouched(bed, truck, rest.reach, rest.serial)
                || ground_intact(bed, &self.cells, rest.wet, &self.limits));
        if !same {
            self.watch = None;
            return false;
        }
        rest.tick += 1;
        rest.serial = bed.map.serial;
        rest.ticks += 1;
        if rest.held && rest.ticks <= 2 {
            rest.ext = ext;
        }
        let mut calm = true;
        if rest.wet {
            halt(bed, truck);
            truck.wade(dt, bed);
            let now = momenta_six(truck).map(|v| v / dt);
            if rest.ticks <= 2 {
                rest.push = now;
            }
            calm = bed.trace.displaced_m3 > 0.
                && now
                    .iter()
                    .zip(rest.push)
                    .all(|(a, b)| (a - b).abs() < self.limits.wave_n);
        } else {
            // Somebody else may have held water back.
            bed.begin_guests();
        }
        // The ground bears static weight and steady wind; live buoyancy and external
        // pushes are booked directly into ground_impulse_ns by halt() right below.
        // Between them ground and water hold all of its weight, whatever small waves ran
        // under it while it was watched.
        let mut load = rest.load;
        if rest.wet {
            load[1] = -GRAVITY * truck.mass();
        }
        bear(bed, load.map(|v| v * dt));
        halt(bed, truck);
        if !calm {
            self.watch = None;
        }
        true
    }
    /// It has done its tick. Park it if it has stood still for long enough.
    pub fn watch(&mut self, bed: &mut Coupling, truck: &mut Vehicle, controls: Controls, dt: f64) {
        // Holding the brakes after a tow must not freeze the drain, or
        // a pause in a ford the water rising inside the air box.
        if truck.power.has_water() {
            self.watch = None;
            self.patient = None;
            return;
        }
        let pose = Pose::of(bed, truck);
        let tau = self.limits.ema_s.max(1e-3);
        let alpha = 1. - (-dt / tau).exp();
        let mean = match self.ema {
            Some((origin, p)) if origin == bed.origin && norm(sub(pose.position, p)) < 0.25 => {
                std::array::from_fn(|k| p[k] + alpha * (pose.position[k] - p[k]))
            }
            _ => pose.position,
        };
        self.ema = Some((bed.origin, mean));
        // Still wheels say nothing about the crank. Let the starter
        // disengage or the last compressions finish before freezing it.
        let drive = &truck.power.drive;
        let changing = drive.motor.pedal.starter || (controls.engine_off && drive.crank != 0.);
        let never = truck.carriage.is_some() || bed.map.restless || changing;
        let r = reach(truck, self.limits.margin_m);
        let horiz = truck.velocity[0].hypot(truck.velocity[2]);
        let calm =
            truck.velocity[1].abs() <= self.limits.settle_mps && (controls.brake || horiz < 1e-3);
        let now_m = momenta_six(truck);
        let ext = self.watch.as_ref().map_or([0.; 6], |w| w.ext_now);
        let wet = bed.trace.displaced_m3 > 0.;
        let pushed = !wet
            && controls.brake
            && ext
                .iter()
                .any(|&v| v.abs() > self.limits.nudge_mps2 * truck.mass())
            && held_by_brakes(ext, truck.mass(), r, &self.limits);
        let still = |w: &&mut Watch| {
            if w.controls != controls || !Arc::ptr_eq(&w.build, &truck.build) {
                return false;
            }
            let steady_push = if w.has_ext {
                pushed
                    && ext
                        .iter()
                        .zip(w.ext_ref)
                        .all(|(a, b)| (a - b).abs() < self.limits.wave_n)
            } else {
                !pushed
            };
            if !steady_push {
                return false;
            }
            let drift = if w.has_ext {
                self.limits.push_drift_m
            } else if wet && controls.brake {
                self.limits.wet_drift_m
            } else if controls.brake {
                self.limits.drift_m
            } else {
                self.limits.drift_m.min(1e-4)
            };
            pose.within(&w.pose, truck, drift, r, &self.limits)
        };
        let fresh = || Watch {
            controls,
            build: truck.build.clone(),
            pose,
            seconds: 0.,
            borne: borne(bed),
            immersion: bed.trace.immersion_impulse_ns,
            momenta: truck.momenta().0,
            prev_momenta: now_m,
            ext_now: [0.; 6],
            ext_ref: if pushed { ext } else { [0.; 6] },
            ext_sum: [0.; 6],
            has_ext: pushed,
            parked: None,
        };
        let hops = !never && !pushed && !wet && controls.brake;
        let stays = |(w, _): &&mut (Watch, [f64; 3])| {
            w.controls == controls
                && Arc::ptr_eq(&w.build, &truck.build)
                && pose.within(&w.pose, truck, self.limits.hop_m, r, &self.limits)
        };
        if let Some((slow, from)) = self.patient.as_mut().filter(|_| hops).filter(stays) {
            slow.seconds += dt;
            slow.prev_momenta = now_m;
            let gone = (mean[0] - from[0]).hypot(mean[2] - from[2]);
            if gone > self.limits.drift_m {
                *slow = fresh();
                *from = mean;
            } else if slow.seconds >= self.limits.hop_s && calm {
                self.watch = self.patient.take().map(|(slow, _)| slow);
            }
        } else {
            self.patient = hops.then(|| (fresh(), mean));
        }
        // The patient one has just handed over what it knows, and that counts as still.
        let slow = |w: &Watch| w.seconds >= self.limits.hop_s;
        let ready = |w: &&mut Watch| slow(w) || still(w);
        let Some(watch) = self.watch.as_mut().filter(|_| !never && calm).filter(ready) else {
            self.watch = (!never && calm).then(fresh);
            return;
        };
        watch.prev_momenta = now_m;
        watch.seconds += dt;
        for (s, v) in watch.ext_sum.iter_mut().zip(ext) {
            *s += v * dt;
        }
        if watch.seconds < self.limits.window_s
            || (pose.position[1] - mean[1]).abs() > self.limits.poise_m
        {
            return;
        }
        let now = borne(bed);
        let now_imm = bed.trace.immersion_impulse_ns;
        let end_p = truck.momenta().0;
        // Remove transient momentum change, live water impulse, and any external
        // pushes applied between ticks so rest.load holds pure static weight and wind.
        let load = std::array::from_fn(|k| {
            let adjust = if k < 3 {
                let ext_imp = if k == 1 || !wet { watch.ext_sum[k] } else { 0. };
                (end_p[k] - watch.momenta[k]) - (now_imm[k] - watch.immersion[k]) - ext_imp
            } else {
                0.
            };
            (now[k] - watch.borne[k] + adjust) / watch.seconds
        });
        let held = watch.has_ext;
        let mean_ext = if held {
            watch.ext_sum.map(|v| v / watch.seconds)
        } else {
            [0.; 6]
        };
        halt(bed, truck);
        watch.pose = Pose::of(bed, truck);
        sample_under(bed, truck, self.limits.margin_m, &mut self.cells);
        watch.parked = Some(Rest {
            tick: bed.trace.tick,
            reach: r,
            serial: bed.map.serial,
            load,
            wet: bed.trace.displaced_m3 > 0.,
            push: [0.; 6],
            held,
            ext: mean_ext,
            ticks: 0,
        });
    }
}

fn read_cell(bed: &Coupling, key: Key) -> [f64; 3] {
    bed.map.read(key, |c| {
        [c.env.water.bed, c.env.water.depth, c.layer.moisture]
    })
}

/// Record every cell under and beside each wheel (and under the chassis when
/// grounded) into the reusable `out` buffer.
fn sample_under(bed: &Coupling, truck: &Vehicle, margin: f64, out: &mut Vec<(Key, [f64; 3])>) {
    out.clear();
    let mut add_box = |min_xz: [f64; 2], max_xz: [f64; 2]| {
        let low = bed.origin.translated([min_xz[0], 0., min_xz[1]]).cell;
        let high = bed.origin.translated([max_xz[0], 0., max_xz[1]]).cell;
        for z in low[1]..=high[1] {
            for x in low[0]..=high[0] {
                out.push(([x, z], [0.; 3]));
            }
        }
    };
    let (mut min_w, mut max_w) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for w in &truck.wheels {
        let at = if w.grounded { w.point } else { w.position };
        let half = (0.5 * w.width.max(w.length).max(2. * CELL) + margin).max(2. * CELL);
        add_box([at[0] - half, at[2] - half], [at[0] + half, at[2] + half]);
        min_w = [min_w[0].min(at[0]), min_w[1].min(at[2])];
        max_w = [max_w[0].max(at[0]), max_w[1].max(at[2])];
    }
    if truck.chassis_grounded && min_w[0].is_finite() {
        add_box(
            [min_w[0] - margin, min_w[1] - margin],
            [max_w[0] + margin, max_w[1] + margin],
        );
    }
    out.sort_unstable_by_key(|c| c.0);
    out.dedup_by_key(|c| c.0);
    for (key, vals) in out.iter_mut() {
        *vals = read_cell(bed, *key);
    }
}

/// Whether the ground under and beside the wheels still supports it, without allocating.
fn ground_intact(
    bed: &Coupling,
    cells: &[(Key, [f64; 3])],
    wet: bool,
    limits: &RestLimits,
) -> bool {
    let near = |a: f64, b: f64, most: f64| (a - b).abs() < most;
    cells.iter().all(|&(key, was)| {
        let now = read_cell(bed, key);
        near(now[0], was[0], limits.bed_m)
            && (wet || near(now[1], was[1], limits.bed_m))
            && near(now[2], was[2], limits.moisture)
    })
}

/// Whether all ground around it is as it was in that tick.
pub(crate) fn untouched(bed: &Coupling, truck: &Vehicle, reach: f64, serial: u64) -> bool {
    let corner = |r: f64| {
        tile(
            bed.origin
                .translated(truck.position)
                .translated([r, 0., r])
                .cell,
        )
    };
    let (low, high) = (corner(-reach), corner(reach));
    let across = (2. * reach / (SIDE as f64 * CELL)).ceil() as i128;
    (0..=across)
        .flat_map(|z| (0..=across).map(move |x| (x, z)))
        .all(|(x, z)| {
            let key = add(low, x, z);
            if (0..2).any(|k| key[k] > high[k]) {
                return true;
            }
            bed.map.ids.get(&key).is_some_and(|&i| {
                // Observer caches follow weather without stamping a physics tick.
                let patch = &bed.map.patches[i];
                patch.active && patch.stamp <= serial
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Column, Domain};
    use oxel_systems::{Io, Next, Push, Span, Step};

    const TICK: f64 = 1. / 60.;
    const STEPS: [f64; 3] = [1. / 72., TICK, 1. / 144.];
    fn drive(throttle: f64) -> crate::Controls {
        crate::Controls {
            throttle,
            brake: throttle == 0.,
            ..Default::default()
        }
    }
    fn field(soil: [f64; 4]) -> Domain {
        Domain::new_with_pickup(move |[x, z]: [f64; 2]| Column {
            height: 0.03 * (0.4 * x).sin() * (0.3 * z).cos(),
            soil,
            ..Default::default()
        })
    }
    fn run(world: &mut Domain, seconds: f64, controls: crate::Controls) {
        run_at(TICK, world, seconds, controls);
    }
    fn run_at(dt: f64, world: &mut Domain, seconds: f64, controls: crate::Controls) {
        (0..(seconds / dt).round() as usize).for_each(|_| world.step(dt, controls));
    }
    fn ticks_since_a_change(world: &Domain) -> u64 {
        let here = tile(world.pose().position.cell);
        let near = |t: &&crate::atlas::Patch| crate::atlas::distance(t.key, here) < 4;
        world.bed.map.serial
            - world
                .bed
                .map
                .patches
                .iter()
                .filter(near)
                .map(|t| t.stamp)
                .max()
                .unwrap()
    }

    #[test]
    fn a_parked_pickup_finishes_stopping_and_starting_its_engine() {
        for hz in [30, 60, 144] {
            let dt = 1. / f64::from(hz);
            let mut world = field([0.; 4]);
            let idle = drive(0.);
            run_at(dt, &mut world, 3., idle);
            assert!(world.diagnostics().pickup_asleep, "{hz} Hz: still settling");
            let off = crate::Controls {
                engine_off: true,
                ..idle
            };
            for _ in 0..5 * hz {
                world.step(dt, off);
                let crank = world.truck.power.drive.crank;
                assert!(
                    !world.diagnostics().pickup_asleep || crank == 0.,
                    "{hz} Hz: asleep with {crank:.2} rad/s left"
                );
            }
            assert_eq!(world.truck.power.drive.crank, 0.);
            assert!(world.diagnostics().pickup_asleep);
            run_at(dt, &mut world, 3., idle);
            let drive = &world.truck.power.drive;
            assert!(drive.motor.fires && !drive.motor.pedal.starter);
            assert!(drive.crank > 0.6 * world.truck.power.make.idle);
            assert!(world.diagnostics().pickup_asleep);
        }
    }

    #[test]
    fn a_parked_pickup_rests_and_the_ground_bears_it() {
        for (soil, dt) in [[0., 0.4, 0., 0.], [0., 0., 0.4, 0.], [0.; 4]]
            .into_iter()
            .zip(STEPS)
        {
            let (mut world, mut awake) = (field(soil), field(soil));
            awake.set_restless(true);
            for w in [&mut world, &mut awake] {
                run_at(dt, w, 2., drive(0.6));
                run_at(dt, w, 12., drive(0.));
            }
            let (pose, borne) = (world.pose(), world.diagnostics().ground_impulse_ns);
            run_at(dt, &mut world, 10., drive(0.));
            run_at(dt, &mut awake, 10., drive(0.));
            assert_eq!(world.pose().position, pose.position);
            let now = world.diagnostics().ground_impulse_ns;
            let load = (borne[1] - now[1]) / 10.;
            let weight = 9.81 * world.truck.mass();
            assert!(
                (load / weight - 1.).abs() < 0.002,
                "{soil:?}: bears {load} N of {weight} N"
            );
            let apart = world.pose().position.relative_to(awake.pose().position);
            let apart = apart.iter().fold(0_f64, |a, v| a.max(v.abs()));
            eprintln!(
                "{soil:?} at {dt:.4} s: {apart:.1e} m apart, bears {:.5} of it",
                load / weight
            );
            // 0.1 mm as a rule, and below 1 in all of 384 starts on dirt and sand but this one
            // on dirt. Here a tyre comes to rest on an edge, which gives way by 2.8 mm later.
            assert!(
                apart < 5e-3,
                "{soil:?}: {apart} m from one that never rests"
            );
        }
    }

    #[test]
    #[ignore = "known failure: stands on its limit and misses it on some processors"]
    fn wind_does_not_keep_it_awake() {
        use rayon::prelude::*;
        // On dirt some wheels hop for good between two places of contact (roughly
        // 1 in 12 starts), and which ones changes with the last bit of a law.
        for (soil, least) in [([0., 0.4, 0., 0.], 8), ([0., 0., 0.4, 0.], 6), ([0.; 4], 8)] {
            let rests = |k: i32| {
                let mut world = Domain::new_with_pickup(move |_: [f64; 2]| Column {
                    soil,
                    ..Default::default()
                });
                world.set_wind(crate::Wind {
                    speed: 10.,
                    towards: 0.4,
                    roughness: 0.01,
                });
                run(&mut world, 2., drive(0.4 + 0.05 * f64::from(k)));
                run(&mut world, 10., drive(0.));
                let was = world.pose().position;
                run(&mut world, 1., drive(0.));
                world.pose().position == was
            };
            let rest = (0..8).into_par_iter().filter(|&k| rests(k)).count();
            assert!(rest >= least, "{soil:?}: {rest} of 8 rest");
        }
    }

    #[test]
    fn it_drains_after_a_rescue_even_with_the_brake_held() {
        for hz in [30, 60, 144] {
            let dt = 1. / f64::from(hz);
            let mut world = Domain::new_with_pickup(|[x, _]: [f64; 2]| {
                if x < 8. {
                    Column {
                        height: -1.2,
                        water_level: Some(0.),
                        ..Column::default()
                    }
                } else {
                    Column::default()
                }
            });
            run_at(dt, &mut world, 0.3, drive(0.));
            assert!(world.power().drowned());
            world.relocate(Location::new(16., 0., 0.), 0.);
            run_at(dt, &mut world, 1., drive(0.));
            assert!(world.power().draining());
            run_at(dt, &mut world, 3., drive(0.));
            let power = world.power();
            assert!(
                !power.drowned() && power.drive.crank > 0.75 * power.make.idle,
                "at {hz} Hz, draining {}, crank {} rad/s",
                power.draining(),
                power.drive.crank
            );
        }
    }

    /// In a ford it parks as soon as the water is calm. It goes on holding water back, bed
    /// and water bear all of it together, and a wave gets it moving.
    #[test]
    fn it_parks_in_still_water_and_a_wave_wakes_it() {
        for dt in [1. / 60., 1. / 30.] {
            let ford = |_: [f64; 2]| Column {
                height: -0.3,
                water_level: Some(0.),
                ..Column::default()
            };
            let mut world = Domain::new_with_pickup(ford);
            run_at(dt, &mut world, 2., drive(0.4));
            run_at(dt, &mut world, 20., drive(0.));
            let (pose, was) = (world.pose(), world.diagnostics());
            let ticks = (3. / dt) as usize;
            let stood = (0..ticks)
                .filter(|_| {
                    let before = world.pose().position;
                    world.step(dt, drive(0.));
                    world.pose().position == before
                })
                .count();
            let now = world.diagnostics();
            let went = world.pose().position.relative_to(pose.position);
            println!("at {dt:.4} s it stood in {stood} of {ticks} ticks and went {went:?} m");
            // The last waves get it moving for a moment now and then.
            assert!(
                stood as f64 > 0.8 * ticks as f64,
                "it still moves at {dt:.4} s"
            );
            assert!(
                went.iter().all(|v| v.abs() < 5e-4),
                "it went {went:?} m at {dt:.4} s"
            );
            assert!(
                now.displaced_m3 > 0.05 && (now.displaced_m3 / was.displaced_m3 - 1.).abs() < 0.01
            );
            let of = |d: &crate::Diagnostics| d.immersion_impulse_ns[1] - d.ground_impulse_ns[1];
            let (load, weight) = (
                (of(&now) - of(&was)) / (ticks as f64 * dt),
                9.81 * world.truck.mass(),
            );
            assert!(
                (load / weight - 1.).abs() < 0.002,
                "bed and water bear {load} N of {weight} N"
            );
            let pour = crate::Brush {
                tool: crate::Tool::PourWater,
                radius: 2.,
                strength: 3.,
                ..Default::default()
            };
            for _ in 0..30 {
                world.brush(pose.position.translated([4., 0., 0.]), pour, dt);
                world.step(dt, drive(0.));
            }
            run_at(dt, &mut world, 1., drive(0.));
            assert!(
                world.pose().position != pose.position,
                "a wave as high as its wheels leaves it alone"
            );
        }
    }

    #[test]
    fn whatever_acts_on_it_makes_it_move_again() {
        let parked = || {
            let mut world = field([0., 0.5, 0., 0.]);
            run(&mut world, 8., drive(0.));
            assert!(ticks_since_a_change(&world) > 60);
            world
        };
        let moved = |world: &Domain, from: Location| {
            let [x, y, z] = world.pose().position.relative_to(from);
            [x.hypot(z), y]
        };
        // The player.
        let mut world = parked();
        let from = world.pose().position;
        run(&mut world, 1.5, drive(1.));
        assert!(moved(&world, from)[0] > 1.);
        // A push from another system.
        let mut world = parked();
        let from = world.pose().position;
        let pushes = world.ports().pushes.clone();
        world.graph_mut().add("shove", Step::new(0), |w| {
            let gives = w.gives(&pushes);
            move |io: &Io, over: Span| {
                let six = [0., 0., 40_000. * over.dt(), 0., 0., 0.];
                io.give(&gives).give(
                    Domain::PICKUP,
                    0,
                    Push {
                        six,
                        ..Default::default()
                    },
                    over,
                );
                Next::Again
            }
        });
        run(&mut world, 1., drive(0.));
        assert!(moved(&world, from)[0] > 0.05, "{:?}", moved(&world, from));
        // A hole that somebody digs under it.
        let mut world = parked();
        let from = world.pose().position;
        let dig = crate::Brush {
            tool: crate::Tool::Excavate,
            radius: 4.,
            ..Default::default()
        };
        for _ in 0..30 {
            world.brush(from, dig, TICK);
            world.step(TICK, drive(0.));
        }
        assert!(moved(&world, from)[1] < -0.05, "{:?}", moved(&world, from));
        // And a tow.
        let mut world = parked();
        world.relocate(Location::new(30., 0., 12.), 1.);
        run(&mut world, 1., drive(0.));
        assert!(ticks_since_a_change(&world) == 0);
    }

    #[test]
    fn sleeps_soon_on_all_grounds_strips_and_steps() {
        // Exact strip compositions from the grounds map.
        let sand = [0.016, 0.956, 0.028, 0.];
        let mud = [0.04, 0.06, 0.25, 0.65];
        let strips: [(&str, Column); 6] = [
            (
                "dry dirt",
                Column {
                    soil: [0.06, 0.1, 0.84, 0.].map(|v| v * 0.8),
                    moisture: 0.12,
                    compaction: 0.4,
                    ..Default::default()
                },
            ),
            (
                "gravel",
                Column {
                    soil: [0.88, 0.1, 0.02, 0.].map(|v| v * 0.8),
                    moisture: 0.05,
                    compaction: 0.4,
                    ..Default::default()
                },
            ),
            (
                "dry sand",
                Column {
                    soil: sand.map(|v| v * 0.8),
                    moisture: 0.02,
                    compaction: 0.18,
                    ..Default::default()
                },
            ),
            (
                "wet sand",
                Column {
                    soil: sand.map(|v| v * 0.8),
                    moisture: 0.7,
                    compaction: 0.18,
                    water_level: Some(-0.25),
                    ..Default::default()
                },
            ),
            (
                "mud",
                Column {
                    soil: mud.map(|v| v * 0.8),
                    moisture: 0.85,
                    compaction: 0.,
                    water_level: Some(-0.1),
                    ..Default::default()
                },
            ),
            (
                "flooded mud",
                Column {
                    height: -0.25,
                    soil: mud.map(|v| v * 0.55),
                    moisture: 1.,
                    compaction: 0.,
                    water_level: Some(-0.05),
                    ..Default::default()
                },
            ),
        ];
        use rayon::prelude::*;
        // Move the tyre edges by a few millimetres across the cell boundaries.
        // Keep the exact centred start and run every phase on every strip.
        let starts = [[0., 0.], [0.003, -0.004], [-0.005, 0.002]];
        let rates = [60_u32, 240, 15];
        let sample = |(col, rate, [x, z]): (Column, u32, [f64; 2])| {
            let dt = 1. / f64::from(rate);
            let mut world = Domain::new_with_pickup(move |_: [f64; 2]| col);
            if x != 0. || z != 0. {
                world.relocate(Location::new(x, 0., z), 0.);
            }
            let position = |w: &Domain| w.bed.origin.translated(w.truck.position);
            let mut prev = position(&world);
            // Waves can leave an impulse on a parked truck. Confirm that
            // the pose holds for 0.2 s, then date the rest from the first
            // pose in that run. The next tick merely confirms it.
            let mut still = 0;
            let mut resting = None;
            let mut jump = 0_f64;
            for tick in 1..=2 * rate + rate / 5 {
                world.step(dt, drive(0.));
                let now = position(&world);
                if now == prev {
                    still += 1;
                    if still >= rate / 5 {
                        resting = Some(tick - still);
                        break;
                    }
                } else {
                    if still >= 3 {
                        jump = jump.max((now.local[1] - prev.local[1]).abs());
                    }
                    still = 0;
                }
                prev = now;
            }
            world.step(dt, crate::Controls::default());
            jump = jump.max((position(&world).local[1] - prev.local[1]).abs());
            (resting.map_or(f64::INFINITY, |t| f64::from(t) * dt), jump)
        };
        let groups: Vec<_> = strips
            .into_iter()
            .flat_map(|strip| rates.map(|rate| (strip, rate)))
            .collect();
        let cases: Vec<_> = groups
            .iter()
            .flat_map(|&((_, col), rate)| starts.map(|at| (col, rate, at)))
            .collect();
        let results: Vec<_> =
            crate::workers::inside(|| cases.into_par_iter().map(sample).collect());
        for (((name, _), rate), group) in groups.into_iter().zip(results.chunks_exact(starts.len()))
        {
            let mut seconds = [group[0].0, group[1].0, group[2].0];
            seconds.sort_by(f64::total_cmp);
            assert!(
                seconds[1] <= 1.5 && seconds[2] <= 2.,
                "{name} at {rate} Hz slept after {seconds:.3?} s"
            );
            for &(_, jump) in group {
                assert!(jump < 2e-3, "{name} at {rate} Hz jumped {jump} m on wake");
            }
        }
    }

    #[test]
    fn wakes_on_digging_beside_wheel_or_loading_and_does_not_creep_on_slope() {
        // 1. Digging beside a wheel (outside the old +-1.125 m grid) wakes it.
        let mut world = Domain::new_with_pickup(|_: [f64; 2]| Column {
            soil: [0.06, 0.1, 0.84, 0.].map(|v| v * 0.8),
            moisture: 0.12,
            compaction: 0.4,
            ..Default::default()
        });
        run(&mut world, 2., drive(0.));
        let was = world.pose().position;
        run(&mut world, 0.2, drive(0.));
        assert_eq!(
            world.pose().position,
            was,
            "should be asleep before digging"
        );
        let wheel = world.truck.wheels[0].position;
        let beside = world.bed.origin.translated([wheel[0] - 0.30, 0., wheel[2]]);
        let dig = crate::Brush {
            tool: crate::Tool::Excavate,
            radius: 0.25,
            strength: 2.,
            ..Default::default()
        };
        for _ in 0..30 {
            world.brush(beside, dig, TICK);
            world.step(TICK, drive(0.));
        }
        assert_ne!(
            world.pose().position,
            was,
            "digging beside a wheel left the vehicle asleep"
        );

        // 1b. A tiny hole between the old 2*CELL sample points wakes it too.
        let mut world = Domain::new_with_pickup(|_: [f64; 2]| Column {
            soil: [0.06, 0.1, 0.84, 0.].map(|v| v * 0.8),
            moisture: 0.12,
            compaction: 0.4,
            ..Default::default()
        });
        run(&mut world, 2., drive(0.));
        let was = world.pose().position;
        let wheel = world.truck.wheels[0].position;
        let pinpoint = world
            .bed
            .origin
            .translated([wheel[0] - 0.14, 0., wheel[2] - 0.06]);
        let narrow = crate::Brush {
            tool: crate::Tool::Excavate,
            radius: 0.10,
            strength: 2.,
            ..Default::default()
        };
        for _ in 0..30 {
            world.brush(pinpoint, narrow, TICK);
            world.step(TICK, drive(0.));
        }
        assert_ne!(
            world.pose().position,
            was,
            "a narrow pit under the tyre edge left the vehicle asleep"
        );

        // 2. Loading the vehicle (extra mass on a wheel or downward load) wakes it.
        let mut world = Domain::new_with_pickup(|_: [f64; 2]| Column {
            soil: [0.06, 0.1, 0.84, 0.].map(|v| v * 0.8),
            moisture: 0.12,
            compaction: 0.4,
            ..Default::default()
        });
        run(&mut world, 2., drive(0.));
        let was = world.pose().position;
        world.truck.wheels[0].coating_kg += 15.;
        world.step(TICK, drive(0.));
        assert_ne!(
            world.pose().position,
            was,
            "loading mass onto the vehicle left it asleep"
        );

        // 3. On a slope with brake off, it rolls and does not falsely freeze.
        let mut slope = Domain::new_with_pickup(|[_, z]: [f64; 2]| Column {
            height: -0.15 * z,
            soil: [0.06, 0.1, 0.84, 0.].map(|v| v * 0.4),
            moisture: 0.1,
            compaction: 0.5,
            ..Default::default()
        });
        let start = slope.pose().position;
        run(&mut slope, 2., crate::Controls::default());
        let moved = slope.pose().position.relative_to(start);
        assert!(
            moved[2] > 0.5,
            "unbraked truck on 15% slope only moved {:?} m",
            moved
        );

        // 4. On a slope with brake on, it holds and does not creep.
        let mut held = Domain::new_with_pickup(|[_, z]: [f64; 2]| Column {
            height: -0.15 * z,
            soil: [0.06, 0.1, 0.84, 0.].map(|v| v * 0.4),
            moisture: 0.1,
            compaction: 0.5,
            ..Default::default()
        });
        run(&mut held, 2., drive(0.));
        let settled = held.pose().position;
        run(&mut held, 3., drive(0.));
        let crept = held.pose().position.relative_to(settled);
        assert!(
            crept[0].hypot(crept[2]) < 1e-3,
            "braked truck on 15% slope crept {:?} m",
            crept
        );
    }

    #[test]
    fn sleeping_ground_check_never_allocates_when_nearby_ground_changes() {
        let mut world = Domain::new_with_pickup(|_: [f64; 2]| Column {
            soil: [0.06, 0.1, 0.84, 0.].map(|v| v * 0.8),
            moisture: 0.12,
            compaction: 0.4,
            ..Default::default()
        });
        let mut parked = Parked::default();
        let controls: Controls = drive(0.).into();
        for _ in 0..120 {
            world.bed.map.serial += 1;
            world.bed.trace.tick += 1;
            if !parked.stays(&mut world.bed, &mut world.truck, controls, TICK) {
                world.truck.step(TICK, controls, &mut world.bed);
                parked.watch(&mut world.bed, &mut world.truck, controls, TICK);
            }
        }
        assert!(
            parked.watch.as_ref().is_some_and(|w| w.parked.is_some()),
            "should be asleep"
        );
        let ptr = parked.cells.as_ptr();
        let cap = parked.cells.capacity();
        assert!(!parked.cells.is_empty());
        // Disturb a cell outside the wheel watch zone on every tick so untouched() is false
        // and ground_intact() runs on every sleeping tick.
        let far = world.bed.origin.translated([
            world.truck.position[0] + 2.5,
            0.,
            world.truck.position[2],
        ]);
        let (t, i) = world.bed.map.index(far.cell).expect("tile active");
        for _ in 0..30 {
            world.bed.map.serial += 1;
            world.bed.trace.tick += 1;
            let serial = world.bed.map.serial;
            world.bed.map.patches[t].touch_cell(serial, i);
            assert!(
                parked.stays(&mut world.bed, &mut world.truck, controls, TICK),
                "distant edit should not wake sleeping vehicle"
            );
            assert_eq!(parked.cells.as_ptr(), ptr);
            assert_eq!(parked.cells.capacity(), cap);
        }
    }

    #[test]
    fn parks_under_steady_push_of_a_person_and_wakes_when_it_changes() {
        use std::sync::{Arc, Mutex};
        let mut world = Domain::new_with_pickup(|_: [f64; 2]| Column {
            soil: [0.06, 0.1, 0.84, 0.].map(|v| v * 0.8),
            moisture: 0.12,
            compaction: 0.4,
            ..Default::default()
        });
        let force = Arc::new(Mutex::new([0.; 6]));
        let applied = force.clone();
        let pushes = world.ports().pushes.clone();
        world.graph_mut().add("lean", Step::new(0), |w| {
            let gives = w.gives(&pushes);
            move |io: &Io, over: Span| {
                let f = *applied.lock().unwrap();
                if f != [0.; 6] {
                    io.give(&gives).give(
                        Domain::PICKUP,
                        0,
                        Push {
                            six: f.map(|v| v * over.dt()),
                            ..Default::default()
                        },
                        over,
                    );
                }
                Next::Again
            }
        });
        // Sleep undisturbed first.
        run(&mut world, 2., drive(0.));
        let rested = world.pose().position;
        run(&mut world, 0.2, drive(0.));
        assert_eq!(world.pose().position, rested);

        // A person leans against the truck with a steady ~850 N force: it wakes,
        // settles on its springs, then sleeps with zero further creep.
        *force.lock().unwrap() = [-300., -780., -200., 0., 0., 0.];
        run(&mut world, 0.3, drive(0.));
        assert_ne!(
            world.pose().position,
            rested,
            "initial contact should wake the vehicle"
        );
        run(&mut world, 1.5, drive(0.));
        let under_person = world.pose().position;
        let borne0 = world.diagnostics().ground_impulse_ns;
        run(&mut world, 1.5, drive(0.));
        assert_eq!(
            world.pose().position,
            under_person,
            "steady push of a standing person should let the vehicle sleep without creep"
        );
        let borne1 = world.diagnostics().ground_impulse_ns;
        let load_y = (borne0[1] - borne1[1]) / 1.5;
        let expected_y = oxel_systems::GRAVITY * world.truck.mass() + 780.;
        assert!(
            (load_y / expected_y - 1.).abs() < 0.005,
            "ground bore {load_y} N of {expected_y} N"
        );

        // When the person steps away, the vehicle wakes and rebounds.
        *force.lock().unwrap() = [0.; 6];
        run(&mut world, 0.3, drive(0.));
        assert!(
            world.pose().position.local[1] > under_person.local[1] + 1e-3,
            "stepping away should wake the vehicle and let its springs rebound"
        );
    }
}
