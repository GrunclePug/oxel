//! A lake to drive into, sail on and walk around. All of it rests at one level,
//! 0 m, until somebody touches it. Metres, +Z runs from the slip over the lake.
//!
//! The slip lies at the origin. A sandy beach runs to its east, a shallow bay
//! behind a sandbar lies in the west, an island in the middle, and a river comes
//! in from the north, first as a still arm of the lake with a ford, then as
//! pools behind bars of gravel.
use super::{
    noise::{bumps, hills, mix, smooth},
    road::{Paint, Spot},
};
use oxel_ground::{CELL, Column, Domain, Geology, GroundKind, Location};
use oxel_ground_render::Mark;
use std::f64::consts::{FRAC_PI_2, PI};

/// Middle of the lake.
const MIDDLE: [f64; 2] = [10., 150.];
pub const ISLAND: [f64; 2] = [62., 196.];
const BAY: [f64; 2] = [-185., 112.];
/// Middle of the waterline on the east landing beach, where a boat can come ashore.
pub const LANDING: [f64; 2] = [64., 31.];
/// Where the river leaves the lake, and how far the water of the lake reaches up.
const MOUTH: f64 = 286.;
const ARM: f64 = 95.;
/// Length of a pool of the river and the step from one to the next.
const POOL: f64 = 36.;
const STEP: f64 = 0.35;
/// The dry crest of the bar below a pool.
const SILL: f64 = 0.12;
/// Level ground for ships, with its height: 14 m around the middle, and smooth
/// into the land over as much again.
pub const MEADOW: [f64; 2] = [-128., -78.];
pub const PAD: [f64; 2] = [128., -78.];
const LEVEL: [f64; 2] = [9., 9.];
/// So far over the shore the yard has run down to the beach.
const SHORE: f64 = 5.;
/// Top of the quay and of the slip, over the water.
pub const QUAY: f64 = 1.25;

/// Half the width of the road, for two lanes.
pub const ROAD: f64 = 3.2;
/// The paved yard behind the quay: half its width, and its far end.
pub const YARD: [f64; 2] = [14.6, -24.];
/// How far the asphalt of the landing pad reaches.
pub const APRON: f64 = 13.;
/// Where the asphalt ends in the hills, on a round place to turn, and its radius.
pub const END: f64 = -660.;
pub const TURN: f64 = 9.;
/// Where the middle of the road is at a `z`, and how far it goes along +X for each metre.
/// It is straight where it comes to the yard.
fn bends(z: f64) -> [f64; 2] {
    let past = (z + 20.).min(0.);
    let slow = past.hypot(15.);
    let u = (15. - slow) / 74.;
    [26. * u.sin(), 26. / 74. * u.cos() * -past / slow]
}
/// Where the middle of the road is at a `z`.
pub fn way(z: f64) -> f64 {
    bends(z)[0]
}
/// Metres from the middle of the road, straight across it.
pub fn beside([x, z]: [f64; 2]) -> f64 {
    let [middle, turn] = bends(z);
    (x - middle).abs() / turn.hypot(1.)
}

pub struct Lake;
impl Geology for Lake {
    fn column(&self, cell: [i128; 2]) -> Column {
        super::shore::grown(cell.map(|c| (c as f64 + 0.5) * CELL))
    }
    fn temperature(&self) -> f64 {
        super::LAKE_AIR
    }
    fn spawn(&self) -> Location {
        Location::new(-3.4, 0., -2.7)
    }
}
pub fn from(middle: [f64; 2], at: [f64; 2]) -> f64 {
    (at[0] - middle[0]).hypot(at[1] - middle[1])
}
pub fn world(_: &super::Site, _: u32) -> Domain {
    Domain::new_with_pickup(Lake)
}

