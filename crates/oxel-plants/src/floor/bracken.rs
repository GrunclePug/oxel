//! Pinna-by-pinna 3D woodland bracken (*Pteridium aquilinum*) and high-resolution pinna atlas,
//! built directly from [`crate::shape::bracken`].
//!
//! Real bracken stands as scattered single fronds on bare vertical stalks (0.3–1.0 m) whose
//! nearly-level deltoid blades are ~50% open air between tapering triangular pinnae leaving the
//! rachis nearly at right angles. Each pinna gets its own drooping, turned, tapered 3D strip so
//! the open-air silhouette between pinnae is true 3D geometry and empty cutout overdraw stays low,
//! while four distinct atlas quadrants supply deeply divided tripinnate basal pinnae, scalloped
//! nearly-square mid/upper pinnules with crisp gaps, and a visible lighter midrib.
use super::{Cut, Look, Stands, VERTEX};
use crate::shape::{Frond, FrondAge, StalkPoint, bracken, pictures::FLOOR};
use glam::Vec3;
use oxel_systems::params;
use rayon::prelude::*;

/// Texture page index appended after [`FLOOR`] for the baked bracken pinna atlas.
pub const BRACKEN_PAGE: u8 = FLOOR.len() as u8;

/// Three scattered single fronds per rhizome patch (never a radial rosette from one root):
/// `(age_idx, seed, foot_x_cm, foot_z_cm, yaw_deg, scale_pct, extra_stalk_cm)`.
const PATCH_FRONDS: [(u8, u32, i8, i8, i16, u8, u8); 3] = [
    (0, 23, -34, -22, 18, 102, 12),
    (0, 37, 36, -16, 132, 92, 0),
    (1, 11, -4, 38, -108, 88, 6),
];

/// Four distinct pinna cutouts packed into the 2×2 `BRACKEN_PAGE` atlas:
/// `(tripinnate_basal, n_pairs, seed)`:
/// - 0: basal tripinnate sub-frond pinna A (13 deeply divided secondary pinnae)
/// - 1: basal tripinnate sub-frond pinna B (14 secondary pinnae, opposite costa bow/phase)
/// - 2: mid-blade bipinnate scalloped pinna (18 pairs of slender square-set pinnules)
/// - 3: upper pinna / frond apex (16 pairs) + bottom woody stipe strip
const PINNA_QUADS: [(bool, u8, u32); 4] = [
    (true, 13, 101),
    (true, 14, 217),
    (false, 18, 331),
    (false, 16, 449),
];

params! {
    /// Proportions for the pinna-by-pinna 3D bracken patch and its high-res pinna atlas.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct BrackenPatch {
        /// Ground burial depth of each stipe foot to prevent floating on slopes, m.
        pub foot_burial: f64 = 0.02, "stipe burial" [0.0..=0.05, "m", 0.005];
        /// Projected ground area hidden by one 3-frond open-air patch, m².
        pub patch_hides: f64 = 0.48, "patch ground cover" [0.20..=0.80, "m²", 0.02];
        /// Stipe radius visual multiplier for crisp bare stalks at 2–5 m.
        pub stipe_boost: f64 = 1.35, "stipe visual factor" [1.0..=2.5, "", 0.05];
        /// Length multiplier for the largest lowest (basal) pinna pair.
        pub basal_len_boost: f64 = 1.15, "basal pinna length factor" [1.0..=1.4, "", 0.02];
        /// Width/length aspect of the deeply divided lowest (basal) sub-frond pinna pair.
        pub basal_aspect: f64 = 0.68, "basal pinna width/length" [0.40..=0.90, "", 0.02];
        /// Width/length aspect of the second pinna pair.
        pub second_aspect: f64 = 0.54, "second pinna width/length" [0.35..=0.75, "", 0.02];
        /// Maximum width/length aspect of mid-blade pinnae.
        pub pinna_aspect: f64 = 0.48, "pinna width/length" [0.25..=0.70, "", 0.02];
        /// Pinna width taper reduction toward apical pinnae.
        pub pinna_taper_aspect: f64 = 0.14, "apical pinna narrowing" [0.0..=0.30, "", 0.02];
        /// Pinna strip tip width as a share of base width (tapered trapezoid trims empty overdraw).
        pub tip_taper: f64 = 0.12, "pinna tip taper width" [0.06..=0.35, "", 0.01];
        /// Pinna card width cap relative to inter-pinna spacing (keeps ~50% open air).
        pub pinna_gap_scale: f64 = 1.72, "pinna spacing width ratio" [0.8..=2.4, "", 0.05];
        /// Downward arch of each individual 3D pinna tip as a share of its length.
        pub pinna_arch_droop: f64 = 0.19, "3D pinna droop" [0.0..=0.40, "", 0.02];
        /// Initial upward lift of each 3D pinna leaving the rachis, rad.
        pub pinna_base_lift: f64 = 0.14, "3D pinna lift" [0.0..=0.40, "rad", 0.02];
        /// Organic roll/twist amplitude around each pinna's costa, rad.
        pub pinna_roll: f64 = 0.24, "3D pinna roll" [0.0..=0.50, "rad", 0.02];
        /// Apical tip card length as a share of frond blade length.
        pub apex_len_share: f64 = 0.19, "apical tip length share" [0.08..=0.30, "", 0.01];
        /// Apical tip card width as a share of its length.
        pub apex_aspect: f64 = 0.68, "apical tip width ratio" [0.40..=1.10, "", 0.02];
        /// Margin inside each atlas quadrant to prevent bleed across cells.
        pub cell_pad: f64 = 0.025, "atlas cell margin" [0.01..=0.08, "", 0.005];
        /// Bottom UV coordinate of the apical tip inside quadrant 3 (stipe strip sits below).
        pub apex_bottom: f64 = 0.90, "apex region bottom V" [0.80..=0.94, "", 0.01];
        /// Top UV coordinate of the solid woody stipe strip inside quadrant 3.
        pub stipe_top: f64 = 0.93, "stipe strip top V" [0.90..=0.97, "", 0.01];
        /// Acropetal pair spacing exponent along a pinna costa (wider near base, finer at tip).
        pub pair_crowd: f64 = 1.34, "pinnule spacing power" [1.0..=1.7, "", 0.02];
        /// Pinna outline taper exponent from widest near stalk to sharp point.
        pub env_power: f64 = 0.90, "pinna taper exponent" [0.6..=1.3, "", 0.02];
        /// Pinnule half-width as a share of inter-pinnule spacing (leaves crisp thin dark gaps).
        pub pinnule_fill: f64 = 0.40, "pinnule width/spacing" [0.25..=0.48, "", 0.01];
        /// Basal secondary-pinna half-span as a share of inter-pair spacing.
        pub basal_lobe_fill: f64 = 0.42, "basal sub-pinna fill" [0.28..=0.48, "", 0.01];
        /// Forward sweep of pinnules at pinna base (tiny -> nearly square to midrib).
        pub pinnule_sweep: f64 = 0.03, "pinnule base sweep" [0.0..=0.20, "", 0.01];
        /// Extra forward sweep of pinnules toward the pointed pinna tip.
        pub pinnule_tip_sweep: f64 = 0.12, "pinnule tip sweep" [0.0..=0.30, "", 0.01];
        /// Subtle organic S-bow of each pinna's central costa as a share of cell width.
        pub costa_bow: f64 = 0.016, "costa organic bow" [0.0..=0.04, "", 0.002];
        /// Costa brightening boost so the lighter midrib reads clearly against the lamina.
        pub costa_bright: f64 = 1.22, "costa brightness boost" [1.0..=1.6, "", 0.02];
        /// Costa base half-width as a share of supersampled quadrant width.
        pub costa_width: f64 = 0.0052, "costa base half-width" [0.002..=0.012, "", 0.0004];
        /// Normal relief slope strength across pinnule cross-sections and veins.
        pub relief_slope: f64 = 0.46, "pinnule relief slope" [0.0..=0.80, "", 0.02];
        /// Subtle ambient darkening where sub-lobes meet the pinnule core.
        pub overlap_ao: f64 = 0.05, "overlap occlusion" [0.0..=0.20, "", 0.01];
        /// Tip sway encoding factor at full frond height.
        pub sway_scale: f64 = 0.78, "frond wind bend" [0.2..=1.0, "", 0.05];
        /// Minimum interior openness near the stipe foot (blade stays high 0.80..1.0 for translucency).
        pub foot_open: f64 = 0.36, "foot openness" [0.1..=0.6, "", 0.02];
    }
}

