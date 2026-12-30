//! One last-year shoot per species as deterministic botanical data.
//!
//! Near the player, renderers instance individual needles (or leaves) directly from a [`Shoot`];
//! farther away they bake sheets from the same shoot so crowns never jump or change colour across
//! ranges. Local coordinates place the twig foot at the origin, `+Y` along the twig axis (m), and
//! `+Z` along the broad-side "up" of a horizontal lateral twig.
use super::stand::dice;
use crate::Species;
use glam::Vec3;
use oxel_systems::params;

/// One last-year shoot in local twig coordinates: foot at `(0, 0, 0)`, `+Y` up the twig (m),
/// `+Z` broad-side up.
#[derive(Clone, Debug, PartialEq)]
pub struct Shoot {
    /// Twig axis length, m.
    pub length: f32,
    /// Twig bark radius at `[base, tip]`, m.
    pub radius: [f32; 2],
    /// Linear sRGB bark colour of the shoot twig.
    pub twig_rgb: [f32; 3],
    /// Individual needles (or leaves, for broadleaves) attached along the twig.
    pub needles: Vec<Needle>,
}

/// One needle or leaf blade along a [`Shoot`], in local shoot metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Needle {
    /// Attachment point on the twig bark, m.
    pub base: Vec3,
    /// Actual curved midpoint halfway along the blade, m.
    pub middle: Vec3,
    /// Blade tip, m.
    pub tip: Vec3,
    /// Unit broad-side surface normal at `middle`.
    pub normal: Vec3,
    /// Full blade width at mid-length, m (tapers toward the tip).
    pub width: f32,
    /// Cross-section thickness, m (for light transmission and baking).
    pub thickness: f32,
    /// Fascicle / bundle index along the twig (pairs share an index in Scots pine).
    pub bundle: u16,
    /// Position along the twig axis (`0` = base, `1` = tip) for wind sway and shade gradients.
    pub along: f32,
    /// Linear sRGB colour of this needle.
    pub rgb: [f32; 3],
}

