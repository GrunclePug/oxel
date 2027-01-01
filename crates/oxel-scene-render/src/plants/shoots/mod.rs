//! A shoot is in metres in the frame of the twig that bears it. The
//! same local mesh can hang on many different limbs and trees, and
//! bakes the multi-view sheets used beyond the near range.
pub(crate) mod bake;

use crate::plants::class::{limb_rank, shoot_rank};
use oxel_ground_render::{
    Crowd, Gpu,
    crowd::{Coat, Corner, Level, Model, Shoot as Placement, Skin},
};
use oxel_plants::{
    math::{DMat3, DQuat, DVec3},
    shape::{Shoot, Tuft, pictures::LEAVES, shoot},
    species::PINE,
};

pub(crate) const FORMS: usize = 4;
pub(crate) const LENGTH: f64 = 0.58;
pub(crate) const PINE_PAGE: u8 = LEAVES.len() as u8;
pub(crate) const PINE_SHADE: f32 = 0.28;
pub(crate) const PINE_THROUGH: f32 = 0.36;

#[derive(Default)]
pub(crate) struct Pines {
    forms: Option<[usize; FORMS]>,
}
impl Pines {
    pub fn attach(&mut self, gpu: &Gpu, crowd: &mut Crowd, tree: usize, mut tufts: Vec<Placement>) {
        if tufts.is_empty() {
            return;
        }
        let forms = self.forms.get_or_insert_with(|| {
            std::array::from_fn(|i| {
                let (mesh, coats) = tuft(i as u32);
                crowd.add(gpu, Model::new(&[mesh], false), &coats)
            })
        });
        for t in &mut tufts {
            t.shape = forms[t.shape];
        }
        crowd.shoots(tree, tufts);
    }
}

pub(crate) fn frame(t: &Tuft) -> (DVec3, DVec3, DVec3, f64) {
    let y = (DVec3::from(t.out) - 0.65 * t.sags * DVec3::Y).normalize();
    let mut flat = y.cross(t.face.into());
    if flat.length() < 0.05 {
        flat = y.cross(DVec3::new(0.31, 0.2, 0.93));
    }
    let x = flat.normalize_or(y.any_orthonormal_vector());
    let z = x.cross(y);
    (x, y, z, t.long / LENGTH)
}

pub(crate) fn place(t: &Tuft, rank: f32, limb: f32) -> Placement {
    let (x, y, z, scale) = frame(t);
    let turn = DQuat::from_mat3(&DMat3::from_cols(x, y, z));
    Placement {
        shape: t.seed as usize % FORMS,
        at: t.at.map(|v| v as f32),
        turn: turn.as_quat().to_array(),
        scale: scale as f32,
        rank,
        limb,
        hangs: t.hangs as f32,
        open: t.open as f32,
    }
}

/// Coat for multi-view pine sheets baked from the same [`tuft`] geometry.
pub(crate) fn baked_coat() -> Coat {
    Coat {
        colours: [[0.85; 3], [1.15; 3]],
        turns: None,
        rough: 0.42,
        sheet: Some([PINE_SHADE, PINE_THROUGH]),
        skin: Some(Skin::Page(PINE_PAGE)),
    }
}