/// Sample position, tangent, upward normal, right vector and radius along `stalk` at `s in 0..=1`.
fn stalk_at(stalk: &[StalkPoint], s: f32) -> (Vec3, Vec3, Vec3, Vec3, f32) {
    let n = stalk.len().saturating_sub(1);
    let f = s.clamp(0., 1.) * n as f32;
    let i = (f.floor() as usize).min(n.saturating_sub(1));
    let t = f - i as f32;
    let a = stalk[i];
    let b = stalk[i + 1];
    let pos = a.pos.lerp(b.pos, t);
    let radius = a.radius + (b.radius - a.radius) * t;
    let tan = (b.pos - a.pos).normalize_or(Vec3::Y);
    let up = tan.cross(Vec3::X).normalize_or(Vec3::Y);
    let up = if up.y < 0. { -up } else { up };
    let right = up.cross(tan).normalize_or(Vec3::X);
    (pos, tan, up, right, radius)
}

/// Convert local `(u_loc, v_loc)` inside quadrant `q` (`0..4`) to full-page UV `[0, 1]^2`.
fn quad_uv(q: usize, u_loc: f32, v_loc: f32) -> [f32; 2] {
    let col = (q % 2) as f32;
    let row = (q / 2) as f32;
    [
        0.5 * (col + u_loc.clamp(0., 1.)),
        0.5 * (row + v_loc.clamp(0., 1.)),
    ]
}

fn pack_i16(v: f32) -> [u8; 2] {
    let scaled = (v * f32::from(8192u16))
        .round()
        .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
    scaled.to_le_bytes()
}

fn pack_u16(v: f32) -> [u8; 2] {
    let scaled = (v.clamp(0., 1.) * f32::from(u16::MAX)).round() as u16;
    scaled.to_le_bytes()
}

fn pack_i8(v: f32) -> u8 {
    ((v.clamp(-1., 1.) * f32::from(i8::MAX)).round() as i8) as u8
}

#[expect(
    clippy::too_many_arguments,
    reason = "packs all eight fields of the fixed 24-byte floor vertex record"
)]
fn push_vertex(
    out: &mut Vec<u8>,
    pos: Vec3,
    rank: f32,
    foot: [f32; 2],
    uv: [f32; 2],
    normal: Vec3,
    yaw: f32,
    bend: f32,
    open: f32,
    tone: u8,
) {
    let n = normal.normalize_or(Vec3::Y);
    let rank_i16 = (rank.clamp(0., 1.) * f32::from(i16::MAX)).round() as i16;
    let yaw_wrapped = (std::f32::consts::FRAC_PI_2 - yaw).rem_euclid(std::f32::consts::TAU);
    let yaw_signed = if yaw_wrapped > std::f32::consts::PI {
        yaw_wrapped - std::f32::consts::TAU
    } else {
        yaw_wrapped
    };
    let mut raw = [0u8; VERTEX];
    raw[0..2].copy_from_slice(&pack_i16(pos.x));
    raw[2..4].copy_from_slice(&pack_i16(pos.y));
    raw[4..6].copy_from_slice(&pack_i16(pos.z));
    raw[6..8].copy_from_slice(&rank_i16.to_le_bytes());
    raw[8..10].copy_from_slice(&pack_i16(foot[0]));
    raw[10..12].copy_from_slice(&pack_i16(foot[1]));
    raw[12..14].copy_from_slice(&pack_u16(uv[0]));
    raw[14..16].copy_from_slice(&pack_u16(uv[1]));
    raw[16] = pack_i8(n.x);
    raw[17] = pack_i8(n.y);
    raw[18] = pack_i8(n.z);
    raw[19] = pack_i8(yaw_signed / std::f32::consts::PI);
    raw[20] = (bend.clamp(0., 1.) * f32::from(u8::MAX)).round() as u8;
    raw[21] = (open.clamp(0., 1.) * f32::from(u8::MAX)).round() as u8;
    raw[22] = tone;
    // Bit 7 marks divided leaflets on a cutout page (`>= 128`).
    raw[23] = 128 | BRACKEN_PAGE;
    out.extend_from_slice(&raw);
}

/// Deterministic signed scatter in `[-1, 1]` from small integer keys.
fn jitter(a: usize, b: usize, c: usize) -> f32 {
    let mut x = (a as u32).wrapping_mul(73_856_093)
        ^ (b as u32).wrapping_mul(19_349_663)
        ^ (c as u32).wrapping_mul(83_492_791);
    x ^= x >> 13;
    x = x.wrapping_mul(1_274_126_177);
    x ^= x >> 16;
    let frac = f32::from((x & 0xFFFF) as u16) / f32::from(u16::MAX);
    2. * frac - 1.
}

