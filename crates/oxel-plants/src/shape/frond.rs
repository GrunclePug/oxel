//! Deterministic botanical description of one bracken frond (*Pteridium aquilinum* (L.) Kuhn).
//!
//! Supplies the bare upright stalk, nearly-level rachis, wide-spaced triangular pinnae,
//! individual pinnules, and material contrasts (upper vs lower lamina, young vs mature vs
//! senescing fronds, stipe/rachis vs leaf, and basal-to-apical variation) so renderers can
//! build pinna-by-pinna 3D fronds and high-resolution pinna sheets from the same sourced data.
//! Local coordinates place the stipe foot at the origin, `+Y` upward, and `+Z` along the blade.
use super::stand::dice;
use glam::Vec3;
use oxel_systems::params;

/// Growth and senescence stage of a bracken frond.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FrondAge {
    /// Expanding fresh frond: upright, bright yellow-green lamina, tender olive-green stipe.
    Young,
    /// Full mid-summer woodland bracken: upright bare stipe, nearly-level open deltoid blade.
    Mature,
    /// Late-summer or drought-stressed senescing frond: russet-ochre blade, dark brown stipe.
    Old,
}

/// One sample point along the bracken stipe and rachis, in local metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StalkPoint {
    /// Centreline position from stipe foot, m.
    pub pos: Vec3,
    /// Stalk radius at this station, m.
    pub radius: f32,
    /// Linear sRGB colour (woody brown-olive stipe base transitioning to yellow-green rachis).
    pub rgb: [f32; 3],
}

/// One leaflet (pinnule) along a bracken pinna, in local frond metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pinnule {
    /// Attachment point on the pinna midrib (costa), m.
    pub base: Vec3,
    /// Curved midpoint halfway along the pinnule, m.
    pub middle: Vec3,
    /// Pinnule tip, m.
    pub tip: Vec3,
    /// Unit adaxial (upper-surface) normal at `middle`.
    pub normal: Vec3,
    /// Full lamina width at mid-pinnule, m.
    pub width: f32,
    /// Side of the rachis (`-1` left `-X`, `+1` right `+X`).
    pub side: i8,
    /// Pinna pair index from lowest (`0`) to apex.
    pub pinna: u8,
    /// Fractional distance along the frond (`0` = foot, `1` = apex) for wind bend and shade.
    pub along: f32,
    /// Linear sRGB reflectance of the darker, waxier upper (adaxial) epidermis.
    pub upper_rgb: [f32; 3],
    /// Linear sRGB reflectance of the paler, matte lower (abaxial) surface.
    pub lower_rgb: [f32; 3],
    /// Linear sRGB diffuse transmittance through the thin lamina.
    pub transmit_rgb: [f32; 3],
}

/// One complete bracken frond described as a central stalk and individual pinnules.
#[derive(Clone, Debug, PartialEq)]
pub struct Frond {
    /// Age stage of this frond.
    pub age: FrondAge,
    /// Arc length from stipe foot to lamina tip, m.
    pub length: f32,
    /// Bare stipe length below the lowest pinna pair, m.
    pub stipe: f32,
    /// Total forward arch angle from base to tip, rad.
    pub arch: f32,
    /// Ordered centreline samples along stipe and rachis from foot to apex.
    pub stalk: Vec<StalkPoint>,
    /// Individual pinnules across all pinna pairs.
    pub pinnules: Vec<Pinnule>,
}

