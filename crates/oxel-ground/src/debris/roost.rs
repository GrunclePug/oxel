//! Ground that slipping lugs throw behind them, and the dust a tyre raises.
//!
//! Sticky soil rides on the tread and is let go by the vehicle's own model.
//! Here the lugs act as paddles: what they cut out of the ground has to go
//! where they go as long as they press on it, and leaves with their speed
//! where the tyre lifts off the ground.
use super::{haze::Puff, *};
use oxel_soil::{BULK_DENSITY, throw_of_dice};
use oxel_systems::math::{cross, dot, norm, rotate};
use oxel_vehicle::Cargo;

oxel_systems::params! {
    /// How spinning and rolling wheels throw stones, clods and dust.
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct RoostParams {
        /// Sweeping slower than this only smears the ground, m/s.
        pub drag_only_mps: f64 = 0.5, "min fling slip" [0.05..=5.0, "m/s", 0.05];
        /// Lugs that would lift the ground by less than this push it aside, m.
        pub lug_m: f64 = 0.02, "lug lift clearance" [0.005..=0.1, "m", 0.005];
        /// Dust comes out from under the tyre behind it, this far around the rim, rad.
        pub lee_rad: f64 = 0.9, "dust lee angle" [0.2..=1.8, "rad", 0.05];
        /// Angle around the rim for thrown dust wake, rad.
        pub leaves_rad: f64 = 0.5, "wake fling angle" [0.1..=1.2, "rad", 0.05];
        /// Share of rim speed given to the dust wake.
        pub leaves_share: f64 = 0.85, "wake rim share" [0.1..=1.0, "", 0.05];
        /// Max sine of rear exit angle behind bottom dead center (calibration assumption
        /// keeping deep-rut exit behind the wheel low, guided by Wong and Reece 1967 and SAE J682).
        pub rear_exit_sin: f64 = 0.35, "max rear exit sine" [0.1..=0.8, "", 0.02];
        /// Stopping distance in loose soil piled behind a buried tyre, m.
        pub plow_drag_m: f64 = 0.20, "mound plow drag length" [0.02..=1.0, "m", 0.01];
        /// Angular step when searching above a mound behind the tyre, rad.
        pub clearance_step: f64 = 0.11, "clearance step" [0.02..=0.3, "rad", 0.01];
        /// Upper angle limit of the rear clearance search, rad.
        pub clearance_max: f64 = 1.0, "max clearance angle" [0.3..=1.5, "rad", 0.05];
        /// Mean share of rim speed kept by cohesive lumps leaving the lugs.
        pub launch_speed: f64 = 0.75, "lug launch share" [0.2..=1.0, "", 0.05];
        /// Mean share of rim speed kept by loose gravel stones kicked by lugs (calibration
        /// assumption for gravel slip relative to cohesive lug packing; rolling side-squeeze
        /// uses `squeezed_mps` from Bless et al. 1983).
        pub stone_launch_speed: f64 = 0.55, "stone launch share" [0.2..=1.0, "", 0.05];
        /// Half-width of random speed spread around `launch_speed`.
        pub launch_spread: f64 = 0.15, "lug speed spread" [0.0..=0.4, "", 0.02];
        /// Speed scale of stones squeezed sideways by a rolling tyre (Bless et al. 1983), m/s.
        pub squeezed_mps: f64 = 0.9, "squeezed stone speed" [0.1..=5.0, "m/s", 0.1];
        /// Mass of stones squeezed per metre of rolling on gravel (Paige-Green 1989), kg/m.
        pub squeezed_kg_per_m: f64 = 5e-4, "squeezed gravel rate" [0.0..=5e-3, "kg/m", 1e-4];
        /// Minimum stone mass accumulated before a rolling tyre flings a handful, kg.
        pub handful_kg: f64 = 0.002, "stone handful mass" [2e-4..=0.05, "kg", 2e-4];
        /// Tread arc length that merges into one lump under a slow wheel, m.
        pub lump_m: f64 = 0.02, "tread lump length" [0.005..=0.1, "m", 0.005];
    }
}

/// Diameters of road dust in m and how much of each a wheel raises for every
/// kg below 30 µm. 31 % of that is below 10 µm and 3 % below 2.5 (AP-42, table
/// 13.2.2-2). Each diameter is the one that gives its class the right surface,
/// if every size in it holds as much matter. The coarse grains are an estimate:
/// they fall within some metres of the truck and samplers beside a road miss
/// them.
pub(crate) const DUST: [(f64, f64); 3] = [(3.8e-6, 0.31), (1.65e-5, 0.69), (5.2e-5, 0.5)];
/// Loose silt and clay in the four mineral stocks by mass. Most of what the
/// soil holds stays in crumbs: freshly graded dirt roads have 18 to 29 % when
/// sieved dry (table 13.2.2-1), and 35 % is the most the fit has seen. Roads
/// of crushed stone have 10 %, from 2.4 to 16. Dune sand has 1 to 3 %.
pub(super) const SILT: [f64; 4] = [0.1, 0.03, 0.24, 0.35];