/// Build the pinna-by-pinna 3D woodland bracken patch (`Look`, vertex bytes, triangle indices)
/// directly from [`crate::shape::bracken`]. Uses 3 scattered single fronds × 64 triangles = 192
/// triangles (`< 224` legacy bracken) with tapered trapezoid pinna strips and 4 rank-ordered cuts.
pub fn clump() -> (Look, Vec<u8>, Vec<u16>) {
    let cfg = BrackenPatch::default();
    let fronds: Vec<Frond> = PATCH_FRONDS
        .iter()
        .map(|&(age_idx, seed, ..)| {
            let age = if age_idx == 1 {
                FrondAge::Young
            } else {
                FrondAge::Mature
            };
            bracken(age, seed)
        })
        .collect();

    // Mean mature lamina colour for floor metadata and distant shading consistency.
    let mature = &fronds[0];
    let mut rgb_sum = [0_f32; 3];
    for pin in &mature.pinnules {
        for (acc, &c) in rgb_sum.iter_mut().zip(&pin.upper_rgb) {
            *acc += c;
        }
    }
    let count_f = mature.pinnules.len().max(1) as f32;
    let colour = rgb_sum.map(|c| c / count_f);

    let mut corners = Vec::new();
    // Keep all 3 scattered fronds intact at rank 0: `crowd_floor.wgsl` shrinks `rank > 0`
    // vertices toward their 2D ground foot `(foot.x, 0, foot.y)`, so per-pinna ranks detach
    // leaflets from a rank-0 stem while per-frond ranks collapse a 3-frond clump to 1 frond
    // at 60 m. Clump-level `floor_keeps` smoothly thins whole bracken clumps from 45 to 205 m.
    let mut indices = Vec::new();
    let mut radius = 0_f32;
    let mut high = 0_f32;

    let burial = cfg.foot_burial as f32;
    let sway_scale = cfg.sway_scale as f32;
    let foot_open = cfg.foot_open as f32;
    let stipe_boost = cfg.stipe_boost as f32;
    let stipe_v0 = cfg.stipe_top as f32 + 0.01;
    let stipe_v1 = 1. - 0.01;
    let pad = cfg.cell_pad as f32;
    let apex_bot = cfg.apex_bottom as f32;
    let basal_len_boost = cfg.basal_len_boost as f32;
    let basal_aspect = cfg.basal_aspect as f32;
    let second_aspect = cfg.second_aspect as f32;
    let pinna_aspect = cfg.pinna_aspect as f32;
    let pinna_taper_aspect = cfg.pinna_taper_aspect as f32;
    let tip_taper = cfg.tip_taper as f32;
    let pinna_gap_scale = cfg.pinna_gap_scale as f32;
    let pinna_droop = cfg.pinna_arch_droop as f32;
    let pinna_lift = cfg.pinna_base_lift as f32;
    let pinna_roll = cfg.pinna_roll as f32;

    for (f_idx, (&(_age_idx, _, fx_cm, fz_cm, yaw_deg, scale_pct, extra_cm), frond)) in
        PATCH_FRONDS.iter().zip(&fronds).enumerate()
    {
        let scale = f32::from(scale_pct) * 0.01;
        let extra_y = f32::from(extra_cm) * 0.01;
        let foot = [f32::from(fx_cm) * 0.01, f32::from(fz_cm) * 0.01];
        let yaw = f32::from(yaw_deg).to_radians();
        let (sy, cy) = yaw.sin_cos();

        let to_world = |local: Vec3, y_lift: f32| -> Vec3 {
            let p = local * scale;
            Vec3::new(
                foot[0] + p.x * cy + p.z * sy,
                p.y + y_lift - burial,
                foot[1] - p.x * sy + p.z * cy,
            )
        };
        let norm_world = |local: Vec3| -> Vec3 {
            Vec3::new(
                local.x * cy + local.z * sy,
                local.y,
                -local.x * sy + local.z * cy,
            )
            .normalize_or(Vec3::Y)
        };

        let s_knee = (frond.stipe / frond.length.max(0.1)).clamp(0.25, 0.5);
        let blade_m = (frond.length - frond.stipe).max(0.25);
        let frond_rank = 0_f32;
        let base_tone = match f_idx {
            0 => 112u8,
            1 => 176u8,
            _ => 228u8,
        };

        // 1. Bare upright 3-sided woody stalk from ground up to the blade knee (6 triangles).
        // The upright stipe bends from 0 at ground to `blade_bend` at the knee, while the
        // nearly-level rachis shares that uniform `blade_bend` so `crowd_floor.wgsl`'s quadratic
        // wind drop (`-0.5 * out^2 / tall`) lowers every leaflet joint by the exact same amount
        // as the drawn rachis chord at every wind speed and direction.
        let blade_bend = sway_scale * 0.5;
        let stipe_base = (corners.len() / VERTEX) as u16;
        for ring in 0..2usize {
            let t = ring as f32;
            let s = s_knee * t;
            let (pos, _, up, right, r_raw) = stalk_at(&frond.stalk, s);
            let y_lift = extra_y * t;
            let r = r_raw * stipe_boost;
            let bend = blade_bend * t;
            let open = foot_open + (0.5 - foot_open) * t;
            let v_loc = stipe_v1 + (stipe_v0 - stipe_v1) * t;
            for side in 0..4usize {
                let a = std::f32::consts::TAU * ((side % 3) as f32 / f32::from(3u8));
                let (sa, ca) = a.sin_cos();
                let dir = (right * ca + up * sa).normalize_or(Vec3::X);
                let wp = to_world(pos + dir * r, y_lift);
                radius = radius.max(wp.x.hypot(wp.z));
                high = high.max(wp.y);
                let u_loc = 0.01 + (1. - 2. * 0.01) * (side as f32 / f32::from(3u8));
                push_vertex(
                    &mut corners,
                    wp,
                    frond_rank,
                    foot,
                    quad_uv(3, u_loc, v_loc),
                    norm_world(dir),
                    yaw,
                    bend,
                    open,
                    base_tone,
                );
            }
        }
        for side in 0..3u16 {
            let r0 = stipe_base;
            let r1 = stipe_base + 4;
            let next = side + 1;
            indices.extend_from_slice(&[
                r0 + side,
                r0 + next,
                r1 + next,
                r0 + side,
                r1 + next,
                r1 + side,
            ]);
        }

        // 2. Slender tapering central rachis along the horizontal blade (4 triangles).
        // Record the exact drawn rachis stations so every pinna and the apex anchor directly
        // on the drawn chord with matching wind bend.
        let rachis_base = (corners.len() / VERTEX) as u16;
        let mut rachis_pos = [Vec3::ZERO; 3];
        let mut rachis_up = [Vec3::Y; 3];
        let mut rachis_right = [Vec3::X; 3];
        let mut rachis_bend = [0_f32; 3];
        for seg in 0..3usize {
            let t = seg as f32 * 0.5;
            let s = s_knee + (1. - s_knee) * t;
            let (pos, _, up, right, r_raw) = stalk_at(&frond.stalk, s);
            let hw = (r_raw * stipe_boost).max(0.001);
            let bend = blade_bend;
            let open = 0.5 + 0.5 * t;
            rachis_pos[seg] = pos;
            rachis_up[seg] = up;
            rachis_right[seg] = right;
            rachis_bend[seg] = bend;
            for side in [-1_f32, 1_f32] {
                let wp = to_world(pos + right * (side * hw), extra_y);
                radius = radius.max(wp.x.hypot(wp.z));
                high = high.max(wp.y);
                let u_loc = if side < 0. { 0.25 } else { 1. - 0.25 };
                push_vertex(
                    &mut corners,
                    wp,
                    frond_rank,
                    foot,
                    quad_uv(3, u_loc, stipe_v0),
                    norm_world(up),
                    yaw,
                    bend,
                    open,
                    base_tone,
                );
            }
        }
        for seg in 0..2u16 {
            let r0 = rachis_base + seg * 2;
            let r1 = r0 + 2;
            indices.extend_from_slice(&[r0, r1 + 1, r0 + 1, r0, r1, r1 + 1]);
        }
        let rachis_at = |along: f32| -> (Vec3, Vec3, Vec3, Vec3, f32) {
            let u_blade = ((along - s_knee) / (1. - s_knee)).clamp(0., 1.);
            let (a, b, w) = if u_blade <= 0.5 {
                (0, 1, 2. * u_blade)
            } else {
                (1, 2, 2. * (u_blade - 0.5))
            };
            let pos = rachis_pos[a].lerp(rachis_pos[b], w);
            let tan = (rachis_pos[b] - rachis_pos[a]).normalize_or(Vec3::Z);
            let up = rachis_up[a].lerp(rachis_up[b], w).normalize_or(Vec3::Y);
            let right = rachis_right[a]
                .lerp(rachis_right[b], w)
                .normalize_or(Vec3::X);
            let bend = rachis_bend[a] + (rachis_bend[b] - rachis_bend[a]) * w;
            (pos, tan, up, right, bend)
        };

        // 3. Measure actual pinna positions and spans from `frond.pinnules` (10 pairs).
        let max_pinna = frond
            .pinnules
            .iter()
            .map(|p| usize::from(p.pinna))
            .max()
            .unwrap_or(0);
        let n_pairs = (max_pinna + 1).min(10);
        let mut pair_along = Vec::with_capacity(n_pairs);
        let mut pair_len = Vec::with_capacity(n_pairs);
        for pair in 0..n_pairs {
            let mut sum_a = 0_f32;
            let mut cnt = 0u32;
            let mut max_span = 0_f32;
            for p in &frond.pinnules {
                if usize::from(p.pinna) != pair {
                    continue;
                }
                sum_a += p.along;
                cnt += 1;
                max_span = max_span.max(p.tip.x.abs());
            }
            let frac = pair as f32 / n_pairs as f32;
            let fallback_a = s_knee + (1. - s_knee) * frac;
            let a = if cnt > 0 {
                (sum_a / cnt as f32).clamp(s_knee, 1. - 0.01)
            } else {
                fallback_a
            };
            let span = max_span.max(0.1 * 0.5);
            pair_along.push(a);
            pair_len.push(span);
        }

        // 4. Individual 3D drooping, turned, tapered pinna strips (10 pairs = 20 strips per frond).
        // Lowest 3 pairs: 2 segments (4 tris) each; upper 7 pairs: 1 tapered segment (2 tris) each.
        for pair in 0..n_pairs {
            let v_frac = pair as f32 / n_pairs as f32;
            let along = pair_along[pair];
            let next_along = if pair + 1 < n_pairs {
                pair_along[pair + 1]
            } else {
                1.
            };
            let gap_m = ((next_along - along) * frond.length).max(0.01 * 2.);
            let (anchor, rachis_tan, rachis_up, rachis_right, stem_bend) = rachis_at(along);

            // Lowest pair is the largest, broadest tripinnate wing (gives bracken its triangle).
            let len_boost = if pair == 0 { basal_len_boost } else { 1. };
            let aspect = match pair {
                0 => basal_aspect,
                1 => second_aspect,
                _ => pinna_aspect - pinna_taper_aspect * v_frac,
            };
            let plen_base = pair_len[pair] * len_boost;
            let gap_cap = if pair == 0 {
                gap_m * (pinna_gap_scale + 0.5)
            } else {
                gap_m * pinna_gap_scale
            };
            let pwid = (plen_base * aspect).min(gap_cap).max(0.01 * 2.);
            let hw = 0.5 * pwid;
            let segs: usize = if pair < 3 { 2 } else { 1 };
            // Leave rachis nearly at a right angle at the base (~80° -> ~58° at apex).
            let sweep = std::f32::consts::FRAC_PI_2 - (0.1 + 0.25 * v_frac + 0.1 * v_frac * v_frac);

            for side in [-1i8, 1i8] {
                let s_idx = usize::from(side > 0);
                let sgn = f32::from(side);
                let j_len = 1. + jitter(f_idx + 2, pair, s_idx) * 0.1;
                let plen = plen_base * j_len;
                let j_sw = jitter(f_idx, pair, s_idx) * 0.1;
                let j_rl = jitter(f_idx + 5, pair, s_idx) * pinna_roll;
                let j_dr = 1. + jitter(f_idx + 9, pair, s_idx) * 0.25;
                let (sa, ca) = (sweep + j_sw).sin_cos();
                let base_dir =
                    (rachis_right * (sgn * sa) + rachis_tan * ca + rachis_up * pinna_lift)
                        .normalize();
                let side_flat = base_dir.cross(rachis_up).normalize_or(rachis_tan);
                let up_flat = side_flat.cross(base_dir).normalize_or(rachis_up);
                let (sr, cr) = j_rl.sin_cos();
                let across = (side_flat * cr + up_flat * sr).normalize();
                let normal_base = (up_flat * cr - side_flat * sr).normalize();

                // Assign distinct quadrants & horizontal mirror flips so no two neighbours repeat.
                let phase = (f_idx + pair + s_idx) % 2;
                let quad = match pair {
                    0 => phase,
                    1 => 1 - phase,
                    2..=4 => {
                        if (f_idx + pair + s_idx).is_multiple_of(3) {
                            1
                        } else if phase == 0 {
                            2
                        } else {
                            3
                        }
                    }
                    _ => {
                        if phase == 0 {
                            3
                        } else {
                            2
                        }
                    }
                };
                let flip = if (f_idx + pair + s_idx * 3).is_multiple_of(2) {
                    1_f32
                } else {
                    -1_f32
                };
                let v_bot = if quad == 3 { apex_bot } else { 1. - pad };

                // Slight per-pinna tone offset for organic sunlit/shaded variation.
                let delta_tone = (jitter(f_idx + 13, pair, s_idx) * f32::from(36u8)).round() as i16;
                let tone = (i16::from(base_tone) + delta_tone).clamp(24, 248) as u8;

                let base_v = (corners.len() / VERTEX) as u16;
                for row in 0..=segs {
                    let u = row as f32 / segs as f32;
                    // Proportional linear taper on both 3D width and UV U keeps texels undistorted
                    // across both trapezoid triangles while cutting ~44% of empty cutout overdraw.
                    let w_scale = 1. - (1. - tip_taper) * u;
                    let droop_y = pinna_droop * j_dr * plen * u * u;
                    let along_dist = u * plen;
                    let center = anchor + base_dir * along_dist - rachis_up * droop_y;
                    let slope_t =
                        (base_dir - rachis_up * (2. * pinna_droop * j_dr * u)).normalize();
                    let row_n = across.cross(slope_t).normalize_or(normal_base);
                    let row_n = if row_n.dot(normal_base) < 0. {
                        -row_n
                    } else {
                        row_n
                    };
                    let bend = (stem_bend + 0.25 * u * (sway_scale - stem_bend)).clamp(0., 1.);
                    let open = (1. - 0.25) + 0.25 * (0.5 * v_frac + 0.5 * u);
                    let v_loc = v_bot - u * (v_bot - pad);
                    for col in [-1_f32, 1_f32] {
                        let wp = to_world(center + across * (col * hw * w_scale), extra_y);
                        radius = radius.max(wp.x.hypot(wp.z));
                        high = high.max(wp.y);
                        let u_loc = 0.5 + (col * flip) * (0.5 - pad) * w_scale;
                        push_vertex(
                            &mut corners,
                            wp,
                            frond_rank,
                            foot,
                            quad_uv(quad, u_loc, v_loc),
                            norm_world(row_n),
                            yaw,
                            bend,
                            open,
                            tone,
                        );
                    }
                }
                for row in 0..segs as u16 {
                    let r0 = base_v + row * 2;
                    let r1 = r0 + 2;
                    indices.extend_from_slice(&[r0, r1 + 1, r0 + 1, r0, r1, r1 + 1]);
                }
            }
        }

        // 5. Tapered apical frond tip (2 triangles) attached directly to the drawn rachis.
        let apex_len = blade_m * cfg.apex_len_share as f32;
        let apex_hw = 0.5 * apex_len * cfg.apex_aspect as f32;
        let (apex_anchor, apex_tan, apex_up, apex_right, apex_bend) = rachis_at(1. - 0.1);
        let apex_base = (corners.len() / VERTEX) as u16;
        for row in 0..2usize {
            let u = row as f32;
            let w_scale = 1. - (1. - tip_taper) * u;
            let droop_y = pinna_droop * apex_len * u * u;
            let center = apex_anchor + apex_tan * (u * apex_len) - apex_up * droop_y;
            let slope_t = (apex_tan - apex_up * (2. * pinna_droop * u)).normalize();
            let row_n = slope_t.cross(apex_right).normalize_or(apex_up);
            let row_n = if row_n.y < 0. { -row_n } else { row_n };
            let bend = (apex_bend + 0.25 * u * (sway_scale - apex_bend)).clamp(0., 1.);
            let v_loc = apex_bot - u * (apex_bot - pad);
            for col in [-1_f32, 1_f32] {
                let wp = to_world(center + apex_right * (col * apex_hw * w_scale), extra_y);
                radius = radius.max(wp.x.hypot(wp.z));
                high = high.max(wp.y);
                let u_loc = 0.5 + col * (0.5 - pad) * w_scale;
                push_vertex(
                    &mut corners,
                    wp,
                    frond_rank,
                    foot,
                    quad_uv(3, u_loc, v_loc),
                    norm_world(row_n),
                    yaw,
                    bend,
                    1.,
                    base_tone.saturating_add(16),
                );
            }
        }
        indices.extend_from_slice(&[
            apex_base,
            apex_base + 3,
            apex_base + 1,
            apex_base,
            apex_base + 2,
            apex_base + 3,
        ]);
    }

    let count = indices.len() as u32;
    let cuts = vec![
        Cut {
            first: 0,
            count,
            base: 0,
            until: 1.,
        },
        Cut {
            first: 0,
            count,
            base: 0,
            until: 0.5 - 0.01,
        },
        Cut {
            first: 0,
            count,
            base: 0,
            until: 0.25 - 0.01,
        },
        Cut {
            first: 0,
            count,
            base: 0,
            until: 0.1,
        },
    ];

    let look = Look {
        name: "fern-bracken",
        cuts,
        stands: Stands::Plant,
        radius,
        high,
        hides: cfg.patch_hides as f32,
        colour,
    };
    (look, corners, indices)
}