/// A hollow in the wood where water stands below the moss, and level ground without trees.
/// Their middles, the height of the bottom and of the meadow, and their radii, m.
pub const HOLLOW: [f64; 2] = [52., -26.];
const BOTTOM: f64 = 1.85;
pub const DAMP: f64 = 6.;
pub const CLEARING: [f64; 2] = [-54., -37.];
const GLADE: f64 = 1.8;
pub const OPEN: f64 = 9.;
/// Where people walk: from the yard past the hollow to the pad, and to the clearing.
const PATHS: [&[[f64; 2]]; 2] = [
    &[
        [14.6, -22.7],
        [24., -23.],
        [35., -31.],
        [44., -38.],
        [57., -40.],
        [70., -50.],
        [84., -58.],
        [100., -66.],
        [116., -74.],
    ],
    &[[-14.6, -21.8], [-24., -24.], [-33., -31.], [-46., -35.]],
];
/// Half as wide as a path is trodden, m.
const TRODDEN: f64 = 0.6;
/// Share of a trodden dirt path at `at`, 0 outside to 1 on its centreline.
pub fn trodden(at: [f64; 2]) -> f64 {
    1. - smooth(0.6 * TRODDEN, 1.7 * TRODDEN, path(at))
}
/// Share of the waterlogged moss hollow at `at`, 0 outside to 1 in its basin.
pub fn wet_hollow(at: [f64; 2]) -> f64 {
    1. - smooth(0.35 * DAMP, DAMP, from(HOLLOW, at))
}
/// Metres from the middle of the nearest path.
pub fn path(at: [f64; 2]) -> f64 {
    // Nobody walks straight.
    let at = [0, 1].map(|k| at[k] + 0.9 * bumps(at, 9., 55 + k as u64));
    let legs = PATHS.iter().flat_map(|p| p.windows(2));
    legs.map(|leg| {
        let [a, b] = [leg[0], leg[1]];
        let (way, from) = ([b[0] - a[0], b[1] - a[1]], [at[0] - a[0], at[1] - a[1]]);
        let along = (from[0] * way[0] + from[1] * way[1]) / (way[0].powi(2) + way[1].powi(2));
        let along = along.clamp(0., 1.);
        (from[0] - along * way[0]).hypot(from[1] - along * way[1])
    })
    .fold(f64::INFINITY, f64::min)
}

/// Share of the east boat landing beach at a place, from 0 outside to 1 on its planar slope.
pub fn landing([x, z]: [f64; 2]) -> f64 {
    let across = 1. - smooth(10., 20., (x - LANDING[0]).abs());
    let along = smooth(6., 16., z) * (1. - smooth(49., 64., z));
    across * along
}

/// Metres to the shore, positive on the water.
pub fn shore([x, z]: [f64; 2]) -> f64 {
    let [dx, dz] = [x - MIDDLE[0], z - MIDDLE[1]];
    let a = dz.atan2(dx);
    let reach = 157.
        * (1.
            + 0.10 * (2. * a + 0.6).sin()
            + 0.07 * (3. * a + 2.1).sin()
            + 0.04 * (5. * a + 0.3).sin());
    let wobble =
        9. * bumps([x, z], 64., 10) + 3. * bumps([x, z], 23., 11) + 0.7 * bumps([x, z], 7., 12);
    // Kept away from the harbour, which was measured out.
    let wobble = wobble * smooth(18., 60., x.hypot(z - 14.));
    let bay = 60. - ((x - BAY[0]) * 0.8).hypot((z - BAY[1]) * 1.15);
    let main = reach - dx.hypot(dz);
    // The two join in a round corner.
    let both = (0.5 + 0.05 * (main - bay)).clamp(0., 1.);
    mix(bay, main, both) + 10. * both * (1. - both) + wobble
}

pub struct River {
    /// Metres from the middle of the stream, and along it from the lake.
    pub side: f64,
    pub along: f64,
    /// Of the water, and of the foot of its banks.
    level: f64,
    rim: f64,
    /// That of the flood plain, which falls evenly with the valley.
    plain: f64,
    /// Depth of the bed below the foot of the banks, in the middle.
    depth: f64,
}
pub const HALF: f64 = 6.5;
pub fn river([x, z]: [f64; 2]) -> Option<River> {
    let along = z - MOUTH;
    if along < -45. {
        return None;
    }
    let bend = |u: f64| -8. + 30. * (u / 51.).sin() + 7. * (u / 21.).sin();
    let turn = 30. / 51. * (along / 51.).cos() + 7. / 21. * (along / 21.).cos();
    let side = (x - bend(along)) / turn.hypot(1.);
    let pool = ((along - ARM) / POOL).floor();
    // The bed rises over cobbles to the crest of the next bar, in the last metres of a
    // pool, and the banks with it.
    let rises = |long: f64, here: f64| smooth(long - 11., long - 1., here);
    let (level, rim, depth) = if pool < 0. {
        // The ford is knee deep and lies 60 m up the arm.
        let ford = 1.5 - 1.15 * (1. - smooth(3., 11., (along - 60.).abs()));
        let up = rises(ARM, along);
        (0., STEP * up, mix(ford, -SILL, up))
    } else {
        let here = along - ARM - pool * POOL;
        let up = rises(POOL, here);
        let level = STEP * (pool + 1.);
        (
            level,
            level + STEP * up,
            mix(mix(-SILL, 0.75, smooth(1., 11., here)), -SILL, up),
        )
    };
    let plain = STEP * ((along - ARM) / POOL + 1.).max(0.);
    Some(River {
        side,
        along,
        level,
        rim,
        plain: plain.max(rim),
        depth,
    })
}

