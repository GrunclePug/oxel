//! A lake to drive into, sail on and walk around. All of it rests at one level,
//! 0 m, until somebody touches it. Metres, +Z runs from the slip over the lake.
//!
//! The slip lies at the origin. A sandy beach runs to its east, a shallow bay
//! behind a sandbar lies in the west, an island in the middle, and a river comes
//! in from the north, first as a still arm of the lake with a ford, then as
//! pools behind bars of gravel.
use super::noise::{bumps, hills, mix, smooth};
use oxel_ground::{CELL, Column, Domain, Geology, Location};

/// Middle of the lake.
const MIDDLE: [f64; 2] = [10., 150.];
const ISLAND: [f64; 2] = [62., 196.];
const BAY: [f64; 2] = [-185., 112.];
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
/// Top of the quay and of the slip, over the water.
const QUAY: f64 = 1.25;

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
pub fn world(_: &super::Site, _: u32) -> Domain {
    Domain::new_with_pickup(Lake)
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
    along: f64,
    level: f64,
    /// Depth of the bed below the level in the middle.
    depth: f64,
}
const HALF: f64 = 6.5;
pub fn river([x, z]: [f64; 2]) -> Option<River> {
    let along = z - MOUTH;
    if along < -45. {
        return None;
    }
    let bend = |u: f64| -8. + 30. * (u / 51.).sin() + 7. * (u / 21.).sin();
    let turn = 30. / 51. * (along / 51.).cos() + 7. / 21. * (along / 21.).cos();
    let side = (x - bend(along)) / turn.hypot(1.);
    let pool = ((along - ARM) / POOL).floor();
    let (level, depth) = if pool < 0. {
        // The ford is knee deep and lies 60 m up the arm.
        (0., 1.5 - 1.15 * (1. - smooth(3., 11., (along - 60.).abs())))
    } else {
        // Each pool ends in a dry bar on its lower side.
        let here = along - ARM - pool * POOL;
        (
            STEP * (pool + 1.),
            mix(-SILL, 0.75, smooth(3., 9., here)) * (1. - smooth(POOL - 5., POOL, here) * 0.6),
        )
    };
    Some(River {
        side,
        along,
        level,
        depth,
    })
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
        let floor = river.level + 0.75 + 0.02 * (d - HALF).max(0.);
        let valley = (1. - smooth(16., 95., d)) * smooth(2., 26., t);
        height = mix(height, floor.min(height), valley).max(mix(-9., floor, valley));
        let bank = river.level - river.depth * (1. - (d / HALF).powi(2)).max(0.)
            + 0.42 * (d - HALF).max(0.);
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

    let mut asphalt = 0.;
    // The road comes down from the hills to a yard on the shore.
    let bend = 26. * ((z + 20.).min(0.) / 74.).sin();
    if z < 2. && z > -700. {
        let side = (x - bend).abs();
        let yard = (1. - smooth(13., 15., x.abs())) * (1. - smooth(14., 17., (z + 8.).abs()));
        // It climbs evenly, by at most 1 in 15.
        let grade = QUAY + (-(z + 16.)).max(0.) * 0.052;
        let half = 3.2;
        let cut = 1. - smooth(half + 1.5, half + 26., side);
        let on = cut.max(yard * f64::from(u8::from(z < 0.)));
        let ramp = smooth(0., 1., on);
        height = mix(
            height,
            if yard > 0. && z > -25. { QUAY } else { grade },
            ramp,
        );
        asphalt = f64::from(u8::from((side < half || yard > 0.5) && z < 0.));
        sand *= 1. - ramp;
        gravel = gravel.max(ramp * (1. - smooth(half, half + 2.5, side)));
    }
    for (k, middle) in [MEADOW, PAD].into_iter().enumerate() {
        let r = (x - middle[0]).hypot(z - middle[1]);
        height = mix(LEVEL[k], height, smooth(14., 34., r));
        if k == 1 && r < 13. {
            asphalt = 1.;
        }
    }
    // The harbour: a ramp of 1 in 8 for the truck, a quay, and a berth for the boat.
    if (0. ..34.).contains(&z) && (-9. ..22.).contains(&x) {
        if (-6.4..-0.5).contains(&x) && z < 27. {
            (height, asphalt) = (QUAY - z / 8., 1.);
        } else if (-0.5..1.3).contains(&x) && z < 17.5 {
            (height, asphalt) = (QUAY - 0.2, 1.);
        } else if x >= 1.3 {
            // Dredged, with a slope of blocks towards the beach.
            let side = -2.1 + (x - 9.8).max(0.) * 0.62;
            let pit = mix(side, height, smooth(24., 34., z));
            if pit < height {
                height = pit;
                rock = f64::from(u8::from(x > 9.8));
                sand *= 0.5;
            }
        }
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
    let mut land = Column {
        height,
        soil: loose.map(|m| cover * m / total),
        compaction: 0.18 + 0.4 * grown + 0.3 * gravel,
        moisture: 0.05 + 0.22 * grown + 0.6 * damp,
        water_level: (height < level + 3.
            && (s > -90. || river(at).is_some_and(|r| r.side.abs() < 60.)))
        .then_some(level),
        asphalt,
        hardness: 0.85,
        joints: 0.25,
        ..Column::default()
    };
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
        assert!(depth([5.4, 9.]) > 1.8, "{} m at the quay", depth([5.4, 9.]));
        assert!(column(ISLAND).height > 3.);
        // From the berth straight out to deep water.
        for z in 2..80 {
            let d = depth([5.4, f64::from(z)]);
            assert!(d > 1., "{d} m at {z} m");
        }
        // And past the bar into the bay.
        let gap = (-150..-110)
            .map(|x| depth([f64::from(x), 122.]))
            .fold(f64::MAX, f64::min);
        assert!(gap > 0.7, "{gap} m in the gap of the bar");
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
}
