//! A winter snowfield with six test strips side by side, a groomed pad at the
//! origin, a curving wind-sculpted bank, a flanking slope, and rolling ridges
//! around it. Metres. Strips run along +Z and lie flush on the ground.
pub(super) use super::strips::beyond;
use super::{
    Pole,
    noise::{hills, mix, smooth},
    strips::{self, crags, land, strip},
};
use oxel_ground::{Column, Domain, Location};
use std::f64::consts::TAU;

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
/// Packed snow for the lanes between the strips and the start pad.
const ROLLED: Kind = kind("Rolled snow", [500., 0.7, 0.3, 0., 0.3]);
/// Deep wind-deposited powder for sheltered hollows.
const POCKET: Kind = kind("Deep powder", [155., 0.25, 0.35, 0., 0.85]);
/// Wind-scoured firm snow for exposed crests.
const SLAB: Kind = kind("Packed by wind", [340., 0.65, 0.3, 0., 0.22]);

/// Bounds of the flat field (`strips::FIELD`), used to feather the outer pad edge.
const FIELD_LOW: [f64; 2] = [-62., -30.];
const FIELD_HIGH: [f64; 2] = [48., 205.];
/// Width of the feathered transition from rolled snow to settled snow inside the field edge, m.
const PAD_FEATHER: f64 = 12.;
/// Distance inside a strip edge where its kind blends cleanly with rolled snow, m.
const STRIP_BLEND: f64 = 2.0;

/// Distances where `strips::land` and `strips::crags` first turn non-zero, m.
const LAND_START: f64 = 4.;
const CRAGS_START: f64 = 120.;

/// Unit vector along and across the starting wind (`towards = 1.2 rad`).
const WIND_ALONG: [f64; 2] = [0.932_039, 0.362_358];
const WIND_ACROSS: [f64; 2] = [-0.362_358, 0.932_039];

/// The foot of the main slope, which rises towards -X.
const FOOT: f64 = -66.;

/// Shape of the curving, asymmetric wind-sculpted bank along the western edge.
struct BankShape {
    /// Uncurved centerline `[x, z]`, m.
    at: [f64; 2],
    /// Half-length along Z and end taper distance, m.
    half_len: f64,
    taper: f64,
    /// Flank widths on the steeper lee (+X, facing the field) and gentler windward (-X) sides, m.
    lee_width: f64,
    wind_width: f64,
    /// Maximum extra widening factor at crest scallops.
    flare: f64,
    /// Crest height mean and sway amplitude, m.
    crest_base: f64,
    crest_sway: f64,
    /// Lateral curve amplitude and wavelength along Z, m.
    meander_amp: f64,
    meander_len: f64,
}
const BANK: BankShape = BankShape {
    at: [-73., 115.],
    half_len: 44.,
    taper: 12.,
    lee_width: 7.4,
    wind_width: 11.5,
    flare: 0.14,
    crest_base: 2.05,
    crest_sway: 0.45,
    meander_amp: 2.4,
    meander_len: 54.,
};

/// Shape of the eastern ridge, sheltered bowl, and mogul run (`+X` flank).
struct EastRun {
    ridge_x: f64,
    ridge_sway: f64,
    ridge_width: f64,
    ridge_height: f64,
    bowl_x: f64,
    bowl_width: f64,
    bowl_dip: f64,
    mogul_height: f64,
}
const EAST: EastRun = EastRun {
    ridge_x: 124.,
    ridge_sway: 9.,
    ridge_width: 34.,
    ridge_height: 8.5,
    bowl_x: 84.,
    bowl_width: 18.,
    bowl_dip: 1.15,
    mogul_height: 1.05,
};

/// Shape of the north overlook ridge beyond the far end of the strips (`+Z`).
struct NorthRidge {
    z: f64,
    sway: f64,
    width: f64,
    height: f64,
    saddle_share: f64,
    saddle_width: f64,
}
const NORTH: NorthRidge = NorthRidge {
    z: 262.,
    sway: 14.,
    width: 36.,
    height: 10.5,
    saddle_share: 0.28,
    saddle_width: 30.,
};