/// Emits multi-view baked shoot cards at the exact [`Tuft`] poses so the
/// transition between 3D shoots and baked sheets preserves shape and colour.
pub(crate) fn baked_corners(
    tufts: &[Tuft],
    part_number: usize,
    coat: u8,
    crossed: bool,
    inflate: f64,
    out: &mut Vec<Corner>,
    indices: &mut Vec<u32>,
) {
    let atlas = 2048.0_f32;
    let half_w = 0.5 * bake::EXTENT[0];
    let y0 = bake::BOTTOM;
    let y1 = bake::BOTTOM + bake::EXTENT[1];
    for (i, t) in tufts.iter().enumerate() {
        let (x, y, z, base_scale) = frame(t);
        let scale = base_scale * if t.rim { 1. } else { inflate };
        let at = DVec3::from(t.at);
        let away = DVec3::from(t.away);
        let form = t.seed as usize % FORMS;
        let v0 = (t.seed as usize / FORMS) % 2;
        let views: &[usize] = if crossed { &[v0, v0 + 2] } else { &[v0] };
        let rank = shoot_rank(t, part_number, i);
        let limb = limb_rank(t.limb);
        let u0 = (form * bake::WIDTH) as f32 / atlas + 0.5 / atlas;
        let u1 = ((form + 1) * bake::WIDTH) as f32 / atlas - 0.5 / atlas;

        for &view in views {
            let angle = std::f64::consts::PI * view as f64 / bake::VIEWS as f64;
            let (sa, ca) = angle.sin_cos();
            // Matches `DQuat::from_rotation_y(-angle)` in `bake::project`.
            let h = x * ca - z * sa;
            let view_n = x * sa + z * ca;
            let normal = (away * 0.55 + view_n * 0.45)
                .normalize_or(view_n)
                .as_vec3()
                .to_array();
            let tv0 = (view * bake::HEIGHT) as f32 / atlas + 0.5 / atlas;
            let tv1 = ((view + 1) * bake::HEIGHT) as f32 / atlas - 0.5 / atlas;

            let first = out.len() as u32;
            for (u_sign, y_loc, uv, flutter) in [
                (-1.0, y0, [u0, tv1], 0.35),
                (1.0, y0, [u1, tv1], 0.35),
                (-1.0, y1, [u0, tv0], 1.0),
                (1.0, y1, [u1, tv0], 1.0),
            ] {
                let arm = h * (u_sign * half_w * scale) + y * (y_loc * scale);
                let p = at + arm;
                out.push(Corner {
                    position: p.as_vec3().to_array(),
                    arm: arm.as_vec3().to_array(),
                    rank,
                    grows: !t.rim,
                    normal,
                    uv,
                    tone: 0.5,
                    open: t.open as f32,
                    cut: true,
                    hangs: t.hangs as f32,
                    flutter,
                    limb,
                    coat,
                    ..Corner::default()
                });
            }
            indices.extend([first, first + 1, first + 2, first + 1, first + 3, first + 2]);
        }
    }
}

pub(crate) fn tuft(seed: u32) -> (Level, [Coat; 2]) {
    let mut mesh = Level {
        corners: vec![],
        indices: vec![],
        until: f32::INFINITY,
        whole: f32::INFINITY,
        least: 1.,
    };
    let pine = |i| shoot(&PINE, seed * 19 + i).expect("Scots pine has a shoot");
    let top = pine(0);
    let wood = Coat {
        colours: [top.twig_rgb.map(|x| x * 0.55), top.twig_rgb],
        turns: None,
        rough: 0.88,
        sheet: None,
        skin: None,
    };
    let green = Coat {
        colours: [[1.; 3]; 2],
        turns: None,
        rough: 0.40,
        sheet: Some([PINE_SHADE, PINE_THROUGH]),
        skin: None,
    };
    // Scots pine keeps needles on the outer 2-3 years of growth and forks in
    // upturned whorls near the tip, leaving older inner wood bare.
    let fork = DVec3::Y * (LENGTH - f64::from(top.length) - 0.03).max(0.24);
    stem(
        &mut mesh,
        DVec3::ZERO,
        fork,
        [1.55 * top.radius[0], top.radius[0]],
    );

    // Last year's darker, sparser shoot just behind the terminal whorl.
    let old = pine(4);
    let old_base = DVec3::Y * (fork.y - f64::from(old.length) * 0.92).max(0.14);
    blades(
        &mut mesh,
        &old,
        old_base,
        DQuat::IDENTITY,
        [0.44, 0.72, 0.50],
        true,
    );

    // This year's upturned terminal shoot: fresher glaucous Scots pine green.
    let lift_top = DQuat::from_rotation_x(0.18);
    blades(&mut mesh, &top, fork, lift_top, [0.74, 1.08, 0.62], false);

    // Terminal whorl of 3 current-year lateral shoots forking near `fork`
    // and curving gently skyward (+Z) to form Scots pine's tufted crown edge.
    for i in 1..=3 {
        let twig = pine(i);
        let azimuth = f64::from(i) * (std::f64::consts::TAU / 3.)
            + f64::from(seed) * 1.37
            + 0.35 * ((i as f64) * 1.7).sin();
        let spread = 0.52 + 0.26 * ((azimuth * 2.3).sin() + 1.) * 0.5;
        let turn = DQuat::from_rotation_x(0.15)
            * DQuat::from_rotation_y(azimuth)
            * DQuat::from_rotation_x(spread);
        let base = fork - DVec3::Y * (0.015 + 0.014 * f64::from(i - 1));
        blades(&mut mesh, &twig, base, turn, [0.68, 1.00, 0.58], false);
    }
    (mesh, [wood, green])
}

