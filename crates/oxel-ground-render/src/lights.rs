//! Local lights shared across terrain, solids, trees, water and haze.
//!
//! Any emitter — flames today, vehicle headlights and lamps tomorrow — fills
//! [`Light`]s in physical SI units. The renderer packs the brightest [`LIGHTS`]
//! into the frame uniform each frame.
use crate::{Actors, Flame, camera::FAR, flames};
use bytemuck::{Pod, Zeroable};
use glam::{DVec3, Vec3, Vec4};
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
const SPREAD_PER_M: f32 = 0.5;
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
#[derive(Clone, Copy, Debug, Default, PartialEq)]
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

impl Light {
    /// An omnidirectional light shining in all directions.
    pub fn point(at: Location, light: [f32; 3], reach: f32, size: f32) -> Self {
        Self {
            at,
            light,
            reach,
            size,
            ..Self::default()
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
            way,
            cone,
            ..Self::point(at, light, reach, size)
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
    Vec3::from(rgb).max_element()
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
    let way = Vec3::from(f.way.map(|v| (v / long) as f32));
    let fan = f.opens > FAN_RAD && (f.cell <= 0. || f.cell >= f.length);
    let has_ground = !fan && f.ground > 0. && f.ground < f.length;
    let when = |yes: bool, value: f32| if yes { value } else { 0. };
    let ground = when(has_ground, f.ground);
    let jet_len = if has_ground { f.ground } else { f.length };
    let spreads = when(has_ground, (f.length - f.ground) * SPREAD_PER_M);

    // Radiance times the area that shines: the mouth, the body with its shocks and the tail,
    // along the jet and where it spreads over the ground.
    let light = |rgb: [f32; 3], area: f32| Vec3::from(rgb).max(Vec3::ZERO) * area;
    let strong = (f.uneven.abs() * SHOCK_GAIN).min(1.);
    let a_spots = SHOCK_AREA * f.width * jet_len * strong * (look.shocks as f32).max(0.);
    let a_body = if fan {
        2. * f.exit * f.exit
    } else {
        0.25 * f.width * jet_len
    };
    let mouth = light(f.mouth, FRAC_PI_4 * f.exit * f.exit);
    let shocked = !fan && f.cell > 0. && f.cell < f.length;
    let core = light(f.body, a_body) + light(f.spots, when(shocked, a_spots));
    let tail_jet = light(f.tail, when(!fan, TAIL_JET_WIDTH * f.width * jet_len));
    let a_sheet = (0.5 + 0.25) * PI * spreads * spreads;
    let tail_sheet = Vec3::from(f.tail).max(Vec3::ZERO) * Vec3::from(SHEET_EMBER) * a_sheet;
    let sum = mouth + core + (tail_jet + tail_sheet);
    let total = sum.max_element();
    if !sum.is_finite() || total < DARK {
        return None;
    }
    let [p_mouth, p_core, p_tail_jet, p_sheet] =
        [mouth, core, tail_jet, tail_sheet].map(Vec3::max_element);

    // Flicker strictly in phase with `flames.wgsl::flame_flow`, proportional to turbulent tail share.
    let turb_share = (p_tail_jet + p_sheet) / total;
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
    let light = sum * (bright * (1. + amp * wave).max(0.5));

    // Energy-weighted centroid along the jet, smoothly blended toward the lifted pad sheet.
    let p_jet = p_mouth + p_core + p_tail_jet;
    let s_jet = if fan || p_jet <= 0. {
        f.exit
    } else {
        (p_mouth * 0.5 * f.exit + p_core * 0.25 * jet_len + p_tail_jet * 0.5 * jet_len) / p_jet
    };
    let w_sheet = (p_sheet / total).clamp(0., 1.);
    let sheet_radius = (0.5 * f.width + SHEET_RADIUS_SHARE * spreads).clamp(0.5, MAX_SHEET_RADIUS);
    let up = if way.y < -0.5 { Vec3::Y } else { -way };
    let jet_off = way * s_jet;
    let off = jet_off + (way * ground + up * sheet_radius - jet_off) * w_sheet;
    let size = if fan {
        f.exit
    } else {
        let jet_radius = (0.5 * f.width + JET_RADIUS_SHARE * jet_len).max(0.5 * f.exit);
        (jet_radius + (sheet_radius - jet_radius) * w_sheet).max(0.5 * f.exit)
    };
    let at = f.at.translated(off.as_dvec3().to_array());
    let light = light.to_array();
    Some((
        Light::point(at, light, reach_of(light, size), size),
        w_sheet,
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
    for (next, next_sheet) in flames
        .iter()
        .filter_map(|f| from_flame_with_sheet(f, time, look))
    {
        let apart = |e: &Light| DVec3::from(next.at.relative_to(e.at));
        let Some(idx) = scratch.iter().position(|e| {
            let limit = f64::from(2. * (e.size + next.size));
            apart(e).length_squared() <= limit * limit
        }) else {
            scratch.push(next);
            sheet_shares.push(next_sheet);
            continue;
        };
        let d = apart(&scratch[idx]);
        let existing = &mut scratch[idx];
        let [pa, pb] = [existing.light, next.light].map(peak);
        let w = f64::from(pb / (pa + pb).max(1e-6));
        let (wa, wb) = ((1. - w) as f32, w as f32);
        existing.at = existing.at.translated((d * w).to_array());
        existing.light = std::array::from_fn(|c| existing.light[c] + next.light[c]);
        existing.size = (wa * existing.size * existing.size
            + wb * next.size * next.size
            + wa * wb * d.length_squared() as f32)
            .sqrt();
        existing.reach = reach_of(existing.light, existing.size);
        sheet_shares[idx] = wa * sheet_shares[idx] + wb * next_sheet;
    }

    // Smoothly expand wide ground-fire clusters into a centre lobe plus a horizontal ring
    // gated by ground-sheet share so outward-facing hulls receive firelight without a
    // single-frame pop on climb/landing or relaxing the strict geometric normal clamp.
    for (i, sheet_share) in sheet_shares.into_iter().enumerate() {
        let base = scratch[i];
        let dimmed = |share: f32| base.light.map(|v| v * share);
        let t = ((base.size - RING_LO) / (RING_HI - RING_LO)).clamp(0., 1.);
        let smooth = t * t * ((1. + 2.) - 2. * t);
        let ring = 0.5 * smooth * sheet_share;
        if ring <= RING_MIN_SHARE {
            continue;
        }
        let ring_r = f64::from(base.size * RING_OFFSET_SHARE);
        let lobe = dimmed(ring / (RING_LOBES as f32));
        let ring_size = (0.5 * base.size).max(1.);
        scratch[i].light = dimmed(1. - ring);
        scratch[i].reach = reach_of(scratch[i].light, scratch[i].size);
        for k in 0..RING_LOBES {
            let angle = (k as f32) * (TAU / (RING_LOBES as f32));
            let (s, c) = angle.sin_cos();
            let by = [ring_r * f64::from(c), 0., ring_r * f64::from(s)];
            let reach = reach_of(lobe, ring_size);
            scratch.push(Light::point(base.at.translated(by), lobe, reach, ring_size));
        }
    }

    // Explicit actor lights (headlights, lamps) are never merged with each other or flames.
    actors.lights(scratch);

    let seen = |l: &Light| {
        let light = Vec3::from(l.light);
        let sound = light.is_finite()
            && light.max_element() > 0.
            && l.reach.is_finite()
            && l.reach > 0.
            && l.size.is_finite();
        let at = l.at.relative_to(anchor);
        let bound = FAR + f64::from(l.reach);
        if !sound || !at.iter().all(|v| v.abs() < bound) {
            return None;
        }
        let mut aim = Vec4::new(0., 0., 0., -2.);
        if l.cone > 0. && l.cone < PI {
            let way = Vec3::from(l.way);
            let len = way.length();
            if !way.is_finite() || len <= 1e-6 {
                return None;
            }
            aim = (way / len).extend(l.cone.cos().min(MAX_SPOT_COS));
        }
        Some(GpuLight {
            place: Vec3::from(at.map(|v| v as f32)).extend(l.reach),
            light: light.max(Vec3::ZERO).extend(l.size.max(1e-2)),
            aim,
        })
    };
    let strength = |l: &GpuLight| {
        let [r, g, b, _] = l.light.to_array();
        r.max(g).max(b)
    };
    let mut ranked = Vec::with_capacity(scratch.len());
    ranked.extend(scratch.iter().filter_map(seen));
    ranked.sort_by(|a, b| strength(b).total_cmp(&strength(a)));
    let mut lights = [GpuLight::default(); LIGHTS];
    for (slot, light) in lights.iter_mut().zip(&ranked) {
        *slot = *light;
    }
    ([ranked.len().min(LIGHTS) as u32, 0, 0, 0], lights)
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
            .fold(Vec3::ZERO, |acc, l| acc + Vec3::from(l.light))
            .to_array();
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
