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

/// Sweeping slower than this only smears the ground, m/s.
const DRAG_ONLY: f64 = 0.5;
/// Lugs that would lift the ground by less than this push it aside, m.
pub(super) const LUG_M: f64 = 0.02;
/// Diameters of road dust in m and how much of each a wheel raises for every
/// kg below 30 µm. 31 % of that is below 10 µm and 3 % below 2.5 (AP-42, table
/// 13.2.2-2). Each diameter is the one that gives its class the right surface,
/// if every size in it holds as much matter. The coarse grains are an estimate:
/// they fall within some metres of the truck and samplers beside a road miss
/// them.
pub(crate) const DUST: [(f64, f64); 3] = [(3.8e-6, 0.31), (1.65e-5, 0.69), (5.2e-5, 0.5)];
/// Dust comes out from under the tyre behind it, this far around the rim from
/// the contact in radians.
const LEE: f64 = 0.9;
/// Ground that lugs throw leaves the tyre this far around, in radians, which is
/// 29 degrees up, with this share of their speed.
const LEAVES: (f64, f64) = (0.5, 0.85);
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
/// Stones of a wheel that only rolls are another matter, see [`SQUEEZED_KG_PER_M`].
fn flung(slip: f64) -> [f64; 4] {
    let grows = (slip / DRAG_ONLY).ln().max(0.);
    let fine = (0.12 * grows).min(0.15);
    [(0.15 * grows).min(0.6), fine, fine, fine]
}

/// A rolling tyre squeezes stones out from under its edges, however little it slips. They
/// go off to the side, and how fast has nothing to do with how fast it rolls: of a thousand
/// that rose over 75 mm beside a tyre at 11 to 18 m/s, nine in ten were slower than 2.5 m/s
/// and most within 40° of the axle (Bless and others 1983, section VIII B). Two chances
/// alike with this deviation in m/s give that, if they go up at 30 to 75 degrees and up to
/// 50 off the axle.
const SQUEEZED_MPS: f64 = 0.9;
/// Mass in kg of them for every metre that a wheel rolls on nothing but stones. Four wheels
/// make the 1 to 3 g of gravel per metre that roads lose to a rolling car (Paige-Green
/// 1989, Indiana 1960).
const SQUEEZED_KG_PER_M: f64 = 5e-4;

/// A rolling tyre flings a stone now and then and not a trace all the time.
/// About this much in kg comes together first.
const HANDFUL_KG: f64 = 0.002;
/// What leaves a tread within this time in s flies as one lump, however short
/// the steps are. Its pieces leave one after the other, so that nobody sees
/// where one lump ends. A slow wheel waits until this much of its tread in m has
/// gone by.
const LUMP_S: f64 = 1. / 60.;
const LUMP_M: f64 = 0.02;
/// A wheel that stirs up less than this in kg/s leaves no dust to be seen, while
/// a puff of it costs as much as any.
pub(super) const TRACE: f64 = 1e-7;