/// Dust below 30 µm in kg that tyres under a load of `kg` raise on each metre,
/// by the share of silt and the kg of water per kg of soil.
///
/// It grows in proportion to the load. Vehicles of 1.2 to 18 t raised 3 mg of
/// what is below 10 µm for each km, km/h and kg on a road with 4 to 7 % of silt
/// (Gillies and others 2005), and a car of 1.6 t a little less where there was
/// more (Midwest Research Institute 1998, tables 4-11 and 4-12). The factor
/// lies between them. Goossens and Buck (2009) drove a quad off the road, and
/// with the silt of our dirt and the weight of our truck it is 0.7 to 1.7 times
/// this, so loose ground needs no factor of its own.
///
/// The power of the speed is 1 on that road, 1.8 on the other and 1.3 to 1.4
/// off the road. Water clings to clay first and holds the grains together from
/// about 1.8 % on, for a soil with a tenth of clay (Fecan and others 1999). The
/// fall above that is from a watered haul road (Midwest Research Institute 1998,
/// table 4-18).
pub(crate) fn dust_kg_per_m(silt: f64, water: f64, speed: f64, kg: f64) -> f64 {
    let fast = 10. * (speed / 10.).powf(1.13);
    let dry = 1. / (1. + (water.max(0.) / 0.019).powf(2.5));
    2.9e-8 * (silt / 0.055) * kg * fast * dry
}

/// Share of what lugs cut out that they fling away at this slip speed in m/s.
/// The rest slides off them behind the tyre and stays on the ground.
///
/// Ground that rubber drags along keeps up with it at the rubber and less with
/// depth, losing the same part of its speed in each layer. The part faster than
/// a fixed speed then grows with the logarithm of the slip speed. No test gives the
/// share under a spinning wheel. Fine ground flows back around a lug, so its share
/// grows less and stops early. A larger one digs in the truck of `drive_bench` faster
/// than drivers find, while stones that fly farther change neither its grip nor its hole.
/// Stones of a wheel that only rolls are another matter, see [`RoostParams::squeezed_kg_per_m`].
fn flung(slip: f64, drag_only: f64) -> [f64; 4] {
    let grows = (slip / drag_only).ln().max(0.);
    let fine = (0.12 * grows).min(0.15);
    [(0.15 * grows).min(0.6), fine, fine, fine]
}

/// What leaves a tread within this time in s flies as one lump, however short
/// the steps are. Its pieces leave one after the other, so that nobody sees
/// where one lump ends.
const LUMP_S: f64 = 1. / 60.;
/// A wheel that stirs up less than this in kg/s leaves no dust to be seen, while
/// a puff of it costs as much as any.
pub(super) const TRACE: f64 = 1e-7;

/// Stones that a wheel flings, by loose volume in m³.
#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
struct Stones {
    /// What it would have flung by now if stones came as a powder.
    owed: f64,
    /// How much of that comes together before some fly. The amounts of a chance
    /// that is the same for every kg.
    waits: Option<f64>,
    drawn: u32,
}

impl Stones {
    /// What flies out of `here`, if `due` of that does on average.
    /// `dice` tells those of one wheel and kind from all others.
    fn fling(&mut self, dice: usize, due: f64, here: f64, handful_kg: f64) -> f64 {
        self.owed += due;
        let waits = *self.waits.get_or_insert_with(|| {
            self.drawn += 1;
            let part = 0.5 - 0.5 * throw_of_dice(self.drawn, 60 + dice as u32);
            -part.ln() * handful_kg / BULK_DENSITY[0]
        });
        if self.owed < waits {
            return 0.;
        }
        let gone = self.owed.min(here);
        self.owed -= gone;
        if self.owed <= 0. {
            self.waits = None;
        }
        gone
    }
}

/// What the lugs of one wheel hold until the next lump is full.
#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Load {
    /// Loose volumes in m³ and the first moment of their moisture.
    soil: [f64; 4],
    wet: f64,
    /// Snow in kg and m³, and the first moments of its temperature, bonds and grains.
    snow: [f64; 5],
    /// Volume in m³ of everything cut, flung or not.
    cut: f64,
}

#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Scoop {
    load: Load,
    /// Seconds since the last lump left, and how much of the next one is there.
    since: f64,
    full: f64,
    /// Share of each mineral the wheel flings away as it turns now. Snow goes
    /// with the fine ones.
    share: [f64; 4],
    stones: Stones,
    squeezed: Stones,
    /// What it has flung since dust was last raised under it, m³.
    dug: f64,
    /// Share of the fines it has blown out of the ground it works on.
    spent: f64,
}