#[derive(Clone, Copy)]
struct Sample {
    depth: f32,
    hits: u8,
    rgb: [f32; 3],
    slope: [f32; 2],
}
impl Sample {
    const EMPTY: Self = Self {
        depth: f32::NEG_INFINITY,
        hits: 0,
        rgb: [0.; 3],
        slope: [0.; 2],
    };
}

/// Rasterize one 2D triangle in sample-grid space with depth test and overlap count.
fn draw_tri(
    grid: &mut [Sample],
    w: usize,
    h: usize,
    pts: [[f32; 3]; 3],
    rgb: [f32; 3],
    slopes: [[f32; 2]; 3],
) {
    let [a, b, c] = pts;
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if area.abs() < 1e-6 {
        return;
    }
    let inv = 1. / area;
    let x0 = a[0].min(b[0]).min(c[0]).floor().max(0.) as usize;
    let y0 = a[1].min(b[1]).min(c[1]).floor().max(0.) as usize;
    let x1 = (a[0].max(b[0]).max(c[0]).ceil() as usize).min(w);
    let y1 = (a[1].max(b[1]).max(c[1]).ceil() as usize).min(h);
    let ux = b[0] - a[0];
    let uy = b[1] - a[1];
    let uz = b[2] - a[2];
    let vx = c[0] - a[0];
    let vy = c[1] - a[1];
    let vz = c[2] - a[2];
    for y in y0..y1 {
        let dy = y as f32 + 0.5 - a[1];
        let row = y * w;
        for x in x0..x1 {
            let dx = x as f32 + 0.5 - a[0];
            let s = (dx * vy - dy * vx) * inv;
            let t = (dy * ux - dx * uy) * inv;
            if s < 0. || t < 0. || s + t > 1. {
                continue;
            }
            let z = a[2] + uz * s + vz * t;
            let cell = &mut grid[row + x];
            cell.hits = cell.hits.saturating_add(1);
            if z <= cell.depth {
                continue;
            }
            let w0 = 1. - s - t;
            cell.depth = z;
            cell.rgb = rgb;
            cell.slope = [
                slopes[0][0] * w0 + slopes[1][0] * s + slopes[2][0] * t,
                slopes[0][1] * w0 + slopes[1][1] * s + slopes[2][1] * t,
            ];
        }
    }
}