/// Smooth cross-section from 1 at `r = 0` to 0 at `r = 1`, flat at both ends,
/// with peak slope `1 / (1 - ROUND)` so flanks stay well inside snow repose.
fn ridge_profile(r: f64) -> f64 {
    const ROUND: f64 = 0.18;
    let r = r.clamp(0., 1.);
    let s = 1. / (1. - ROUND);
    if r < ROUND {
        1. - 0.5 * s * r * r / ROUND
    } else if r > 1. - ROUND {
        let d = 1. - r;
        0.5 * s * d * d / ROUND
    } else {
        1. - s * (r - 0.5 * ROUND)
    }
}

/// Lateral centerline of the bank at `z`, curving gently along the field edge.
fn bank_center_x(z: f64) -> f64 {
    let dz = z - BANK.at[1];
    let wave = (dz * TAU / BANK.meander_len).sin()
        + 0.3 * (dz * TAU / (BANK.meander_len * 0.47) + 1.1).sin();
    BANK.at[0] + BANK.meander_amp * (wave / 1.3)
}

/// Scalloped crest height of the bank at `z`, in `[1.6, 2.5]` m.
fn bank_crest(z: f64) -> f64 {
    let dz = z - BANK.at[1];
    let wave = 0.65 * (dz * TAU / 40. + 0.5).cos() + 0.35 * (dz * TAU / 22. - 0.8).sin();
    BANK.crest_base + BANK.crest_sway * wave
}

/// Height of the curving wind-sculpted bank above the surrounding snowfield.
fn bank([x, z]: [f64; 2]) -> f64 {
    let dz = z - BANK.at[1];
    if dz.abs() >= BANK.half_len {
        return 0.;
    }
    let max_lee = BANK.lee_width * (1. + BANK.flare);
    let max_wind = BANK.wind_width * (1. + BANK.flare);
    if x > BANK.at[0] + BANK.meander_amp + max_lee || x < BANK.at[0] - BANK.meander_amp - max_wind {
        return 0.;
    }
    let center = bank_center_x(z);
    let spread = 1. + BANK.flare * (0.5 + 0.5 * (dz * TAU / 31. + 0.4).sin());
    let width = if x >= center {
        BANK.lee_width * spread
    } else {
        BANK.wind_width * spread
    };
    let r = (x - center).abs() / width;
    if r >= 1. {
        return 0.;
    }
    let along = smooth(0., BANK.taper, BANK.half_len - dz.abs());
    bank_crest(z) * ridge_profile(r) * along
}

/// Parallel wind-carved drift waves across open snow outside the field.
fn sastrugi([x, z]: [f64; 2], out: f64) -> f64 {
    if out <= 2. || out >= 280. {
        return 0.;
    }
    let across_w = WIND_ACROSS[0] * x + WIND_ACROSS[1] * z;
    let along_w = WIND_ALONG[0] * x + WIND_ALONG[1] * z;
    let wobble = 2.8 * (along_w * 0.045).sin() + 1.4 * (along_w * 0.11 + 1.7).cos();
    let ridge = (0.5 + 0.5 * ((across_w + wobble) * 0.31).sin()).powf(1.6) - 0.38;
    let fine = 0.35 * ((across_w - 0.4 * wobble) * 0.62 + 0.9).sin();
    (0.28 * ridge + 0.08 * fine) * smooth(2., 28., out) * (1. - smooth(150., 280., out))
}

/// Eastern ridge, sheltered powder bowl, and mogul run. Returns `(height, bowl_share, crest_rock)`.
fn east_run([x, z]: [f64; 2]) -> (f64, f64, f64) {
    if !(48. ..210.).contains(&x) || !(12. ..192.).contains(&z) {
        return (0., 0., 0.);
    }
    let lz = smooth(18., 52., z) * (1. - smooth(150., 188., z));
    let ridge_x = EAST.ridge_x + EAST.ridge_sway * ((z - 100.) * TAU / 130.).sin();
    let r_dx = (x - ridge_x) / EAST.ridge_width;
    let ridge = EAST.ridge_height * (-1.4 * r_dx * r_dx).exp() * lz;

    let b_dx = (x - EAST.bowl_x) / EAST.bowl_width;
    let bowl_shape = (-1.4 * b_dx * b_dx).exp() * lz;
    let bowl = -EAST.bowl_dip * bowl_shape;

    let run_x = smooth(50., 62., x) * (1. - smooth(94., 112., x));
    let run_z = smooth(25., 50., z) * (1. - smooth(150., 175., z));
    let wave = (0.5 + 0.5 * (z * 0.26 + 0.6 * (x * 0.14).sin()).sin())
        * (0.5 + 0.5 * (x * 0.24 - 0.5).cos());
    let moguls = EAST.mogul_height * wave * run_x * run_z;

    let pocket = bowl_shape * (1. - wave * 0.55);
    let crest_rock = if ridge > 6.6 {
        let patch = 0.5 + 0.5 * (x * 0.37 + z * 0.21).sin() * (z * 0.29 - x * 0.17).cos();
        smooth(6.6, 8.2, ridge) * smooth(0.32, 0.72, patch) * 0.72
    } else {
        0.
    };
    (ridge + bowl + moguls, pocket, crest_rock)
}