/// Stones that a wheel flings, by loose volume in m³.
#[derive(Clone, Copy, Default)]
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
    fn fling(&mut self, dice: usize, due: f64, here: f64) -> f64 {
        self.owed += due;
        let waits = *self.waits.get_or_insert_with(|| {
            self.drawn += 1;
            let part = 0.5 - 0.5 * throw_of_dice(self.drawn, 60 + dice as u32);
            -part.ln() * HANDFUL_KG / BULK_DENSITY[0]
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
#[derive(Clone, Copy, Default)]
struct Load {
    /// Loose volumes in m³ and the first moment of their moisture.
    soil: [f64; 4],
    wet: f64,
    /// Snow in kg and m³, and the first moments of its temperature, bonds and grains.
    snow: [f64; 5],
    /// Volume in m³ of everything cut, flung or not.
    cut: f64,
}

#[derive(Clone, Copy, Default)]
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
    fn turn(&mut self, dt: f64, speed: f64, share: [f64; 4]) -> Option<(Load, f64)> {
        self.share = share;
        self.since += dt;
        self.full += dt * (1. / LUMP_S).min(speed / LUMP_M);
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

impl Debris {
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
        let Some((wheel, s)) = wheel
            .and_then(|w| Some((w, self.scoops.get_mut(w)?)))
            .filter(|(_, s)| s.share[3] > 0.)
        else {
            return (soil, snow);
        };
        let mut gone: [f64; 4] = std::array::from_fn(|k| s.share[k] * soil[k]);
        if soil[0] > 0. {
            gone[0] = s.stones.fling(wheel, gone[0], soil[0]);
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
        let count = truck.first + truck.wheels.len();
        if self.scoops.len() < count {
            self.scoops.resize(count, Scoop::default());
        }
        for (i, w) in (truck.first..).zip(&truck.wheels) {
            let radius = w.mount.tyre.radius;
            self.emission_offset = now;
            let axle = rotate(w.orientation, [1., 0., 0.]);
            let up = if w.grounded { w.normal } else { [0., 1., 0.] };
            let ahead = cross(axle, up);
            // Measured from the contact toward the side that lifts off.
            let way = -w.omega.signum();
            let rim = |angle: f64| {
                let (s, c) = angle.sin_cos();
                let arm = add(scale(up, -c * radius), scale(ahead, way * s * radius));
                (arm, add(w.velocity, cross(scale(axle, w.omega), arm)))
            };
            let sweep = rim(0.).1;
            let slip = norm(sub(sweep, scale(up, dot(sweep, up))));
            let travel = norm(w.velocity).max((w.omega * radius).abs());
            let seed = self.number();
            // A wheel that only drops or bounces raises nothing.
            let along = norm(sub(w.velocity, scale(up, dot(w.velocity, up))));
            let rolls = along.max((w.omega * radius).abs());
            if w.grounded && w.normal_load > 0. && rolls > 1. {
                let burst = wake.burst((i & 1) as u32);
                // The air behind the tyre follows it part of the way.
                let lee = add(w.position, rim(LEE).0);
                let share = slip / rolls.max(slip);
                let spin = sub(rim(LEAVES.0).1, w.velocity);
                let flung = scale(spin, share * LEAVES.1);
                let drags = add(scale(w.velocity, 0.35), scale(up, 0.6));
                let puff = Puff {
                    velocity: add(drags, flung),
                    stir: norm(w.velocity),
                    ride: wake.ride(),
                    ..Puff::new(chart, lee, [0.; 3], seed)
                };
                let fanned = puff.blown(0., share * share * LUG_M * w.width);
                self.dust_from(map, dt, (i, w), rolls, burst, fanned);
                let side = if i & 1 == 0 { -1. } else { 1. };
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
            if w.grounded {
                let rolled = (w.omega * radius).abs().min(dot(w.velocity, ahead).abs());
                self.squeeze(map, chart, (i, w), [axle, up, ahead], rolled * dt, trace);
            }
            // Where the tyre clears the ground behind the contact.
            let mut angle = (0.5 * w.length / radius).clamp(0.05, 0.9).asin();
            for _ in 0..7 {
                let p = chart.translated(add(w.position, rim(angle).0));
                if p.local[1] > map.height(p) || angle > 1. {
                    break;
                }
                angle += 0.11;
            }
            let (arm, speed) = rim(angle);
            // The ground lay still and is not glued to the tread. The back of a lug
            // pushes it along its own normal, which is the way the tread goes, and
            // no faster than the lug comes at it. So a wheel that rolls lifts the
            // ground as little as it drags it.
            let tangent = scale(cross(axle, arm), 1. / radius);
            let speed = scale(tangent, dot(speed, tangent));
            let clears = speed[1] > (2. * G * LUG_M).sqrt();
            let share = if clears { flung(slip) } else { [0.; 4] };
            let Some((load, over)) = self.scoops[i].turn(dt, travel, share) else {
                continue;
            };
            // Half of it left before this moment and half after it.
            self.emission_offset = now - 0.5 * over;
            let place = add(add(w.position, arm), scale(w.velocity, -0.5 * over));
            let left = Leaves {
                over,
                hub: w.velocity,
            };
            // Ground pressed into the lugs leaves with nine tenths of their
            // speed at most and lags behind when it slides over them.
            let velocity = scale(speed, 0.75 + 0.15 * throw_of_dice(seed, 5));
            let extent = [(travel * over).max(LUMP_M), w.width];
            let volume: f64 = load.soil.iter().sum();
            // Part of the contact flies as whole chunks, not all of it as a
            // film.
            let flown = (volume + load.snow[1]) / load.cut.max(f64::MIN_POSITIVE);
            let area = flown * w.width * w.length.max(0.1);
            if volume > 0. {
                let mass: f64 = load.soil.iter().zip(BULK_DENSITY).map(|(v, d)| v * d).sum();
                self.aloft.flung_kg[0] += mass;
                let mut lump = Grain::new(place, velocity, load.soil);
                lump.moisture = load.wet / volume;
                trace.thrown_ns = add(trace.thrown_ns, scale(velocity, lump.mass()));
                let tread = TreadRelease {
                    omega: w.omega,
                    radius,
                    extent,
                    axle,
                    tangent,
                    stress_pa: 0.,
                };
                self.burst(chart, lump, tread, area, Self::LETS_GO, left);
            }
            let [kg, bulk, heat, bond, grain] = load.snow;
            if kg > 0. {
                self.aloft.flung_kg[1] += kg;
                trace.thrown_ns = add(trace.thrown_ns, scale(velocity, kg));
                self.shed_snow_from(
                    chart,
                    Cargo {
                        wheel: i,
                        point: place,
                        velocity,
                        snow_kg: kg,
                        snow_density: kg / bulk,
                        snow_temperature: heat / kg,
                        snow_bond: bond / kg,
                        snow_grain: grain / kg,
                        source_omega: w.omega,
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
        let covered = cell.env.snow_depth > 0.004 || cell.env.water.depth > LUG_M;
        let loose = cell.layer.soil;
        if covered || loose[0] <= 0. {
            return;
        }
        let share = loose[0] / loose.iter().sum::<f64>();
        let due = share * rolled * SQUEEZED_KG_PER_M / BULK_DENSITY[0];
        let volume = self.scoops[wheel]
            .squeezed
            .fling(4 + wheel, due, loose[0] * area);
        if volume <= 0. {
            return;
        }
        cell.layer.lose([volume / area, 0., 0., 0.]);
        let moisture = cell.layer.moisture;
        cell.sync();
        tile.strew(map.serial, k);

        let seed = self.number();
        let chance = |k: u32| 0.5 - 0.5 * throw_of_dice(seed, k);
        let speed = SQUEEZED_MPS * (-2. * chance(1).ln()).sqrt();
        let out = scale(axle, if chance(2) < 0.5 { -1. } else { 1. });
        let [rises, turns] = [30. + 45. * chance(3), 100. * chance(4) - 50.].map(f64::to_radians);
        let level = add(scale(out, turns.cos()), scale(ahead, turns.sin()));
        let velocity = scale(
            add(scale(level, rises.cos()), scale(up, rises.sin())),
            speed,
        );
        // Just beside the rubber and above the ground there.
        let mut at = add(w.point, scale(out, 0.5 * w.width + LUG_M));
        let there = chart.translated(at);
        at[1] += (map.height(there) + LUG_M - there.local[1]).max(0.);
        let mut lump = Grain::new(at, velocity, [volume, 0., 0., 0.]);
        lump.moisture = moisture;
        self.aloft.flung_kg[0] += lump.mass();
        trace.thrown_ns = add(trace.thrown_ns, scale(velocity, lump.mass()));
        let extent = [w.length.max(0.1), LUG_M];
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
            volume / LUG_M,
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
        let at = puff.origin.translated(w.point);
        let [long, dug] = [
            w.length.max(0.1),
            std::mem::take(&mut self.scoops[wheel].dug),
        ];
        let worked = long * w.width * LUG_M;
        // New ground comes in as the wheel moves on and as it digs down.
        let new = norm(w.velocity) * dt / long + dug / worked;
        let spent = self.scoops[wheel].spent;
        self.scoops[wheel].spent *= (-new).exp();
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
        self.scoops[wheel].spent = then;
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
}