/// Draw a parallel-sided, softly rounded-tip bracken pinnule or tertiary lobe.
#[expect(
    clippy::too_many_arguments,
    reason = "rasterizes one rounded-oblong bracken leaflet into the supersampled grid"
)]
fn draw_tongue(
    grid: &mut [Sample],
    w: usize,
    h: usize,
    p0: [f32; 3],
    p1: [f32; 3],
    hw: f32,
    rgb: [f32; 3],
    slope_amp: f32,
) {
    let dx = p1[0] - p0[0];
    let dy = p1[1] - p0[1];
    let dz = p1[2] - p0[2];
    let len = dx.hypot(dy);
    if len < 1. {
        return;
    }
    let nx = -dy / len;
    let ny = dx / len;
    let sl = [-nx * slope_amp, ny * slope_amp];
    let sr = [nx * slope_amp, -ny * slope_amp];
    let sc = [0., 0.];

    // Five parallel-sided stations ending in a soft rounded fern tip.
    let stations: [(f32, f32); 5] = [
        (0., (1. - 0.1) * hw),
        (0.25, hw),
        (0.5, hw),
        (0.5 + 0.25, (1. - 0.1) * hw),
        (1. - 0.1, (0.5 + 0.1) * hw),
    ];
    let mut prev_c = p0;
    let mut prev_l = [
        p0[0] - nx * stations[0].1,
        p0[1] - ny * stations[0].1,
        p0[2],
    ];
    let mut prev_r = [
        p0[0] + nx * stations[0].1,
        p0[1] + ny * stations[0].1,
        p0[2],
    ];
    for &(u, rw) in &stations[1..] {
        let cur_c = [p0[0] + dx * u, p0[1] + dy * u, p0[2] + dz * u + 0.001];
        let cur_l = [cur_c[0] - nx * rw, cur_c[1] - ny * rw, cur_c[2] - 0.001];
        let cur_r = [cur_c[0] + nx * rw, cur_c[1] + ny * rw, cur_c[2] - 0.001];
        draw_tri(grid, w, h, [prev_l, cur_l, cur_c], rgb, [sl, sl, sc]);
        draw_tri(grid, w, h, [prev_l, cur_c, prev_c], rgb, [sl, sc, sc]);
        draw_tri(grid, w, h, [prev_c, cur_c, cur_r], rgb, [sc, sc, sr]);
        draw_tri(grid, w, h, [prev_c, cur_r, prev_r], rgb, [sc, sr, sr]);
        prev_c = cur_c;
        prev_l = cur_l;
        prev_r = cur_r;
    }
    draw_tri(grid, w, h, [prev_l, p1, prev_c], rgb, [sl, sc, sc]);
    draw_tri(grid, w, h, [prev_c, p1, prev_r], rgb, [sc, sc, sr]);
}