impl Scoop {
    pub fn soil(&self) -> [f64; 4] {
        self.load.soil
    }
    pub fn snow_kg(&self) -> f64 {
        self.load.snow[0]
    }
    /// Turn on by `dt` seconds with the tread at `speed`, and let go of the lump
    /// that is full, or of all there is once the wheel flings nothing any more.
    /// Returns it with the time over which it left.
    fn turn(&mut self, dt: f64, speed: f64, share: [f64; 4], lump_m: f64) -> Option<(Load, f64)> {
        self.share = share;
        self.since += dt;
        self.full += dt * (1. / LUMP_S).min(speed / lump_m);
        let flings = share != [0.; 4];
        if flings && self.full < 1. - 1e-9 {
            return None;
        }
        self.full = if flings { (self.full - 1.).max(0.) } else { 0. };
        let lump = std::mem::take(&mut self.load);
        let over = std::mem::take(&mut self.since);
        (lump.cut > 0.).then_some((lump, over))
    }
}

/// Of ground whose fines are gone but for `1 - spent`, a wheel blows out `uses`
/// and drives onto `new`, both as shares of what lies under it. Returns what is
/// spent then and what it has blown out, as if both went on side by side.
fn blow_out(spent: f64, new: f64, uses: f64) -> [f64; 2] {
    let all = new + uses;
    if all <= 0. {
        return [spent, 0.];
    }
    let (ends, gone) = (uses / all, -(-all).exp_m1());
    let over = spent - ends;
    [
        ends + over * (1. - gone),
        uses * (1. - ends - over * gone / all),
    ]
}

/// Debris side effects deferred by a parallel vehicle worker and replayed in
/// exact vehicle and wheel order so RNG seeds and particle IDs match serial.
pub(super) enum DeferredDebris {
    Wake {
        first: usize,
        wake: haze::Wake,
    },
    WheelSeed,
    Dust {
        emission_offset: f64,
        puff: Puff,
        kg: f64,
        parts: [[f64; 4]; 3],
    },
    Squeeze {
        emission_offset: f64,
        chart: Location,
        point: [f64; 3],
        width: f64,
        length: f64,
        axle: [f64; 3],
        up: [f64; 3],
        ahead: [f64; 3],
        volume: f64,
        moisture: f64,
        height_neg: f64,
        height_pos: f64,
    },
    Lump {
        emission_offset: f64,
        chart: Location,
        wheel: usize,
        place: [f64; 3],
        speed: [f64; 3],
        load: Load,
        left: Leaves,
        extent: [f64; 2],
        area: f64,
        omega_through: f64,
        radius: f64,
        axle: [f64; 3],
        tangent: [f64; 3],
    },
    Splash {
        emission_offset: f64,
        origin: Location,
        drop: Spray,
    },
    Launch {
        emission_offset: f64,
        origin: Location,
        water: Spray,
        sheet: Sheet,
    },
    Tear {
        emission_offset: f64,
        origin: Location,
        lump: Grain,
        tread: TreadRelease,
        area: f64,
    },
    ShedSnow {
        emission_offset: f64,
        origin: Location,
        cargo: Cargo,
    },
    ResetOffset,
}

impl Debris {
    #[inline]
    fn scoop_slot(&self, wheel: usize) -> Option<usize> {
        wheel.checked_sub(self.scoop_offset)
    }

    /// Take the flung share of the soil in m³ and the snow that a wheel has
    /// cut out of the ground, to throw it when enough has come together.
    /// Returns what stays on the ground, which is all of it under a slow wheel.
    pub(crate) fn scoop(
        &mut self,
        wheel: Option<usize>,
        soil: [f64; 4],
        moisture: f64,
        snow: Cargo,
    ) -> ([f64; 4], Cargo) {
        let handful = self.roost.handful_kg;
        let offset = self.scoop_offset;
        let Some((wheel, s)) = wheel
            .and_then(|w| Some((w, self.scoops.get_mut(w.checked_sub(offset)?)?)))
            .filter(|(_, s)| s.share[3] > 0.)
        else {
            return (soil, snow);
        };
        let mut gone: [f64; 4] = std::array::from_fn(|k| s.share[k] * soil[k]);
        if soil[0] > 0. {
            gone[0] = s.stones.fling(wheel, gone[0], soil[0], handful);
        }
        let powder = s.share[3];
        s.dug += gone.iter().sum::<f64>();
        let s = &mut s.load;
        for (sum, v) in s.soil.iter_mut().zip(gone) {
            *sum += v;
        }
        s.wet += moisture * gone.iter().sum::<f64>();
        s.cut += soil.iter().sum::<f64>();
        if snow.snow_kg > 0. {
            let kg = snow.snow_kg;
            let volume = kg / snow.snow_density;
            let [bond, grain] = [snow.snow_bond, snow.snow_grain].map(|v| kg * v);
            let parts = [kg, volume, kg * snow.snow_temperature, bond, grain];
            for (sum, v) in s.snow.iter_mut().zip(parts) {
                *sum += powder * v;
            }
            s.cut += volume;
        }
        (
            std::array::from_fn(|k| soil[k] - gone[k]),
            Cargo {
                snow_kg: snow.snow_kg * (1. - powder),
                ..snow
            },
        )
    }