/// Scenic ridge curving beyond the north end of the strips with a central saddle.
fn north_ridge([x, z]: [f64; 2]) -> (f64, f64) {
    if z <= 205. || !(-92. ..100.).contains(&x) || z >= 360. {
        return (0., 0.);
    }
    let lx = smooth(-88., -48., x) * (1. - smooth(52., 96., x));
    let ridge_z = NORTH.z + NORTH.sway * (x * TAU / 150.).cos();
    let dz = (z - ridge_z) / NORTH.width;
    let saddle = 1. - NORTH.saddle_share * (-(x / NORTH.saddle_width).powi(2)).exp();
    let height = NORTH.height * saddle * (-1.4 * dz * dz).exp() * lx * smooth(205., 220., z);
    let rock = if height > 8.4 {
        let patch = 0.5 + 0.5 * (x * 0.31 - z * 0.27).sin() * (x * 0.19 + z * 0.33).cos();
        smooth(8.4, 10.2, height) * smooth(0.35, 0.75, patch) * 0.65
    } else {
        0.
    };
    (height, rock)
}

/// The top of the snow without the bank, returning `(height, bowl_pocket, crest_rock)`.
fn surface_parts(at: [f64; 2], out: f64) -> (f64, f64, f64) {
    if out <= 0. {
        return (0., 0., 0.);
    }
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
    // Keep the drivable test ramp corridor smooth while sculpting flanking chutes and crest swells.
    let ramp_core = smooth(20., 32., z) * (1. - smooth(58., 72., z)) * (1. - smooth(24., 42., up));
    let shoulder = along * smooth(4., 18., up) * (1. - ramp_core);
    let chutes = 1.6 * (z * 0.085 + 0.5 * (up * 0.06).sin()).sin() * shoulder;
    let crest_swell = 2.1
        * (0.5 + 0.5 * (z * 0.055 + 1.2).cos())
        * along
        * smooth(24., 52., up)
        * (1. - smooth(75., 115., up));
    let slope_rock = if crest_swell > 1.7 && up > 36. {
        let patch = 0.5 + 0.5 * (x * 0.25 + z * 0.19).cos() * (z * 0.23 - x * 0.29).sin();
        smooth(1.7, 2.05, crest_swell) * smooth(0.45, 0.82, patch) * 0.55
    } else {
        0.
    };

    let base_land = if out > LAND_START { land(at) } else { 0. };
    let damp_slope = along * smooth(0., 6., up) * (1. - smooth(45., 80., up));
    let (east_h, east_pocket, east_rock) = east_run(at);
    let (north_h, north_rock) = north_ridge(at);
    let ripples = sastrugi(at, out) * (1. - 0.75 * ramp_core);

    let height =
        slope + chutes + crest_swell + east_h + north_h + ripples + mix(base_land, 0., damp_slope);
    let rock = east_rock.max(north_rock).max(slope_rock);
    (height, east_pocket, rock)
}

/// The top of the snow, without the bank.
fn surface(at: [f64; 2]) -> f64 {
    surface_parts(at, beyond(at)).0
}

/// How far inside the field margin a point lies blended towards natural snow (`0` on the inner pad, `1` at the edge).
fn pad_edge([x, z]: [f64; 2]) -> f64 {
    let margin = (x - FIELD_LOW[0])
        .min(FIELD_HIGH[0] - x)
        .min(z - FIELD_LOW[1])
        .min(FIELD_HIGH[1] - z);
    let waver = 2.8 * (x * 0.08 + z * 0.06).sin() + 1.6 * (z * 0.13 - x * 0.05).cos();
    1. - smooth(0., PAD_FEATHER, margin + waver)
}