fn corner(p: DVec3, n: DVec3) -> Corner {
    let along = (p.y / LENGTH).clamp(0., 1.) as f32;
    Corner {
        position: p.as_vec3().to_array(),
        normal: n.as_vec3().to_array(),
        tone: along,
        open: 0.45 + 0.45 * along,
        flutter: 0.35 + 0.65 * along,
        grows: true,
        ..Corner::default()
    }
}

fn stem(mesh: &mut Level, a: DVec3, b: DVec3, radii: [f32; 2]) {
    let Some(y) = (b - a).try_normalize() else {
        return;
    };
    let x = y.any_orthonormal_vector();
    let z = x.cross(y);
    let first = mesh.corners.len() as u32;
    for i in 0..5 {
        let (s, c) = (std::f64::consts::TAU * f64::from(i) / 5.).sin_cos();
        let n = x * c + z * s;
        for (p, r) in [a, b].into_iter().zip(radii) {
            mesh.corners.push(corner(p + f64::from(r) * n, n));
        }
        let here = first + 2 * i;
        let next = first + 2 * ((i + 1) % 5);
        mesh.indices
            .extend([here, here + 1, next, next, here + 1, next + 1]);
    }
}

fn linear_to_srgb(v: f32) -> f32 {
    let v = v.clamp(0., 1.);
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    }
}

