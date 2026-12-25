//! Mist, dust and powder snow: drops and grains so fine that air carries
//! them. Each puff is a round Gaussian cloud that takes up the speed of the
//! air, spreads by turbulence, sinks, loses matter to the ground below it and,
//! if wet, dries.
use super::*;
use crate::others::Flying;
use terrain_soil::native::{throw_of_dice, BULK_DENSITY};
use terrain_systems::math::{dot, norm, rotate, Vec3};

/// Drops below this size are followed as mist.
pub(super) const FINEST_DROP_M: f64 = 0.00015;
/// d² of a drop shrinks at this rate in m²/s. 8 D (rho_wet - rho_air)/rho_water
/// for air at 15 °C and 60 % relative humidity.
const DRYING: f64 = 4.8e-10;
/// A puff is spent once a ray through its middle meets less than this share.
/// A dozen of them overlap in a trail, which then hides less than a hundredth.
const FAINT: f64 = 0.0006;
/// Deposits wait this long so that a trail does not rework the ground's
/// cells for every speck.
const DEPOSIT_S: f64 = 0.75;
/// One deposit covers a cell with this much at most, kg/m². Fresh snow is then
/// less than a millimetre deep.
const THIN: f64 = 0.1;
/// A puff looks this far ahead at the land it drifts over.
const LOOK_S: f64 = 0.25;
/// Speed of the eddies right behind whatever stirred the air, as a share of
/// its own speed, and the distance in m over which they start to die. A trail
/// then becomes 3.4 m high and 8 m wide behind a car (EPA 2012).
const STIRRED: f64 = 0.2;
const CALMS_M: f64 = 2.;
/// The same for a spray of drops, against a body that drags the air along.
const BLOWN: f64 = 0.5;
/// Density of air in kg/m³.
pub(super) const AIR: f64 = 1.225;
/// Growth of the deviation of a round jet per metre of its way: its speed
/// falls to half within 0.094 of the way from its nozzle (Hussein and others
/// 1994), and a Gaussian does so at 1.18 deviations.
const WIDENS: f64 = 0.08;
/// The same for the sheet of gas that runs along the ground under a jet from above.
/// Its half thickness grows by 0.09 of its way (Launder and Rodi 1983, the radial
/// wall jet).
const SHEET: f64 = 0.076;
/// Friction speed in m/s of air without wind. The sun alone stirs it.
const LEAST: f64 = 0.05;
/// Two puffs that lie closer than this part of their deviation look like one.
const REACH: f64 = 0.6;
/// The patterns of a renderer repeat after this many metres.
const PATTERN_M: f64 = 2304.;
/// Mean height of matter that spreads from the ground up, in deviations.
const RISES: f64 = 0.8;

/// Whatever forms this close together in m and within the same interval of this
/// length in s is one puff, however short the ticks are. Wheels feed it many times
/// in that. The intervals are those of the haze's own clock.
const FORMS_M: f64 = 0.45;
const FORMS_S: f64 = 1. / 60.;
/// The jet that carries a new puff comes at the body of the truck. This far from
/// a panel in m its middle stops, and it takes its way along that. An older puff
/// rides on air that flows around the body.
const HALTS_M: f64 = 0.1;
/// The eddies that a new puff rides on change quickly. Until this age in s it
/// takes steps no longer than such an interval.
const NEW_S: f64 = 0.3;

#[derive(Clone, Copy)]
pub(super) struct Puff {
    pub origin: Location,
    pub at: Vec3,
    pub velocity: Vec3,
    pub sigma: f64,
    /// Speed in m/s of what stirred the air around the puff.
    pub stir: f64,
    /// Speed of the eddy that carries it, as a share of all their speed.
    pub ride: Vec3,
    /// Way of the jet it flies in and its strength in m²/s, see `Puff::blown`.
    pub jet: Vec3,
    pub diameter: f64,
    pub density: f64,
    pub id: u32,
    pub age: f64,
    pub water: f64,
    pub cargo: [f64; 16],
    pub minerals: [f64; 4],
    /// Snow in kg, and that times its temperature.
    pub snow: [f64; 2],
    /// Settled share still to be handed to the ground.
    pub settled: f64,
    /// Surface below in the chart of `at`, and how fast it rises along the way.
    pub floor: f64,
    pub climb: f64,
    /// Way over the latest tick, in m/s.
    pub pace: Vec3,
    /// How far the wind had moved the air of the world at the launch, and how
    /// far it has moved the air around the puff since, in m. Two puffs from one
    /// place then ride on air of their own, and neighbours on nearly the same.
    pub way: Vec3,
    /// Growth of `way` and of `sigma` over the latest tick, in m/s.
    pub breeze: Vec3,
    pub widens: f64,
}