fn mix_kind(a: Kind, b: Kind, t: f64) -> Kind {
    Kind {
        label: if t >= 0.5 { b.label } else { a.label },
        density: mix(a.density, b.density, t),
        bond: mix(a.bond, b.bond, t),
        grain_mm: mix(a.grain_mm, b.grain_mm, t),
        water: mix(a.water, b.water, t),
        depth: mix(a.depth, b.depth, t),
    }
}

/// Blend snow properties and depth for a point using precomputed `out` and `bank_h`.
fn snow_cover(at: [f64; 2], out: f64, bank_h: f64, pocket: f64, height: f64) -> (Kind, f64) {
    if let Some((i, inside)) = strip(at) {
        let kind = STRIPS[i];
        if inside >= STRIP_BLEND {
            return (kind, kind.depth);
        }
        let t = smooth(0., STRIP_BLEND, inside);
        let blended = mix_kind(ROLLED, kind, t);
        return (
            Kind {
                label: kind.label,
                ..blended
            },
            blended.depth,
        );
    }
    if out <= 0. {
        let edge = pad_edge(at);
        if edge <= 0. {
            return (ROLLED, ROLLED.depth);
        }
        let ripple = 0.03 * (at[0] * 0.21 + at[1] * 0.17).sin();
        let cover = mix_kind(ROLLED, SETTLED, edge * 0.85);
        return (
            Kind {
                label: ROLLED.label,
                ..cover
            },
            cover.depth + ripple * edge,
        );
    }
    // Drifts, deeper powder in sheltered hollows, firmer wind-scoured slab on high crests,
    // and thin where the wind takes it, so that grass looks out there.
    let drifts = 0.06 * hills(at, 11., 21) + 0.1 * hills(at, 60., 22);
    let fade = smooth(0., 8., out);
    let mut cover = SETTLED;
    let swept = 0.42
        * smooth(0.15, 0.6, hills(at, 26., 23))
        * smooth(4., 16., out)
        * (1. - smooth(0.05, 0.4, pocket));
    let mut depth = (0.42 + drifts * fade - swept).max(0.05) + bank_h;
    if bank_h <= 0. {
        if pocket > 0.05 {
            let t = smooth(0.05, 0.75, pocket);
            cover = mix_kind(cover, POCKET, t);
            depth += (POCKET.depth - 0.42) * t;
        }
        let scour = smooth(5.5, 9.5, height) * (1. - smooth(0.05, 0.4, pocket));
        if scour > 0. {
            cover = mix_kind(cover, SLAB, scour);
            depth = mix(depth, SLAB.depth, scour * 0.65);
        }
    }
    (cover, depth.max(0.05))
}

/// What the lab calls a place.
pub fn name(at: Location) -> &'static str {
    let [x, _, z] = at.relative_to(Location::ZERO);
    let p = [x, z];
    if let Some((i, _)) = strip(p) {
        return STRIPS[i].label;
    }
    let bank_h = bank(p);
    if bank_h > 0. {
        return "Bank of settled snow";
    }
    let out = beyond(p);
    if out <= 0. {
        return ROLLED.label;
    }
    let (height, pocket, _) = surface_parts(p, out);
    snow_cover(p, out, bank_h, pocket, height).0.label
}

pub fn poles() -> Vec<Pole> {
    strips::poles(surface)
}

pub fn world(_: &super::Site, _: u32) -> Domain {
    Domain::new_with_pickup(super::Air(AIR, super::firs::grown))
}

