//! Local lights shared across terrain, solids, trees, water and haze.
//!
//! Any emitter — flames today, vehicle headlights and lamps tomorrow — fills
//! [`Light`]s in physical SI units. The renderer packs the brightest [`LIGHTS`]
//! into the frame uniform each frame.
use crate::{Actors, Flame, camera::FAR, flames};
use bytemuck::{Pod, Zeroable};
use glam::Vec4;
use oxel_ground::Location;
use std::f32::consts::{FRAC_PI_4, PI, TAU};

/// Maximum number of local lights active in one frame.
pub const LIGHTS: usize = 8;

/// Radiant intensity below which a flame casts no perceptible light, W/sr.
const DARK: f32 = 1e-2;
/// Hard ceiling on a flame light's reach, m.
const MAX_REACH: f32 = 1e3;
/// Radians from which a plume fans out into a vacuum instead of a collimated jet.
const FAN_RAD: f32 = 0.25;
/// Pad-fire radius per metre of remaining flame length, matching `flames.wgsl`.
const SPREAD_PER_M: f32 = 2. / (1. + 2.);
/// Eddy renewals per second, matching `FLAME_RENEWS` in `flames.wgsl`.
const RENEWS_HZ: f32 = 1. + 2.;
/// Effective radiating width multiplier of the turbulent afterburning shear mantle.
const TAIL_JET_WIDTH: f32 = 2. + 0.5;
/// Fractional area of bright shock-diamond knots along a jet (`flames.wgsl`).
const SHOCK_AREA: f32 = 2. * 1e-2;
/// Factor converting pressure mismatch `|uneven|` into shock visibility (`flames.wgsl`).
const SHOCK_GAIN: f32 = 1. + 0.5;
/// Fraction of a jet's length that defines its extended source radius in flight.
const JET_RADIUS_SHARE: f32 = 1e-1;
/// Fraction of a pad sheet's spread radius used as its effective light radius and lift.
const SHEET_RADIUS_SHARE: f32 = 0.25 + 1e-1;
/// Ceiling on a pad sheet's source radius and lift above the pad, m.
const MAX_SHEET_RADIUS: f32 = 2. + 1. + 0.5;
/// Cooling soot tint on a pad fire sheet, matching `ember` in `flames.wgsl`.
const SHEET_EMBER: [f32; 3] = [1., 0.5 + 0.25, 0.5];
/// Number of horizontal ring lobes representing a wide ground-fire sheet around a vehicle.
const RING_LOBES: usize = 3;
/// Source radius in metres where pad-fire ring expansion begins to fade in.
const RING_LO: f32 = 1.;
/// Source radius in metres where pad-fire ring expansion reaches full share.
const RING_HI: f32 = 2. + 1.;
/// Minimum ring intensity share below which ring lobes are omitted.
const RING_MIN_SHARE: f32 = 1e-3;
/// Ring lobe offset as a multiple of the sheet source radius, placing lobes outside the hull.
const RING_OFFSET_SHARE: f32 = 1. + 0.5;
/// Maximum spotlight cosine so `smoothstep` never collapses to `[1, 1]`.
const MAX_SPOT_COS: f32 = 1. - 1e-4;

/// One local light source in the scene: a lamp, headlight, fire or glowing jet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// World position of the source.
    pub at: Location,
    /// Radiant intensity leaving the source in W/sr, linear red, green and blue.
    pub light: [f32; 3],
    /// Distance in metres at which the light fades smoothly to zero.
    pub reach: f32,
    /// Effective source radius in metres, preventing singularities up close.
    pub size: f32,
    /// Unit aim direction for a directed beam; ignored when [`Self::cone`] is zero or less.
    pub way: [f32; 3],
    /// Beam half-angle in radians (`0 < cone < PI`); zero or less shines in all directions.
    pub cone: f32,
}

impl Default for Light {
    fn default() -> Self {
        Self {
            at: Location::ZERO,
            light: [0.; 3],
            reach: 0.,
            size: 0.,
            way: [0.; 3],
            cone: 0.,
        }
    }
}