/// Eddies as large as the truck carry what its wheels raise, and these lift
/// it in bursts. Both follow the way the wheels have rolled.
#[derive(Clone, Copy, Default)]
pub(super) struct Wake {
    rolled: f64,
    /// Speed of the truck in m/s.
    pub speed: f64,
}

impl Wake {
    /// A wake sheds an eddy to one side and the next to the other within
    /// about four widths of the body (Strouhal number 0.2 to 0.3), m.
    const EDDY_M: f64 = 4.;
    /// Loose fines lie in patches and lift in bursts of this length, m.
    const BURST_M: f64 = 2.5;

    pub fn roll(&mut self, by: f64) {
        self.rolled += by;
    }
    /// Random numbers along the way with a smooth path between them. Their
    /// standard deviation is one half.
    fn wave(&self, length: f64, k: u32) -> f64 {
        let at = self.rolled / length;
        let [a, b] = [0., 1.].map(|n| throw_of_dice((at.floor() + n) as i64 as u32, k));
        let t = at.fract();
        a + (b - a) * t * t * (3. - 2. * t)
    }
    pub fn ride(&self) -> Vec3 {
        [0, 1, 2].map(|k| self.wave(Self::EDDY_M, 20 + k))
    }
    /// How much more than usual one side of the truck lifts now. The mean is
    /// one and the standard deviation one half.
    pub fn burst(&self, side: u32) -> f64 {
        (1.1 * self.wave(Self::BURST_M, 30 + side)).exp() / 1.158
    }
}

#[derive(Default)]
pub(crate) struct Haze {
    puffs: Vec<Puff>,
    /// Those that still form, with the time at which they began. Nobody has seen
    /// them yet.
    forming: Vec<(f64, Puff)>,
    /// Seconds since the first tick.
    clock: f64,
    /// Puffs that formed so far, without those that others took in at once.
    pub formed: u64,
    /// Water that dried in flight, in m³.
    pub vapour_m3: f64,
    /// How far the wind a metre up has moved the air of the world, in m.
    come: Vec3,
}

/// What a puff meets during one tick.
pub(super) struct Weather<'a> {
    pub flow: Flow,
    pub chart: Location,
    pub truck: &'a terrain_vehicle::Vehicle,
    pub gusts: &'a [Reach],
    pub shell: &'a Shell,
    pub sweep: &'a Sweep,
}

#[derive(Clone, Copy)]
struct Stand {
    at: Vec3,
    way: Vec3,
    sigma: f64,
}

/// What the puffs leave behind: m³ of water that dries, and what they do to the truck.
struct Sink<'a> {
    vapour: &'a mut f64,
    reactions: &'a mut Reactions,
}

/// A puff that formed during this tick, when, and as what it began.
struct Fresh {
    born: f64,
    from: Stand,
    puff: Puff,
}

/// Air dragged along by the truck, in the truck's direction. A bluff body's
/// wake loses speed with the -2/3 power of distance.
fn wake(truck: &terrain_vehicle::Vehicle, at: Vec3) -> Vec3 {
    let forward = rotate(truck.orientation, [0., 0., 1.]);
    let rel = sub(at, truck.position);
    let behind = -dot(rel, forward);
    let speed = dot(truck.velocity, forward);
    if behind * speed.signum() < 0. {
        return [0.; 3];
    }
    let behind = behind.abs();
    let off = add(rel, scale(forward, dot(rel, scale(forward, -1.))));
    let width = 0.9 + 0.12 * behind;
    let share =
        0.45 * (1. + 0.5 * behind).powf(-2. / 3.) * (-0.5 * dot(off, off) / (width * width)).exp();
    scale(forward, speed * share)
}

