//! Water a tyre pushes out of its way instead of carrying it.
//!
//! What neither fits under the contact nor in the grooves leaves beside the
//! tyre as two side waves and, for a small part, in front as the bow wave.
//! The side waves run outward over the water beside the track and take it
//! along, until the work of the drag is spent. They leave as rows of sheets,
//! one row per stretch of road, from the crest at the front of the wetted arc
//! to the foot, far out and behind.
use super::tear::{Seam, Sheet, rim_speed};
use super::*;
use oxel_systems::GRAVITY;

/// Share of the water in the way that leaves in the bow wave. The rest leaves
/// in equal halves (Weir and others 1978).
const BOW: f64 = 0.1;
/// Outlet speed of the bow wave over the vehicle speed, chosen from video
/// (Flintsch and others 2014).
const BOW_SPEED: f64 = 0.2;
/// Speed of the crest over that of the wheel, outward and upward. Filmed on
/// aircraft tyres at 12 to 55 m/s: 45 degrees from the front and 19 to 20
/// from the side (Slatter 1968, NASA TP-2718).
const CREST: [f64; 2] = [0.36, 0.36];
/// The foot rises as steeply, since film shows 43 degrees from the front
/// without a spread (Daugherty and Stubbs 1987, NASA TP-2718). That it leaves
/// slower is an assumption. At more than 0.2 the work of the drag could not
/// throw the five times the water in the way that they saw at least.
const FOOT: [f64; 2] = [0.15, 0.15];
/// Upward speed of the crest where the tyre stands deep in the water and its
/// tread meets the surface at a steep angle, and how deep that is, over the
/// radius. The wing beside a pickup at 7 m/s in 20 cm rises to 1.2 to 1.8 m, read
/// by eye from film of a wading test.
const STEEP: f64 = 0.75;
const DEEP: [f64; 2] = [0.12, 0.45];
/// Layer of water over the width of the tyre that leaves as spray where the water
/// is deep. The rest goes round it as a wave. The spray of a strut that stands
/// through the surface drags with 0.24 on the square of its width (Hoerner 1965,
/// Fluid-Dynamic Drag, ch. 10), which pays for this much at the speed of the
/// tyre.
const LAYER: f64 = 0.24;
/// Water in both side waves over that in the way, at most. They estimate 5 to
/// 10 from film at 12 m/s and more.
const MOST: f64 = 10.;
/// Below the first Froude number the water that runs outward from the tyre does not
/// tear up what lies beside it but pushes it along as a wave, above the second it takes
/// all it can. The slowest film with much water has 7, the first is an assumption.
const TEARS: [f64; 2] = [2., 7.];
/// Where the water is as `DEEP` as for `STEEP`, it piles up before the tyre and breaks
/// through in turns. Length of such a surge in m, how much more or less leaves in
/// it, and how much faster or slower. Read by eye from the same film.
const SURGE_M: f64 = 0.3;
const SURGE: [f64; 2] = [0.45, 0.2];
/// Thickness of the crest over the mean.
const TIP: f64 = 0.35;
/// The film left under the contact.
const FILM_M: f64 = 1e-4;
/// Below the first Froude number water flows round the tyre as a wave, above
/// the second all of it separates. The filmed range starts at 5.
const FROUDE: [f64; 2] = [1.5, 5.];

/// Least road between two rows of sheets in m, most rows in a second, and
/// sheets from crest to foot.
const ROW_M: f64 = 0.08;
const ROWS_HZ: f64 = 120.;
pub(super) const LAYERS: usize = 6;
/// Random speed in the splash over its launch speed.
const UNREST: f64 = 0.12;
/// Lugs open and close the way out. How unevenly water leaves along the road,
/// as a share of the mean, and the length of its tongues in m.
const PULSE: f64 = 0.9;
const TONGUE_M: f64 = 0.05;

/// Share of the soil that a tyre has just stirred up which the splash takes along, by
/// assumption. Water piles up and leaves before the tread reaches the bed, so spray
/// from clear water over sand is white.
const SOILED: f64 = 0.18;
/// Width in m of the parts of that wave that go their own way, by assumption.
const TORN_M: f64 = 0.3;
/// Longest patch in m that leaves in one piece. The foot of a wave that runs far
/// out lies along metres of water.
const PATCH_M: f64 = 0.16;