impl Light {
    /// An omnidirectional light shining in all directions.
    pub fn point(at: Location, light: [f32; 3], reach: f32, size: f32) -> Self {
        Self {
            at,
            light,
            reach,
            size,
            way: [0.; 3],
            cone: 0.,
        }
    }

    /// A directed beam such as a headlight or floodlight. `cone` is the half-angle in radians.
    pub fn spot(
        at: Location,
        light: [f32; 3],
        reach: f32,
        size: f32,
        way: [f32; 3],
        cone: f32,
    ) -> Self {
        Self {
            at,
            light,
            reach,
            size,
            way,
            cone,
        }
    }
}

/// GPU representation of one local light, matching `LocalLight` in `frame.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct GpuLight {
    /// Anchor-relative position in metres, and reach in metres.
    pub place: Vec4,
    /// Radiant intensity in W/sr, and source radius in metres.
    pub light: Vec4,
    /// Unit aim direction, and cosine of beam half-angle (`-2` when omnidirectional).
    pub aim: Vec4,
}

fn peak(rgb: [f32; 3]) -> f32 {
    rgb[0].max(rgb[1]).max(rgb[2])
}

fn scale(rgb: [f32; 3], k: f32) -> [f32; 3] {
    rgb.map(|v| v * k)
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn finite3(v: [f32; 3]) -> bool {
    v.into_iter().all(f32::is_finite)
}

fn reach_of(intensity: [f32; 3], size: f32) -> f32 {
    (2. * peak(intensity))
        .sqrt()
        .max(2. * size.max(0.5))
        .min(MAX_REACH)
}

/// Deterministic value in `[-1, 1]` for one eddy generation of a flame.
fn eddy_wave(seed: u32, gen_id: i32) -> f32 {
    let mixed = seed
        .wrapping_mul(0x9E37_79B9)
        .wrapping_add((gen_id as u32).wrapping_mul(0x85EB_CA6B));
    let h = (mixed ^ (mixed >> 16)).wrapping_mul(0x7FEB_352D);
    let unit = ((h ^ (h >> 15)) >> 16) as f32 / f32::from(u16::MAX);
    2. * unit - 1.
}

/// Derive a physical local light from one flame, flickering in lockstep with its eddies,
/// together with the fraction of its intensity coming from a ground-fire sheet (`0..=1`).
fn from_flame_with_sheet(f: &Flame, time: f32, look: &flames::Look) -> Option<(Light, f32)> {
    let bright = (look.brightness as f32).max(0.);
    let long = f.way.iter().map(|v| v * v).sum::<f64>().sqrt();
    let valid = f.length > 0. && f.exit > 0. && f.width > 0. && long > 0. && long.is_finite();
    if !valid || bright <= 0. {
        return None;
    }
    let way = f.way.map(|v| (v / long) as f32);
    let fan = f.opens > FAN_RAD && (f.cell <= 0. || f.cell >= f.length);
    let has_ground = !fan && f.ground > 0. && f.ground < f.length;
    let jet_len = if has_ground { f.ground } else { f.length };
    let spreads = if has_ground {
        (f.length - f.ground) * SPREAD_PER_M
    } else {
        0.
    };

    let a_mouth = FRAC_PI_4 * f.exit * f.exit;
    let a_body = if fan {
        2. * f.exit * f.exit
    } else {
        0.25 * f.width * jet_len
    };
    let strong = (f.uneven.abs() * SHOCK_GAIN).min(1.);
    let a_spots = if !fan && f.cell > 0. && f.cell < f.length {
        SHOCK_AREA * f.width * jet_len * strong * (look.shocks as f32).max(0.)
    } else {
        0.
    };
    let a_tail_jet = if fan {
        0.
    } else {
        TAIL_JET_WIDTH * f.width * jet_len
    };
    let a_sheet = if has_ground {
        0.5 * PI * spreads * spreads
    } else {
        0.
    };

    let mouth = scale(f.mouth.map(|v| v.max(0.)), a_mouth);
    let body = scale(f.body.map(|v| v.max(0.)), a_body);
    let spots = scale(f.spots.map(|v| v.max(0.)), a_spots);
    let tail_jet = scale(f.tail.map(|v| v.max(0.)), a_tail_jet);
    let tail_sheet = std::array::from_fn(|i| f.tail[i].max(0.) * SHEET_EMBER[i] * a_sheet);

    let core = add(body, spots);
    let sum = add(add(mouth, core), add(tail_jet, tail_sheet));
    let total = peak(sum);
    if !finite3(sum) || total < DARK {
        return None;
    }

    // Flicker strictly in phase with `flames.wgsl::flame_flow`, proportional to turbulent tail share.
    let turb_share = (peak(tail_jet) + peak(tail_sheet)) / total;
    let pace = (look.speed as f32).max(1e-1);
    let seed_phase = ((f.seed.wrapping_mul(0x9E37_79B9) >> 16) as f32) / f32::from(u16::MAX);
    let beat = time * RENEWS_HZ * pace + seed_phase;
    let a = beat.floor();
    let b = (beat + 0.5).floor();
    let p = beat - a;
    let share = (2. * p - 1.).abs();
    let norm = (1. - 2. * share * (1. - share)).max(0.25).sqrt().recip();
    let wave = ((1. - share) * eddy_wave(f.seed, a as i32)
        + share * eddy_wave(f.seed.wrapping_add(1), b as i32))
        * norm;
    let amp = 0.5 * 1e-1 * (look.turbulence as f32).clamp(0., 2.) * turb_share;
    let gain = bright * (1. + amp * wave).max(0.5);
    let light = scale(sum, gain);

    // Energy-weighted centroid along the jet, smoothly blended toward the lifted pad sheet.
    let p_mouth = peak(mouth);
    let p_core = peak(core);
    let p_tail_jet = peak(tail_jet);
    let p_jet = p_mouth + p_core + p_tail_jet;
    let s_jet = if fan || p_jet <= 0. {
        f.exit
    } else {
        (p_mouth * 0.5 * f.exit + p_core * 0.25 * jet_len + p_tail_jet * 0.5 * jet_len) / p_jet
    };
    let w_sheet = (peak(tail_sheet) / total).clamp(0., 1.);
    let jet_off = scale(way, s_jet);
    let sheet_radius = (0.5 * f.width + SHEET_RADIUS_SHARE * spreads).clamp(0.5, MAX_SHEET_RADIUS);
    let off = if has_ground {
        let up = if way[1] < -0.5 {
            [0., 1., 0.]
        } else {
            scale(way, -1.)
        };
        let sheet_off = add(scale(way, f.ground), scale(up, sheet_radius));
        [
            jet_off[0] + (sheet_off[0] - jet_off[0]) * w_sheet,
            jet_off[1] + (sheet_off[1] - jet_off[1]) * w_sheet,
            jet_off[2] + (sheet_off[2] - jet_off[2]) * w_sheet,
        ]
    } else {
        jet_off
    };

    let size = if fan {
        f.exit
    } else if has_ground {
        let jet_radius = (0.5 * f.width + JET_RADIUS_SHARE * jet_len).max(0.5 * f.exit);
        (jet_radius + (sheet_radius - jet_radius) * w_sheet).max(0.5 * f.exit)
    } else {
        (0.5 * f.width + JET_RADIUS_SHARE * jet_len).max(0.5 * f.exit)
    };
    let reach = reach_of(light, size);
    let sheet_share = if has_ground { w_sheet } else { 0. };
    Some((
        Light::point(f.at.translated(off.map(f64::from)), light, reach, size),
        sheet_share,
    ))
}

#[cfg(test)]
pub(crate) fn from_flame(f: &Flame, time: f32, look: &flames::Look) -> Option<Light> {
    from_flame_with_sheet(f, time, look).map(|(l, _)| l)
}

/// Merge nearby flame lights into clusters, append explicit actor lights, and pack
/// the brightest [`LIGHTS`] relative to `anchor`.
pub(crate) fn pack(
    flames: &[Flame],
    time: f32,
    look: &flames::Look,
    actors: &dyn Actors,
    anchor: Location,
    scratch: &mut Vec<Light>,
) -> ([u32; 4], [GpuLight; LIGHTS]) {
    scratch.clear();
    let mut sheet_shares: Vec<f32> = Vec::new();
    for f in flames {
        let Some((next, next_sheet)) = from_flame_with_sheet(f, time, look) else {
            continue;
        };
        if let Some(idx) = scratch.iter().position(|e| {
            let d = next.at.relative_to(e.at);
            let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
            let limit = f64::from(2. * (e.size + next.size));
            d2 <= limit * limit
        }) {
            let existing = &mut scratch[idx];
            let pa = peak(existing.light);
            let pb = peak(next.light);
            let w = f64::from(pb / (pa + pb).max(1e-6));
            let d = next.at.relative_to(existing.at);
            let d2 = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) as f32;
            let wa = (1. - w) as f32;
            let wb = w as f32;
            existing.at = existing.at.translated(d.map(|v| v * w));
            existing.light = add(existing.light, next.light);
            existing.size =
                (wa * existing.size * existing.size + wb * next.size * next.size + wa * wb * d2)
                    .sqrt();
            existing.reach = reach_of(existing.light, existing.size);
            sheet_shares[idx] = wa * sheet_shares[idx] + wb * next_sheet;
        } else {
            scratch.push(next);
            sheet_shares.push(next_sheet);
        }
    }

    // Smoothly expand wide ground-fire clusters into a centre lobe plus a horizontal ring
    // gated by ground-sheet share so outward-facing hulls receive firelight without a
    // single-frame pop on climb/landing or relaxing the strict geometric normal clamp.
    let flame_clusters = scratch.len();
    for i in 0..flame_clusters {
        let base = scratch[i];
        let t = ((base.size - RING_LO) / (RING_HI - RING_LO)).clamp(0., 1.);
        let smooth = t * t * ((1. + 2.) - 2. * t);
        let ring = 0.5 * smooth * sheet_shares[i];
        if ring <= RING_MIN_SHARE {
            continue;
        }
        let ring_r = f64::from(base.size * RING_OFFSET_SHARE);
        let ring_share = ring / (RING_LOBES as f32);
        let ring_size = (0.5 * base.size).max(1.);
        scratch[i].light = scale(base.light, 1. - ring);
        scratch[i].reach = reach_of(scratch[i].light, scratch[i].size);
        for k in 0..RING_LOBES {
            let angle = (k as f32) * (TAU / (RING_LOBES as f32));
            let (s, c) = angle.sin_cos();
            let lobe_light = scale(base.light, ring_share);
            scratch.push(Light::point(
                base.at
                    .translated([ring_r * f64::from(c), 0., ring_r * f64::from(s)]),
                lobe_light,
                reach_of(lobe_light, ring_size),
                ring_size,
            ));
        }
    }

    // Explicit actor lights (headlights, lamps) are never merged with each other or flames.
    actors.lights(scratch);

    if scratch.is_empty() {
        return ([0; 4], [GpuLight::default(); LIGHTS]);
    }

    let mut ranked: Vec<(f32, GpuLight)> = Vec::with_capacity(scratch.len());
    for l in scratch.iter() {
        let strength = peak(l.light);
        if !finite3(l.light)
            || strength <= 0.
            || !l.reach.is_finite()
            || l.reach <= 0.
            || !l.size.is_finite()
        {
            continue;
        }
        let rel = l.at.relative_to(anchor);
        let bound = FAR + f64::from(l.reach);
        if !rel.into_iter().all(|v| v.is_finite() && v.abs() < bound) {
            continue;
        }
        let aim = if l.cone > 0. && l.cone < PI {
            if !finite3(l.way) {
                continue;
            }
            let len = (l.way[0] * l.way[0] + l.way[1] * l.way[1] + l.way[2] * l.way[2]).sqrt();
            if len <= 1e-6 {
                continue;
            }
            Vec4::new(
                l.way[0] / len,
                l.way[1] / len,
                l.way[2] / len,
                l.cone.cos().min(MAX_SPOT_COS),
            )
        } else {
            Vec4::new(0., 0., 0., -2.)
        };
        ranked.push((
            strength,
            GpuLight {
                place: Vec4::new(rel[0] as f32, rel[1] as f32, rel[2] as f32, l.reach),
                light: Vec4::new(
                    l.light[0].max(0.),
                    l.light[1].max(0.),
                    l.light[2].max(0.),
                    l.size.max(1e-2),
                ),
                aim,
            },
        ));
    }

    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    let count = ranked.len().min(LIGHTS);
    let mut out = [GpuLight::default(); LIGHTS];
    for (slot, (_, gpu)) in out.iter_mut().zip(ranked.into_iter().take(count)) {
        *slot = gpu;
    }
    ([count as u32, 0, 0, 0], out)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Lamps(Vec<Light>);
    impl Actors for Lamps {
        fn lights(&self, out: &mut Vec<Light>) {
            out.extend_from_slice(&self.0);
        }
    }

    fn booster_flame(at: Location, ground: f32, seed: u32) -> Flame {
        Flame {
            at,
            way: [0., -1., 0.],
            exit: 0.85,
            width: 0.85,
            length: 18.,
            opens: 0.05,
            cell: 2.0,
            uneven: 0.2,
            disk: 0.,
            ground,
            bow: 0.,
            mouth: [40., 90., 250.],
            body: [26., 59., 169.],
            spots: [135., 297., 839.],
            tail: [101., 44., 13.],
            seed,
        }
    }

    #[test]
    fn empty_scene_packs_zero_lights() {
        let mut scratch = vec![];
        let (info, gpu) = pack(
            &[],
            1.5,
            &flames::Look::default(),
            &(),
            Location::ZERO,
            &mut scratch,
        );
        assert_eq!(info[0], 0);
        assert_eq!(gpu, [GpuLight::default(); LIGHTS]);
    }

    #[test]
    fn brightest_lights_win_the_eight_slots_and_stay_separate() {
        let lamps = Lamps(
            (1..=12)
                .map(|i| {
                    let v = i as f32 * 50.;
                    Light::point(Location::new(0.1 * i as f64, 2., 0.), [v, v, v], 30., 0.5)
                })
                .collect(),
        );
        let mut scratch = vec![];
        let (info, gpu) = pack(
            &[],
            0.,
            &flames::Look::default(),
            &lamps,
            Location::ZERO,
            &mut scratch,
        );
        assert_eq!(info[0] as usize, LIGHTS);
        assert_eq!(gpu[0].light.x, 600.);
        assert_eq!(gpu[LIGHTS - 1].light.x, 250.);
        for w in gpu.windows(2) {
            assert!(w[0].light.x >= w[1].light.x);
        }
    }

    #[test]
    fn seven_booster_engines_cluster_and_conserve_intensity() {
        let look = flames::Look::default();
        let flames: Vec<_> = (0..7)
            .map(|i| {
                let a = i as f64 * (std::f64::consts::TAU / 7.);
                let r = if i == 0 { 0. } else { 1.4 };
                booster_flame(Location::new(r * a.cos(), 3.5, r * a.sin()), 3.5, i)
            })
            .collect();
        let single_sum: [f32; 3] = flames
            .iter()
            .filter_map(|f| from_flame(f, 2.0, &look))
            .fold([0.; 3], |acc, l| add(acc, l.light));
        let mut scratch = vec![];
        let (info, gpu) = pack(&flames, 2.0, &look, &(), Location::ZERO, &mut scratch);
        assert_eq!(
            info[0] as usize,
            1 + RING_LOBES,
            "7 pad engines should form 1 centre + {RING_LOBES} ring lobes"
        );
        for c in 0..3 {
            let packed_sum: f32 = (0..info[0] as usize).map(|k| gpu[k].light[c]).sum();
            let diff = (packed_sum - single_sum[c]).abs();
            assert!(
                diff < 1e-1,
                "channel {c}: {} vs {}",
                packed_sum,
                single_sum[c]
            );
        }
        // Pad fire is warm (red > blue), lifted above the ground plane, and clustering
        // overlapping sheets keeps their effective radius near one sheet's radius.
        assert!(gpu[0].light.x > gpu[0].light.z);
        assert!(gpu[0].place.y > 1.0, "lifted pad light: {}", gpu[0].place.y);
        assert!(
            gpu[0].light.w <= MAX_SHEET_RADIUS + 1.0,
            "cluster radius should not grow by sqrt(N): {}",
            gpu[0].light.w
        );
        // In-flight booster plumes (no ground sheet) cluster into 1 warm light.
        let flight_flames: Vec<_> = (0..7)
            .map(|i| {
                let a = i as f64 * (std::f64::consts::TAU / 7.);
                let r = if i == 0 { 0. } else { 1.4 };
                booster_flame(Location::new(r * a.cos(), 25., r * a.sin()), 0., i)
            })
            .collect();
        let (f_info, f_gpu) = pack(
            &flight_flames,
            2.0,
            &look,
            &(),
            Location::ZERO,
            &mut scratch,
        );
        assert_eq!(f_info[0], 1, "7 in-flight booster engines form 1 cluster");
        assert!(
            f_gpu[0].light.x > f_gpu[0].light.z,
            "flight plume should be warm: {:?}",
            f_gpu[0].light
        );
    }

    #[test]
    fn vacuum_fan_is_steady_while_turbulent_pad_fire_breathes_with_time() {
        let look = flames::Look::default();
        let vac = Flame {
            at: Location::new(0., 10., 0.),
            way: [0., -1., 0.],
            exit: 1.4,
            width: 16.,
            length: 27.,
            opens: 1.1,
            cell: 54.,
            mouth: [9., 22., 62.],
            body: [2., 5., 15.],
            seed: 4,
            ..Flame::default()
        };
        let a = from_flame(&vac, 1.0, &look).unwrap();
        let b = from_flame(&vac, 1.25, &look).unwrap();
        assert_eq!(a.light, b.light, "vacuum plume has no turbulent flicker");
        assert!(a.light[2] > a.light[0], "methalox vacuum plume is blue");

        let pad = booster_flame(Location::new(0., 3.5, 0.), 3.5, 9);
        let samples: Vec<_> = (0..10)
            .map(|k| from_flame(&pad, k as f32 * 0.13, &look).unwrap().light[0])
            .collect();
        let lo = samples.iter().copied().fold(f32::INFINITY, f32::min);
        let hi = samples.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            hi > lo * 1.005 && hi < lo * 1.25,
            "pad fire should breathe gently: {lo}..{hi}"
        );
    }

    #[test]
    fn spotlight_cone_packs_unit_direction_and_cosine() {
        let beam = Lamps(vec![Light::spot(
            Location::new(0., 1., 0.),
            [300., 280., 220.],
            50.,
            0.1,
            [0., 0., 2.],
            0.5,
        )]);
        let mut scratch = vec![];
        let (info, gpu) = pack(
            &[],
            0.,
            &flames::Look::default(),
            &beam,
            Location::ZERO,
            &mut scratch,
        );
        assert_eq!(info[0], 1);
        assert!((gpu[0].aim.z - 1.).abs() < 1e-5);
        assert!((gpu[0].aim.w - 0.5_f32.cos()).abs() < 1e-5);

        // Zero direction drops the malformed spotlight; ultra-narrow cones clamp below 1.0.
        let bad_and_tight = Lamps(vec![
            Light::spot(
                Location::new(0., 1., 0.),
                [300., 280., 220.],
                50.,
                0.1,
                [0., 0., 0.],
                0.5,
            ),
            Light::spot(
                Location::new(0., 1., 0.),
                [300., 280., 220.],
                50.,
                0.1,
                [0., 0., 1.],
                1e-6,
            ),
        ]);
        let (info, gpu) = pack(
            &[],
            0.,
            &flames::Look::default(),
            &bad_and_tight,
            Location::ZERO,
            &mut scratch,
        );
        assert_eq!(info[0], 1);
        assert!(gpu[0].aim.w < 1.0);
        // Oversized flame radius never panics in reach_of.
        assert_eq!(reach_of([10., 10., 10.], 600.), MAX_REACH);
    }

    #[test]
    fn pad_fire_ring_fades_smoothly_during_liftoff_and_never_expands_in_flight() {
        let look = flames::Look::default();
        let mut scratch = vec![];
        let mut prev_centre: Option<f32> = None;
        let mut prev_ring: Option<f32> = None;
        for step in 8..=74 {
            let g = step as f32 * 0.25;
            let flames: Vec<_> = (0..7)
                .map(|i| {
                    let a = i as f64 * (std::f64::consts::TAU / 7.);
                    let r = if i == 0 { 0. } else { 1.4 };
                    booster_flame(Location::new(r * a.cos(), f64::from(g), r * a.sin()), g, i)
                })
                .collect();
            let (info, gpu) = pack(&flames, 2.0, &look, &(), Location::ZERO, &mut scratch);
            let centre = gpu[0].light.x;
            let ring: f32 = (1..info[0] as usize).map(|k| gpu[k].light.x).sum();
            let total = centre + ring;
            if let (Some(pc), Some(pr)) = (prev_centre, prev_ring) {
                let scale = total.max(pc + pr).max(1.);
                assert!(
                    (centre - pc).abs() / scale < 0.08,
                    "centre jumped at ground={g}: {pc} -> {centre} (total={total})"
                );
                assert!(
                    (ring - pr).abs() / scale < 0.08,
                    "ring jumped at ground={g}: {pr} -> {ring} (total={total})"
                );
            }
            prev_centre = Some(centre);
            prev_ring = Some(ring);
        }
        assert_eq!(
            prev_ring.unwrap(),
            0.,
            "ring must be zero above plume length"
        );

        // Large vacuum bell and wide in-flight plume never expand into ground ring lobes.
        let huge_vac = Flame {
            at: Location::new(0., 100., 0.),
            way: [0., -1., 0.],
            exit: 5.0,
            width: 30.,
            length: 40.,
            opens: 1.1,
            cell: 80.,
            mouth: [9., 22., 62.],
            body: [2., 5., 15.],
            seed: 1,
            ..Flame::default()
        };
        let (v_info, _) = pack(&[huge_vac], 1.0, &look, &(), Location::ZERO, &mut scratch);
        assert_eq!(v_info[0], 1, "vacuum fan never splits into ground ring");

        let wide_flight = Flame {
            at: Location::new(0., 100., 0.),
            way: [0., -1., 0.],
            exit: 2.0,
            width: 4.0,
            length: 40.,
            opens: 0.05,
            cell: 4.,
            uneven: 0.2,
            ground: 0.,
            mouth: [40., 90., 250.],
            body: [26., 59., 169.],
            spots: [135., 297., 839.],
            tail: [101., 44., 13.],
            seed: 2,
            ..Flame::default()
        };
        let (f_info, _) = pack(
            &[wide_flight],
            1.0,
            &look,
            &(),
            Location::ZERO,
            &mut scratch,
        );
        assert_eq!(
            f_info[0], 1,
            "in-flight plume never splits into ground ring"
        );
    }
}