impl Puff {
    /// Nothing yet, at a place and with a speed.
    pub fn new(origin: Location, at: Vec3, velocity: Vec3, id: u32) -> Self {
        Self {
            origin,
            at,
            velocity,
            sigma: 0.2,
            stir: norm(velocity),
            ride: [0.; 3],
            jet: [0.; 3],
            diameter: 1e-5,
            density: 2650.,
            id,
            age: 0.,
            water: 0.,
            cargo: [0.; 16],
            minerals: [0.; 4],
            snow: [0.; 2],
            settled: 0.,
            floor: f64::NAN,
            climb: 0.,
            pace: velocity,
            way: [0.; 3],
            breeze: [0.; 3],
            widens: 0.,
        }
    }
    /// The same in a stream that lugs throw along its velocity, with this much
    /// matter in kg per metre and the air between lugs of this section in m².
    ///
    /// A single grain stops at once in still air. A stream of them drags the
    /// air along and shares its momentum with all it takes in. The middle of a
    /// round jet of J newton then moves with the root of J/(pi rho) over its
    /// deviation, however far it has come.
    pub fn blown(self, kg_per_m: f64, section: f64) -> Self {
        let speed = norm(self.velocity);
        if speed < 1e-3 {
            return self;
        }
        let strength = speed * ((kg_per_m / AIR + section) / PI).sqrt();
        Self {
            jet: scale(self.velocity, strength / speed),
            sigma: self.sigma.max(strength / speed),
            ..self
        }
    }
    /// Speed of the air of its jet now. A source that moves off spreads the
    /// same momentum over the way it goes.
    fn blows(&self, sigma: f64) -> Vec3 {
        let strength = norm(self.jet);
        if strength == 0. {
            return [0.; 3];
        }
        let (leaves, still) = (0.5 * self.stir, strength / sigma);
        let speed = leaves.hypot(still) - leaves;
        scale(self.jet, speed / strength)
    }
    fn mass(&self) -> f64 {
        let soil = self.minerals.iter().zip(BULK_DENSITY);
        1000. * self.water + soil.map(|(v, d)| v * d).sum::<f64>() + self.snow[0]
    }
    /// Projected area of its specks in m². Bulk volume of soil has pores.
    fn area(&self) -> f64 {
        1.5 * self.mass() / (self.density * self.diameter)
    }
    /// Drops of any size mix. Grains keep to their own size, as they fall at
    /// different speeds.
    fn like(&self, other: &Self) -> bool {
        let kind = |p: &Self| (p.water > 0., p.snow[0] > 0.);
        let ratio = self.diameter / other.diameter;
        kind(self) == kind(other) && (self.water > 0. || (0.7..1.4).contains(&ratio))
    }
    fn gap(&self, other: &Self) -> Vec3 {
        let apart = sub(other.at, self.at);
        if self.origin == other.origin {
            apart
        } else {
            add(other.origin.relative_to(self.origin), apart)
        }
    }
    /// Pool with a neighbour. Volume, momentum, cross section and second
    /// moment are those of the two.
    fn absorb(&mut self, other: Self) {
        let shift = self.gap(&other);
        let (a, b) = (self.mass(), other.mass());
        let share = b / (a + b).max(f64::MIN_POSITIVE);
        let area = self.area() + other.area();
        let mix = |a: Vec3, b: Vec3| add(a, scale(sub(b, a), share));
        self.at = add(self.at, scale(shift, share));
        self.velocity = mix(self.velocity, other.velocity);
        self.sigma = (self.sigma.powi(2) * (1. - share)
            + other.sigma.powi(2) * share
            + share * (1. - share) * dot(shift, shift) / 3.)
            .sqrt();
        self.pace = mix(self.pace, other.pace);
        // A new one has not met the air yet.
        if !other.floor.is_nan() {
            self.way = mix(self.way, other.way);
        }
        self.breeze = mix(self.breeze, other.breeze);
        self.widens += (other.widens - self.widens) * share;
        self.ride = mix(self.ride, other.ride);
        self.jet = mix(self.jet, other.jet);
        self.stir += (other.stir - self.stir) * share;
        self.age += (other.age - self.age) * share;
        self.water += other.water;
        for (x, y) in self.cargo.iter_mut().zip(other.cargo) {
            *x += y;
        }
        for (x, y) in self.minerals.iter_mut().zip(other.minerals) {
            *x += y;
        }
        for (x, y) in self.snow.iter_mut().zip(other.snow) {
            *x += y;
        }
        self.settled = (self.settled * a + other.settled * b) / (a + b).max(f64::MIN_POSITIVE);
        self.diameter = 1.5 * self.mass() / (self.density * area.max(f64::MIN_POSITIVE));
    }
    /// The same puff with this share of its matter.
    fn cut(self, share: f64) -> Self {
        Self {
            water: self.water * share,
            cargo: self.cargo.map(|c| c * share),
            minerals: self.minerals.map(|v| v * share),
            snow: self.snow.map(|v| v * share),
            ..self
        }
    }
    /// A running cell in the shadow of the puff.
    fn spot(&self, map: &Atlas, part: u32) -> Option<(usize, usize)> {
        // From its place and not its number, which counts everything thrown.
        let key = [self.at[0], self.at[2], self.age].iter().fold(0, |k, v| {
            let bits = v.to_bits();
            (k ^ bits as u32 ^ (bits >> 32) as u32).wrapping_mul(0x9e37_79b9)
        });
        let side = |k: u32| {
            let [a, b] = [0, 1].map(|j| throw_of_dice(key, 4 * part + 2 * k + j));
            1.2 * self.sigma * (a + b)
        };
        [[side(0), 0., side(1)], [0.; 3]]
            .into_iter()
            .find_map(|off| {
                let at = self.origin.translated(add(self.at, off));
                let (t, i) = map.index(at.cell)?;
                map.patches[t].active.then_some((t, i))
            })
    }
    /// Lay `share` of the puff on the ground or the water below it, over as
    /// many cells as it takes to leave no heaps.
    fn settle(&mut self, share: f64, map: &mut Atlas) {
        let share = share.clamp(0., 1.);
        let kg = share * self.mass();
        if kg > 0. {
            let parts = (kg / (THIN * crate::CELL.powi(2))).ceil().clamp(1., 64.);
            let bit = self.cut(share / parts);
            for part in 0..parts as u32 {
                bit.lay(part, map);
            }
        }
        *self = self.cut(1. - share);
    }
    fn lay(&self, part: u32, map: &mut Atlas) {
        let below = self.origin.translated(self.at);
        let (t, i) = self.spot(map, part).unwrap_or_else(|| receiver(map, below));
        let tile = &mut map.patches[t];
        let area = tile.area();
        let cell = &mut tile.data[i];
        if self.water > 0. {
            cell.env.land(
                area,
                Spray {
                    volume: self.water,
                    cargo: self.cargo,
                    ..Default::default()
                },
            );
            tile.wet = true;
        } else if self.snow[0] > 0. {
            // Far too little to set the snow there in motion.
            let flakes = terrain_vehicle::Cargo {
                snow_kg: self.snow[0],
                snow_temperature: self.snow[1] / self.snow[0],
                snow_density: 150.,
                ..Default::default()
            };
            crate::cargo::deposit_snow(cell, &flakes, area, [0.; 2], map.now);
            map.replan |= !tile.snow_active;
        } else if cell.env.water.depth > 0.001 {
            for (k, v) in self.minerals.into_iter().enumerate() {
                cell.env.suspend(k, v / area);
            }
        } else {
            let moisture = cell.layer.moisture;
            cell.layer
                .deposit_moist(self.minerals, area, [0.; 2], [0.; 3], moisture);
            cell.sync();
        }
        tile.strew(map.serial, i);
    }
    /// Drift for `time` seconds until `late` seconds before the tick ends, and stop
    /// at the body of the truck. False once it is gone.
    fn pass(
        &mut self,
        map: &mut Atlas,
        [time, late]: [f64; 2],
        sky: &Weather<'_>,
        out: &mut Sink<'_>,
    ) -> bool {
        let steps = if self.age < NEW_S {
            (time / FORMS_S - 1e-6).ceil().max(1.)
        } else {
            1.
        };
        let h = time / steps;
        (1..=steps as u32).all(|k| {
            let (from, late) = (self.at, late + time - h * f64::from(k));
            let stays = self.drift(map, h, late, sky, out.vapour);
            if stays && self.age < NEW_S {
                self.strike(from, [h, late], sky, out.reactions);
            }
            stays
        })
    }
    fn strike(
        &mut self,
        from: Vec3,
        [time, late]: [f64; 2],
        sky: &Weather<'_>,
        out: &mut Reactions,
    ) {
        // The body stands where it does at the end of the tick.
        let since = scale(sky.truck.velocity, late);
        let (mass, jet) = (self.mass(), &mut self.jet);
        let mut slow = |n: Vec3| *jet = sub(*jet, scale(n, dot(*jet, n).min(0.)));
        if !sky.sweep.others.is_empty() {
            let offset = self.origin.relative_to(sky.shell.origin);
            let (velocity, dt) = (self.velocity, time);
            let [start, to] = [from, self.at].map(|p| add(p, offset));
            let mut flying = Flying {
                from: start,
                to,
                velocity,
                mass,
                r: HALTS_M,
                bounces: 0.,
                dt,
                late,
            };
            if sky.sweep.others.stop(&mut flying, out, &mut slow) {
                (self.at, self.velocity) = (sub(flying.to, offset), flying.velocity);
            }
        }
        let mut at = add(self.at, since);
        let hit = sky.sweep.at_truck(
            sky.shell,
            self.origin,
            add(from, since),
            &mut at,
            &mut self.velocity,
            mass,
            HALTS_M,
            0.,
            time,
            out,
            |_, n| {
                slow(n);
                false
            },
        );
        if hit {
            self.at = sub(at, since);
        }
    }
    /// Where it was, how wide and on which air.
    fn stand(&self) -> Stand {
        Stand {
            at: self.at,
            way: self.way,
            sigma: self.sigma,
        }
    }
    /// Note what became of it in `time` seconds.
    fn came(&mut self, from: Stand, time: f64) {
        self.pace = scale(sub(self.at, from.at), 1. / time);
        self.breeze = scale(sub(self.way, from.way), 1. / time);
        self.widens = (self.sigma - from.sigma) / time;
    }
    /// One step of `dt` seconds that ends `late` seconds before the tick does.
    fn drift(
        &mut self,
        map: &mut Atlas,
        dt: f64,
        late: f64,
        sky: &Weather<'_>,
        vapour: &mut f64,
    ) -> bool {
        // All of it has landed.
        if self.mass() <= 0. {
            return false;
        }
        let p = self;
        let shear = sky.flow.wind().friction().max(LEAST);
        p.age += dt;
        let place = p.origin.translated(p.at);
        let below = |p: &Puff, ahead: f64| {
            let [x, _, z] = p.velocity.map(|v| ahead * v);
            let there = place.translated([x, 0., z]);
            p.at[1] - place.local[1] + surface(map, there)
        };
        let new = p.floor.is_nan();
        if new {
            p.floor = below(p, 0.);
        }
        // Far land is slow to look up, so look ahead now and then.
        if new || due(p.age, LOOK_S, dt) {
            p.climb = (below(p, LOOK_S) - p.floor) / LOOK_S;
        }
        let high = p.at[1] - p.floor;
        p.floor += p.climb * dt;
        // Most of a puff lies higher than its centre while that is low.
        let above = (p.at[1] - p.floor).max(0.7 * p.sigma);
        // As they are halfway through the step.
        let since = p.age - 0.5 * dt;
        let eddies = STIRRED * p.stir * (1. + p.stir * since / CALMS_M).powf(-2. / 3.);
        // The truck has gone on since then, until the end of the tick.
        let mid = place.translated(scale(p.velocity, 0.5 * dt));
        let wind = sky.flow.at(mid, above);
        let beside = mid.translated(scale(sky.truck.velocity, late + 0.5 * dt));
        let dragged = wake(sky.truck, beside.relative_to(sky.chart));
        let jet = gust(sky.gusts, mid);
        let dragged = add(dragged, jet);
        // The jet of a new one weakens within a step, so take it halfway.
        let turbulent = 0.6 * eddies + WIDENS * norm(p.blows(p.sigma));
        let blows = p.blows(p.sigma + 0.5 * dt * turbulent);
        let air = add(add(wind, dragged), add(scale(p.ride, eddies), blows));
        // Stokes response with the inertial correction of Schiller and
        // Naumann, exact for the air speed of this step.
        let slip = norm(sub(p.velocity, air));
        let re = 1.225 * slip * p.diameter / 1.81e-5;
        let rate =
            18. * 1.81e-5 / (p.density * p.diameter * p.diameter) * (1. + 0.15 * re.powf(0.687));
        let gone = -(-rate * dt).exp_m1();
        let limit = add(air, [0., -G / rate, 0.]);
        let lag = sub(p.velocity, limit);
        p.at = add(p.at, add(scale(limit, dt), scale(lag, gone / rate)));
        p.velocity = add(limit, scale(lag, 1. - gone));
        // Eddies smaller than the puff spread it, larger ones carry it.
        let own = 1.25 * shear * (p.sigma / (0.4 * above)).min(1.).cbrt();
        let sheet = SHEET * jet[0].hypot(jet[2]);
        let grows = (0.6 * eddies + 0.4 * own + WIDENS * norm(blows) + sheet) * dt;
        // How it lies over the ground halfway.
        let sigma = p.sigma + 0.5 * grows;
        let half = (0.5 * (high + p.at[1] - p.floor)).max(RISES * sigma);
        p.sigma += grows;
        if p.water > 0. {
            let d2 = p.diameter * p.diameter;
            let left = (1. - DRYING * dt / d2).max(0.).powf(1.5);
            *vapour += p.water * (1. - left);
            p.water *= left;
            p.diameter *= left.cbrt();
        }
        // What would lie below the ground is in the air above it.
        let above = (p.at[1] - p.floor).max(RISES * p.sigma);
        p.at[1] = p.floor + above;
        // Wall value of the cloud and its mirror image times fall speed.
        // Wind stirs fine dust into the ground faster than it falls, by
        // 0.12 of its friction speed squared (Zhang and others 2014, 7.5
        // and 17.5 µm over sand at 0.14 to 0.49 m/s).
        let fall = G / rate + 0.01 * eddies + 0.12 * shear * shear;
        let wall = (2. / PI).sqrt() / sigma * (-0.5 * (half / sigma).powi(2)).exp();
        p.settled -= (1. - p.settled) * (-fall * wall * dt).exp_m1();
        p.way = add(p.way, scale(wind, dt));
        let spent = p.area() * (1. - p.settled) / (2. * PI * p.sigma * p.sigma) < FAINT
            || p.diameter < 4e-6 && p.water > 0.;
        if spent {
            p.settle(1., map);
            return false;
        }
        // Where the land does not run in full, the puff keeps what has
        // settled until it is spent. A trail does not wake land far away.
        let full = |(t, _): (usize, usize)| map.patches[t].level == 0;
        if due(p.age, DEPOSIT_S, dt) && p.spot(map, 0).is_some_and(full) {
            p.settle(p.settled, map);
            p.settled = 0.;
        }
        true
    }
    /// What a renderer gets. `laps` are whole periods of its patterns.
    fn picture(&self, laps: Vec3) -> Particle {
        let water = self.water > 0.;
        // Volume of solid matter, not of the loose soil it came from.
        let solid = self.mass() * (1. - self.settled) / self.density;
        let sum: f64 = self.minerals.iter().sum();
        Particle {
            position: self.origin.translated(self.at),
            velocity: self.velocity,
            pace: single(self.pace),
            radius: (solid * 0.75 / PI).cbrt() as f32,
            drop_diameter: self.diameter as f32,
            suspension: if water {
                std::array::from_fn(|k| (self.cargo[k + 1] / self.water) as f32)
            } else {
                [0.; 3]
            },
            mineral_area: self
                .minerals
                .map(|v| if sum > 0. { (v / sum) as f32 } else { 0. }),
            scatter: self.sigma as f32,
            haze: true,
            water,
            material: if water {
                Default::default()
            } else if self.snow[0] > 0. {
                crate::Material::Snow
            } else {
                mineral(self.minerals)
            },
            drift: single(sub(self.way, laps)),
            breeze: single(self.breeze),
            widens: self.widens as f32,
            orientation: [0., 0., 0., 1.],
            id: self.id,
            age_s: self.age as f32,
            ..Default::default()
        }
    }
}