/// Draw a tapered rib segment (pinna costa or pinnule midvein) between `a` and `b`.
#[expect(
    clippy::too_many_arguments,
    reason = "rasterizes one tapered rib directly into the supersampled grid"
)]
fn draw_rib(
    grid: &mut [Sample],
    w: usize,
    h: usize,
    a: [f32; 3],
    b: [f32; 3],
    ra: f32,
    rb: f32,
    rgb: [f32; 3],
    slope_amp: f32,
) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len = dx.hypot(dy).max(1e-4);
    let nx = -dy / len;
    let ny = dx / len;
    let al = [a[0] - nx * ra, a[1] - ny * ra, a[2]];
    let ar = [a[0] + nx * ra, a[1] + ny * ra, a[2]];
    let bl = [b[0] - nx * rb, b[1] - ny * rb, b[2]];
    let br = [b[0] + nx * rb, b[1] + ny * rb, b[2]];
    let sl = [-nx * slope_amp, ny * slope_amp];
    let sr = [nx * slope_amp, -ny * slope_amp];
    draw_tri(grid, w, h, [al, ar, br], rgb, [sl, sr, sr]);
    draw_tri(grid, w, h, [al, br, bl], rgb, [sl, sr, sl]);
}

/// Draw one secondary pinna (deeply divided mini-frond on basal pinnae, or scalloped slender
/// pinnule on mid/upper pinnae) with a visible lighter midvein.
#[expect(
    clippy::too_many_arguments,
    reason = "rasterizes one lobed or deeply divided bracken pinnule with smooth depth transition"
)]
fn draw_sub_pinna(
    grid: &mut [Sample],
    w: usize,
    h: usize,
    p0: [f32; 3],
    p1: [f32; 3],
    max_reach: f32,
    rgb: [f32; 3],
    vein_rgb: [f32; 3],
    n_lobes: usize,
    deepness: f32,
    slope_amp: f32,
    seed_k: usize,
) {
    let dx = p1[0] - p0[0];
    let dy = p1[1] - p0[1];
    let len = dx.hypot(dy);
    if len < 2. {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let nx = -uy;
    let ny = ux;

    // Smooth blend from deep tripinnate rachilla (`0.25 * reach`) to solid bipinnate blade (`0.75 * reach`).
    let core_share = if n_lobes >= 2 {
        (1. - 0.25) - 0.5 * deepness.clamp(0., 1.)
    } else {
        1. - 0.1 * 0.5
    };
    let core_hw = (max_reach * core_share).max(1. + 0.5);
    draw_tongue(grid, w, h, p0, p1, core_hw, rgb, slope_amp);

    if n_lobes >= 2 && len > f32::from(16u8) {
        let usable = len * (1. - 0.1);
        let step = usable / n_lobes as f32;
        let lobe_hw_share = 0.5 - 0.1 - 0.01 * 2. * deepness;
        let lobe_hw = (step * lobe_hw_share).max(1. + 0.5);
        for l in 0..n_lobes {
            let lu = (l as f32 + 0.5) / (n_lobes as f32 + 0.5);
            // Taper lobes continuously toward the fine pointed tip of this secondary pinna.
            let l_env = (1. - lu * (1. - 0.1)).max(0.25);
            let reach = max_reach * l_env;
            let base = [
                p0[0] + dx * (lu * (1. - 0.1)),
                p0[1] + dy * (lu * (1. - 0.1)),
                0.,
            ];
            for ls in [-1_f32, 1_f32] {
                let s_idx = usize::from(ls > 0.);
                let jl = 1. + jitter(seed_k, l, s_idx) * 0.1;
                let ja =
                    0.1 + 0.01 * f32::from(4u8) + jitter(seed_k + 9, l, s_idx) * (0.1 - 0.01 * 2.);
                let tip = [
                    base[0] + (nx * ls * reach + ux * reach * ja) * jl,
                    base[1] + (ny * ls * reach + uy * reach * ja) * jl,
                    -0.001,
                ];
                let shade = 1. - 0.1 * 0.5 + 0.1 * lu + 0.1 * 0.5 * jitter(seed_k + 3, l, s_idx);
                let lcol = rgb.map(|c| (c * shade).clamp(0., 1.));
                draw_tongue(grid, w, h, base, tip, lobe_hw, lcol, slope_amp);
            }
        }
    }

    // Lighter fine midvein drawn cleanly on top of the pinnule.
    let v_end = [p0[0] + dx * (1. - 0.1), p0[1] + dy * (1. - 0.1), 0.01];
    let vr = (max_reach * 0.1).max(1.);
    draw_rib(grid, w, h, p0, v_end, vr, 0.5, vein_rgb, slope_amp);
}

/// Bake one high-resolution single-pinna quadrant (`cell × cell`) using colours sourced from `frond`.
#[expect(
    clippy::too_many_arguments,
    reason = "bakes one distinct pinna quadrant with morphological flags and sRGB encoder"
)]
fn bake_pinna_quadrant(
    frond: &Frond,
    cell: usize,
    cfg: &BrackenPatch,
    tripinnate_basal: bool,
    n_pairs: usize,
    with_stipe_strip: bool,
    seed: u32,
    encode: &(impl Fn(f32) -> u8 + Sync),
) -> (Vec<u8>, Vec<u8>) {
    const SS: usize = 2;
    let sw = cell * SS;
    let sh = cell * SS;
    let mut grid = vec![Sample::EMPTY; sw * sh];

    let slope_amp = cfg.relief_slope as f32;
    let pad = cfg.cell_pad as f32;
    let tip_taper = cfg.tip_taper as f32;
    let v_top = pad * sh as f32;
    let v_bot = if with_stipe_strip {
        cfg.apex_bottom as f32 * sh as f32
    } else {
        (1. - pad) * sh as f32
    };
    let span_y = (v_bot - v_top).max(1.);
    let cx_base = 0.5 * sw as f32;

    // Sample sourced colours directly from `frond`, lifting the costa so midribs read clearly.
    let stipe_rgb = frond.stalk[0].rgb;
    let costa_boost = cfg.costa_bright as f32;
    let costa_rgb = frond.stalk[frond.stalk.len() / 2]
        .rgb
        .map(|c| (c * costa_boost).clamp(0., 1.));
    let mut leaf_rgb = [0_f32; 3];
    for pin in &frond.pinnules {
        for (acc, &c) in leaf_rgb.iter_mut().zip(&pin.upper_rgb) {
            *acc += c;
        }
    }
    let pin_cnt = frond.pinnules.len().max(1) as f32;
    let leaf_base = leaf_rgb.map(|c| c / pin_cnt);

    // Subtle organic gentle arch along each quadrant's central costa so strips aren't ruler-straight.
    let bow = jitter(seed as usize, 3, 7) * cfg.costa_bow as f32 * sw as f32;
    let costa_x = |t: f32| cx_base + bow * (std::f32::consts::PI * t).sin();

    // 1. Optional grooved woody stipe/rachis strip at the bottom of quadrant 3.
    if with_stipe_strip {
        let stipe_y0 = ((cfg.stipe_top as f32) * sh as f32).floor() as usize;
        for y in stipe_y0..sh {
            let ty = (y - stipe_y0) as f32 / (sh - stipe_y0).max(1) as f32;
            let row = y * sw;
            for x in 0..sw {
                let tx = x as f32 / sw as f32;
                let groove = (tx * std::f32::consts::TAU * f32::from(8u8)).sin();
                let shade = 1. + 0.1 * groove;
                let rgb = std::array::from_fn(|c| {
                    ((stipe_rgb[c] + (costa_rgb[c] - stipe_rgb[c]) * (1. - ty)) * shade)
                        .clamp(0., 1.)
                });
                grid[row + x] = Sample {
                    depth: 0.,
                    hits: 1,
                    rgb,
                    slope: [0.25 * groove, 0.],
                };
            }
        }
    }

    // 2. Pairs of tapering, nearly-square, irregular pinnules (or deeply divided sub-pinnae on Q0/Q1).
    let crowd = cfg.pair_crowd as f32;
    let env_pow = cfg.env_power as f32;
    let pinnule_fill = cfg.pinnule_fill as f32;
    let basal_fill = cfg.basal_lobe_fill as f32;
    let sweep_base = cfg.pinnule_sweep as f32;
    let sweep_tip = cfg.pinnule_tip_sweep as f32;
    let max_half_w = (0.5 - pad) * sw as f32;

    let pair_pos = |k: usize| -> f32 {
        let u = ((k as f32 + 0.5 - 0.1) / (n_pairs as f32 + 0.25)).clamp(0., 1.);
        1. - (1. - u).powf(crowd)
    };

    for k in 0..n_pairs {
        let t_raw = pair_pos(k);
        let t_next = if k + 1 < n_pairs {
            pair_pos(k + 1)
        } else {
            1. - 0.01
        };
        let gap_t = (t_next - t_raw).max(0.01);

        for side in [-1_f32, 1_f32] {
            let s_idx = usize::from(side > 0.);
            let j_pos = jitter(seed as usize, k, s_idx) * 0.1;
            let j_len = 1. + jitter(seed as usize + 17, k, s_idx) * 0.1;
            let j_ang = jitter(seed as usize + 31, k, s_idx) * 0.1;
            let j_wid = 1. + jitter(seed as usize + 53, k, s_idx) * (0.1 - 0.01 * 2.);
            let j_col = jitter(seed as usize + 71, k, s_idx);

            // Natural sub-opposite / slightly alternate offset + irregular spacing along costa.
            let t = (t_raw + (0.1 * side + j_pos) * gap_t).clamp(0.01, 1. - 0.01 * 2.);
            let y = v_bot - t * span_y;
            let cx = costa_x(t);
            let gap_px = (gap_t * span_y).max(f32::from(4u8));

            // Smooth triangular taper from widest near the stalk to a sharp pointed tip.
            let base_curve = if tripinnate_basal || k > 0 {
                1.
            } else {
                1. - 0.1
            };
            // Subtle basiscopic asymmetry on basal pinnae (longer lower-side secondary pinnae).
            let asym = if tripinnate_basal && t < 0.5 {
                if side < 0. { 1. + 0.1 } else { 1. - 0.1 * 0.5 }
            } else {
                1.
            };
            let env = (1. - t).powf(env_pow).max(0.01 * 2.) * base_curve * asym;
            // Stay strictly inside the tapered 3D trapezoid edge so no pinnule tip ever clips!
            let trap_env = (1. - (1. - tip_taper) * t) * (1. - 0.01 * f32::from(4u8));
            let plen = (max_half_w * env * j_len)
                .min(max_half_w * trap_env)
                .max(2.);

            // Nearly square to the midrib (tiny forward sweep + organic tilt jitter), never chevron.
            let sweep = sweep_base + sweep_tip * t + j_ang * 0.5;
            let p0 = [cx, y, 0.];
            let p1 = [cx + side * plen, y - plen * sweep, -0.001];

            // Warm sunlit gradient toward tip + organic per-pinnule variation.
            let grad = (1. - 0.1 + 0.25 * t) * (1. + 0.1 * j_col);
            let warm_r = 1. + 0.1 * t + 0.1 * j_col.max(0.);
            let col = [
                (leaf_base[0] * grad * warm_r).clamp(0., 1.),
                (leaf_base[1] * grad).clamp(0., 1.),
                (leaf_base[2] * grad * (1. - 0.1 * t)).clamp(0., 1.),
            ];
            let vein_col = costa_rgb.map(|c| (c * grad).clamp(0., 1.));

            // Smooth transition on tripinnate basal pinnae so upper pairs never step wider!
            let deepness = if tripinnate_basal {
                ((0.5 + 0.25 - t) / 0.25).clamp(0., 1.)
            } else {
                0.
            };
            let fill = pinnule_fill + (basal_fill - pinnule_fill) * deepness;
            let reach = (gap_px * fill * j_wid).max(2.);
            let n_lobes = if deepness > 0.25 && plen > f32::from(28u8) {
                ((plen / reach).round() as usize).clamp(4, 11)
            } else if t < 0.5 + 0.25 && plen > f32::from(24u8) {
                ((plen / (reach * 2.)).round() as usize).clamp(3, 8)
            } else {
                0
            };

            draw_sub_pinna(
                &mut grid,
                sw,
                sh,
                p0,
                p1,
                reach,
                col,
                vein_col,
                n_lobes,
                deepness,
                slope_amp,
                seed as usize + 200 + k * 2 + s_idx,
            );
        }
    }

    // 3. Delicate seamless pointed terminal tip at top of pinna (never blunt).
    let t_end = 1. - 0.01 * f32::from(4u8);
    let y_end = v_bot - t_end * span_y;
    let tip_col = [
        (leaf_base[0] * (1. + 0.1)).clamp(0., 1.),
        (leaf_base[1] * (1. + 0.1)).clamp(0., 1.),
        leaf_base[2],
    ];
    let tip_hw = (max_half_w * 0.01 * 2.).max(2.);
    draw_tongue(
        &mut grid,
        sw,
        sh,
        [costa_x(t_end), y_end, 0.],
        [costa_x(1.), v_top, -0.001],
        tip_hw,
        tip_col,
        slope_amp,
    );

    // 4. Lighter pale yellow-green central pinna costa drawn ON TOP in gently bowed segments.
    let costa_r0 = (sw as f32 * cfg.costa_width as f32).max(2.);
    let costa_r1 = (sw as f32 * 0.001).max(0.5);
    let costa_segs = 10usize;
    for i in 0..costa_segs {
        let t0 = i as f32 / costa_segs as f32;
        let t1 = (i + 1) as f32 / costa_segs as f32;
        let r0 = costa_r0 + (costa_r1 - costa_r0) * t0;
        let r1 = costa_r0 + (costa_r1 - costa_r0) * t1;
        draw_rib(
            &mut grid,
            sw,
            sh,
            [costa_x(t0), v_bot - t0 * span_y, 0.01 * 2.],
            [costa_x(t1), v_bot - t1 * span_y, 0.01 * 2.],
            r0,
            r1,
            costa_rgb,
            slope_amp,
        );
    }

    // Resolve 2×2 supersampled grid into straight sRGB `colour` and `[nx, ny, cover]` `relief`.
    let total = (SS * SS) as f32;
    let ao_step = cfg.overlap_ao as f32;
    let mut colour = vec![0u8; cell * cell * 3];
    let mut relief = vec![0u8; cell * cell * 3];
    for y in 0..cell {
        for x in 0..cell {
            let mut rgb = [0_f32; 3];
            let mut slope = [0_f32; 2];
            let mut hits = 0_f32;
            for sy in 0..SS {
                let row = (y * SS + sy) * sw + x * SS;
                for sx in 0..SS {
                    let s = grid[row + sx];
                    if s.depth.is_finite() {
                        hits += 1.;
                        let ao = 1. - ao_step * f32::from(s.hits.saturating_sub(1).min(4));
                        for (acc, v) in rgb.iter_mut().zip(s.rgb) {
                            *acc += v * ao;
                        }
                        slope[0] += s.slope[0];
                        slope[1] += s.slope[1];
                    }
                }
            }
            let out = (y * cell + x) * 3;
            if hits == 0. {
                relief[out] = 128;
                relief[out + 1] = 128;
                relief[out + 2] = 0;
                continue;
            }
            for c in 0..3 {
                colour[out + c] = encode(rgb[c] / hits);
            }
            let mid_byte = f32::from(128u8);
            let span_byte = f32::from(i8::MAX);
            relief[out] = (mid_byte + span_byte * (slope[0] / hits).clamp(-1., 1.)).round() as u8;
            relief[out + 1] =
                (mid_byte + span_byte * (slope[1] / hits).clamp(-1., 1.)).round() as u8;
            relief[out + 2] = (f32::from(u8::MAX) * hits / total).round() as u8;
        }
    }

    // Dilate covered leaf colours into adjacent transparent texels so bilinear filtering
    // and mipmaps never bleed dark fringes along pinnule margins.
    let mut filled: Vec<bool> = (0..cell * cell).map(|i| relief[i * 3 + 2] > 0).collect();
    let mut next_colour = colour.clone();
    let mut next_filled = filled.clone();
    for _ in 0..8usize {
        let mut any = false;
        for y in 0..cell {
            let y0 = y.saturating_sub(1);
            let y1 = (y + 1).min(cell - 1);
            for x in 0..cell {
                let idx = y * cell + x;
                if filled[idx] {
                    continue;
                }
                let x0 = x.saturating_sub(1);
                let x1 = (x + 1).min(cell - 1);
                let mut sum = [0u32; 3];
                let mut n = 0u32;
                for ny in y0..=y1 {
                    let row = ny * cell;
                    for nx in x0..=x1 {
                        let ni = row + nx;
                        if filled[ni] {
                            let off = ni * 3;
                            sum[0] += u32::from(colour[off]);
                            sum[1] += u32::from(colour[off + 1]);
                            sum[2] += u32::from(colour[off + 2]);
                            n += 1;
                        }
                    }
                }
                let [Some(r), Some(g), Some(b)] = sum.map(|s| s.checked_div(n)) else {
                    continue;
                };
                let off = idx * 3;
                next_colour[off] = r as u8;
                next_colour[off + 1] = g as u8;
                next_colour[off + 2] = b as u8;
                next_filled[idx] = true;
                any = true;
            }
        }
        colour.copy_from_slice(&next_colour);
        filled.copy_from_slice(&next_filled);
        if !any {
            break;
        }
    }
    (colour, relief)
}