params! {
    /// Published morphology of a lateral annual shoot of Scots pine (*Pinus sylvestris* L.).
    ///
    /// Sources:
    /// - Stenberg, Linder, Smolander & Flower-Ellis (1994), *Tree Physiology* 14:981–995
    ///   (shoot length 0.10–0.20 m, 2 needles/fascicle, ~120–240 needles/shoot, angle 35°–55°).
    /// - Smolander, Stenberg & Linder (1994), *Forest Science* 40:279–290
    ///   (needle length 45–60 mm, width ~1.5 mm).
    /// - Oker-Blom, Kellomäki & Smolander (1983), *Photosynthetica* 17:440–447
    ///   (spiral phyllotaxis and needle inclination gradient along the shoot).
    /// - Niinemets & Lukjanova (2003), *Trees* 17:199–210 & Flora Europaea (1993)
    ///   (2-needle fascicles with basal sheath, 30–70 mm × 1.5–2.0 mm × 0.6–0.8 mm,
    ///   1-year shoot diameter 3–6 mm, slight helical twist, glaucous blue-green colour).
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct PineShoot {
        /// Mean annual lateral shoot length, m (Stenberg et al. 1994).
        pub length: f64 = 0.17, "shoot length" [0.08..=0.30, "m", 0.01];
        /// Relative per-shoot length variation around the mean.
        pub length_spread: f64 = 0.18, "shoot length spread" [0.0..=0.4, "", 0.02];
        /// Basal twig bark radius, m (1-year shoot diameter ~5.6 mm).
        pub base_radius: f64 = 0.0028, "twig base radius" [0.001..=0.006, "m", 0.0002];
        /// Distal twig bark radius below the terminal bud, m (~3.6 mm).
        pub tip_radius: f64 = 0.0018, "twig tip radius" [0.0008..=0.004, "m", 0.0002];
        /// Basal share of the shoot bearing bud-scale scars rather than needles.
        pub bare_base: f64 = 0.24, "bare base share" [0.0..=0.4, "", 0.02];
        /// Distal margin reserved for the terminal bud.
        pub tip_margin: f64 = 0.02, "tip bud margin" [0.0..=0.1, "", 0.01];
        /// Fascicle linear density along the needle-bearing span, fascicles/m (~6.4/cm).
        pub density: f64 = 640., "fascicle density" [300.0..=1100.0, "1/m", 25.0];
        /// Exponent (< 1) crowding fascicles strongly toward the distal tuft of the shoot.
        pub tip_power: f64 = 0.62, "tip crowding power" [0.4..=1.2, "", 0.05];
        /// Phyllotactic divergence angle between successive fascicles, rad (golden angle 137.508°).
        pub spiral_rad: f64 = 2.399_963_2, "spiral phyllotaxis" [1.0..=3.1, "rad", 0.01];
        /// Organic azimuth jitter around the golden spiral, rad (tousled, not combed).
        pub azimuth_jitter: f64 = 0.28, "azimuth jitter" [0.0..=0.6, "rad", 0.02];
        /// Mean needle length, m (Smolander et al. 1994; Flora Europaea: 45–65 mm).
        pub needle_length: f64 = 0.060, "needle length" [0.030..=0.080, "m", 0.002];
        /// Full needle width at mid-blade, m (Flora Europaea: 1.5–2.0 mm).
        pub needle_width: f64 = 0.00165, "needle width" [0.0010..=0.0025, "m", 0.0001];
        /// Semi-circular needle cross-section thickness, m (Niinemets et al. 2001: 0.6–0.8 mm).
        pub needle_thickness: f64 = 0.0007, "needle thickness" [0.0004..=0.0012, "m", 0.00005];
        /// Relative per-needle length and width variation.
        pub size_jitter: f64 = 0.16, "needle size jitter" [0.0..=0.35, "", 0.01];
        /// Insertion angle from `+Y` near the shoot base, rad (~58°; Oker-Blom et al. 1983).
        pub base_angle: f64 = 1.02, "base needle angle" [0.4..=1.35, "rad", 0.05];
        /// Insertion angle from `+Y` at the distal tuft, rad (~24°).
        pub tip_angle: f64 = 0.42, "tip needle angle" [0.15..=0.9, "rad", 0.05];
        /// Per-fascicle inclination scatter, rad (breaks parallel combing).
        pub angle_jitter: f64 = 0.20, "needle angle jitter" [0.0..=0.4, "rad", 0.01];
        /// Half-angle of divergence between the two needles in one fascicle, rad (~25° full V).
        pub pair_spread: f64 = 0.22, "pair V half-angle" [0.04..=0.40, "rad", 0.01];
        /// Half-spacing between the two needle bases inside the basal fascicle sheath, m.
        pub sheath_half: f64 = 0.0005, "sheath half-width" [0.0002..=0.0012, "m", 0.0001];
        /// Pitch offset between the two needles in a pair, rad.
        pub pair_pitch: f64 = 0.08, "pair pitch spread" [0.0..=0.20, "rad", 0.01];
        /// Outward arch at `middle` as a share of needle length.
        pub arch: f64 = 0.085, "needle arch" [0.0..=0.2, "", 0.01];
        /// Lateral curve and splay at `middle` as a share of needle length (separates pairs).
        pub lateral_bow: f64 = 0.065, "needle lateral splay" [0.0..=0.2, "", 0.01];
        /// Gravity droop of the tip along `-Z` as a share of needle length.
        pub droop: f64 = 0.09, "needle droop" [0.0..=0.25, "", 0.01];
        /// Opposing flat-face roll of the two paired needles around their axes, rad.
        pub pair_roll: f64 = 0.42, "pair face roll" [0.0..=1.0, "rad", 0.05];
        /// Helical blade twist amplitude characteristic of Scots pine needles, rad.
        pub twist: f64 = 0.68, "needle twist" [0.0..=1.4, "rad", 0.05];
        /// Length multiplier at the basal end of the needle-bearing span.
        pub base_taper: f64 = 0.74, "base length factor" [0.4..=1.0, "", 0.02];
        /// Length multiplier at the distal end beside the terminal bud.
        pub tip_taper: f64 = 0.78, "tip length factor" [0.4..=1.0, "", 0.02];
        /// Basal/inner needle linear sRGB red channel (darker older inner needles).
        pub base_r: f64 = 0.038, "base needle red" [0.01..=0.3, "", 0.005];
        /// Basal/inner needle linear sRGB green channel.
        pub base_g: f64 = 0.070, "base needle green" [0.01..=0.4, "", 0.005];
        /// Basal/inner needle linear sRGB blue channel.
        pub base_b: f64 = 0.030, "base needle blue" [0.01..=0.3, "", 0.005];
        /// Distal/young needle linear sRGB red channel (lighter glaucous tip tuft; keeps crown mean).
        pub tip_r: f64 = 0.096, "tip needle red" [0.01..=0.3, "", 0.005];
        /// Distal/young needle linear sRGB green channel.
        pub tip_g: f64 = 0.142, "tip needle green" [0.01..=0.4, "", 0.005];
        /// Distal/young needle linear sRGB blue channel.
        pub tip_b: f64 = 0.069, "tip needle blue" [0.01..=0.3, "", 0.005];
        /// Per-fascicle colour brightness jitter.
        pub colour_jitter: f64 = 0.13, "needle colour jitter" [0.0..=0.25, "", 0.01];
        /// Linear sRGB red channel of 1-year tawny-brown Scots pine shoot twigs.
        pub twig_r: f64 = 0.214, "twig bark red" [0.05..=0.6, "", 0.01];
        /// Linear sRGB green channel of 1-year Scots pine shoot twigs.
        pub twig_g: f64 = 0.121, "twig bark green" [0.02..=0.4, "", 0.01];
        /// Linear sRGB blue channel of 1-year Scots pine shoot twigs.
        pub twig_b: f64 = 0.057, "twig bark blue" [0.01..=0.3, "", 0.01];
    }
}