/// 0 before the first of `ends`, 1 after the second, and smooth between them.
fn ease(x: f64, ends: [f64; 2]) -> f64 {
    let t = ((x - ends[0]) / (ends[1] - ends[0])).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
/// A number from 0 to 1 that belongs to `x`.
pub fn dice(mut x: u32) -> f64 {
    x = (x ^ 61) ^ (x >> 16);
    x = x.wrapping_mul(9);
    x ^= x >> 4;
    x = x.wrapping_mul(0x27d4_eb2d);
    x ^= x >> 15;
    f64::from(x >> 8) / 16_777_216.
}
/// Smooth random vector over a plane, about one standard deviation per axis.
fn wander(seed: u32, x: f64, y: f64) -> V {
    let (i, j) = (x.floor(), y.floor());
    let ease = |t: f64| t * t * (3. - 2. * t);
    let (a, b) = (ease(x - i), ease(y - j));
    let mut sum = [0.; 3];
    for (di, wide) in [(0, 1. - a), (1, a)] {
        for (dj, high) in [(0, 1. - b), (1, b)] {
            let h = seed
                ^ ((i as i64 + di) as u32).wrapping_mul(0x9e37_79b9)
                ^ ((j as i64 + dj) as u32).wrapping_mul(0x85eb_ca6b);
            let node = [h, h ^ 0xabcd_1234, h ^ 0x1357_9bdf].map(|h| 2. * dice(h) - 1.);
            sum = add(sum, mul(node, 2.6 * wide * high));
        }
    }
    sum
}
/// A strip of road across one half of a tyre.
struct Strip {
    middle: V,
    across: V,
    along: V,
}
impl Strip {
    const ACROSS: [f64; 5] = [-0.4, -0.2, 0., 0.2, 0.4];
    const ALONG: [f64; 2] = [-0.25, 0.25];
    /// Leave in the columns under it what `water` holds of soil beyond the share
    /// `clear`, but for a part.
    fn settle(&self, domain: &mut impl WaterDomain, water: &mut Spray, clear: &[f64; LOADS]) {
        let points = Self::ACROSS
            .into_iter()
            .flat_map(|a| Self::ALONG.map(|b| (a, b)));
        let points =
            points.map(|(a, b)| add(self.middle, add(mul(self.across, a), mul(self.along, b))));
        let wet = |c: &Column| c.water.depth > 0.;
        let count = points
            .clone()
            .filter(|at| domain.water_cell(at[0], at[2]).is_some_and(|(c, _)| wet(c)))
            .count();
        if count == 0 {
            return;
        }
        let stirred: [f64; LOADS] = std::array::from_fn(|k| {
            let more = if k == 0 {
                0.
            } else {
                (water.cargo[k] - clear[k] * water.volume).max(0.)
            };
            (1. - SOILED) * more
        });
        for (c, more) in water.cargo.iter_mut().zip(stirred) {
            *c -= more;
        }
        for at in points {
            if let Some((c, area)) = domain.water_cell(at[0], at[2]).filter(|(c, _)| wet(c)) {
                for (c, more) in c.water.cargo.iter_mut().zip(stirred) {
                    *c += more / (count as f64 * area);
                }
            }
        }
    }
    /// Take a layer of water `thick` metres deep out of every column under it.
    /// None gives more than it has above `keep`.
    fn drain(&self, domain: &mut impl WaterDomain, thick: f64, keep: f64) -> Spray {
        let each = thick * norm(cross(self.across, self.along))
            / (Self::ACROSS.len() * Self::ALONG.len()) as f64;
        let mut sum = Spray::default();
        let points = Self::ACROSS
            .into_iter()
            .flat_map(|a| Self::ALONG.map(|b| (a, b)));
        for (a, b) in points {
            let at = add(self.middle, add(mul(self.across, a), mul(self.along, b)));
            let Some((c, area)) = domain.water_cell(at[0], at[2]) else {
                continue;
            };
            let some = c.lift(area, each.min((c.water.depth - keep) * area));
            gather(&mut sum, some);
        }
        sum
    }
}
/// Number of loads that water carries, the first of which is air.
const LOADS: usize = 16;
/// Add water that lies elsewhere to `sum`, with its momentum and its load.
fn gather(sum: &mut Spray, more: Spray) {
    let volume = sum.volume + more.volume;
    if volume <= 0. {
        return;
    }
    let momentum = [&*sum, &more].map(|s| mul(s.velocity, s.volume / volume));
    sum.velocity = add(momentum[0], momentum[1]);
    sum.volume = volume;
    for (sum, c) in sum.cargo.iter_mut().zip(more.cargo) {
        *sum += c;
    }
}

/// Air that the roll of a hydraulic jump folds in, over the water that runs
/// into it (Rajaratnam 1967, Froude numbers from 2.5 to 9). A tyre stands in
/// the water like such a jump, by assumption.
fn folded(froude: f64) -> f64 {
    0.018 * (froude.min(9.) - 1.).max(0.).powf(1.245)
}

/// Launch the bow and side waves of a wheel after `immerse` or
/// `immerse_tread` has returned `out` for the same step. The work of that
/// drag pays for the splash and so decides how much water it takes.
pub fn part_water(
    q: &Immersion,
    memory: &mut WheelMemory,
    domain: &mut impl SplashDomain,
    out: &mut Reaction,
) {
    let refused = norm(std::mem::take(&mut out.refused));
    let drag_ns = out.drag_ns + out.entry_ns + refused;
    let flat = q.axle[0].hypot(q.axle[2]);
    let [mut way, mut work, mut push] = std::mem::take(&mut memory.owed);
    if drag_ns <= 0. || q.wheel.is_none() || flat < 0.3 || !(q.radius > 0. && q.dt > 0.) {
        return;
    }
    let halves = [-1., 1.].map(|sign| Half::gauge(q, sign, domain));
    let wet = halves.iter().flatten();
    let count = wet.clone().count() as f64;
    if count == 0. {
        memory.run = 0.;
        return;
    }
    let speed = wet.clone().map(|h| h.speed).sum::<f64>() / count;
    way += speed * q.dt;
    work += drag_ns * speed;
    push += refused;
    let long = ROW_M.max(speed / ROWS_HZ);
    let [paid, pushed] = [work, push].map(|v| v / way * long);
    while way >= long {
        way -= long;
        memory.road += long;
        memory.run += long;
        let row = Row {
            number: memory.waves,
            road: memory.road - 0.5 * long,
            run: memory.run,
            long,
            flown: way / speed - 0.5 * q.dt,
            paid: paid / count,
            push: pushed / count,
        };
        memory.waves = memory.waves.wrapping_add(1);
        for half in wet.clone() {
            half.leave(q, &row, domain, out);
        }
    }
    memory.owed = [way, paid / long * way, pushed / long * way];
}

/// The water that leaves one stretch of road.
struct Row {
    number: u64,
    /// Middle and length of the stretch in m.
    road: f64,
    long: f64,
    /// Road since the wave began to run, in m.
    run: f64,
    /// Seconds since it left, at the middle of the step.
    flown: f64,
    /// Work in J that the drag did on each half of this stretch, and the part
    /// of its impulse in N s that the water in the way could not take.
    paid: f64,
    push: f64,
}

/// One half of a tyre and the water in its way.
struct Half {
    /// Which half, -1 or 1 along the axle.
    sign: f64,
    outward: V,
    ahead: V,
    /// Speed through the water.
    speed: f64,
    /// Surface of the pool.
    head: f64,
    /// Layer of water that leaves, and what fits under the contact and in the
    /// grooves and stays, in m.
    parted: f64,
    keep: f64,
    /// Air that the roll in front of the tyre folds in, over the water it meets.
    air: f64,
    depth: f64,
    /// What the water before the tyre holds, as shares of its volume.
    clear: [f64; LOADS],
    /// Half of the wetted arc, and the thickness of the side wave at its root.
    reach: f64,
    root: f64,
    /// Upward speed of its crest over that of the wheel, and how much it surges.
    rise: f64,
    surge: f64,
    /// Water that it takes along at most, over that in the way.
    most: f64,
}
impl Half {
    /// None where the water flows round the tyre as a wave.
    fn gauge(q: &Immersion, sign: f64, domain: &mut impl WaterDomain) -> Option<Self> {
        let flat = q.axle[0].hypot(q.axle[2]);
        let level = [q.axle[0] / flat, 0., q.axle[2] / flat];
        let side = [-level[2], 0., level[0]];
        let ambient = incident(q, mul(q.axle, 0.25 * sign * q.width), side, domain)?;
        let along = dot(add(q.velocity, mul(ambient.flow, -1.)), side);
        let speed = along.abs();
        let depth = ambient.head - ambient.bed;
        let keep = FILM_M + q.lug_height * q.void_fraction * (1. - q.coverage).clamp(0., 1.);
        let froude = speed / (GRAVITY * depth.max(1e-9)).sqrt();
        // Water closes over a tyre that is under it.
        let out = crate::stands_out(q.radius, ambient.head - q.position[1], friction(q));
        let layer = LAYER * q.width;
        let above = (depth - keep).max(0.);
        let parted = out * ease(froude, FROUDE) * above / 1_f64.hypot(above / layer);
        let dip = (ambient.head - (q.position[1] - q.radius)).min(q.radius);
        if !(parted > 0. && dip > 0.) {
            return None;
        }
        // What passes the arc at the launch speed.
        let reach = (dip * (2. * q.radius - dip)).sqrt();
        let deep = ease(dip / q.radius, DEEP);
        let rise = CREST[1] + (STEEP - CREST[1]) * deep;
        let launch = CREST[0].hypot(rise);
        let root = 0.5 * (1. - BOW) * parted * q.width / (reach * launch);
        let root = root.min(depth).max(1e-3);
        // Slower than its rim runs back, it stays a wave (Culick 1960).
        let ahead = mul(side, along.signum());
        let dx = domain.water_lattice().map_or(0.5 * q.radius, |g| g[2]);
        let front = add(
            add(q.position, mul(q.axle, 0.25 * sign * q.width)),
            mul(ahead, q.radius + 2. * dx),
        );
        let clear = domain
            .water_cell(front[0], front[2])
            .map_or([0.; LOADS], |(c, _)| {
                c.water.cargo.map(|load| load / c.water.depth.max(1e-3))
            });
        // Where another tyre has gone before, more may lie beside its track than in it.
        let outward = mul(level, sign);
        let beside = add(front, mul(outward, 0.25 * q.width + dx));
        let beside = domain
            .water_cell(beside[0], beside[2])
            .map_or(0., |(c, _)| c.water.depth);
        let outer = CREST[0] * speed / (GRAVITY * beside.max(depth)).sqrt();
        (launch * speed >= 2. * rim_speed(root)).then_some(Self {
            sign,
            outward,
            ahead,
            speed,
            head: ambient.head,
            parted,
            keep,
            air: folded(froude),
            depth,
            clear,
            reach,
            root,
            rise,
            surge: 0.2 + 0.8 * deep,
            most: 1. + (MOST - 1.) * ease(outer, TEARS),
        })
    }

    fn leave(&self, q: &Immersion, row: &Row, domain: &mut impl SplashDomain, out: &mut Reaction) {
        let &Self {
            outward,
            ahead,
            reach,
            ..
        } = self;
        let hub = add(q.position, mul(q.velocity, -row.flown));
        let half = 0.5 * q.width;
        let wave = Wave::new(self, q, row);
        // The tyre has pushed the water in its way until it leaves it behind.
        let parted = self.parted * wave.surge;
        let own = parted * half * row.long;
        let sweep = wave.sweep(own, row.paid, self.speed, self.most);
        let track = Strip {
            middle: add(hub, add(mul(outward, 0.5 * half), mul(ahead, -reach))),
            across: mul(outward, half),
            along: mul(ahead, row.long),
        };
        let thick = parted * (sweep / own).min(1.);
        let mut water = track.drain(domain, thick, self.keep);
        let bow = BOW * water.volume;
        // The side wave takes less and less of what lies further out. It runs
        // outward as fast as its crest, while the tyre rolls on, and has not come
        // far when the tyre has just met the water.
        let wide = (2. * (sweep / own - 1.).max(0.) * half).min(CREST[0] * row.run);
        let sweep = own * (sweep / own).min(1. + 0.5 * wide / half);
        let lag = |out: f64| add(mul(outward, out), mul(ahead, -out / CREST[0]));
        let strips = (wide / 0.15).ceil();
        for i in 0..strips as usize {
            let out = (i as f64 + 0.5) / strips;
            let strip = Strip {
                middle: add(add(hub, mul(outward, half)), lag(out * wide)),
                across: lag(wide / strips),
                along: mul(ahead, row.long),
            };
            let more = strip.drain(domain, parted * (1. - out), FILM_M);
            gather(&mut water, more);
        }
        // The water in front rolls over and falls down beside the tyre, on a strip as
        // wide as that. What is thrown takes its share of the air along, and the rest
        // goes under.
        let rolled = self.air * self.depth * 2. * half * row.long;
        let flies = (self.air * water.volume).min(rolled);
        water.cargo[0] += flies;
        out.rolled_m3 += rolled - flies;
        if water.volume <= 1e-9 {
            return;
        }
        track.settle(domain, &mut water, &self.clear);
        out.spray_m3 += water.volume;
        let all = WATER_DENSITY * water.volume;
        // No faster than the tyre that pushes it.
        let push = row.push.min(all * self.speed);
        out.at(mul(outward, 0.5 * half), mul(ahead, -push));
        out.drag_ns += push;
        let along = mul(ahead, push / all);
        let bow = if wave.bow.share > 0. {
            bow / water.volume
        } else {
            0.
        };
        // How far out the water of the side wave lay from which the part `s` of
        // the way to its foot comes.
        let from = |s: f64| {
            let before = (TIP + (1. - TIP) * s) * s;
            let first = own / sweep;
            let c = ((before - first) / (1. - first)).clamp(0., 1.);
            if wide > 0. {
                wide * (1. - (1. - c).sqrt())
            } else {
                0.
            }
        };
        let beside = half + self.root.max(0.01);
        let place = |s: f64| {
            add(
                add(mul(outward, beside), mul(ahead, reach * (0.5 - s))),
                lag(from(s)),
            )
        };
        let mut throw =
            |part: &Part, share: f64, foot: V, at: V, kick: V, arc: V, sheet: Sheet, seed: u32| {
                out.at(foot, mul([kick[0], 0., kick[2]], -all * share));
                let mut at = add(hub, at);
                at[1] = self.head;
                let mut body = Spray {
                    position: at,
                    velocity: add(water.velocity, add(kick, along)),
                    volume: share * water.volume,
                    cargo: water.cargo.map(|c| share * c),
                    spray_strip: part.edges[0],
                    spray_arc: arc,
                    scatter_m: 0.01,
                    ..Default::default()
                };
                let mut sheet = sheet;
                sheet.fill(&mut body, seed);
                domain.launch(body, sheet);
            };
        if bow > 0. {
            let front = add(mul(outward, 0.5 * half), mul(ahead, reach + 0.03));
            let part = &wave.bow;
            throw(
                part,
                bow,
                front,
                front,
                part.kick,
                part.edges[1],
                part.sheet,
                wave.seed ^ 0xb00,
            );
        }
        // The tyre pushes the water sideways, and this what lies further out. The
        // bed carries the reaction to its rise, which the wedge of water passes on
        // as pressure. Counted from the crest, each patch hangs on the one before it.
        let mut hangs = 0;
        let ds = 1. / LAYERS as f64;
        let pieces: [f64; LAYERS] = std::array::from_fn(|k| {
            let ends = [k as f64 * ds, (k + 1) as f64 * ds];
            let long = norm(add(place(ends[1]), mul(place(ends[0]), -1.)));
            (long / PATCH_M).ceil().clamp(1., 16.)
        });
        // Torn out of the water beside the tyre, a piece is less even than what the tyre
        // itself has pushed. Neighbours still go nearly the same way.
        let own = |k: usize, i: usize| {
            if pieces[k] <= 1. {
                return [0.; 3];
            }
            let down = k as f64 + (i as f64 + 0.5) / pieces[k];
            let way = wander(wave.edge ^ 0x1357_9bdf, row.road / TORN_M, down);
            mul(way, 0.5 * wave.parts[k].sheet.unrest)
        };
        // The eddies of a row push each other and not the tyre, so all of them together
        // go nowhere.
        let (mut sum, mut shares) = ([0.; 3], 0.);
        for (k, part) in wave.parts.iter().enumerate() {
            shares += part.share;
            for i in 0..pieces[k] as usize {
                sum = add(sum, mul(own(k, i), part.share / pieces[k]));
            }
        }
        let common = mul(sum, -1. / shares);
        for (k, part) in wave.parts.iter().enumerate() {
            let ends = [k as f64 * ds, (k + 1) as f64 * ds];
            let pieces = pieces[k];
            for i in 0..pieces as usize {
                let ends = [i, i + 1].map(|i| ends[0] + ds * i as f64 / pieces);
                let s = 0.5 * (ends[0] + ends[1]);
                let arc = add(place(ends[1]), mul(place(ends[0]), -1.));
                let foot = add(mul(outward, beside), mul(ahead, reach * (0.5 - s)));
                let seed = wave.seed ^ ((k as u32) << 8) ^ ((i as u32) << 16);
                let mut kick = add(part.kick, add(own(k, i), common));
                let mut sheet = part.sheet;
                if pieces > 1. {
                    kick = add(kick, mul(sheet.grow[1], (i as f64 + 0.5) / pieces - 0.5));
                    sheet.grow[1] = mul(sheet.grow[1], 1. / pieces);
                }
                sheet.seam.place = hangs;
                hangs += 1;
                for (end, s) in sheet.seam.weave.iter_mut().zip(ends) {
                    let out = from(s);
                    end[0] -= (reach * s + out / CREST[0]) as f32;
                    end[1] = (reach * s + out) as f32;
                }
                throw(
                    part,
                    part.share * (1. - bow) / pieces,
                    foot,
                    place(s),
                    kick,
                    arc,
                    sheet,
                    seed,
                );
            }
        }
    }
}

/// One sheet of a row: its share, launch speed and edges.
#[derive(Clone, Copy, Default)]
struct Part {
    share: f64,
    kick: V,
    edges: [V; 2],
    sheet: Sheet,
}
/// How one half of a row leaves: the side wave from crest to foot, whose shares
/// add up to one, and the bow wave, without a share where it stays water.
struct Wave {
    parts: [Part; LAYERS],
    bow: Part,
    /// Water that leaves over the usual amount.
    surge: f64,
    /// Numbers that belong to this half and row, and to all rows of this half.
    seed: u32,
    edge: u32,
}
impl Wave {
    fn new(half: &Half, q: &Immersion, row: &Row) -> Self {
        let &Half {
            outward,
            ahead,
            speed,
            reach,
            root,
            rise,
            ..
        } = half;
        let edge = 2 * q.wheel.unwrap_or(0) as u32 + u32::from(half.sign > 0.);
        let seed = (edge + 1).wrapping_mul(0x51f1_5e51);
        let x = row.road;
        let ds = 1. / LAYERS as f64;
        // Eddies as large as the root and a few times larger.
        let small = root.max(0.012);
        let large = 5. * small;
        let span = 0.5 * reach.max(0.1);
        let crest = [CREST[0], rise];
        let unrest = UNREST * crest[0].hypot(crest[1]) * speed;
        // A long row holds several small eddies and tongues, which even out.
        let calm = (ROW_M / row.long).sqrt();
        // A patch goes the way its water goes on average. Eddies smaller than it stir it
        // but do not move it, or neighbours would crumple the sheet between them.
        let moves = (small / ROW_M).min(1.);
        let surge =
            |x: f64| half.surge * wander(seed ^ 0x5a5a, x / SURGE_M, 0.)[0].clamp(-1.5, 1.5);
        // Launch speed at a place on the road, `s` of the way to the foot.
        let throw = |x: f64, s: f64, calm: f64| {
            let a = wander(seed, x / small, s * span / small);
            let b = wander(seed ^ 0x77, x / large, s * span / large);
            let usual = speed * (1. + SURGE[1] * surge(x));
            let [side, up] = [0, 1].map(|k| (crest[k] + (FOOT[k] - crest[k]) * s) * usual);
            let mean = add(mul(outward, side), [0., up, 0.]);
            add(
                mean,
                mul(add(mul(a, 0.6 * calm * moves), mul(b, 0.5)), unrest),
            )
        };
        let change = |a: V, b: V| add(a, mul(b, -1.));
        // A long row stretches like short ones do.
        let near = 0.5 * ROW_M;
        let mut parts = [Part::default(); LAYERS];
        for (k, part) in parts.iter_mut().enumerate() {
            let s = (k as f64 + 0.5) * ds;
            let [open, tough, _] = wander(seed ^ 0x3_1415, x / TONGUE_M, s * 3.);
            let usual = TIP + 2. * (1. - TIP) * s;
            *part = Part {
                share: usual * (1. + PULSE * calm * open).max(0.05),
                kick: throw(x, s, calm),
                edges: [mul(ahead, row.long), [0.; 3]],
                sheet: Sheet {
                    flown: row.flown,
                    seam: Seam {
                        edge: edge + 1,
                        row: row.number as u32,
                        place: k as u32,
                        weave: [[(x % 1024.) as f32, 0.]; 2],
                    },
                    grow: [
                        mul(
                            change(throw(x + near, s, 1.), throw(x - near, s, 1.)),
                            0.5 * row.long / near,
                        ),
                        change(throw(x, s + 0.5 * ds, 1.), throw(x, s - 0.5 * ds, 1.)),
                    ],
                    unrest,
                    eddy: root,
                    // The crest is thin and meets the air first.
                    tough: (0.5 + 0.8 * s) * (0.25 * tough).exp(),
                    threads: threads(row.long, root),
                    ..Default::default()
                },
            };
        }
        // Eddies stir the splash, but do not push it as a whole.
        let all: f64 = parts.iter().map(|p| p.share).sum();
        let mut push = 0.;
        for part in &mut parts {
            part.share /= all;
            push += part.share * dot(part.kick, ahead);
        }
        for part in &mut parts {
            part.kick = add(part.kick, mul(ahead, -push));
        }
        // The bow wave rises in front and fans out over the tyre's width.
        let nod = BOW_SPEED * speed;
        let fan = mul(outward, 0.5 * nod);
        let kick = add(mul(fan, 0.25), [0., 0.7 * nod, 0.]);
        let sheet = (0.25 * half.parted).max(1e-3);
        let bow = Part {
            share: f64::from(u8::from(norm(kick) > rim_speed(sheet))),
            kick,
            edges: [mul(outward, 0.5 * q.width), mul(ahead, row.long)],
            sheet: Sheet {
                flown: row.flown,
                grow: [mul(fan, 0.5), [0.; 3]],
                unrest: UNREST * norm(kick),
                eddy: sheet,
                tough: 1.,
                threads: threads(0.5 * q.width, sheet),
                ..Default::default()
            },
        };
        Self {
            edge: seed,
            seed: seed ^ (row.number as u32).wrapping_mul(0x9e37_79b9),
            parts,
            bow,
            surge: 1. + SURGE[0] * surge(x),
        }
    }
    /// Volume in m³ that leaves for the work `paid`, where `own` lies in the way
    /// of a tyre with this `speed`, and at most `most` times that.
    fn sweep(&self, own: f64, paid: f64, speed: f64, most: f64) -> f64 {
        let energy = |p: &Part| p.share * 0.5 * WATER_DENSITY * dot(p.kick, p.kick);
        let side: f64 = self.parts.iter().map(energy).sum();
        let bow = BOW * energy(&self.bow);
        let first = bow + (1. - BOW) * side;
        let volume = |paid: f64| {
            if paid < own * first {
                return paid / first;
            }
            (own + (paid - own * first) / side).min(most * own)
        };
        // The water also moves ahead with the impulse of the drag.
        let push = paid / speed;
        volume(paid - 0.5 * push * push / (WATER_DENSITY * volume(paid)).max(1e-12))
    }
}
/// Threads that a sheet of this width tears into: half a centimetre apart, in
/// a layer per centimetre.
pub(super) fn threads(wide: f64, thick: f64) -> f64 {
    (wide / 0.005).round() * (thick / 0.01).round().clamp(1., 3.)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Pool {
        cells: Vec<Column>,
        thrown: Vec<Spray>,
        sheets: Vec<Sheet>,
    }
    const DX: f64 = 0.14;
    const SIDE: usize = 96;
    impl WaterDomain for Pool {
        fn water_cell(&mut self, x: f64, z: f64) -> Option<(&mut Column, f64)> {
            let [i, k] = [x, z].map(|v| (v / DX + 0.5 * SIDE as f64).floor() as usize);
            (i < SIDE && k < SIDE).then(|| (&mut self.cells[k * SIDE + i], DX * DX))
        }
        fn water_lattice(&self) -> Option<[f64; 3]> {
            Some([0.5 * DX, 0.5 * DX, DX])
        }
    }
    impl SplashDomain for Pool {
        fn launch(&mut self, water: Spray, sheet: Sheet) {
            self.thrown.push(water);
            self.sheets.push(sheet);
        }
    }
    impl Pool {
        fn new(depth: f64) -> Self {
            let mut c = Column::default();
            c.water.depth = depth;
            Self {
                cells: vec![c; SIDE * SIDE],
                thrown: Vec::new(),
                sheets: Vec::new(),
            }
        }
        fn water(&self) -> f64 {
            self.cells.iter().map(|c| c.water.depth * DX * DX).sum()
        }
        fn sum(&self, f: impl Fn(&Spray) -> f64) -> f64 {
            self.thrown.iter().map(f).sum()
        }
        fn air(&self) -> f64 {
            self.sum(|s| s.volume)
        }
    }
    fn wheel(speed: f64) -> Immersion {
        Immersion {
            wheel: Some(0),
            position: [0., 0.44, 0.],
            velocity: [0., 0., speed],
            axle: [1., 0., 0.],
            forward: [0., 0., 1.],
            up: [0., 1., 0.],
            omega: speed / 0.44,
            radius: 0.44,
            width: 0.34,
            lug_height: 0.012,
            void_fraction: 0.4,
            dt: 1. / 240.,
            ..Default::default()
        }
    }
    const KEEP: f64 = 1e-4 + 0.012 * 0.4;

    /// Roll over `road` metres of pool, with so much drag per metre.
    fn launch(p: &mut Pool, speed: f64, road: f64, drag_n: f64) -> Reaction {
        let mut memory = WheelMemory::default();
        let mut out = Reaction::default();
        let steps = (road / speed * 240.).round() as usize;
        for step in 0..steps {
            let mut q = wheel(speed);
            out.drag_ns = drag_n * q.dt;
            q.position[2] = -0.5 * road + speed * q.dt * step as f64;
            part_water(&q, &mut memory, p, &mut out);
        }
        out
    }

    #[test]
    fn a_wave_takes_its_volume_and_momentum_from_the_pool_and_the_tyre() {
        let mut p = Pool::new(0.06);
        for c in &mut p.cells {
            c.water.vz = 0.3;
            c.water.cargo[7] = 2e-4;
        }
        let momentum = |p: &Pool, k: usize| -> f64 {
            let still = |c: &Column| 1000. * c.water.depth * DX * DX * [c.water.vx, c.water.vz][k];
            let flies = |s: &Spray| 1000. * s.volume * s.velocity[2 * k];
            p.cells.iter().map(still).sum::<f64>() + p.sum(flies)
        };
        let silt = |p: &Pool| -> f64 {
            let load = |s: &Spray| s.cargo[7];
            let still: f64 = p.cells.iter().map(|c| c.water.cargo[7] * DX * DX).sum();
            still + p.sum(load)
        };
        let before = (p.water(), momentum(&p, 0), momentum(&p, 1), silt(&p));
        let out = launch(&mut p, 8., 2., 500.);
        let air = p.air();
        assert!((before.0 - p.water() - air).abs() < 1e-12);
        assert!((out.spray_m3 - air).abs() < 1e-12);
        assert!((momentum(&p, 0) + out.impulse[0] - before.1).abs() < 1e-9);
        assert!((momentum(&p, 1) + out.impulse[2] - before.2).abs() < 1e-9);
        assert!((silt(&p) - before.3).abs() < 1e-12);
        assert_eq!(out.impulse[1], 0., "the bed carries the lift");
        let way = 0.34 * (0.06 - KEEP) * 2.;
        // Slower than on film it takes less from beside the track.
        assert!((1.4..3.).contains(&(air / way)), "{air} for {way} m3");
        let bow = p.sum(|s| if s.spray_strip[0] != 0. { s.volume } else { 0. }) / way;
        assert!((0.08..0.13).contains(&bow), "{bow} in the bow wave");
    }

    #[test]
    fn spray_from_clear_water_is_clear_though_the_tyre_stirs_the_bed() {
        let mut p = Pool::new(0.1);
        let (mut memory, mut out) = (WheelMemory::default(), Reaction::default());
        let speed = 8.;
        for step in 0..60 {
            let mut q = wheel(speed);
            q.position[2] = -1. + speed * q.dt * f64::from(step);
            for (i, c) in p.cells.iter_mut().enumerate() {
                let z = ((i / SIDE) as f64 + 0.5 - 0.5 * SIDE as f64) * DX;
                c.water.cargo[7] = if z < q.position[2] {
                    0.02 * c.water.depth
                } else {
                    0.
                };
            }
            out.drag_ns = 900. * q.dt;
            part_water(&q, &mut memory, &mut p, &mut out);
        }
        let load = p.sum(|s| s.cargo[7]) / p.air();
        assert!(
            p.air() > 0.01 && load < 0.004,
            "{load} of 0.02 in {} m3",
            p.air()
        );
    }

    #[test]
    fn a_tyre_empties_its_track_and_the_side_waves_take_less_further_out() {
        // One launch used to take from a single column.
        let mut p = Pool::new(0.05);
        launch(&mut p, 17., 8., 1800.);
        let mut left = [(0., 0.); 20];
        for (i, c) in p.cells.iter().enumerate() {
            let [x, z] = [i % SIDE, i / SIDE].map(|k| (k as f64 + 0.5 - 0.5 * SIDE as f64) * DX);
            // The foot is taken 5 m behind the tyre.
            if (-3.0..-1.).contains(&z) {
                let (sum, count) = &mut left[((x.abs() / DX) as usize).min(19)];
                *sum += c.water.depth;
                *count += 1.;
            }
        }
        let left = left.map(|(sum, count)| sum / count);
        assert!(
            (KEEP..0.02).contains(&left[0]),
            "{} m left in the track",
            left[0]
        );
        assert!(p.cells.iter().all(|c| c.water.depth >= FILM_M - 1e-12));
        for (near, far) in left[1..13].iter().zip(&left[4..16]) {
            assert!(near < far, "{left:?}");
        }
        assert!((left[19] - 0.05).abs() < 1e-12, "{left:?}");
        // A second tyre in the same track finds little.
        let first = std::mem::take(&mut p.thrown);
        launch(&mut p, 17., 8., 1800.);
        let first: f64 = first.iter().map(|s| s.volume).sum();
        assert!(p.air() < 0.3 * first, "{} after {first} m3", p.air());
    }

    #[test]
    fn the_work_of_the_drag_pays_for_the_splash() {
        let mut p = Pool::new(0.05);
        launch(&mut p, 17., 2., 200.);
        let energy = |s: &Spray| 500. * s.volume * dot(s.velocity, s.velocity);
        let used = p.sum(energy);
        let paid = 200. * 2.;
        assert!((0.7 * paid..=paid).contains(&used), "{used} J of {paid}");
    }

    #[test]
    fn each_patch_of_a_row_lay_where_the_one_before_it_ends() {
        let mut p = Pool::new(0.05);
        launch(&mut p, 12., 1., 2000.);
        let mut pairs = 0;
        for (a, b) in p
            .sheets
            .iter()
            .zip(&p.sheets[1..])
            .map(|(a, b)| (a.seam, b.seam))
        {
            if a.edge == 0 || [a.edge, a.row, a.place + 1] != [b.edge, b.row, b.place] {
                continue;
            }
            let gap = |k: usize| (a.weave[1][k] - b.weave[0][k]).abs();
            assert!(gap(0) < 1e-3 && gap(1) < 1e-3, "{a:?} {b:?}");
            assert!(a.weave[1][1] > a.weave[0][1] + 0.01, "{a:?}");
            pairs += 1;
        }
        assert!(pairs > 20, "{pairs}");
    }

    /// The foot of a wave can lie along metres of water. It is one sheet with the crest all
    /// the same.
    #[test]
    fn a_wide_wave_is_one_sheet_from_crest_to_foot() {
        let mut p = Pool::new(0.05);
        launch(&mut p, 18., 3., 3000.);
        let side: Vec<&Sheet> = p.sheets.iter().filter(|s| s.seam.edge > 0).collect();
        let last = side.iter().map(|s| s.seam.place).max().unwrap();
        assert!(
            last as usize >= LAYERS,
            "no row of more than {last} patches"
        );
        assert!(side.iter().all(|s| !s.torn()));
        let loose = p.sheets.len() - side.len();
        // Only the bow wave has no neighbours.
        assert!(
            3 * loose < side.len(),
            "{loose} of {} alone",
            p.sheets.len()
        );
    }

    #[test]
    fn water_on_one_side_leaves_on_that_side() {
        let mut p = Pool::new(0.05);
        for (i, c) in p.cells.iter_mut().enumerate() {
            if i % SIDE < SIDE / 2 {
                c.water.depth = 1e-3;
            }
        }
        launch(&mut p, 12., 2., 2000.);
        let right = p.sum(|s| if s.velocity[0] > 0. { s.volume } else { 0. });
        let left = p.sum(|s| if s.velocity[0] < 0. { s.volume } else { 0. });
        assert!(right > 1e-3 && left < 0.05 * right, "{left} and {right} m3");
    }

    #[test]
    fn the_roll_in_front_of_a_tyre_takes_air_under() {
        let foam = |speed: f64| {
            let mut p = Pool::new(0.15);
            let under = launch(&mut p, speed, 2., 3000.).rolled_m3;
            assert!(
                p.cells.iter().all(|c| c.water.cargo[0] == 0.),
                "air in the pool and in the roll"
            );
            assert!(under > 0.);
            under + p.sum(|s| s.cargo[0])
        };
        // Water twice the width of the tyre passes through the roll.
        let met = 0.15 * 2. * 2. * 0.34;
        let share = foam(5.) / met;
        assert!(
            (0.05..0.1).contains(&share),
            "{share} at a Froude number of 4.1"
        );
        assert!(foam(3.) < 0.5 * foam(5.));
    }

    #[test]
    fn a_crawling_wheel_leaves_the_water_in_the_puddle() {
        for (speed, depth) in [(0.5, 0.06), (1., 0.06), (8., 0.003), (0.7, 0.01)] {
            let mut p = Pool::new(depth);
            launch(&mut p, speed, 0.5, 2000.);
            assert!(p.thrown.is_empty(), "{speed} m/s in {depth} m");
        }
    }

    #[test]
    fn heights_and_angles_are_those_of_filmed_side_waves() {
        // Slatter 1968: a top at 0.42 m at 8 m/s and at 2.1 at 18, within
        // 40 %, 45 degrees from the front and 12 to 27 from the side.
        for (speed, top) in [(8., 0.42), (18., 2.1)] {
            let mut p = Pool::new(0.05);
            launch(&mut p, speed, 3., 3000.);
            // The first of each half row.
            let first = |s: &Sheet| s.seam.edge > 0 && s.seam.place == 0;
            let rows = p.thrown.iter().zip(&p.sheets).filter(|(_, s)| first(s));
            let mut crests: Vec<V> = rows.map(|(s, _)| s.velocity).collect();
            let n = crests.len() as f64;
            let [x, y, z] = [0, 1, 2].map(|k| crests.iter().map(|v| v[k].abs()).sum::<f64>() / n);
            let front = y.atan2(x).to_degrees();
            let side = y.atan2(speed - z).to_degrees();
            assert!((front - 45.).abs() < 6., "{front} degrees from the front");
            assert!((12.0..27.).contains(&side), "{side} degrees from the side");
            crests.sort_by(|a, b| a[1].total_cmp(&b[1]));
            let high = crests[crests.len() / 2][1].powi(2) / 19.62;
            assert!((high / top - 1.).abs() < 0.4, "{speed} m/s rises {high} m");
        }
    }

    /// Which way the eddies turn differs from wheel to wheel. What a tyre feels does not.
    #[test]
    fn eddies_in_the_water_do_not_push_the_tyre() {
        let drags = [0, 1, 2, 3, 4, 5, 6, 7].map(|wheel_id| {
            let mut p = Pool::new(0.06);
            let mut memory = WheelMemory::default();
            let mut out = Reaction::default();
            let (speed, road) = (15., 4.);
            for step in 0..(road / speed * 240.) as usize {
                let mut q = wheel(speed);
                q.wheel = Some(wheel_id);
                out.drag_ns = 900. * q.dt;
                q.position[2] = -0.5 * road + speed * q.dt * step as f64;
                part_water(&q, &mut memory, &mut p, &mut out);
            }
            out.impulse[2]
        });
        // The film took all of the drag, so the splash has nothing to add to it.
        assert!(drags.iter().all(|d| d.abs() < 1e-9), "{drags:.1?} N s");
    }
    #[test]
    fn a_film_too_thin_for_the_drag_hands_it_to_the_splash() {
        // Two cells of film took no more than 5.5 m/s, and the rest was lost.
        let mut p = Pool::new(0.0254);
        let mut memory = WheelMemory::default();
        let (speed, road) = (30.5, 25.);
        let mut q = Immersion {
            radius: 0.33,
            width: 0.165,
            omega: speed / 0.33,
            lug_height: 0.,
            void_fraction: 0.,
            ..wheel(speed)
        };
        let (mut push, mut cell) = (0., 0);
        for step in 1..(road / speed / q.dt) as usize {
            // The pool runs past the tyre in whole cells.
            let at = speed * q.dt * step as f64;
            while cell < (at / DX) as usize {
                p.cells.drain(..SIDE);
                p.cells.extend(Pool::new(0.0254).cells.drain(..SIDE));
                cell += 1;
            }
            p.cells.iter_mut().for_each(Column::begin_contact);
            q.position = [0., 0.33, at - cell as f64 * DX];
            let mut out = immerse(q, &mut memory, &mut p);
            part_water(&q, &mut memory, &mut p, &mut out);
            push -= out.impulse[2];
        }
        let way = 0.165 * 0.0254 * road;
        let drag = push / (500. * speed * way);
        assert!((0.68..0.76).contains(&drag), "drag coefficient {drag}");
        let share = p.air() / way;
        assert!(
            (5.0..7.).contains(&share),
            "{share} times the water in the way"
        );
    }

    /// Mean diameter of the drops in the air behind a wheel, in mm.
    fn mean_drop(speed: f64, depth: f64) -> f64 {
        let mut p = Pool::new(depth);
        launch(&mut p, speed, 2., 160. * speed * speed * depth);
        let (mut count, mut sum) = (0., 0.);
        for (mut s, mut sheet) in p.thrown.into_iter().zip(p.sheets) {
            while sheet.fly(&mut s, [0.; 3], 1. / 60.) {}
            count += s.volume / s.diameter.powi(3);
            sum += s.volume / s.diameter.powi(2);
        }
        1e3 * sum / count
    }

    #[test]
    fn faster_wheels_throw_finer_drops_as_filmed_behind_tyres() {
        // Radovich and Browand 2010, groove water at a Weber number of 2700 to
        // 24400: 0.08 to 9 mm, a mean of 0.8 mm at the slow end, and one over
        // the root of the Weber number, so one over the speed. No constant
        // here was fitted to it.
        let [slow, fast] = [10., 30.].map(|v| mean_drop(v, 0.03));
        let power = (fast / slow).ln() / 3_f64.ln();
        assert!((-1.2..-0.6).contains(&power), "speed to the {power}");
        assert!((0.4..1.6).contains(&slow), "{slow} mm at 10 m/s");
    }
}