pub(super) fn column(at: [f64; 2]) -> Column {
    let out = beyond(at);
    let bank_h = if out > 0. { bank(at) } else { 0. };
    let (base_h, pocket, crest_rock) = surface_parts(at, out);
    let (kind, depth) = snow_cover(at, out, bank_h, pocket, base_h);
    let ground = base_h + bank_h - depth;
    let far_rock = if out > CRAGS_START { crags(at) } else { 0. };
    let rock = far_rock.max(crest_rock).clamp(0., 1.);
    let mut land = Column {
        height: ground,
        soil: [0.04, 0., 0.36, 0.].map(|m| m * (1. - rock)),
        compaction: 0.6,
        moisture: 0.2,
        snow_depth: depth * (1. - rock),
        snow_density: kind.density,
        snow_bond: kind.bond,
        snow_grain_mm: kind.grain_mm,
        snow_water: kind.water,
        hardness: 0.85,
        joints: 0.3,
        ..Column::default()
    };
    land.blend_ground(oxel_ground::GroundKind::Meadow, 1. - rock);
    land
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

    #[test]
    fn bank_is_curving_asymmetric_scalloped_and_stable() {
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_crest = f64::INFINITY;
        let mut max_crest = f64::NEG_INFINITY;
        for iz in (BANK.at[1] - BANK.half_len + 1.) as i32..(BANK.at[1] + BANK.half_len) as i32 {
            let z = f64::from(iz);
            let cx = bank_center_x(z);
            min_x = min_x.min(cx);
            max_x = max_x.max(cx);
            if (z - BANK.at[1]).abs() < BANK.half_len - BANK.taper {
                let h = bank([cx, z]);
                min_crest = min_crest.min(h);
                max_crest = max_crest.max(h);
            }
        }
        assert!(max_x - min_x > 3.0, "bank should curve laterally");
        assert!(
            min_crest >= 1.55 && max_crest <= 2.55 && max_crest - min_crest > 0.5,
            "unexpected crest range: {min_crest}..{max_crest}"
        );
        // Leeward (+X) face should be steeper than windward (-X) face at midpoint.
        let z = BANK.at[1];
        let cx = bank_center_x(z);
        let lee_drop = bank([cx, z]) - bank([cx + 4., z]);
        let wind_drop = bank([cx, z]) - bank([cx - 4., z]);
        assert!(
            lee_drop > wind_drop * 1.25,
            "bank should be steeper on lee side: {lee_drop} vs {wind_drop}"
        );
        // Verify gradient stays <= 0.45 everywhere across the bank footprint.
        let step = 0.5;
        let mut max_grad = 0_f64;
        for ix in -180..-120 {
            let x = f64::from(ix) * step;
            for iz in 140..320 {
                let z = f64::from(iz) * step;
                let h = bank([x, z]);
                let gx = (bank([x + step, z]) - h) / step;
                let gz = (bank([x, z + step]) - h) / step;
                max_grad = max_grad.max(gx.hypot(gz));
            }
        }
        assert!(max_grad <= 0.45, "bank slope too steep: {max_grad}");
    }

    #[test]
    fn terrain_has_sastrugi_east_run_north_ridge_and_crest_outcrops() {
        // Sastrugi ripple height varies outside the field without disturbing the pad.
        let s_vals: Vec<f64> = (0..20)
            .map(|k| sastrugi([88., 50. + f64::from(k) * 2.5], 40.))
            .collect();
        let s_span = s_vals.iter().copied().fold(f64::NEG_INFINITY, f64::max)
            - s_vals.iter().copied().fold(f64::INFINITY, f64::min);
        assert!(s_span > 0.15, "sastrugi too flat: {s_span}");
        assert_eq!(surface([0., 0.]), 0.);

        // East ridge rises above the bowl and carries rock outcrops on high crests.
        let east_crest = surface([EAST.ridge_x, 100.]);
        let east_bowl = surface([EAST.bowl_x, 100.]);
        assert!(
            east_crest - east_bowl > 6.0,
            "east ridge/bowl relief too small: {east_crest} vs {east_bowl}"
        );
        let found_east_rock = (90..150).any(|z| {
            let z = f64::from(z);
            let rx = EAST.ridge_x + EAST.ridge_sway * ((z - 100.) * TAU / 130.).sin();
            (0..5).any(|dx| surface_parts([rx + f64::from(dx), z], 75.).2 > 0.2)
        });
        assert!(found_east_rock, "expected rock outcrops on east ridge");

        // North overlook rises behind the strips with a central saddle.
        let north_saddle = surface([0., NORTH.z + NORTH.sway]);
        let north_shoulder = surface([40., NORTH.z + NORTH.sway * (40. * TAU / 150.).cos()]);
        assert!(
            north_saddle > 5.0 && north_shoulder > north_saddle + 1.0,
            "north ridge missing saddle: {north_saddle} vs {north_shoulder}"
        );

        // Outer pad margin feathers away from flat rolled snow while staying flush.
        let edge_c = column([-60., 100.]);
        assert!(edge_c.snow_density < ROLLED.density);
        assert!((edge_c.height + edge_c.snow_depth).abs() < 1e-9);
    }

    /// A field on which nobody moved stays as it was laid, bank and slope too.
    #[test]
    fn the_field_rests_until_someone_drives() {
        let map = crate::maps::find("snow").unwrap();
        for key in ["deep", "wet", "bank", "slope"] {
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