/// The share of a cell that is paved, by how far inside the edge its middle lies.
fn paved(inside: f64) -> f64 {
    (0.5 + inside / CELL).clamp(0., 1.)
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bay {
    Car,
    /// For who has a permit.
    Permit,
    /// Between two of those, to get out into a wheelchair.
    Aisle,
    /// For a car with a trailer behind it.
    Long,
}
pub struct Space {
    pub kind: Bay,
    /// The middle of its back, and the way in.
    pub spot: Spot,
    /// Width and length.
    pub size: [f64; 2],
}
/// The car park. Those who need the short way are beside the quay.
pub fn bays() -> Vec<Space> {
    const LONG: f64 = 5.;
    let back = YARD[0] - 0.4;
    let row = |side: f64, start: f64, kinds: &[Bay]| {
        let mut z = start;
        let mut all = vec![];
        for &kind in kinds {
            let wide = match kind {
                Bay::Car => 2.5,
                Bay::Permit => 2.44,
                Bay::Aisle => 1.52,
                Bay::Long => 3.2,
            };
            all.push(Space {
                kind,
                spot: Spot::new([side * back, z - 0.5 * wide], side * FRAC_PI_2),
                size: [wide, LONG],
            });
            z -= wide;
        }
        all
    };
    use Bay::{Aisle, Car, Permit};
    let mut all = row(1., -2.4, &[Permit, Aisle, Permit, Car, Car, Car, Car, Car]);
    all.extend(row(-1., -4.6, &[Car, Car]));
    // Straight ahead for who comes in, with room before the slip to back a trailer down.
    all.extend([-12.6, -9.4].map(|x| Space {
        kind: Bay::Long,
        spot: Spot::new([x, -11.], 0.),
        size: [3.2, 12.2],
    }));
    all
}
/// What is painted on the road, on the yard and on the pad.
pub fn marks(_: &super::Site) -> Vec<Mark> {
    let mut paint = Paint::default();
    // On the road, so far to the left of its middle, looking down to the lake.
    let lane = |z: f64, left: f64| {
        let [middle, turn] = bends(z);
        Spot::new([middle + left * turn.hypot(1.), z], turn.atan())
    };

    // Frost has broken the road here and there, and somebody filled the holes.
    for (z, side, size) in [
        (-42., 1.7, [1.3, 2.2]),
        (-61., -1.9, [2.1, 5.5]),
        (-104., 1.5, [1.6, 1.4]),
        (-158., -1.4, [2.6, 9.]),
        (-243., 1.8, [1.2, 3.1]),
        (-331., -1.6, [2.4, 4.]),
    ] {
        paint.patch(lane(z, side), size, 0.9);
    }
    paint.patch(Spot::new([4.4, -15.3], 0.04), [2.8, 1.9], 0.75);

    let end = YARD[1] - 4.;
    paint.line(|z| [way(z), z], [END + TURN, end], [3., 9.], 0.8);
    for side in [-1., 1.] {
        // With a hand's breadth of asphalt left outside of it.
        let edge = side * (ROAD - 0.35);
        paint.line(|z| lane(z, edge).at, [END + TURN, end], [1., 2.], 0.7);
    }
    // In on the right and out on the other side, and down to the water.
    paint.arrow(lane(-34., -1.6), 0.75);
    let out = lane(-34., 1.6);
    paint.arrow(Spot::new(out.at, out.ahead + PI), 0.75);
    paint.arrow(Spot::new([-3.45, -9.5], 0.), 0.62);
    paint.stop([[-6.2, -0.75], [-0.7, -0.75]], 0.72);

    for bay in bays() {
        let left = 0.8 + 0.12 * bumps(bay.spot.at, 3., 92) as f32;
        match bay.kind {
            Bay::Car | Bay::Long => {
                paint.space(bay.spot, bay.size, left);
                paint.oil(bay.spot.on([0.15, -1.6]), 0.5, 0.5 + left - 0.8);
            }
            Bay::Permit => paint.accessible(bay.spot, bay.size, 0.88),
            Bay::Aisle => paint.hatched(
                Spot::new(bay.spot.on([0., -0.5 * bay.size[1]]), bay.spot.ahead),
                bay.size,
                0.85,
            ),
        }
    }
    paint.oil([-3.2, -4.4], 0.7, 0.4);
    paint.landing(PAD, APRON - 1.5, 0.7);
    paint.done()
}

pub fn column(at: [f64; 2]) -> Column {
    let [x, z] = at;
    let s = shore(at);
    let mut level = 0.;

    // Land. A beach, a low terrace behind it, then hills around the lake.
    let t = (-s).max(0.);
    let beach = 0.085 * t.min(15.) + 0.35 * smooth(12., 30., t);
    let rise = smooth(45., 460., t);
    let relief = 0.22 * bumps(at, 9., 1) * smooth(14., 40., t)
        + 1.1 * (0.6 + hills(at, 46., 2)) * smooth(20., 70., t);
    // Trees that fell long ago left a pit and beside it the soil of their roots, 0.3 to 1 m
    // high and some metres wide.
    let fallen = 0.38 * bumps(at, 5., 51) + 0.3 * bumps(at, 11., 52);
    let relief = relief + fallen * smooth(62., 80., t) * smooth(-104., -122., z);
    let mountains = rise * (30. + 62. * hills(at, 260., 5)).max(2.) + 0.012 * (t - 460.).max(0.);
    let land = beach + relief + mountains;

    // The bed of the lake, flat and shallow in the bay.
    let w = s.max(0.);
    let deep = 6.2 * (1. - (-(w / 38.).powf(1.3)).exp());
    let shallow = 0.95 * (1. - (-w / 14.).exp());
    let bay = smooth(-116., -140., x);
    let ripples = 0.05 * bumps(at, 3.1, 21) * smooth(2., 10., w);
    let mut height = land - mix(deep, shallow, bay) + ripples;
    let mut sand = 1. - smooth(9., 24., t);
    let mut rock = 0.;
    let mut gravel = 0.;

    // The sandbar, awash, with two crests above the water and one gap. It falls
    // off gently towards the deep side.
    let bar = x + 134. - 9. * ((z - 60.) / 31.).sin();
    let bar = bar / if bar > 0. { 24. } else { 8. };
    if bar.abs() < 3. && (30. ..200.).contains(&z) {
        let crest = -0.10 + 0.34 * ((z - 47.) / 17.5).sin()
            - 0.9 * (1. - smooth(6., 13., (z - 122.).abs()));
        let there = (-bar * bar).exp() * smooth(40., 62., z) * (1. - smooth(166., 186., z));
        height = mix(height, height.max(crest), there);
    }

    // The island, sand below a knoll of rock.
    let r = (x - ISLAND[0]).hypot((z - ISLAND[1]) * 1.25) + 1.8 * bumps(at, 13., 31);
    if r < 80. {
        let dome = 3.6 * (-(r / 22.).powi(2)).exp() - 0.1 * (r - 19.).max(0.);
        let knoll = (r / 7.5).powi(2);
        let top = dome + 3.1 * (-knoll).exp() * (1. + 0.25 * bumps(at, 2.3, 32));
        // Without an edge where its foot meets the bed.
        let t = (0.5 + 0.25 * (top - height)).clamp(0., 1.);
        height = mix(height, top, t) + t * (1. - t);
        rock = 1. - smooth(6., 9.5, r);
    }

    if let Some(river) = river(at) {
        let d = river.side.abs();
        let inland = smooth(-40., 4., river.along);
        // The flood plain follows the river up its valley.
        let floor = river.plain + 0.75 + 0.02 * (d - HALF).max(0.);
        let valley = (1. - smooth(16., 95., d)) * smooth(2., 26., t);
        height = mix(height, floor.min(height), valley).max(mix(-9., floor, valley));
        let bank =
            river.rim - river.depth * (1. - (d / HALF).powi(2)).max(0.) + 0.42 * (d - HALF).max(0.);
        let channel = height.min(bank);
        height = mix(height, channel, inland);
        if d < HALF + 1.5 {
            gravel = inland;
        }
        sand *= 1. - 0.8 * valley;
        if d < 60. && river.along > 0. {
            level = river.level;
        }
    }

    let mut asphalt: f64 = 0.;
    // The road comes down from the hills to a yard on the shore.
    if z < 6. && z > END - 80. {
        let side = beside(at);
        // Behind the yard it begins to climb, evenly after the first 10 m, by 1 in 19, and
        // where the asphalt ends it runs out into the hill.
        let past = (-(z.max(END) + 26.)).max(0.);
        let climbs = if past < 10. {
            0.05 * past * past
        } else {
            past - 5.
        };
        // Rain runs off to both sides, into ditches.
        let open = smooth(-30., -42., z);
        let crown = 0.025 * side.min(ROAD + 0.6) * open;
        let ditch = 0.32 * open * (1. - smooth(0.2, 1.3, (side - ROAD - 2.1).abs()));
        let grade = QUAY + 0.052 * climbs - crown - ditch;
        // Down to the beach beside the harbour, no steeper than sand lies.
        let shore = 1. - smooth(0.2, SHORE, z);
        let yard = (1. - smooth(15.2, 17.6, x.abs())) * (1. - smooth(16.6, 19.6, -z - 8.)) * shore;
        let turning = 1. - smooth(TURN + 1., TURN + 22., from([way(END), END], at));
        let cut = (1. - smooth(ROAD + 3.5, ROAD + 26., side))
            * shore
            * (1. - smooth(-END, 45. - END, -z));
        let ramp = smooth(0., 1., cut.max(yard).max(turning));
        height = mix(height, grade, ramp);
        if z < 0. {
            let lane = (ROAD - side).min(z - END);
            let circle = TURN - from([way(END), END], at);
            asphalt = paved(lane.max(circle).max((YARD[0] - x.abs()).min(z - YARD[1])));
        }
        sand *= 1. - ramp * (1. - smooth(-1., 3., z));
        gravel =
            gravel.max(ramp * (1. - smooth(ROAD + 0.5, ROAD + 2.5, side)) * smooth(1., -1., z));
    }
    for (k, middle) in [MEADOW, PAD].into_iter().enumerate() {
        let r = (x - middle[0]).hypot(z - middle[1]);
        height = mix(LEVEL[k], height, smooth(14., 34., r));
        if k == 1 {
            asphalt = asphalt.max(paved(APRON - r));
        }
    }
    let wet = wet_hollow(at);
    height = mix(height, BOTTOM, wet);
    height = mix(
        height,
        GLADE + 0.12 * bumps(at, 6., 53),
        1. - smooth(OPEN, 1.8 * OPEN, from(CLEARING, at)),
    );
    let trodden = trodden(at);
    height -= 0.05 * trodden;

    // The harbour: a ramp of 1 in 8 for the truck, a quay, and a berth for the boat. The
    // walls are the concrete of `lakeside`, and here is what they stand on.
    if (-0.4..34.).contains(&z) && (-9. ..22.).contains(&x) {
        if (-6.4..-0.4).contains(&x) && z < 27. {
            // It is cut into the end of the yard, and ends where it meets the bed.
            let ramp = QUAY - z / 8.;
            if z >= 0. && (z < SHORE || ramp > height) {
                (height, asphalt) = (ramp, 1.);
            }
        } else if (-0.4..1.).contains(&x) && z < 17.3 {
            (height, asphalt, rock) = (QUAY - 0.6, 0., 1.);
        } else if x >= 1. {
            asphalt = 0.;
            // Dredged, with a slope of blocks towards the beach.
            let side = -1.9 + (x - 9.8).max(0.) * 0.62;
            let beyond = (1. - smooth(1., 6., x)) * smooth(17.3, 19., z);
            let pit = mix(side, height, smooth(24., 34., z).max(beyond));
            if pit < height {
                height = pit;
                rock = f64::from(u8::from(x > 9.8));
                sand *= 0.5;
            }
        }
    }

    // A clear sandy landing beach of 1 in 9 on the east shore so a boat can come ashore.
    let boat_beach = landing(at);
    if boat_beach > 0. {
        let ramp = (LANDING[1] - z) / 9.;
        height = mix(height, ramp, boat_beach);
        sand = mix(sand, 1., boat_beach);
        rock *= 1. - boat_beach;
        gravel *= 1. - boat_beach;
    }

    // Dry places show through as sand and gravel.
    let bare = smooth(0.15, 0.6, hills(at, 58., 41)) * smooth(20., 60., t);
    gravel =
        gravel.max(0.7 * smooth(0.25, 0.6, hills(at, 31., 45)) * smooth(30., 80., t) * (1. - rock));
    let grown = (1. - sand) * smooth(0.25, 1.1, height - level) * (1. - 0.6 * bare);
    let under = smooth(0.4, 3., level - height);
    let cover = (0.75 - 0.35 * smooth(12., 40., height)) * (1. - rock) * (1. - asphalt);
    let loose = [
        // Waves sort the sand of a beach. Hardly a pebble stays in it.
        0.06 * grown.max(under) + 0.003 + 0.8 * gravel,
        (0.94 - 0.55 * under) * (1. - grown) * (1. - gravel) + 0.1 * grown,
        0.84 * grown * (1. - gravel) + 0.1 * under,
        0.45 * under * (1. - gravel),
    ];
    let total: f64 = loose.iter().sum();
    let damp = 1. - smooth(0.05, 0.9, height - level);
    // Sand draws water up by a hand's breadth and is dark there (Turner and Nielsen 1997).
    let drawn = 1. - smooth(0.05, 0.15, height - level);
    let mut land = Column {
        height,
        soil: loose.map(|m| cover * m / total),
        compaction: 0.18 + 0.4 * grown + 0.3 * gravel,
        moisture: (0.05 + 0.22 * grown + 0.6 * damp).max(drawn),
        water_level: (height < level + 3.
            && (s > -90. || river(at).is_some_and(|r| r.side.abs() < 60.)))
        .then_some(level),
        asphalt,
        hardness: 0.85,
        joints: 0.25,
        ..Column::default()
    };
    land.blend_ground(GroundKind::Beach, sand);
    land.blend_ground(GroundKind::Meadow, grown);
    if trodden > 0. && asphalt == 0. {
        // Feet have worn off what grew there, and pressed the rest.
        for (own, new) in land.soil.iter_mut().zip([0.12, 0.2, 0.68, 0.]) {
            *own = mix(*own, new * cover, trodden);
        }
        land.compaction = mix(land.compaction, 0.85, trodden);
        land.blend_ground(GroundKind::DirtRoad, trodden);
    }
    if wet > 0. {
        land.moisture = mix(land.moisture, 0.92, wet);
        land.water_level = Some(BOTTOM - 0.1);
        land.blend_ground(GroundKind::Remoulded, wet);
    }
    super::shore::turn_over(at, &mut land);
    land
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::Field;

    #[test]
    fn the_lake_has_what_a_boat_needs() {
        let depth = |at| -column(at).height;
        assert!(
            depth([10., 120.]) > 5.,
            "{} m in the middle",
            depth([10., 120.])
        );
        assert!(
            (0.4..1.3).contains(&depth(BAY)),
            "{} m in the bay",
            depth(BAY)
        );
        assert!(
            depth([3.15, 9.]) > 1.8,
            "{} m at the quay",
            depth([3.15, 9.])
        );
        assert!(column(ISLAND).height > 3.);
        // From the berth straight out to deep water.
        for z in 2..80 {
            let d = depth([3.15, f64::from(z)]);
            assert!(d > 1., "{d} m at {z} m");
        }
        // And past the bar into the bay.
        let gap = (-150..-110)
            .map(|x| depth([f64::from(x), 122.]))
            .fold(f64::MAX, f64::min);
        assert!(gap > 0.7, "{gap} m in the gap of the bar");
    }

    /// Along both lanes from the hills to the water nothing is steeper than the slip, and
    /// all of it is paved.
    #[test]
    fn the_road_has_no_step_and_no_hole() {
        for lane in [-1.6, 1.6] {
            let mut before = None;
            for i in 0..4500 {
                let z = END + 0.15 * f64::from(i);
                let lane = if z > YARD[1] + 0.5 {
                    -3.4
                } else {
                    way(z) + lane
                };
                let land = column([lane, z]);
                assert!(
                    land.asphalt == 1. || z > 10.,
                    "{:?} at {lane} {z}",
                    land.asphalt
                );
                if let Some(before) = before.replace(land.height) {
                    let slope = (land.height - before) / 0.15;
                    // The two lanes run together at the yard, which is level.
                    assert!(slope.abs() < 0.13, "1 in {:.1} at z {z}", 1. / slope);
                }
            }
        }
    }

    #[test]
    fn every_place_starts_dry_and_the_lake_rests() {
        let map = crate::maps::find("lake").unwrap();
        for site in &map.sites {
            let mut field = Field::new(map, site, 42, None);
            let world = &mut field.world;
            let start = world.pose().position;
            assert!(
                world.sample(start).water <= 0.,
                "{} starts in the water",
                site.key
            );
            // Along the shore, over the bar, in the river and at the foot of the quay.
            let around = |k: i32| {
                let (s, c) = (0.4 * f64::from(k)).sin_cos();
                start.translated([12. * s, 0., 12. * c])
            };
            let before: Vec<_> = (0..16).map(|k| world.sample(around(k))).collect();
            for _ in 0..180 {
                world.step(
                    1. / 60.,
                    oxel_ground::Controls {
                        brake: true,
                        ..Default::default()
                    },
                );
            }
            for (k, was) in before.iter().enumerate() {
                let now = world.sample(around(k as i32));
                let moved = (now.water - was.water)
                    .abs()
                    .max((now.height - was.height).abs());
                assert!(
                    moved < 2e-4,
                    "{} at {k}: {moved} m, {} m of water",
                    site.key,
                    was.water
                );
            }
            let rolled = world.pose().position.relative_to(start);
            assert!(
                rolled[0].hypot(rolled[2]) < 0.3,
                "{} rolls away by {rolled:?}",
                site.key
            );
        }
    }

    #[test]
    fn the_landing_beach_is_gentle_clear_sand() {
        for x in (56..=72).step_by(4) {
            let x = f64::from(x);
            assert!(
                column([x, LANDING[1]]).height.abs() < 0.01,
                "waterline shifted at x={x}"
            );
            for z in 18..=46 {
                let z = f64::from(z);
                let h0 = column([x, z]).height;
                let h1 = column([x, z + 1.]).height;
                let slope = h0 - h1;
                assert!(
                    (1. / 10. ..=1. / 8.).contains(&slope),
                    "slope 1 in {:.2} at ({x}, {z})",
                    1. / slope
                );
            }
            assert!(
                -column([x, 48.]).height > 1.8,
                "too shallow offshore at x={x}"
            );
            let dry = column([x, 26.]);
            let total: f64 = dry.soil.iter().sum();
            assert!(
                total > 0.5 && dry.soil[0] / total < 0.005 && dry.soil[1] / total > 0.9,
                "not sorted sand at x={x}: {:?}",
                dry.soil
            );
        }
    }

    #[test]
    fn water_of_different_levels_never_touches() {
        // Every edge between two pools is dry.
        for i in 0..400 {
            for j in 0..200 {
                let at = [-90. + 0.8 * f64::from(j), MOUTH + 0.8 * f64::from(i)];
                let wet = |at| {
                    let c = column(at);
                    c.water_level.filter(|l| *l > c.height)
                };
                let Some(here) = wet(at) else { continue };
                for next in [[at[0] + CELL, at[1]], [at[0], at[1] + CELL]] {
                    if let Some(there) = wet(next) {
                        assert!(
                            (here - there).abs() < 1e-9,
                            "{here} m beside {there} m at {at:?}"
                        );
                    }
                }
            }
        }
    }

    /// Drive the pickup and the six-wheeler on Lake's forest floor and dirt road
    /// with and without map firmness, checking rut depth and whether either stalls.
    #[test]
    fn forest_floor_and_dirt_road_firmness_reduces_ruts() {
        use oxel_ground::{Controls, Ground, Guest, Road, Vehicle, VehicleControls};

        struct SoftLake;
        impl Geology for SoftLake {
            fn column(&self, cell: [i128; 2]) -> Column {
                Column {
                    firmness: 0.,
                    ..Lake.column(cell)
                }
            }
            fn temperature(&self) -> f64 {
                Lake.temperature()
            }
            fn spawn(&self) -> Location {
                Lake.spawn()
            }
        }
        struct Flat<'a>(&'a Domain);
        impl Ground for Flat<'_> {
            fn sample(&self, x: f64, z: f64) -> oxel_ground::systems::ground::Surface {
                let here = self.0.sample(Location::new(x, 0., z));
                oxel_ground::systems::ground::Surface {
                    height: here.height,
                    water_depth: here.water,
                    ..Default::default()
                }
            }
        }
        impl Road for Flat<'_> {}
        struct Driver {
            origin: Location,
            vehicle: Vehicle,
            controls: VehicleControls,
        }
        impl Guest for Driver {
            fn at(&self) -> Location {
                self.origin.translated(self.vehicle.position)
            }
            fn supports(&self, hold: &mut dyn FnMut(Location)) {
                for w in &self.vehicle.wheels {
                    hold(self.origin.translated(w.position));
                }
            }
            fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
                unreachable!("vehicle drives via Road")
            }
            fn vehicle(&mut self, origin: Location) -> Option<(&mut Vehicle, VehicleControls)> {
                self.vehicle.translate(self.origin.relative_to(origin));
                self.origin = origin;
                Some((&mut self.vehicle, self.controls))
            }
        }

        let drive = |firm: bool, craft: &str, start: [f64; 2], heading: f64| {
            let mut world = if firm {
                Domain::new_empty(Lake)
            } else {
                Domain::new_empty(SoftLake)
            };
            let build = match craft {
                "pickup" => oxel_vehicle::fleet::pickup(),
                "sixwheeler" => oxel_vehicle::fleet::sixwheeler(),
                _ => unreachable!(),
            };
            let mut vehicle = Vehicle::new(build).put(start[0], start[1], heading, &Flat(&world));
            vehicle.first = 4;
            let mut driver = Driver {
                origin: Location::ZERO,
                vehicle,
                controls: VehicleControls {
                    brake: true,
                    four_wheel_drive: true,
                    ..Default::default()
                },
            };
            let dt = 1. / 60.;
            for _ in 0..30 {
                let at = driver.at();
                world.step_among(dt, Controls::default(), Some(at), &mut [&mut driver]);
            }
            let begin = driver.at();
            let start_firmness = world.sample(begin).firmness;
            driver.controls.brake = false;
            driver.controls.throttle = 0.45;
            let mut max_rut = 0_f64;
            let mut sum_rut = 0_f64;
            let mut sum_firm = 0_f64;
            let mut samples = 0usize;
            for tick in 0..240 {
                let at = driver.at();
                world.step_among(dt, Controls::default(), Some(at), &mut [&mut driver]);
                if tick >= 60 && tick % 10 == 0 {
                    for w in &driver.vehicle.wheels {
                        let p = driver.origin.translated(w.position);
                        let s = world.sample(p);
                        max_rut = max_rut.max(s.rut);
                        sum_rut += s.rut;
                        sum_firm += s.firmness;
                        samples += 1;
                    }
                }
            }
            let delta = driver.at().relative_to(begin);
            let distance = delta[0].hypot(delta[2]);
            let speed = driver.vehicle.speed();
            let mean_rut = sum_rut / samples.max(1) as f64;
            let mean_firm = sum_firm / samples.max(1) as f64;
            (
                start_firmness.max(mean_firm),
                mean_rut,
                max_rut,
                distance,
                speed,
            )
        };

        // Forest floor in the west wood around [-52, -55] (well inland of beach and clearing),
        // and the dirt path leg [84, -58] -> [100, -66].
        let dir_path = (100.0_f64 - 84.).atan2(-66. - -58.);
        for (place, start, heading) in [
            ("forest_floor", [-52., -55.], -FRAC_PI_2),
            ("dirt_road", [84., -58.], dir_path),
        ] {
            for craft in ["pickup", "sixwheeler"] {
                let before = drive(false, craft, start, heading);
                let after = drive(true, craft, start, heading);
                eprintln!(
                    "lake_drive {place:12} {craft:10} | BEFORE ci+={:5.0} kPa mean_rut={:5.2} mm max_rut={:5.2} mm dist={:5.2} m v={:4.2} m/s | AFTER ci+={:5.0} kPa mean_rut={:5.2} mm max_rut={:5.2} mm dist={:5.2} m v={:4.2} m/s",
                    before.0 / 1e3,
                    before.1 * 1e3,
                    before.2 * 1e3,
                    before.3,
                    before.4,
                    after.0 / 1e3,
                    after.1 * 1e3,
                    after.2 * 1e3,
                    after.3,
                    after.4,
                );
                assert_eq!(before.0, 0.);
                assert!(
                    after.0 > 50e3,
                    "{place} should have map firmness: {}",
                    after.0
                );
                assert!(
                    after.1 < before.1 && after.2 < before.2,
                    "{place}/{craft}: firmer ground should leave shallower ruts: before={before:?}, after={after:?}"
                );
                assert!(
                    after.3 > 4.0,
                    "{place}/{craft} should not get stuck after firmness: dist={:.2} m",
                    after.3
                );
            }
        }
    }

    /// Regenerated Lake road shoulders must stay bit-exact (`6fe48bd4d^1` / `c09c1535e`)
    /// so existing Lake saves never disagree with regenerated sites.
    #[test]
    fn lake_road_shoulder_preserves_legacy_ground() {
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        let mut mix_bits = |v: f64| {
            h ^= v.to_bits();
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for z in [-35., -45., -60., -90., -120.] {
            let [mid, turn] = bends(z);
            let scale = turn.hypot(1.);
            for side in [ROAD + 0.35, ROAD + 1.2, ROAD + 2.0, ROAD + 2.6, ROAD + 3.4] {
                let c = column([mid + side * scale, z]);
                mix_bits(c.height);
                for m in c.soil {
                    mix_bits(m);
                }
                mix_bits(c.compaction);
                mix_bits(c.moisture);
                mix_bits(c.asphalt);
            }
        }
        assert_eq!(
            h, 0xf059_477f_0ac4_f2f7,
            "lake road shoulder legacy ground hash diverged"
        );
    }
}