params! {
    /// Published morphology and reflectance of common bracken (*Pteridium aquilinum* (L.) Kuhn).
    ///
    /// Sources:
    /// - Marrs & Watt (2006), *Journal of Ecology* 94:1272–1321 (woodland fronds 0.6–1.5 m,
    ///   bare vertical stipe 0.3–1.0 m bending into a nearly horizontal triangular blade).
    /// - Page (1976), *Botanical Journal of the Linnean Society* 73:1–34 (10–15 pinna pairs
    ///   leaving the rachis nearly at right angles with open air between pinnae; ~50% silhouette).
    /// - Roberts et al. (2004) & Jacquemoud / PROSPECT fern leaf optics (warm yellow-green
    ///   lamina, brighter matte abaxial underside, golden-yellow transmittance).
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Bracken {
        /// Mean woodland frond arc length (stipe + lamina), m (Marrs & Watt 2006).
        pub length: f64 = 1.18, "frond length" [0.45..=1.60, "m", 0.05];
        /// Relative per-frond length scatter around the mean.
        pub length_spread: f64 = 0.14, "frond length spread" [0.0..=0.4, "", 0.02];
        /// Relative length factor for young expanding fronds.
        pub young_scale: f64 = 0.80, "young frond scale" [0.4..=1.0, "", 0.02];
        /// Share of frond arc length occupied by the bare lower stipe (~0.47 m on a 1.18 m frond).
        pub stipe_share: f64 = 0.40, "stipe length share" [0.20..=0.55, "", 0.02];
        /// Stipe radius at ground level, m (~6.4 mm diameter).
        pub base_radius: f64 = 0.0032, "stipe base radius" [0.0015..=0.006, "m", 0.0002];
        /// Rachis tip radius at apex, m (~1.2 mm diameter).
        pub tip_radius: f64 = 0.0006, "rachis tip radius" [0.0003..=0.002, "m", 0.0001];
        /// Initial lean angle of the bare stipe from vertical `+Y`, rad (~9° upright stalk).
        pub base_lean: f64 = 0.16, "stipe lean angle" [0.05..=0.6, "rad", 0.02];
        /// Forward bend into the nearly-level blade, rad (~71°, total ~80° from vertical).
        pub arch: f64 = 1.24, "frond arch" [0.4..=1.8, "rad", 0.05];
        /// Extra droop added to senescing old fronds, rad.
        pub old_droop: f64 = 0.24, "old frond extra droop" [0.0..=0.6, "rad", 0.02];
        /// Arch reduction factor for upright young fronds.
        pub young_arch: f64 = 0.72, "young frond arch scale" [0.3..=1.0, "", 0.05];
        /// Number of pinna pairs along the lamina (Page 1976: 10–15 pairs).
        pub pinna_pairs: f64 = 11., "pinna pairs" [6.0..=16.0, "", 1.0];
        /// Acropetal pinna spacing exponent (>1 widens lower pinna gaps naturally).
        pub pinna_spacing: f64 = 1.28, "pinna spacing power" [0.8..=1.8, "", 0.05];
        /// Basal pinna half-span as a share of frond length (deltoid silhouette).
        pub basal_span: f64 = 0.34, "basal pinna span ratio" [0.20..=0.48, "", 0.02];
        /// Exponent controlling acropetal taper of pinna length toward apex.
        pub span_taper: f64 = 1.05, "pinna taper power" [0.7..=1.8, "", 0.05];
        /// Forward sweep angle of basal pinnae away from the rachis, rad (~83°, nearly right angle).
        pub pinna_angle_base: f64 = 1.44, "basal pinna angle" [0.7..=1.55, "rad", 0.05];
        /// Forward sweep angle of apical pinnae away from the rachis, rad (~60°).
        pub pinna_angle_tip: f64 = 1.05, "tip pinna angle" [0.4..=1.3, "rad", 0.05];
        /// Gentle upward V-dihedral of pinnae on a healthy frond, rad.
        pub pinna_lift: f64 = 0.14, "pinna lift angle" [0.0..=0.5, "rad", 0.02];
        /// Downward arch of each pinna tip as a share of its length.
        pub pinna_droop: f64 = 0.18, "pinna tip droop" [0.0..=0.4, "", 0.02];
        /// Pinnule pair density along a pinna midrib, pairs/m (~46/m).
        pub pinnule_density: f64 = 46., "pinnule density" [20.0..=70.0, "1/m", 2.0];
        /// Basal pinnule length as a share of its parent pinna length.
        pub pinnule_span: f64 = 0.23, "pinnule length ratio" [0.12..=0.38, "", 0.02];
        /// Maximum pinnule length as a share of inter-pinna spacing so pinnae stay cleanly separated.
        pub pinnule_gap_cap: f64 = 0.62, "pinnule inter-pinna cap" [0.35..=0.85, "", 0.02];
        /// Pinnule width as a share of pinnule length.
        pub pinnule_aspect: f64 = 0.38, "pinnule width/length" [0.16..=0.55, "", 0.02];
        /// Downward tip curl of a pinnule as a share of its length.
        pub pinnule_curl: f64 = 0.14, "pinnule curl" [0.0..=0.35, "", 0.02];
        /// Organic angle scatter on pinnae and pinnules, rad.
        pub angle_jitter: f64 = 0.08, "angle jitter" [0.0..=0.25, "rad", 0.01];
        /// Per-pinnule colour brightness scatter.
        pub colour_jitter: f64 = 0.14, "pinnule colour jitter" [0.0..=0.30, "", 0.01];
        /// Brightening boost toward younger apical pinnae.
        pub apex_bright: f64 = 0.22, "apical brightening" [0.0..=0.40, "", 0.02];
        /// Mature upper (adaxial) lamina linear sRGB red (warm sunlit yellow-olive base for Bracken dyes).
        pub mature_up_r: f64 = 0.068, "mature upper red" [0.01..=0.30, "", 0.005];
        /// Mature upper (adaxial) lamina linear sRGB green.
        pub mature_up_g: f64 = 0.140, "mature upper green" [0.02..=0.40, "", 0.005];
        /// Mature upper (adaxial) lamina linear sRGB blue.
        pub mature_up_b: f64 = 0.030, "mature upper blue" [0.005..=0.20, "", 0.005];
        /// Mature lower (abaxial) lamina linear sRGB red (paler, matte underside).
        pub mature_lo_r: f64 = 0.125, "mature lower red" [0.02..=0.40, "", 0.005];
        /// Mature lower (abaxial) lamina linear sRGB green.
        pub mature_lo_g: f64 = 0.195, "mature lower green" [0.03..=0.50, "", 0.005];
        /// Mature lower (abaxial) lamina linear sRGB blue.
        pub mature_lo_b: f64 = 0.062, "mature lower blue" [0.01..=0.30, "", 0.005];
        /// Young upper lamina linear sRGB red (bright sunlit chartreuse-yellow-green).
        pub young_up_r: f64 = 0.135, "young upper red" [0.02..=0.40, "", 0.005];
        /// Young upper lamina linear sRGB green.
        pub young_up_g: f64 = 0.240, "young upper green" [0.05..=0.55, "", 0.005];
        /// Young upper lamina linear sRGB blue.
        pub young_up_b: f64 = 0.040, "young upper blue" [0.01..=0.25, "", 0.005];
        /// Young lower lamina linear sRGB red.
        pub young_lo_r: f64 = 0.195, "young lower red" [0.03..=0.50, "", 0.005];
        /// Young lower lamina linear sRGB green.
        pub young_lo_g: f64 = 0.295, "young lower green" [0.05..=0.60, "", 0.005];
        /// Young lower lamina linear sRGB blue.
        pub young_lo_b: f64 = 0.078, "young lower blue" [0.01..=0.30, "", 0.005];
        /// Old senescing upper lamina linear sRGB red (warm weathered russet).
        pub old_up_r: f64 = 0.145, "old upper red" [0.05..=0.55, "", 0.005];
        /// Old senescing upper lamina linear sRGB green.
        pub old_up_g: f64 = 0.092, "old upper green" [0.02..=0.40, "", 0.005];
        /// Old senescing upper lamina linear sRGB blue.
        pub old_up_b: f64 = 0.024, "old upper blue" [0.005..=0.20, "", 0.005];
        /// Old senescing lower lamina linear sRGB red.
        pub old_lo_r: f64 = 0.185, "old lower red" [0.05..=0.60, "", 0.005];
        /// Old senescing lower lamina linear sRGB green.
        pub old_lo_g: f64 = 0.125, "old lower green" [0.03..=0.45, "", 0.005];
        /// Old senescing lower lamina linear sRGB blue.
        pub old_lo_b: f64 = 0.048, "old lower blue" [0.01..=0.25, "", 0.005];
        /// Basal stipe linear sRGB red (woody chestnut-olive stalk foot).
        pub stipe_r: f64 = 0.155, "stipe red" [0.02..=0.40, "", 0.005];
        /// Basal stipe linear sRGB green.
        pub stipe_g: f64 = 0.115, "stipe green" [0.02..=0.40, "", 0.005];
        /// Basal stipe linear sRGB blue.
        pub stipe_b: f64 = 0.042, "stipe blue" [0.005..=0.20, "", 0.005];
        /// Upper rachis and costa linear sRGB red (bright warm yellow-olive midrib).
        pub rachis_r: f64 = 0.138, "rachis red" [0.02..=0.40, "", 0.005];
        /// Upper rachis and costa linear sRGB green.
        pub rachis_g: f64 = 0.192, "rachis green" [0.02..=0.45, "", 0.005];
        /// Upper rachis and costa linear sRGB blue.
        pub rachis_b: f64 = 0.048, "rachis blue" [0.005..=0.20, "", 0.005];
        /// Transmitted light warm yellow-green red channel (scaled by age).
        pub transmit_r: f64 = 0.20, "transmittance red" [0.02..=0.50, "", 0.01];
        /// Transmitted light warm yellow-green green channel.
        pub transmit_g: f64 = 0.30, "transmittance green" [0.05..=0.60, "", 0.01];
        /// Transmitted light blue channel (chlorophyll absorbs blue strongly).
        pub transmit_b: f64 = 0.035, "transmittance blue" [0.005..=0.20, "", 0.005];
    }
}