/// Generate one deterministic annual shoot for `species`, if described yet.
/// Scots pine (`species::PINE`) comes first; other species return `None` until their turn.
pub fn shoot(species: &Species, seed: u32) -> Option<Shoot> {
    match species.shape {
        "pine" => Some(pine(seed, &PineShoot::default())),
        _ => None,
    }
}

/// Deterministic Scots pine annual shoot with paired needles in a golden-angle spiral.
fn pine(seed: u32, p: &PineShoot) -> Shoot {
    let roll = |salt: u32| dice(seed, salt) as f32;
    let signed = |salt: u32| 2. * roll(salt) - 1.;

    let len_scale = 1. + p.length_spread as f32 * signed(1);
    let length = (p.length as f32 * len_scale).max(0.01);
    let radius = [p.base_radius as f32, p.tip_radius as f32];
    let twig_rgb = [p.twig_r as f32, p.twig_g as f32, p.twig_b as f32];

    let start = p.bare_base as f32;
    let end = (1. - p.tip_margin as f32).max(start + 0.01);
    let span = end - start;
    let bundles = ((length * span * p.density as f32).round() as usize).clamp(1, u16::MAX as usize);
    let phi0 = std::f32::consts::TAU * roll(2);
    let shoot_needle_scale = 1. + 0.5 * p.size_jitter as f32 * signed(3);

    let mut needles = Vec::with_capacity(bundles * 2);
    let mut salt = 10u32;
    let mut next = || {
        let v = roll(salt);
        salt = salt.wrapping_add(1);
        v
    };

    for i in 0..bundles {
        let u = (i as f32 + 0.5) / bundles as f32;
        let crowded = u.powf(p.tip_power as f32);
        let jitter_u = (2. * next() - 1.) * 0.5 / bundles as f32;
        let along = (start + span * (crowded + jitter_u).clamp(0., 1.)).clamp(start, end);

        let phi =
            phi0 + i as f32 * p.spiral_rad as f32 + p.azimuth_jitter as f32 * (2. * next() - 1.);
        let (sp, cp) = phi.sin_cos();
        let rad = Vec3::new(cp, 0., sp);
        let tan = Vec3::new(-sp, 0., cp);

        // Smooth length taper at the bare base and terminal bud, peaking through mid-upper shoot.
        let pos_norm = ((along - start) / span).clamp(0., 1.);
        let base_end = (pos_norm / 0.25).clamp(0., 1.);
        let tip_end = ((1. - pos_norm) / 0.25).clamp(0., 1.);
        let profile = (p.base_taper as f32 + (1. - p.base_taper as f32) * base_end)
            * (p.tip_taper as f32 + (1. - p.tip_taper as f32) * tip_end);

        // Needles open wider at the base and close forward around the terminal bud.
        let base_pitch =
            p.base_angle as f32 + (p.tip_angle as f32 - p.base_angle as f32) * pos_norm;
        let fascicle_pitch = (base_pitch + p.angle_jitter as f32 * (2. * next() - 1.))
            .clamp(0.1, std::f32::consts::FRAC_PI_2);
        let r_twig = radius[0] + (radius[1] - radius[0]) * along;
        let foot_axis = Vec3::new(0., along * length, 0.);
        let pair_v = p.pair_spread as f32 * (1. + p.size_jitter as f32 * (2. * next() - 1.));
        let col_var = 1. + p.colour_jitter as f32 * (2. * next() - 1.);
        let fascicle_rgb = [
            (p.base_r as f32 + (p.tip_r as f32 - p.base_r as f32) * pos_norm) * col_var,
            (p.base_g as f32 + (p.tip_g as f32 - p.base_g as f32) * pos_norm) * col_var,
            (p.base_b as f32 + (p.tip_b as f32 - p.base_b as f32) * pos_norm) * col_var,
        ];

        for side in [-1.0_f32, 1.0_f32] {
            let n_len = p.needle_length as f32
                * shoot_needle_scale
                * profile
                * (1. + p.size_jitter as f32 * (2. * next() - 1.));
            let width = p.needle_width as f32 * (1. + p.size_jitter as f32 * (2. * next() - 1.));
            let pitch = (fascicle_pitch + side * p.pair_pitch as f32 * next())
                .clamp(0.1, std::f32::consts::FRAC_PI_2);
            let (sa, ca) = pitch.sin_cos();
            let main_dir = Vec3::Y * ca + rad * sa;
            let dir = (main_dir + tan * (side * pair_v.sin())).normalize();

            let base = foot_axis + rad * r_twig + tan * (side * p.sheath_half as f32);
            // Underside needles droop more along -Z; upper-side needles stay slightly lifted.
            let sky_lift = 1. - 0.5 * rad.z.max(0.);
            let droop = -Vec3::Z * (p.droop as f32 * n_len * sky_lift);
            let tip = base + (dir * n_len + droop).normalize() * n_len;

            let chord = tip - base;
            let chord_dir = chord.normalize();
            let arch_axis = (Vec3::Y - chord_dir * chord_dir.y).normalize_or(rad);
            let side_axis = chord_dir.cross(arch_axis).normalize_or(tan);
            let bow = p.arch as f32 * n_len * (0.5 + next());
            let lat_bow = p.lateral_bow as f32 * n_len * (side * 0.5 + 0.5 * (2. * next() - 1.));
            let middle = base + 0.5 * chord + arch_axis * bow + side_axis * lat_bow;

            let twist_ang = side * p.pair_roll as f32 + p.twist as f32 * (2. * next() - 1.);
            let normal = (arch_axis * twist_ang.cos() + side_axis * twist_ang.sin()).normalize();

            // Subtle per-needle tone variation inside each fascicle.
            let tone = 1. + 0.25 * p.colour_jitter as f32 * (2. * next() - 1.);
            let rgb = fascicle_rgb.map(|c| (c * tone).clamp(0., 1.));

            needles.push(Needle {
                base,
                middle,
                tip,
                normal,
                width,
                thickness: p.needle_thickness as f32,
                bundle: i as u16,
                along,
                rgb,
            });
        }
    }

    Shoot {
        length,
        radius,
        twig_rgb,
        needles,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::species::*;

    #[test]
    fn pine_shoot_is_deterministic_and_other_species_wait() {
        let a = shoot(&PINE, 42).expect("Scots pine shoot");
        let b = shoot(&PINE, 42).expect("Scots pine shoot");
        let c = shoot(&PINE, 99).expect("Scots pine shoot");
        assert_eq!(a, b);
        assert_ne!(a.length, c.length);
        for other in [&SPRUCE, &SITKA, &BIRCH, &OAK, &HAZEL, &PALM] {
            assert!(
                shoot(other, 42).is_none(),
                "{} should return None before its turn",
                other.name
            );
        }
    }

    #[test]
    fn pine_shoot_matches_published_scots_pine_morphology() {
        for seed in 0..8 {
            let s = shoot(&PINE, seed).expect("Scots pine shoot");
            assert!(
                (0.10..=0.25).contains(&s.length),
                "shoot length out of range: {}",
                s.length
            );
            assert!(s.radius[0] > s.radius[1] && s.radius[1] > 0.001 && s.radius[0] < 0.005);
            assert!(s.needles.len().is_multiple_of(2));
            let bundles = s.needles.len() / 2;
            assert!(
                (50..=160).contains(&bundles),
                "expected 50..=160 fascicles, got {bundles}"
            );
            let distal_count = s.needles.iter().filter(|n| n.along > 0.62).count();
            assert!(
                distal_count * 2 > s.needles.len(),
                "needles should crowd distally: {distal_count}/{} past 0.62",
                s.needles.len()
            );
            let min_along = s.needles.iter().map(|n| n.along).fold(1.0_f32, f32::min);
            assert!(
                min_along >= 0.20,
                "expected bare inner stalk, got {min_along}"
            );
            let mut mean_rgb = [0.0_f64; 3];
            for (b, pair) in s.needles.as_chunks::<2>().0.iter().enumerate() {
                assert_eq!(pair[0].bundle, b as u16);
                assert_eq!(pair[1].bundle, b as u16);
                let dir0 = (pair[0].tip - pair[0].base).normalize();
                let dir1 = (pair[1].tip - pair[1].base).normalize();
                let v_angle = dir0.dot(dir1).clamp(-1., 1.).acos();
                assert!(
                    (0.20..=0.70).contains(&v_angle),
                    "pair V angle {v_angle:.3} rad out of range"
                );
                for n in pair {
                    let chord = n.tip - n.base;
                    let len = chord.length();
                    assert!((0.025..=0.090).contains(&len), "needle len {len}");
                    assert!((0.0010..=0.0025).contains(&n.width), "width {}", n.width);
                    assert!(
                        (0.0004..=0.0012).contains(&n.thickness),
                        "thickness {}",
                        n.thickness
                    );
                    assert!((0.0..=1.0).contains(&n.along), "along {}", n.along);
                    // Middle sits halfway along the needle with genuine curvature.
                    let d0 = (n.middle - n.base).length();
                    let d1 = (n.tip - n.middle).length();
                    assert!((d0 - d1).abs() < 0.002, "asymmetric middle {d0} vs {d1}");
                    let bow = (n.middle - (n.base + 0.5 * chord)).length();
                    assert!(bow > 0.001, "needle must curve, got bow={bow}");
                    // Normal is unit length and perpendicular to the blade chord.
                    assert!((n.normal.length() - 1.).abs() < 1e-4);
                    assert!(n.normal.dot(chord.normalize()).abs() < 1e-4);
                    for k in 0..3 {
                        assert!(n.rgb[k].is_finite() && (0.01..0.5).contains(&n.rgb[k]));
                        mean_rgb[k] += f64::from(n.rgb[k]);
                    }
                }
            }
            for c in &mut mean_rgb {
                *c /= s.needles.len() as f64;
            }
            // Matches Scots pine crown linear sRGB (~[0.074, 0.114, 0.054]) for 20 m continuity.
            assert!(
                (mean_rgb[0] - 0.074).abs() < 0.015
                    && (mean_rgb[1] - 0.114).abs() < 0.015
                    && (mean_rgb[2] - 0.054).abs() < 0.015,
                "pine mean rgb drifted from crown: {mean_rgb:?}"
            );
        }
    }

    #[test]
    fn mesh_with_tufts_matches_mesh_and_emits_leafy_tufts() {
        use crate::shape::{Detail, Dress, mesh, mesh_with_tufts};
        let tree = Tree::aged(&PINE, 55.);
        let full = Dress {
            leaves: 1.,
            snow: 0.,
        };
        for detail in [Detail::Near, Detail::Middle, Detail::Far, Detail::Distant] {
            let plain = mesh(&tree, 7, detail, full);
            let (parts, tufts) = mesh_with_tufts(&tree, 7, detail, full);
            assert_eq!(plain.len(), parts.len());
            for (a, b) in plain.iter().zip(&parts) {
                assert_eq!(a.material, b.material);
                assert_eq!(a.indices, b.indices);
                assert_eq!(a.vertices.len(), b.vertices.len());
                for (va, vb) in a.vertices.iter().zip(&b.vertices) {
                    assert_eq!(va.position, vb.position);
                    assert_eq!(va.uv, vb.uv);
                    assert_eq!(va.limb, vb.limb);
                }
            }
            assert!(!tufts.is_empty(), "{detail:?} should emit leafy tufts");
            for t in &tufts {
                let len_out =
                    (t.out[0] * t.out[0] + t.out[1] * t.out[1] + t.out[2] * t.out[2]).sqrt();
                assert!((len_out - 1.).abs() < 1e-4, "tuft out not unit: {len_out}");
                assert!(t.long > 0.05 && t.long.is_finite());
            }
        }
        // Bare or dead pines emit zero leafy tufts.
        let (_, bare) = mesh_with_tufts(
            &tree,
            7,
            Detail::Near,
            Dress {
                leaves: 0.,
                snow: 0.,
            },
        );
        assert!(bare.is_empty());
        let mut dead = tree;
        dead.dead = 5.;
        let (_, dead_tufts) = mesh_with_tufts(&dead, 7, Detail::Near, full);
        assert!(dead_tufts.is_empty());
    }
}
