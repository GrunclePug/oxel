//! A field of snow with one strip for each kind, side by side, a slope and a
//! bank. Metres. The strips run along +Z from a pad of rolled snow at the origin,
//! and all of them lie flush, whatever is below. Rolled snow parts them.
pub(super) use super::strips::beyond;
use super::{
    Pole,
    noise::{hills, mix, smooth},
    strips::{self, crags, land, strip},
};
use oxel_ground::{Column, Domain, Location};

/// Cold enough for smoke, and the wet strip stays wet for hours.
pub const AIR: f64 = -4.;

/// What the snow of a place is made of.
#[derive(Clone, Copy)]
struct Kind {
    label: &'static str,
    /// kg/m³, a share of full bonds, mm, and a share of the volume.
    density: f64,
    bond: f64,
    grain_mm: f64,
    water: f64,
    depth: f64,
}
const fn kind(label: &'static str, [density, bond, grain_mm, water, depth]: [f64; 5]) -> Kind {
    Kind {
        label,
        density,
        bond,
        grain_mm,
        water,
        depth,
    }
}
/// From +X to -X, which is from left to right for who looks along them. Densities
/// follow Geldsetzer and Jamieson (2000), grains and liquid water follow the classes
/// of Fierz and others (2009), and bonds follow age-hardening after Jellinek (1959).
/// Only the wet strip has 3 % water rather than 4 %, since snow drains any excess.
const STRIPS: [Kind; 6] = [
    kind("New powder", [100., 0., 0.3, 0., 0.3]),
    SETTLED,
    kind("Old snow", [450., 1., 1., 0., 0.3]),
    kind("Packed by wind", [350., 0.5, 0.3, 0., 0.3]),
    kind("Wet snow", [400., 0.5, 1., 0.03, 0.3]),
    kind("Deep powder", [120., 0., 0.3, 0., 0.7]),
];
const SETTLED: Kind = kind("Settled snow", [200., 0.6, 0.4, 0., 0.3]);
/// Packed snow for the ways between the strips.
const ROLLED: Kind = kind("Rolled snow", [500., 0.7, 0.3, 0., 0.3]);

/// The foot of the slope, which rises towards -X.
const FOOT: f64 = -66.;
/// The bank stands at the foot, as high as this.
const BANK: f64 = 1.8;
const BANK_AT: [f64; 2] = [-70., 115.];
const BANK_HALF: [f64; 2] = [4.2, 40.];

fn bank([x, z]: [f64; 2]) -> f64 {
    let across = 1. - ((x - BANK_AT[0]) / BANK_HALF[0]).abs();
    let along = (BANK_HALF[1] - (z - BANK_AT[1]).abs()) / BANK_HALF[0];
    BANK * across.min(along).clamp(0., 1.)
}
/// The top of the snow, without the bank.
fn surface(at: [f64; 2]) -> f64 {
    let [x, z] = at;
    // 1 in 4 after a soft foot, as high as a house, and flat again.
    let up = FOOT - 9. - x;
    let ramp = if up < 8. {
        up.max(0.).powi(2) / 16.
    } else {
        up - 4.
    };
    let along = smooth(-40., 0., z) * (1. - smooth(175., 215., z));
    let slope = 14. * (1. - (-0.25 * ramp / 14.).exp()) * along;
    // Nothing disturbs the slope until its top.
    slope
        + mix(
            land(at),
            0.,
            along * smooth(0., 6., up) * (1. - smooth(45., 80., up)),
        )
}
fn snow(at: [f64; 2]) -> (Kind, f64) {
    if let Some((i, inside)) = strip(at) {
        let kind = STRIPS[i];
        // The ground goes down to the deep one over some metres.
        return (kind, mix(ROLLED.depth, kind.depth, smooth(0., 2.5, inside)));
    }
    if beyond(at) <= 0. {
        return (ROLLED, ROLLED.depth);
    }
    // Drifts, and thin where the wind takes it from the tops.
    let drifts = 0.06 * hills(at, 11., 21) + 0.1 * hills(at, 60., 22);
    (
        SETTLED,
        0.42 + drifts * smooth(0., 8., beyond(at)) + bank(at),
    )
}
/// What the lab calls a place.
pub fn name(at: Location) -> &'static str {
    let [x, _, z] = at.relative_to(Location::ZERO);
    match strip([x, z]) {
        Some((i, _)) => STRIPS[i].label,
        None if bank([x, z]) > 0. => "Bank of settled snow",
        None => snow([x, z]).0.label,
    }
}
pub fn poles() -> Vec<Pole> {
    strips::poles(surface)
}
pub fn world(_: &super::Site, _: u32) -> Domain {
    Domain::new_with_pickup(super::Air(AIR, super::firs::grown))
}
pub(super) fn column(at: [f64; 2]) -> Column {
    let (kind, depth) = snow(at);
    let ground = surface(at) + bank(at) - depth;
    let crags = crags(at);
    Column {
        height: ground,
        soil: [0.04, 0., 0.36, 0.].map(|m| m * (1. - crags)),
        compaction: 0.6,
        moisture: 0.2,
        snow_depth: depth * (1. - crags),
        snow_density: kind.density,
        snow_bond: kind.bond,
        snow_grain_mm: kind.grain_mm,
        snow_water: kind.water,
        hardness: 0.85,
        joints: 0.3,
        ..Column::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::Field;

    #[test]
    fn strips_are_deep_flush_and_where_their_places_say() {
        for (i, kind) in STRIPS.iter().enumerate() {
            for z in 20..170 {
                for side in -3..=3 {
                    let at = [strips::middle(i) + f64::from(side), f64::from(z)];
                    let c = column(at);
                    assert!(
                        (c.snow_depth - kind.depth).abs() < 1e-9 && c.snow_density == kind.density
                    );
                    assert!(
                        (c.height + c.snow_depth).abs() < 1e-9,
                        "{} is not flush",
                        kind.label
                    );
                }
            }
        }
        let map = crate::maps::find("snow").unwrap();
        let starts = map
            .sites
            .iter()
            .filter(|s| STRIPS.iter().any(|k| k.label == s.label));
        for site in starts.clone() {
            let at = site.berths[0].at;
            assert_eq!(name(Location::new(at[0], 0., at[1] + 10.)), site.label);
        }
        assert_eq!(starts.count(), STRIPS.len());
    }

    /// A field on which nobody moved stays as it was laid, bank and slope too.
    #[test]
    fn the_field_rests_until_someone_drives() {
        let map = crate::maps::find("snow").unwrap();
        for key in ["deep", "wet", "bank"] {
            let mut field = Field::new(map, map.site(Some(key)).unwrap(), 42, None);
            let world = &mut field.world;
            let start = world.pose().position;
            let around = |k: i32| {
                let (s, c) = (0.8 * f64::from(k)).sin_cos();
                start.translated([(5. + f64::from(k)) * s, 0., (5. + f64::from(k)) * c])
            };
            let before: Vec<_> = (0..16).map(|k| world.sample(around(k)).height).collect();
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
                let now = world.sample(around(k as i32)).height;
                assert!(
                    (now - was).abs() < 1e-3,
                    "{key} moved by {} m at {k}",
                    now - was
                );
            }
        }
    }
}