pub(super) fn srgb_to_linear(v: f32) -> f32 {
    let v = v.clamp(0., 1.);
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn blades(
    mesh: &mut Level,
    twig: &Shoot,
    origin: DVec3,
    turn: DQuat,
    age_tint: [f32; 3],
    older: bool,
) {
    let twig_dir = turn * DVec3::Y;
    stem(
        mesh,
        origin,
        origin + twig_dir * f64::from(twig.length),
        twig.radius,
    );
    for blade in &twig.needles {
        // Older 2-3 year segments naturally shed inner basal fascicles.
        if older && blade.along < 0.42 && blade.bundle % 2 != 0 {
            continue;
        }
        let points = [blade.base, blade.middle, blade.tip].map(|p| origin + turn * p.as_dvec3());
        let tangents = [
            (points[1] - points[0]).normalize_or(DVec3::Y),
            (points[2] - points[0]).normalize_or(DVec3::Y),
            (points[2] - points[1]).normalize_or(DVec3::Y),
        ];
        // Blend outward radial direction around the shoot with subtle upward (+Z)
        // bias and botanical blade normal so upper sides catch sunlit highlights
        // while undersides drop smoothly into deep shadow.
        let axis_pt = origin + twig_dir * f64::from(blade.along * twig.length);
        let outward = (points[1] - axis_pt).normalize_or(DVec3::Z);
        let bot_n = (turn * blade.normal.as_dvec3()).normalize_or(DVec3::Z);
        let normal = (outward * 0.65 + DVec3::Z * 0.12 + bot_n * 0.35).normalize_or(DVec3::Z);

        let rgb = [
            (blade.rgb[0] * age_tint[0]).clamp(0., 1.),
            (blade.rgb[1] * age_tint[1]).clamp(0., 1.),
            (blade.rgb[2] * age_tint[2]).clamp(0., 1.),
        ];
        let blue_srgb = linear_to_srgb(rgb[2]);
        let first = mesh.corners.len() as u32;
        // Pointed 5-vertex cylindrical ribbon: vertex shader expands around
        // the centerline facing the camera and fades subpixel width into coverage.
        let half = 0.5 * f64::from(blade.width);
        let push = |mesh: &mut Level, p: DVec3, tan: DVec3, half_w: f64, side: f32, open: f32| {
            mesh.corners.push(Corner {
                coat: 1,
                cut: true,
                arm: (tan * (half_w * 100.)).as_vec3().to_array(),
                rank: side,
                uv: [rgb[0], rgb[1]],
                tone: blue_srgb,
                open,
                ..corner(p, normal)
            });
        };
        let age_open = if older { 0.85 } else { 1.0 };
        for side in [-1.0_f32, 1.0_f32] {
            push(
                mesh,
                points[0],
                tangents[0],
                half * 0.85,
                side,
                0.48 * age_open,
            );
        }
        for side in [-1.0_f32, 1.0_f32] {
            push(mesh, points[1], tangents[1], half, side, 0.86 * age_open);
        }
        push(mesh, points[2], tangents[2], half * 0.75, 0., age_open);
        mesh.indices.extend([
            first,
            first + 1,
            first + 2,
            first + 1,
            first + 3,
            first + 2,
            first + 2,
            first + 3,
            first + 4,
        ]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_plants::{
        Tree,
        shape::{Detail, Dress, mesh_with_tufts},
    };

    #[test]
    fn pine_tuft_fits_baked_bounds_and_has_stems_and_needles() {
        let half_x = 0.5 * bake::EXTENT[0];
        let y_min = bake::BOTTOM;
        let y_max = bake::BOTTOM + bake::EXTENT[1];
        for form in 0..FORMS {
            let (mesh, coats) = tuft(form as u32);
            assert_eq!(coats.len(), 2);
            let cut_verts = mesh.corners.iter().filter(|c| c.cut).count();
            let wood_verts = mesh.corners.len() - cut_verts;
            assert!(wood_verts > 0 && cut_verts > 1000);
            assert_eq!(mesh.indices.len() % 3, 0);
            for view in 0..bake::VIEWS {
                let turn = DQuat::from_rotation_y(
                    -std::f64::consts::PI * view as f64 / bake::VIEWS as f64,
                );
                for c in &mesh.corners {
                    let (p, _) = bake::expand_corner(c, turn);
                    assert!(
                        p.x.abs() < half_x - 0.002 && p.y > y_min + 0.001 && p.y < y_max - 0.002,
                        "form {form} view {view} expanded vertex {p:?} escapes baked bounds x in ±{half_x} y in {y_min}..{y_max}"
                    );
                }
            }
        }
        let tree = Tree::aged(&PINE, 40.);
        let (_, tufts) = mesh_with_tufts(
            &tree,
            1,
            Detail::Near,
            Dress {
                leaves: 1.,
                snow: 0.,
            },
        );
        assert!(!tufts.is_empty());
    }

    #[test]
    fn baked_pine_page_covers_all_forms_and_views() {
        let page = bake::page();
        assert_eq!(page.colour.dimensions(), (2048, 2048));
        assert_eq!(page.relief.dimensions(), (2048, 2048));
        for form in 0..FORMS {
            for view in 0..bake::VIEWS {
                let x0 = (form * bake::WIDTH) as u32;
                let y0 = (view * bake::HEIGHT) as u32;
                let mut covered = 0usize;
                for y in y0..y0 + bake::HEIGHT as u32 {
                    for x in x0..x0 + bake::WIDTH as u32 {
                        if page.relief.get_pixel(x, y)[2] > 0 {
                            covered += 1;
                        }
                    }
                }
                assert!(
                    covered > 5_000,
                    "form {form} view {view} has too little coverage: {covered}"
                );
            }
        }
    }
}