/// Generate one deterministic bracken frond (*Pteridium aquilinum*) for the requested age stage.
pub fn bracken(age: FrondAge, seed: u32) -> Frond {
    generate(age, seed, &Bracken::default())
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Inclination from vertical `+Y` at arc fraction `u`: upright bare stalk below `knee`,
/// bending cleanly into a nearly-level triangular blade above `knee`.
fn theta_at(u: f32, knee: f32, lean: f32, arch: f32) -> f32 {
    if u <= knee {
        let t = (u / knee.max(0.1)).clamp(0., 1.);
        lean + 0.25 * arch * t * t
    } else {
        let b = ((u - knee) / (1. - knee).max(0.1)).clamp(0., 1.);
        let ease = 1. - (1. - b) * (1. - b);
        lean + 0.25 * arch + (1. - 0.25) * arch * ease
    }
}

/// Sample position, unit tangent, and unit upper normal along the upright stipe + level rachis.
fn spine(s: f32, length: f32, knee: f32, lean: f32, arch: f32, sway_x: f32) -> (Vec3, Vec3, Vec3) {
    let steps = 16u32;
    let sc = s.clamp(0., 1.);
    let ds = (sc * length) / steps as f32;
    let mut pos = Vec3::ZERO;
    for k in 0..steps {
        let u = (k as f32 + 0.5) / steps as f32 * sc;
        let theta = theta_at(u, knee, lean, arch);
        let (st, ct) = theta.sin_cos();
        let dir = Vec3::new(sway_x * u, ct, st).normalize();
        pos += dir * ds;
    }
    let theta = theta_at(sc, knee, lean, arch);
    let (st, ct) = theta.sin_cos();
    let tan = Vec3::new(sway_x * sc, ct, st).normalize();
    let up_n = Vec3::X.cross(tan).normalize_or(Vec3::Y);
    let up_n = if up_n.y < 0. { -up_n } else { up_n };
    (pos, tan, up_n)
}

fn generate(age: FrondAge, seed: u32, p: &Bracken) -> Frond {
    let roll = |salt: u32| dice(seed, salt) as f32;
    let signed = |salt: u32| 2. * roll(salt) - 1.;

    let age_len = match age {
        FrondAge::Young => p.young_scale as f32,
        FrondAge::Mature | FrondAge::Old => 1.,
    };
    let length = (p.length as f32 * age_len * (1. + p.length_spread as f32 * signed(1))).max(0.1);
    let stipe_share = p.stipe_share as f32;
    let stipe = length * stipe_share;
    let lean = (p.base_lean as f32 + p.angle_jitter as f32 * signed(2)).max(0.1 * 0.5);
    let arch = match age {
        FrondAge::Young => p.arch as f32 * p.young_arch as f32,
        FrondAge::Mature => p.arch as f32,
        FrondAge::Old => p.arch as f32 + p.old_droop as f32,
    } + p.angle_jitter as f32 * signed(3);
    let sway_x = p.angle_jitter as f32 * signed(4);

    let (base_up, base_lo, stipe_rgb, rachis_rgb, transmit_scale) = match age {
        FrondAge::Young => (
            [
                p.young_up_r as f32,
                p.young_up_g as f32,
                p.young_up_b as f32,
            ],
            [
                p.young_lo_r as f32,
                p.young_lo_g as f32,
                p.young_lo_b as f32,
            ],
            [p.rachis_r as f32, p.young_up_g as f32, p.rachis_b as f32],
            [p.young_up_r as f32, p.young_up_g as f32, p.rachis_b as f32],
            1.,
        ),
        FrondAge::Mature => (
            [
                p.mature_up_r as f32,
                p.mature_up_g as f32,
                p.mature_up_b as f32,
            ],
            [
                p.mature_lo_r as f32,
                p.mature_lo_g as f32,
                p.mature_lo_b as f32,
            ],
            [p.stipe_r as f32, p.stipe_g as f32, p.stipe_b as f32],
            [p.rachis_r as f32, p.rachis_g as f32, p.rachis_b as f32],
            1.,
        ),
        FrondAge::Old => (
            [p.old_up_r as f32, p.old_up_g as f32, p.old_up_b as f32],
            [p.old_lo_r as f32, p.old_lo_g as f32, p.old_lo_b as f32],
            [
                p.stipe_r as f32,
                0.5 * p.stipe_g as f32,
                0.5 * p.stipe_b as f32,
            ],
            [p.old_up_r as f32, p.old_up_g as f32, p.stipe_b as f32],
            0.5,
        ),
    };
    let transmit_base = [
        p.transmit_r as f32 * transmit_scale,
        p.transmit_g as f32 * transmit_scale,
        p.transmit_b as f32 * transmit_scale,
    ];

    let stalk_samples = 16usize;
    let mut stalk = Vec::with_capacity(stalk_samples + 1);
    for i in 0..=stalk_samples {
        let s = i as f32 / stalk_samples as f32;
        let (pos, _, _) = spine(s, length, stipe_share, lean, arch, sway_x);
        let radius = p.base_radius as f32 + (p.tip_radius as f32 - p.base_radius as f32) * s;
        let rgb = lerp3(stipe_rgb, rachis_rgb, s);
        stalk.push(StalkPoint { pos, radius, rgb });
    }

    let pairs = (p.pinna_pairs.round() as usize).clamp(4, 24);
    let mut pinnules = Vec::new();
    let mut salt = 20u32;
    let mut next = || {
        let v = roll(salt);
        salt = salt.wrapping_add(1);
        v
    };

    let frond_tint = 1. + 0.5 * p.colour_jitter as f32 * (2. * next() - 1.);
    let blade_share = (1. - stipe_share).max(0.1);
    let spacing = p.pinna_spacing as f32;
    let pinna_along = |idx: usize| -> f32 {
        let v = idx as f32 / pairs as f32;
        stipe_share + blade_share * (1. - (1. - v).powf(spacing))
    };

    for pair in 0..pairs {
        let v = pair as f32 / pairs as f32;
        let along = pinna_along(pair);
        let next_along = if pair + 1 < pairs {
            pinna_along(pair + 1)
        } else {
            1.
        };
        let gap_m = (next_along - along).max(0.01) * length;
        let (anchor, rachis_tan, rachis_up) = spine(along, length, stipe_share, lean, arch, sway_x);
        let right = rachis_up.cross(rachis_tan).normalize_or(Vec3::X);

        let pinna_len = length
            * p.basal_span as f32
            * (1. - v).powf(p.span_taper as f32).max(0.1)
            * (1. + p.angle_jitter as f32 * (2. * next() - 1.));
        let sweep =
            p.pinna_angle_base as f32 + (p.pinna_angle_tip as f32 - p.pinna_angle_base as f32) * v;
        let lift = match age {
            FrondAge::Old => -0.5 * p.pinna_lift as f32,
            _ => p.pinna_lift as f32,
        };
        let n_sub = ((pinna_len * p.pinnule_density as f32).round() as usize).clamp(2, 16);

        for side in [-1i8, 1i8] {
            let sgn = f32::from(side);
            let ang = sweep + p.angle_jitter as f32 * (2. * next() - 1.);
            let (sa, ca) = ang.sin_cos();
            let costa_dir = (right * (sgn * sa) + rachis_tan * ca + rachis_up * lift).normalize();
            let costa_side = costa_dir.cross(rachis_up).normalize_or(rachis_tan);

            for k in 0..n_sub {
                let u = (k as f32 + 0.5) / n_sub as f32;
                let droop = p.pinna_droop as f32 * pinna_len * u * u;
                let origin = anchor + costa_dir * (u * pinna_len) - rachis_up * droop;

                let raw_len = pinna_len * p.pinnule_span as f32 * (1. - 0.5 * u);
                let cap_len = gap_m * p.pinnule_gap_cap as f32 * (1. - 0.25 * u);
                let p_len = raw_len.min(cap_len).max(0.01)
                    * (1. + p.angle_jitter as f32 * (2. * next() - 1.));
                let width = (p_len * p.pinnule_aspect as f32).max(0.001);

                for leaf_side in [-1.0_f32, 1.0_f32] {
                    let spread = (costa_dir * 0.5 + costa_side * leaf_side).normalize();
                    let curl = -rachis_up * (p.pinnule_curl as f32 * p_len);
                    let base = origin;
                    let tip = base + (spread * p_len + curl).normalize() * p_len;
                    let chord = tip - base;
                    let chord_dir = chord.normalize();
                    let normal =
                        (rachis_up - chord_dir * rachis_up.dot(chord_dir)).normalize_or(rachis_up);
                    let middle =
                        base + 0.5 * chord + normal * (0.5 * p.pinnule_curl as f32 * p_len);

                    let grad = 1. + p.apex_bright as f32 * v;
                    let jitter = 1. + p.colour_jitter as f32 * (2. * next() - 1.);
                    let tone = frond_tint * grad * jitter;
                    let upper_rgb = base_up.map(|c| (c * tone).clamp(0., 1.));
                    let lower_rgb = base_lo.map(|c| (c * tone).clamp(0., 1.));
                    let transmit_rgb = transmit_base.map(|c| (c * grad).clamp(0., 1.));

                    pinnules.push(Pinnule {
                        base,
                        middle,
                        tip,
                        normal,
                        width,
                        side,
                        pinna: pair as u8,
                        along: (along + u * (1. - along) * 0.25).clamp(0., 1.),
                        upper_rgb,
                        lower_rgb,
                        transmit_rgb,
                    });
                }
            }
        }
    }

    Frond {
        age,
        length,
        stipe,
        arch,
        stalk,
        pinnules,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lum(rgb: [f32; 3]) -> f32 {
        0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
    }

    #[test]
    fn bracken_frond_is_deterministic_and_deltoid() {
        let a = bracken(FrondAge::Mature, 17);
        let b = bracken(FrondAge::Mature, 17);
        let c = bracken(FrondAge::Mature, 18);
        assert_eq!(a, b);
        assert_ne!(a.length, c.length);
        assert!((0.65..=1.35).contains(&a.length), "length {}", a.length);
        assert!(a.stipe > 0.2 * a.length && a.stipe < 0.45 * a.length);
        assert!(a.stalk.len() >= 10 && a.pinnules.len() >= 120);

        let max_x = |pinna: u8| {
            a.pinnules
                .iter()
                .filter(|p| p.pinna == pinna)
                .map(|p| p.tip.x.abs())
                .fold(0.0_f32, f32::max)
        };
        assert!(
            max_x(0) > 2. * max_x(8),
            "basal pinnae must be much wider than apical: {} vs {}",
            max_x(0),
            max_x(8)
        );
        for p in &a.pinnules {
            assert!((p.normal.length() - 1.).abs() < 1e-4);
            let chord = (p.tip - p.base).normalize();
            assert!(p.normal.dot(chord).abs() < 1e-4);
            assert!(p.width > 0. && p.width.is_finite());
        }
        let mean_x = |side: i8| {
            let xs: Vec<f32> = a
                .pinnules
                .iter()
                .filter(|p| p.side == side)
                .map(|p| p.tip.x)
                .collect();
            xs.iter().sum::<f32>() / xs.len() as f32
        };
        assert!(mean_x(-1) < -0.05 && mean_x(1) > 0.05);
    }

    #[test]
    fn bracken_provides_upper_lower_age_and_stalk_contrasts() {
        let young = bracken(FrondAge::Young, 5);
        let mature = bracken(FrondAge::Mature, 5);
        let old = bracken(FrondAge::Old, 5);

        let mean_lum = |f: &Frond, lower: bool| {
            let sum: f32 = f
                .pinnules
                .iter()
                .map(|p| lum(if lower { p.lower_rgb } else { p.upper_rgb }))
                .sum();
            sum / f.pinnules.len() as f32
        };

        for f in [&young, &mature, &old] {
            let up = mean_lum(f, false);
            let lo = mean_lum(f, true);
            assert!(
                lo > 1.2 * up,
                "{:?}: abaxial {lo:.4} should be >1.2x adaxial {up:.4}",
                f.age
            );
        }

        assert!(mean_lum(&young, false) > 1.5 * mean_lum(&mature, false));
        let old_mean_r: f32 =
            old.pinnules.iter().map(|p| p.upper_rgb[0]).sum::<f32>() / old.pinnules.len() as f32;
        let old_mean_g: f32 =
            old.pinnules.iter().map(|p| p.upper_rgb[1]).sum::<f32>() / old.pinnules.len() as f32;
        assert!(
            old_mean_r > 1.4 * old_mean_g,
            "old frond must shift russet/ochre: r={old_mean_r:.3}, g={old_mean_g:.3}"
        );

        let stipe = mature.stalk[0].rgb;
        let leaf = mature.pinnules[0].upper_rgb;
        assert!(
            stipe[0] / stipe[1] > 1.8 * (leaf[0] / leaf[1]),
            "stipe {stipe:?} should contrast with leaf {leaf:?}"
        );
    }
}