    /// Throw what the wheels hold and raise their dust over a step of `dt`
    /// seconds whose middle is `now` seconds into the tick. The tyre has passed
    /// on the momentum of the thrown ground in its contact impulse already.
    pub(crate) fn raise(
        &mut self,
        map: &mut Atlas,
        truck: &oxel_vehicle::Vehicle,
        chart: Location,
        [now, dt]: [f64; 2],
        trace: &mut crate::Diagnostics,
    ) {
        let fastest = truck
            .wheels
            .iter()
            .map(|w| norm(w.velocity).max((w.omega * w.mount.tyre.radius).abs()));
        let wake = self.wakes.entry(truck.first).or_default();
        wake.roll(dt * fastest.fold(0., f64::max));
        wake.speed = norm(truck.velocity);
        let wake = *wake;
        if let Some(log) = &mut self.defer {
            log.push(DeferredDebris::Wake {
                first: truck.first,
                wake,
            });
        }
        let count = (truck.first + truck.wheels.len()).saturating_sub(self.scoop_offset);
        if self.scoops.len() < count {
            self.scoops.resize(count, Scoop::default());
        }
        let roost = self.roost;
        for (i, w) in (truck.first..).zip(&truck.wheels) {
            let radius = w.mount.tyre.radius;
            self.emission_offset = now;
            let axle = rotate(w.orientation, [1., 0., 0.]);
            let surface_up = if w.grounded { w.normal } else { [0., 1., 0.] };
            let surface_ahead = cross(axle, surface_up);
            let launch_up = if w.grounded {
                // Project gravity vertical into the wheel plane so rear exit angles
                // stay relative to horizontal rather than tilting skyward in a dug pit
                // or downward under suspension squat on a hill.
                let proj = sub([0., 1., 0.], scale(axle, axle[1]));
                let len = norm(proj);
                if len > 1e-6 {
                    scale(proj, 1. / len)
                } else {
                    [0., 1., 0.]
                }
            } else {
                [0., 1., 0.]
            };
            let launch_ahead = cross(axle, launch_up);
            // Measured from the contact toward the side that lifts off.
            let way = -w.omega.signum();
            let rim_in = |up: [f64; 3], ahead: [f64; 3], angle: f64| {
                let (s, c) = angle.sin_cos();
                let arm = add(scale(up, -c * radius), scale(ahead, way * s * radius));
                (arm, add(w.velocity, cross(scale(axle, w.omega), arm)))
            };
            // Contact slip and rolling kinematics stay in the surface frame so pure
            // rolling on a grade produces zero apparent slip.
            let contact_rim = |angle: f64| rim_in(surface_up, surface_ahead, angle);
            let launch_rim = |angle: f64| rim_in(launch_up, launch_ahead, angle);
            let sweep = contact_rim(0.).1;
            let slip = norm(sub(sweep, scale(surface_up, dot(sweep, surface_up))));
            let travel = norm(w.velocity).max((w.omega * radius).abs());
            let seed = if let Some(log) = &mut self.defer {
                log.push(DeferredDebris::WheelSeed);
                0
            } else {
                self.number()
            };
            // A wheel that only drops or bounces raises nothing.
            let along = norm(sub(
                w.velocity,
                scale(surface_up, dot(w.velocity, surface_up)),
            ));
            let rolls = along.max((w.omega * radius).abs());
            if w.grounded && w.normal_load > 0. && rolls > 1. {
                let burst = wake.burst((i & 1) as u32);
                // The air behind the tyre follows it part of the way.
                let lee = add(w.position, contact_rim(roost.lee_rad).0);
                let share = slip / rolls.max(slip);
                let spin = sub(contact_rim(roost.leaves_rad).1, w.velocity);
                let flung = scale(spin, share * roost.leaves_share);
                let drags = add(scale(w.velocity, 0.35), scale(surface_up, 0.6));
                let puff = Puff {
                    velocity: add(drags, flung),
                    stir: norm(w.velocity),
                    ride: wake.ride(),
                    ..Puff::new(chart, lee, [0.; 3], seed)
                };
                let fanned = puff.blown(0., share * share * roost.lug_m * w.width);
                self.dust_from(map, dt, (i, w), rolls, burst, fanned);
                let side = if i & 1 == 0 { -1. } else { 1. };
                if self.defer.is_some() {
                    // Wave slices are verified snow-free, but the real `seed` is only
                    // drawn at replay time. Probe every cell reachable across the full
                    // `throw_of_dice ∈ [-1, 1]` powder sample box so a wheel beside an
                    // omitted or snowy tile always rolls back to serial execution.
                    let mut lo = [i128::MAX; 2];
                    let mut hi = [i128::MIN; 2];
                    for across in [-0.5, 0.5] {
                        for along in [-0.5, 0.5] {
                            let off = scale(axle, side * w.width * (0.5 + 4. * across));
                            let back = scale(w.velocity, dt * along);
                            let c = chart.translated(add(w.point, add(off, back))).cell;
                            lo[0] = lo[0].min(c[0]);
                            lo[1] = lo[1].min(c[1]);
                            hi[0] = hi[0].max(c[0]);
                            hi[1] = hi[1].max(c[1]);
                        }
                    }
                    if hi[0] - lo[0] > 32 || hi[1] - lo[1] > 32 {
                        map.note_outside();
                    } else {
                        'probe: for cz in lo[1]..=hi[1] {
                            for cx in lo[0]..=hi[0] {
                                let Some((t, k)) = map.index([cx, cz]) else {
                                    map.note_outside();
                                    break 'probe;
                                };
                                if map.patches[t].data[k].env.snow_swe > 0. {
                                    map.note_outside();
                                    break 'probe;
                                }
                            }
                        }
                    }
                } else {
                    // From under the truck to as far outside the wheel.
                    let [across, along] = [7, 8].map(|k| 0.5 * throw_of_dice(seed, k));
                    let off = scale(axle, side * w.width * (0.5 + 4. * across));
                    let back = scale(w.velocity, dt * along);
                    let there = chart.translated(add(w.point, add(off, back)));
                    self.powder_from(
                        map,
                        dt,
                        there,
                        [norm(w.velocity), rolls, slip],
                        burst,
                        fanned,
                    );
                }
            }
            if w.grounded {
                let rolled = (w.omega * radius)
                    .abs()
                    .min(dot(w.velocity, surface_ahead).abs());
                self.squeeze(
                    map,
                    chart,
                    (i, w),
                    [axle, surface_up, surface_ahead],
                    rolled * dt,
                    trace,
                );
            }
            // Where the tyre clears the ground behind the contact. Deep sinkage lies
            // ahead of bottom dead center; the rear exit stays low.
            let edge = (0.5 * w.length / radius)
                .clamp(0.05, roost.rear_exit_sin)
                .asin();
            let mut angle = edge;
            for _ in 0..7 {
                let p = chart.translated(add(w.position, launch_rim(angle).0));
                if p.local[1] > map.height(p) || angle > roost.clearance_max {
                    break;
                }
                angle += roost.clearance_step;
            }
            let (arm, speed) = launch_rim(angle);
            // The ground lay still and is not glued to the tread. The back of a lug
            // pushes it along its own normal, which is the way the tread goes, and
            // no faster than the lug comes at it. So a wheel that rolls lifts the
            // ground as little as it drags it.
            let tangent = scale(cross(axle, arm), 1. / radius);
            let raw_speed = scale(tangent, dot(speed, tangent));
            // Past the unburied rear-exit angle `edge`, the lugs push through piled
            // loose soil, which brakes the emerging lump over a few clod diameters.
            let buried = (angle - edge).max(0.);
            let through = (-buried * radius / roost.plow_drag_m).exp();
            let speed = scale(raw_speed, through);
            let clears = speed[1] > (2. * G * roost.lug_m).sqrt();
            let share = if clears {
                flung(slip, roost.drag_only_mps)
            } else {
                [0.; 4]
            };
            let Some(slot) = self.scoop_slot(i) else {
                continue;
            };
            let Some((load, over)) = self.scoops[slot].turn(dt, travel, share, roost.lump_m) else {
                continue;
            };
            // Half of it left before this moment and half after it.
            self.emission_offset = now - 0.5 * over;
            let place = add(add(w.position, arm), scale(w.velocity, -0.5 * over));
            let left = Leaves {
                over,
                hub: w.velocity,
            };
            let extent = [(travel * over).max(roost.lump_m), w.width];
            let volume: f64 = load.soil.iter().sum();
            let flown = (volume + load.snow[1]) / load.cut.max(f64::MIN_POSITIVE);
            let area = flown * w.width * w.length.max(0.1);
            if let Some(log) = &mut self.defer {
                log.push(DeferredDebris::Lump {
                    emission_offset: self.emission_offset,
                    chart,
                    wheel: i,
                    place,
                    speed,
                    load,
                    left,
                    extent,
                    area,
                    omega_through: w.omega * through,
                    radius,
                    axle,
                    tangent,
                });
                continue;
            }
            let spread = roost.launch_spread * throw_of_dice(seed, 5);
            let packed = scale(speed, roost.launch_speed + spread);
            // Part of the contact flies as whole chunks, not all of it as a
            // film.
            if volume > 0. {
                let tread = TreadRelease {
                    omega: w.omega * through,
                    radius,
                    extent,
                    axle,
                    tangent,
                    stress_pa: 0.,
                };
                // Loose stones slip against rubber. Even in a mixed load
                // they do not turn with the tread like a packed clod.
                let [gravel, sand, dirt, mud] = load.soil;
                let loose = TreadRelease { omega: 0., ..tread };
                for (soil, velocity, release) in [
                    (
                        [gravel, 0., 0., 0.],
                        scale(packed, roost.stone_launch_speed / roost.launch_speed),
                        loose,
                    ),
                    ([0., sand, dirt, mud], packed, tread),
                ] {
                    let bulk: f64 = soil.iter().sum();
                    if bulk <= 0. {
                        continue;
                    }
                    let mut lump = Grain::new(place, velocity, soil);
                    lump.moisture = load.wet / volume;
                    self.aloft.flung_kg[0] += lump.mass();
                    trace.thrown_ns = add(trace.thrown_ns, scale(lump.velocity, lump.mass()));
                    self.burst(
                        chart,
                        lump,
                        release,
                        area * (bulk / volume),
                        Self::LETS_GO,
                        left,
                    );
                }
            }
            let [kg, bulk, heat, bond, grain] = load.snow;
            if kg > 0. {
                self.aloft.flung_kg[1] += kg;
                trace.thrown_ns = add(trace.thrown_ns, scale(packed, kg));
                self.shed_snow_from(
                    chart,
                    Cargo {
                        wheel: i,
                        point: place,
                        velocity: packed,
                        snow_kg: kg,
                        snow_density: kg / bulk,
                        snow_temperature: heat / kg,
                        snow_bond: bond / kg,
                        snow_grain: grain / kg,
                        source_omega: w.omega * through,
                        source_radius: radius,
                        source_extent: extent,
                        source_axle: axle,
                        source_tangent: tangent,
                        source_area: area,
                        ..Default::default()
                    },
                    left,
                );
            }
        }
        self.emission_offset = 0.;
        if let Some(log) = &mut self.defer {
            log.push(DeferredDebris::ResetOffset);
        }
    }

    /// Stones that go off to the sides of a wheel while it rolls this many metres.
    fn squeeze(
        &mut self,
        map: &mut Atlas,
        chart: Location,
        (wheel, w): (usize, &oxel_vehicle::Wheel),
        [axle, up, ahead]: [[f64; 3]; 3],
        rolled: f64,
        trace: &mut crate::Diagnostics,
    ) {
        let Some((t, k)) = map.index(chart.translated(w.point).cell) else {
            return;
        };
        let tile = &mut map.patches[t];
        let area = tile.area();
        let cell = &mut tile.data[k];
        let roost = self.roost;
        let covered = cell.env.snow_depth > 0.004 || cell.env.water.depth > roost.lug_m;
        let loose = cell.layer.soil;
        if covered || loose[0] <= 0. {
            return;
        }
        let share = loose[0] / loose.iter().sum::<f64>();
        let due = share * rolled * roost.squeezed_kg_per_m / BULK_DENSITY[0];
        let Some(slot) = self.scoop_slot(wheel) else {
            return;
        };
        let volume =
            self.scoops[slot]
                .squeezed
                .fling(4 + wheel, due, loose[0] * area, roost.handful_kg);
        if volume <= 0. {
            return;
        }
        cell.layer.lose([volume / area, 0., 0., 0.]);
        let moisture = cell.layer.moisture;
        cell.sync();
        tile.strew(map.serial, k);

        if self.defer.is_some() {
            let side_height = |sign: f64| {
                let out = scale(axle, sign);
                let at = add(w.point, scale(out, 0.5 * w.width + roost.lug_m));
                map.height(chart.translated(at))
            };
            let height_neg = side_height(-1.);
            let height_pos = side_height(1.);
            if let Some(log) = &mut self.defer {
                log.push(DeferredDebris::Squeeze {
                    emission_offset: self.emission_offset,
                    chart,
                    point: w.point,
                    width: w.width,
                    length: w.length,
                    axle,
                    up,
                    ahead,
                    volume,
                    moisture,
                    height_neg,
                    height_pos,
                });
            }
            return;
        }

        let seed = self.number();
        let chance = |k: u32| 0.5 - 0.5 * throw_of_dice(seed, k);
        let speed = roost.squeezed_mps * (-2. * chance(1).ln()).sqrt();
        let out = scale(axle, if chance(2) < 0.5 { -1. } else { 1. });
        let [rises, turns] = [30. + 45. * chance(3), 100. * chance(4) - 50.].map(f64::to_radians);
        let level = add(scale(out, turns.cos()), scale(ahead, turns.sin()));
        let velocity = scale(
            add(scale(level, rises.cos()), scale(up, rises.sin())),
            speed,
        );
        // Just beside the rubber and above the ground there.
        let mut at = add(w.point, scale(out, 0.5 * w.width + roost.lug_m));
        let there = chart.translated(at);
        at[1] += (map.height(there) + roost.lug_m - there.local[1]).max(0.);
        let mut lump = Grain::new(at, velocity, [volume, 0., 0., 0.]);
        lump.moisture = moisture;
        self.aloft.flung_kg[0] += lump.mass();
        trace.thrown_ns = add(trace.thrown_ns, scale(velocity, lump.mass()));
        let extent = [w.length.max(0.1), roost.lug_m];
        let edge = TreadRelease {
            extent,
            axle,
            tangent: ahead,
            ..Default::default()
        };
        self.burst(
            chart,
            lump,
            edge,
            volume / roost.lug_m,
            Self::LETS_GO,
            Leaves::default(),
        );
    }

    fn dust_from(
        &mut self,
        map: &mut Atlas,
        dt: f64,
        (wheel, w): (usize, &oxel_vehicle::Wheel),
        travel: f64,
        burst: f64,
        puff: Puff,
    ) {
        let Some(slot) = self.scoop_slot(wheel) else {
            return;
        };
        let at = puff.origin.translated(w.point);
        let [long, dug] = [
            w.length.max(0.1),
            std::mem::take(&mut self.scoops[slot].dug),
        ];
        let worked = long * w.width * self.roost.lug_m;
        // New ground comes in as the wheel moves on and as it digs down.
        let new = norm(w.velocity) * dt / long + dug / worked;
        let spent = self.scoops[slot].spent;
        self.scoops[slot].spent *= (-new).exp();
        let Some((t, k)) = map.index(at.cell) else {
            return;
        };
        let tile = &mut map.patches[t];
        let area = tile.area();
        let cell = &mut tile.data[k];
        if cell.env.snow_depth > 0.004 || cell.env.water.depth > 0. {
            return;
        }
        let mass = cell.layer.mass_per_area() * area;
        let fines = cell.layer.soil;
        let stock: f64 = (0..4)
            .map(|n| fines[n] * BULK_DENSITY[n] * SILT[n])
            .sum::<f64>()
            * area;
        if stock <= 0. {
            return;
        }
        // Pore water by dry mass, from the share of the pores it fills.
        let bulk = cell.layer.mass_per_area() / cell.layer.depth();
        let water = cell.layer.moisture * 1000. * (1. / bulk - 1. / 2650.).max(0.);
        let road = dust_kg_per_m(stock / mass, water, travel, w.normal_load / G) * travel * dt;
        // Lugs that work the same ground again find fewer fines in it.
        let fines_kg = (worked * bulk * stock / mass).min(stock);
        let all: f64 = DUST.iter().map(|d| d.1).sum();
        let [then, blown] = blow_out(spent, new, all * burst * road / fines_kg);
        self.scoops[slot].spent = then;
        let kg = (blown * fines_kg).min(0.5 * stock) / all;
        if kg <= TRACE * dt {
            return;
        }
        let part = |share: f64| -> [f64; 4] {
            std::array::from_fn(|n| fines[n] * SILT[n] * area * (share * kg / stock))
        };
        cell.layer.lose(part(all).map(|v| v / area));
        cell.sync();
        tile.strew(map.serial, k);
        if let Some(log) = &mut self.defer {
            log.push(DeferredDebris::Dust {
                emission_offset: self.emission_offset,
                puff,
                kg,
                parts: DUST.map(|(_, share)| part(share)),
            });
            return;
        }
        self.aloft.hazed_kg[0] += all * kg;
        for (diameter, share) in DUST {
            let (id, minerals) = (self.number(), part(share));
            let puff = Puff {
                id,
                diameter,
                minerals,
                ..puff
            };
            self.haze.add(puff, self.emission_offset);
        }
    }

    /// Replay deferred worker debris events in exact serial order.
    pub(super) fn replay_deferred(
        &mut self,
        events: Vec<DeferredDebris>,
        trace: &mut crate::Diagnostics,
    ) {
        let roost = self.roost;
        let mut current_seed = 0u32;
        for event in events {
            match event {
                DeferredDebris::Wake { first, wake } => {
                    self.wakes.insert(first, wake);
                }
                DeferredDebris::WheelSeed => {
                    current_seed = self.number();
                }
                DeferredDebris::Dust {
                    emission_offset,
                    puff,
                    kg,
                    parts,
                } => {
                    self.emission_offset = emission_offset;
                    let all: f64 = DUST.iter().map(|d| d.1).sum();
                    self.aloft.hazed_kg[0] += all * kg;
                    for ((diameter, _), minerals) in DUST.into_iter().zip(parts) {
                        let id = self.number();
                        let puff = Puff {
                            id,
                            diameter,
                            minerals,
                            ..puff
                        };
                        self.haze.add(puff, self.emission_offset);
                    }
                }
                DeferredDebris::Squeeze {
                    emission_offset,
                    chart,
                    point,
                    width,
                    length,
                    axle,
                    up,
                    ahead,
                    volume,
                    moisture,
                    height_neg,
                    height_pos,
                } => {
                    self.emission_offset = emission_offset;
                    let seed = self.number();
                    let chance = |k: u32| 0.5 - 0.5 * throw_of_dice(seed, k);
                    let speed = roost.squeezed_mps * (-2. * chance(1).ln()).sqrt();
                    let neg = chance(2) < 0.5;
                    let out = scale(axle, if neg { -1. } else { 1. });
                    let [rises, turns] =
                        [30. + 45. * chance(3), 100. * chance(4) - 50.].map(f64::to_radians);
                    let level = add(scale(out, turns.cos()), scale(ahead, turns.sin()));
                    let velocity = scale(
                        add(scale(level, rises.cos()), scale(up, rises.sin())),
                        speed,
                    );
                    let mut at = add(point, scale(out, 0.5 * width + roost.lug_m));
                    let there = chart.translated(at);
                    let ground_y = if neg { height_neg } else { height_pos };
                    at[1] += (ground_y + roost.lug_m - there.local[1]).max(0.);
                    let mut lump = Grain::new(at, velocity, [volume, 0., 0., 0.]);
                    lump.moisture = moisture;
                    self.aloft.flung_kg[0] += lump.mass();
                    trace.thrown_ns = add(trace.thrown_ns, scale(velocity, lump.mass()));
                    let extent = [length.max(0.1), roost.lug_m];
                    let edge = TreadRelease {
                        extent,
                        axle,
                        tangent: ahead,
                        ..Default::default()
                    };
                    self.burst(
                        chart,
                        lump,
                        edge,
                        volume / roost.lug_m,
                        Self::LETS_GO,
                        Leaves::default(),
                    );
                }
                DeferredDebris::Lump {
                    emission_offset,
                    chart,
                    wheel,
                    place,
                    speed,
                    load,
                    left,
                    extent,
                    area,
                    omega_through,
                    radius,
                    axle,
                    tangent,
                } => {
                    self.emission_offset = emission_offset;
                    let volume: f64 = load.soil.iter().sum();
                    let spread = roost.launch_spread * throw_of_dice(current_seed, 5);
                    let packed = scale(speed, roost.launch_speed + spread);
                    if volume > 0. {
                        let tread = TreadRelease {
                            omega: omega_through,
                            radius,
                            extent,
                            axle,
                            tangent,
                            stress_pa: 0.,
                        };
                        let [gravel, sand, dirt, mud] = load.soil;
                        let loose = TreadRelease { omega: 0., ..tread };
                        for (soil, velocity, release) in [
                            (
                                [gravel, 0., 0., 0.],
                                scale(packed, roost.stone_launch_speed / roost.launch_speed),
                                loose,
                            ),
                            ([0., sand, dirt, mud], packed, tread),
                        ] {
                            let bulk: f64 = soil.iter().sum();
                            if bulk <= 0. {
                                continue;
                            }
                            let mut lump = Grain::new(place, velocity, soil);
                            lump.moisture = load.wet / volume;
                            self.aloft.flung_kg[0] += lump.mass();
                            trace.thrown_ns =
                                add(trace.thrown_ns, scale(lump.velocity, lump.mass()));
                            self.burst(
                                chart,
                                lump,
                                release,
                                area * (bulk / volume),
                                Self::LETS_GO,
                                left,
                            );
                        }
                    }
                    let [kg, bulk, heat, bond, grain] = load.snow;
                    if kg > 0. {
                        self.aloft.flung_kg[1] += kg;
                        trace.thrown_ns = add(trace.thrown_ns, scale(packed, kg));
                        self.shed_snow_from(
                            chart,
                            Cargo {
                                wheel,
                                point: place,
                                velocity: packed,
                                snow_kg: kg,
                                snow_density: kg / bulk,
                                snow_temperature: heat / kg,
                                snow_bond: bond / kg,
                                snow_grain: grain / kg,
                                source_omega: omega_through,
                                source_radius: radius,
                                source_extent: extent,
                                source_axle: axle,
                                source_tangent: tangent,
                                source_area: area,
                                ..Default::default()
                            },
                            left,
                        );
                    }
                }
                DeferredDebris::Splash {
                    emission_offset,
                    origin,
                    drop,
                } => {
                    self.emission_offset = emission_offset;
                    self.splash(origin, drop);
                }
                DeferredDebris::Launch {
                    emission_offset,
                    origin,
                    water,
                    sheet,
                } => {
                    self.emission_offset = emission_offset;
                    self.launch(origin, water, sheet);
                }
                DeferredDebris::Tear {
                    emission_offset,
                    origin,
                    lump,
                    tread,
                    area,
                } => {
                    self.emission_offset = emission_offset;
                    self.tear(origin, lump, tread, area);
                }
                DeferredDebris::ShedSnow {
                    emission_offset,
                    origin,
                    cargo,
                } => {
                    self.emission_offset = emission_offset;
                    self.shed_snow(origin, cargo);
                }
                DeferredDebris::ResetOffset => {
                    self.emission_offset = 0.;
                }
            }
        }
    }
}