impl Haze {
    fn all(&self) -> impl Iterator<Item = &Puff> {
        self.puffs.iter().chain(self.forming.iter().map(|f| &f.1))
    }
    pub fn water(&self) -> f64 {
        self.all().map(|p| p.water).sum()
    }
    pub fn snow_kg(&self) -> f64 {
        self.all().map(|p| p.snow[0]).sum()
    }
    pub fn minerals(&self) -> [f64; 4] {
        Self::grains(self.all())
    }
    fn grains<'a>(puffs: impl Iterator<Item = &'a Puff>) -> [f64; 4] {
        let mut sum = [0.; 4];
        for p in puffs {
            for (k, x) in sum.iter_mut().enumerate() {
                *x += p.minerals[k] + p.cargo[4 + 3 * k..7 + 3 * k].iter().sum::<f64>();
            }
        }
        sum
    }
    /// Matter that comes up `birth` seconds into the tick that is next to pass.
    pub(super) fn add(&mut self, new: Puff, birth: f64) {
        let born = self.clock + birth;
        let near = self.forming.iter_mut().rev().find(|(then, p)| {
            interval(*then) == interval(born) && p.like(&new) && norm(p.gap(&new)) < FORMS_M
        });
        match near {
            Some((then, p)) => {
                let share = new.mass() / (p.mass() + new.mass()).max(f64::MIN_POSITIVE);
                *then += (born - *then) * share;
                p.absorb(new);
            }
            None => self.forming.push((born, new)),
        }
    }
    /// A puff that is there at once.
    pub(super) fn place(&mut self, new: Puff) {
        self.formed += 1;
        self.puffs.push(new);
    }
    /// A rear wheel stirs up more where the front one has just been. That is one
    /// puff, unless it would jump to the newcomer. All of them are compared as
    /// they were `late` seconds before the end of the tick, when `new` had formed.
    fn meet(&mut self, fresh: &mut Vec<Fresh>, new: Fresh, late: f64) {
        let one = |p: &Puff, sigma: f64, gap: Vec3| {
            let room = if p.mass() < new.puff.mass() {
                0.
            } else {
                REACH * sigma
            };
            p.like(&new.puff) && norm(gap) < room
        };
        let near = |f: &&mut Fresh| one(&f.puff, f.puff.sigma, f.puff.gap(&new.puff));
        if let Some(f) = fresh.iter_mut().rev().find(near) {
            let before = f.puff.stand();
            f.puff.absorb(new.puff);
            let after = f.puff.stand();
            f.from.at = add(f.from.at, sub(after.at, before.at));
            f.from.way = add(f.from.way, sub(after.way, before.way));
            f.from.sigma += after.sigma - before.sigma;
            return;
        }
        let near = self.puffs.iter_mut().rev().find(|p| {
            let gap = add(p.gap(&new.puff), scale(p.pace, late));
            p.age < NEW_S + late && one(p, p.sigma - p.widens * late, gap)
        });
        match near {
            // It goes along with the other from then on.
            Some(p) => p.absorb(Puff {
                at: add(new.puff.at, scale(p.pace, late)),
                ..new.puff
            }),
            None => fresh.push(new),
        }
    }
    /// Let go of the puffs whose interval is over, one interval after the other.
    fn release(&mut self, map: &mut Atlas, dt: f64, sky: &Weather<'_>, out: &mut Sink<'_>) {
        // The ends of an interval and of the tick may differ by rounding alone.
        let ready = interval(self.clock + 1e-6);
        let mut ripe = Vec::new();
        self.forming.retain(|f| {
            let forms = interval(f.0) >= ready;
            if !forms {
                ripe.push(*f);
            }
            forms
        });
        // Those of one interval stay in their order.
        ripe.sort_by_key(|f| interval(f.0));
        let clock = self.clock;
        let mut fresh: Vec<Fresh> = Vec::new();
        let mut then = clock;
        for (born, mut puff) in ripe {
            let ends = ((interval(born) + 1) as f64 * FORMS_S).min(clock);
            let late = clock - ends;
            if ends > then {
                fresh.retain_mut(|f| f.puff.pass(map, [ends - then, late], sky, out));
            }
            then = ends;
            puff.way = sub(self.come, scale(sky.flow.wind().mean(1.), clock - born));
            let from = puff.stand();
            if puff.pass(map, [(ends - born).max(0.), late], sky, out) {
                self.meet(&mut fresh, Fresh { born, from, puff }, late);
            }
        }
        if clock > then {
            fresh.retain_mut(|f| f.puff.pass(map, [clock - then, 0.], sky, out));
        }
        for mut f in fresh {
            // One that is older than the tick has come farther than in it.
            f.puff.came(f.from, dt.max(clock - f.born));
            self.place(f.puff);
        }
    }
    pub fn mist(&mut self, origin: Location, s: Spray, id: u32, birth: f64) {
        let span = norm(s.spray_strip)
            .max(norm(s.spray_arc))
            .max(norm(s.spray_spread));
        let puff = Puff {
            sigma: 0.12 + 0.3 * span,
            stir: BLOWN * norm(s.velocity),
            diameter: s.drop_diameter().max(1e-5),
            density: 1000.,
            water: s.volume,
            cargo: s.cargo,
            ..Puff::new(origin, s.position, s.velocity, id)
        };
        self.add(puff, birth);
    }
    pub(super) fn step(
        &mut self,
        map: &mut Atlas,
        dt: f64,
        sky: &Weather<'_>,
        reactions: &mut Reactions,
        out: &mut Vec<Particle>,
    ) {
        self.clock += dt;
        self.come = add(self.come, scale(sky.flow.wind().mean(1.), dt));
        let mut vapour = 0.;
        let mut sink = Sink {
            vapour: &mut vapour,
            reactions,
        };
        self.puffs.retain_mut(|p| {
            if p.floor.is_nan() {
                p.way = self.come;
            }
            let from = p.stand();
            let stays = p.pass(map, [dt, 0.], sky, &mut sink);
            p.came(from, dt);
            stays
        });
        self.release(map, dt, sky, &mut sink);
        self.vapour_m3 += vapour;
        self.join(dt);
        let laps = self.come.map(|m| (m / PATTERN_M).round() * PATTERN_M);
        out.extend(self.puffs.iter().map(|p| p.picture(laps)));
    }
    /// Neighbours in a trail grow into each other. Follow them as one, the
    /// sooner the older they are. Each looks for one now and then, among those
    /// around it and not among those next to it in the list: what is thrown
    /// elsewhere must not matter.
    fn join(&mut self, dt: f64) {
        const YOUNG_S: f64 = 0.15;
        const LOOKS_S: f64 = 8. / 60.;
        // Side of a square in cells, 4.5 m, and the farthest neighbour.
        const SQUARE: i128 = 32;
        const APART_M: f64 = 32. * crate::CELL;
        let square = |p: &Puff| {
            let cell = p.origin.translated(p.at).cell;
            cell.map(|c| c.div_euclid(SQUARE))
        };
        let mut places: Vec<_> = self.puffs.iter().map(square).zip(0_usize..).collect();
        places.sort_unstable();
        let [mut gone, mut grown] = [(); 2].map(|_| vec![false; self.puffs.len()]);
        for i in 0..self.puffs.len() {
            let p = self.puffs[i];
            if p.age <= YOUNG_S || !due(p.age, LOOKS_S, dt) {
                continue;
            }
            let reach = (REACH + 0.03 * p.age).min(1.5);
            let [x, z] = square(&p);
            let near = (x - 1..=x + 1).flat_map(|x| {
                let first = places.partition_point(|q| q.0 < [x, z - 1]);
                places[first..]
                    .iter()
                    .take_while(move |q| q.0 <= [x, z + 1])
            });
            // One at a time, as each moves the centre of the two.
            let near = near
                .map(|q| q.1)
                .filter(|&k| k < i && !gone[k] && !grown[k]);
            let near = near.filter(|&k| {
                let q = &self.puffs[k];
                let room = (reach * q.sigma.min(p.sigma)).min(APART_M);
                let gap = q.gap(&p);
                q.age > YOUNG_S && dot(gap, gap) < room * room && q.like(&p)
            });
            // The latest of them.
            if let Some(k) = near.max() {
                let q = &mut self.puffs[k];
                // The heavier one hardly moves, and lives on under its name.
                q.id = if p.mass() > q.mass() { p.id } else { q.id };
                q.absorb(p);
                (gone[i], grown[k]) = (true, true);
            }
        }
        let mut gone = gone.into_iter();
        self.puffs.retain(|_| gone.next() != Some(true));
    }
}

/// The number of the interval in which puffs form at a time.
fn interval(time: f64) -> i64 {
    (time / FORMS_S).floor() as i64
}

/// Whether another `period` has begun in the last `dt` of an age.
fn due(age: f64, period: f64, dt: f64) -> bool {
    (age / period).floor() != ((age - dt) / period).floor()
}

/// Elevation of soil, snow or water at a place.
fn surface(map: &Atlas, at: Location) -> f64 {
    let s = map.sample(at);
    s.height + s.water
}