/// Bake the complete `side × side` bracken pinna texture page (`colour` sRGB via `encode`, `relief` `[nx, ny, cover]`).
pub fn bake_page(side: u32, encode: impl Fn(f32) -> u8 + Sync) -> (Vec<u8>, Vec<u8>) {
    let side_u = side as usize;
    let cell = side_u / 2;
    let cfg = BrackenPatch::default();
    let mature = bracken(FrondAge::Mature, 23);

    let quads: Vec<(Vec<u8>, Vec<u8>)> = PINNA_QUADS
        .par_iter()
        .enumerate()
        .map(|(q, &(tripinnate, n_pairs, seed))| {
            bake_pinna_quadrant(
                &mature,
                cell,
                &cfg,
                tripinnate,
                usize::from(n_pairs),
                q == 3,
                seed,
                &encode,
            )
        })
        .collect();

    let mut colour = vec![0u8; side_u * side_u * 3];
    let mut relief = vec![0u8; side_u * side_u * 3];
    for px in relief.as_chunks_mut::<3>().0 {
        *px = [128, 128, 0];
    }
    for (q, (qc, qr)) in quads.into_iter().enumerate() {
        let x0 = (q % 2) * cell;
        let y0 = (q / 2) * cell;
        for y in 0..cell {
            let src = y * cell * 3;
            let dst = ((y0 + y) * side_u + x0) * 3;
            colour[dst..dst + cell * 3].copy_from_slice(&qc[src..src + cell * 3]);
            relief[dst..dst + cell * 3].copy_from_slice(&qr[src..src + cell * 3]);
        }
    }
    (colour, relief)
}
