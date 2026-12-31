//! Drawn shape of a thrown or landed stone, clod or lump of snow.
//!
//! One source for both the simulation's resting height (`vertical_span`) and
//! the renderer's mesh buffer ([`shapes`]) and shader ([`wgsl`]).
use glam::{Quat, Vec3};
use std::sync::LazyLock;

/// Corners of the plain icosahedron stored first in [`shapes`].
pub const ROUGH: u32 = 60;
/// Corners of the subdivided icosahedron stored after [`ROUGH`] in [`shapes`].
pub const FINE: u32 = 240;

const ID_MUL: u32 = 31;
const ID_ADD: u32 = 7;

oxel_systems::params! {
    /// Cut-plane and aspect-ratio parameters of a drawn stone, clod or lump of snow.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct StoneShape {
        /// Initial radial bound before cutting planes trim the icosahedron.
        pub cut_max: f32 = 1.12, "stone cut max radius" [0.5..=2.0, "", 0.02];
        /// Minimum dot product against a cutting plane normal before trimming.
        pub cut_min_dot: f32 = 0.05, "stone cut min dot" [0.01..=0.5, "", 0.01];
        /// Distance from the centre to the first cutting plane.
        pub cut_base: f32 = 0.58, "stone cut base distance" [0.2..=1.2, "", 0.02];
        /// Extra distance added per successive cutting plane.
        pub cut_step: f32 = 0.11, "stone cut distance step" [0.0..=0.5, "", 0.01];
        /// Base axial stretch along local X, Y, Z (flattened along Y).
        pub scale_base: [f32; 3] = [1.05, 0.62, 0.92], "stone axial scale base" [0.2..=2.0, "", 0.02];
        /// Random axial stretch span along local X, Y, Z.
        pub scale_span: [f32; 3] = [0.4, 0.35, 0.2], "stone axial scale span" [0.0..=1.0, "", 0.02];
        /// Offset for the second cutting plane direction from the random triple.
        pub cut1_bias: f32 = 0.35, "stone second cut bias" [0.0..=1.0, "", 0.05];
        /// Offset for the third cutting plane direction from the random triple.
        pub cut2_bias: f32 = 0.55, "stone third cut bias" [0.0..=1.0, "", 0.05];
        /// Offsets for the fourth cutting plane direction along X, Y, Z.
        pub cut3_bias: [f32; 3] = [0.5, 0.4, 0.6], "stone fourth cut bias" [0.0..=1.0, "", 0.05];
    }
}

/// Plain icosahedron ([`ROUGH`] corners) followed by its 1-subdivision ([`FINE`] corners).
pub fn shapes() -> Vec<[f32; 4]> {
    let t = (1. + 5_f32.sqrt()) * 0.5;
    #[rustfmt::skip]
    let v = [
        [-1., t, 0.], [1., t, 0.], [-1., -t, 0.], [1., -t, 0.],
        [0., -1., t], [0., 1., t], [0., -1., -t], [0., 1., -t],
        [t, 0., -1.], [t, 0., 1.], [-t, 0., -1.], [-t, 0., 1.],
    ]
    .map(|p| Vec3::from_array(p).normalize());
    #[rustfmt::skip]
    let faces = [
        [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11],
        [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
        [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9],
        [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
    ]
    .map(|f: [usize; 3]| f.map(|i| v[i]));
    let mut out: Vec<Vec3> = faces.into_iter().flatten().collect();
    for [a, b, c] in faces {
        let [ab, bc, ca] = [a + b, b + c, c + a].map(Vec3::normalize);
        out.extend(
            [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
                .into_iter()
                .flatten(),
        );
    }
    out.into_iter().map(|p| p.extend(0.).to_array()).collect()
}

/// Deduplicated vertex directions, unique edges, and drawn triangles of the [`FINE`] mesh.
pub(crate) struct FineMesh {
    /// The 42 unique unit directions of the [`FINE`] subdivided icosahedron.
    pub dirs: [Vec3; 42],
    /// The 120 unique undirected edges as pairs of vertex indices into `dirs`.
    pub edges: [[u8; 2]; 120],
    /// The 80 drawn triangles as triples of vertex indices into `dirs`.
    pub faces: [[u8; 3]; 80],
}

/// Topology and unique unit directions of the [`FINE`] subdivided icosahedron, derived
/// directly from [`shapes`] so simulation contact matches the drawn triangles.
pub(crate) fn fine_mesh() -> &'static FineMesh {
    static MESH: LazyLock<FineMesh> = LazyLock::new(|| {
        let all = shapes();
        let fine = &all[ROUGH as usize..];
        let mut dirs: Vec<Vec3> = Vec::with_capacity(42);
        let mut index_of = |d: Vec3| -> u8 {
            if let Some(i) = dirs.iter().position(|u| u.distance_squared(d) < 1e-10) {
                i as u8
            } else {
                let i = dirs.len() as u8;
                dirs.push(d);
                i
            }
        };
        let mut faces: Vec<[u8; 3]> = Vec::with_capacity(80);
        let mut edges: Vec<[u8; 2]> = Vec::with_capacity(120);
        for tri in fine.as_chunks::<3>().0 {
            let f = [
                index_of(Vec3::new(tri[0][0], tri[0][1], tri[0][2])),
                index_of(Vec3::new(tri[1][0], tri[1][1], tri[1][2])),
                index_of(Vec3::new(tri[2][0], tri[2][1], tri[2][2])),
            ];
            faces.push(f);
            for [a, b] in [[f[0], f[1]], [f[1], f[2]], [f[2], f[0]]] {
                let e = if a < b { [a, b] } else { [b, a] };
                if !edges.contains(&e) {
                    edges.push(e);
                }
            }
        }
        FineMesh {
            dirs: dirs
                .try_into()
                .expect("subdivided icosahedron has 42 unique directions"),
            edges: edges
                .try_into()
                .expect("subdivided icosahedron has 120 unique edges"),
            faces: faces
                .try_into()
                .expect("subdivided icosahedron has 80 triangles"),
        }
    });
    &MESH
}

/// PCG4D hash matching `body_dice` in WGSL.
fn dice(a: u32, b: u32) -> [f32; 4] {
    let mut v = [a, b, a ^ 0x5bd1_e995, b.wrapping_add(0x27d4_eb2f)];
    for x in &mut v {
        *x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    }
    let mix = |v: &mut [u32; 4]| {
        let yzxy = [v[1], v[2], v[0], v[1]];
        let wxyz = [v[3], v[0], v[1], v[2]];
        for i in 0..4 {
            v[i] = v[i].wrapping_add(yzxy[i].wrapping_mul(wxyz[i]));
        }
    };
    mix(&mut v);
    for x in &mut v {
        *x ^= *x >> 16;
    }
    mix(&mut v);
    let inv = 1. / (1_u32 << 24) as f32;
    v.map(|x| (x >> 8) as f32 * inv)
}

/// Random cutting planes for a single piece from `f = dice(id * 31 + 7, index)`.
fn cuts(f: [f32; 4]) -> [Vec3; 4] {
    let s = StoneShape::default();
    [
        (Vec3::new(f[0], f[1], f[2]) - Vec3::splat(0.5) + Vec3::splat(0.01)).normalize(),
        (Vec3::new(f[2], f[0], f[1]) - Vec3::splat(s.cut1_bias)).normalize(),
        (Vec3::splat(s.cut2_bias) - Vec3::new(f[1], f[2], f[0])).normalize(),
        Vec3::new(
            s.cut3_bias[0] - f[1],
            f[0] - s.cut3_bias[1],
            s.cut3_bias[2] - f[2],
        )
        .normalize(),
    ]
}

/// Local-space corner of a cut, flattened stone before rotation.
#[cfg(test)]
fn local(at: Vec3, f: [f32; 4], radius: f32) -> Vec3 {
    let s = StoneShape::default();
    let planes = cuts(f);
    let mut r = s.cut_max;
    for (i, &cut) in planes.iter().enumerate() {
        let c = at.dot(cut);
        if c > s.cut_min_dot {
            r = r.min((s.cut_base + s.cut_step * i as f32) / c);
        }
    }
    let scale = Vec3::new(
        s.scale_base[0] + s.scale_span[0] * f[3],
        s.scale_base[1] + s.scale_span[1] * f[0],
        s.scale_base[2] + s.scale_span[2] * f[1],
    );
    at * r * scale * radius
}

/// Use the same rotation for a drawn stone and its contact with the ground.
pub fn upright(q: Quat) -> Quat {
    if q.length_squared() > 1e-10 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

/// Unique rotated corners of a single piece in world metres relative to its centre.
pub(crate) fn corners(id: u32, solid_radius: f32, orientation: [f64; 4]) -> [Vec3; 42] {
    if !(solid_radius > 0. && solid_radius.is_finite()) {
        return [Vec3::ZERO; 42];
    }
    let s = StoneShape::default();
    let f = dice(id.wrapping_mul(ID_MUL).wrapping_add(ID_ADD), 0);
    let planes = cuts(f);
    let scale = Vec3::new(
        s.scale_base[0] + s.scale_span[0] * f[3],
        s.scale_base[1] + s.scale_span[1] * f[0],
        s.scale_base[2] + s.scale_span[2] * f[1],
    ) * solid_radius;
    let q = upright(Quat::from_array(orientation.map(|v| v as f32)));
    let dirs = &fine_mesh().dirs;
    std::array::from_fn(|k| {
        let at = dirs[k];
        let mut r = s.cut_max;
        for (i, &cut) in planes.iter().enumerate() {
            let c = at.dot(cut);
            if c > s.cut_min_dot {
                r = r.min((s.cut_base + s.cut_step * i as f32) / c);
            }
        }
        q * (at * r * scale)
    })
}

/// Drawn `(bottom, top)` vertical extent and horizontal footprint `[min_x, max_x, min_z, max_z]`
/// (always containing `(0, 0)`), in metres.
pub(crate) fn bounds(corners: &[Vec3; 42]) -> ((f64, f64), [f64; 4]) {
    let (mut min_y, mut max_y) = (0_f32, 0_f32);
    let (mut min_x, mut max_x) = (0_f32, 0_f32);
    let (mut min_z, mut max_z) = (0_f32, 0_f32);
    for &c in corners {
        min_y = min_y.min(c.y);
        max_y = max_y.max(c.y);
        min_x = min_x.min(c.x);
        max_x = max_x.max(c.x);
        min_z = min_z.min(c.z);
        max_z = max_z.max(c.z);
    }
    (
        (f64::from(-min_y), f64::from(max_y)),
        [min_x, max_x, min_z, max_z].map(f64::from),
    )
}

/// Distances from a single piece's centre down to its lowest drawn corner and up
/// to its highest drawn corner, both `>= 0` in metres.
#[cfg(test)]
pub(crate) fn vertical_span(id: u32, solid_radius: f32, orientation: [f64; 4]) -> (f64, f64) {
    if !(solid_radius > 0. && solid_radius.is_finite()) {
        return (0., 0.);
    }
    let s = StoneShape::default();
    let f = dice(id.wrapping_mul(ID_MUL).wrapping_add(ID_ADD), 0);
    let planes = cuts(f);
    let scale = Vec3::new(
        s.scale_base[0] + s.scale_span[0] * f[3],
        s.scale_base[1] + s.scale_span[1] * f[0],
        s.scale_base[2] + s.scale_span[2] * f[1],
    ) * solid_radius;
    // The world-Y coordinate of `rot * (v * scale)` is `dot(v * scale, up_in_local)`.
    let up = upright(Quat::from_array(orientation.map(|v| v as f32))).conjugate() * Vec3::Y;
    let axis = up * scale;
    let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
    for &at in &fine_mesh().dirs {
        let mut r = s.cut_max;
        for (i, &cut) in planes.iter().enumerate() {
            let c = at.dot(cut);
            if c > s.cut_min_dot {
                r = r.min((s.cut_base + s.cut_step * i as f32) / c);
            }
        }
        let y = at.dot(axis) * r;
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    (f64::from((-min_y).max(0.)), f64::from(max_y.max(0.)))
}

/// World-Y coordinate of the lowest drawn corner of a single piece at `center_y`.
#[cfg(test)]
pub(crate) fn lowest_corner_y(
    center_y: f64,
    id: u32,
    solid_radius: f32,
    orientation: [f64; 4],
) -> f64 {
    center_y - vertical_span(id, solid_radius, orientation).0
}

/// WGSL constants and shape functions generated from this single source.
pub fn wgsl() -> String {
    let s = StoneShape::default();
    format!(
        "\
const ROUGH={ROUGH}u;
const FINE={FINE}u;
const STONE_ID_MUL={ID_MUL}u;
const STONE_ID_ADD={ID_ADD}u;
fn body_dice(a:u32, b:u32)->vec4f {{
    // PCG4D.
    var v=vec4u(a,b,a^0x5bd1e995u,b+0x27d4eb2fu)*1664525u+1013904223u;
    v+=v.yzxy*v.wxyz;
    v=v^(v>>vec4u(16u));
    v+=v.yzxy*v.wxyz;
    return vec4f(v>>vec4u(8u))*(1./16777216.);
}}
fn stone_local(at:vec3f, f:vec4f, radius:f32)->vec3f {{
    let cuts=array<vec3f,4>(
        normalize(f.xyz-vec3f(0.5)+vec3f(0.01)),normalize(f.zxy-vec3f({c1:?})),
        normalize(vec3f({c2:?})-f.yzx),normalize(vec3f({c30:?}-f.y,f.x-{c31:?},{c32:?}-f.z)));
    var r={cmax:?};
    for(var i=0;i<4;i++) {{
        let c=dot(at,cuts[i]);
        if c>{cmin:?} {{ r=min(r,({cbase:?}+{cstep:?}*f32(i))/c); }}
    }}
    return at*r*(vec3f({sb0:?},{sb1:?},{sb2:?})+vec3f({ss0:?},{ss1:?},{ss2:?})*vec3f(f.w,f.x,f.y))*radius;
}}",
        c1 = s.cut1_bias,
        c2 = s.cut2_bias,
        c30 = s.cut3_bias[0],
        c31 = s.cut3_bias[1],
        c32 = s.cut3_bias[2],
        cmax = s.cut_max,
        cmin = s.cut_min_dot,
        cbase = s.cut_base,
        cstep = s.cut_step,
        sb0 = s.scale_base[0],
        sb1 = s.scale_base[1],
        sb2 = s.scale_base[2],
        ss0 = s.scale_span[0],
        ss1 = s.scale_span[1],
        ss2 = s.scale_span[2],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_fine_directions_match_all_drawn_corners() {
        let mesh = shapes();
        assert_eq!(mesh.len(), (ROUGH + FINE) as usize);
        let topo = fine_mesh();
        assert_eq!(topo.dirs.len(), 42);
        assert_eq!(topo.edges.len(), 120);
        assert_eq!(topo.faces.len(), 80);
        for (tri, &[ia, ib, ic]) in mesh[ROUGH as usize..]
            .as_chunks::<3>()
            .0
            .iter()
            .zip(&topo.faces)
        {
            for (v, idx) in tri.iter().zip([ia, ib, ic]) {
                assert!(
                    topo.dirs[idx as usize].distance_squared(Vec3::new(v[0], v[1], v[2])) < 1e-10
                );
            }
        }
        let turns = [
            [0., 0., 0., 1.],
            [0., 0., 0., 0.],
            Quat::from_rotation_x(0.7).to_array().map(f64::from),
            Quat::from_euler(glam::EulerRot::XYZ, 1.1, -0.6, 2.3)
                .to_array()
                .map(f64::from),
        ];
        for id in [0, 1, 7, 42, 137, 9999] {
            for &orientation in &turns {
                let radius = 0.025_f32;
                let (bottom, top) = vertical_span(id, radius, orientation);
                let f = dice(id.wrapping_mul(ID_MUL).wrapping_add(ID_ADD), 0);
                let q = upright(Quat::from_array(orientation.map(|v| v as f32)));
                let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
                for &[x, y, z, _] in &mesh[ROUGH as usize..] {
                    let corner = q * local(Vec3::new(x, y, z), f, radius);
                    lo = lo.min(corner.y);
                    hi = hi.max(corner.y);
                }
                assert!((bottom - f64::from(-lo)).abs() < 1e-6);
                assert!((top - f64::from(hi)).abs() < 1e-6);
            }
        }
        let code = wgsl();
        assert!(code.contains("const ROUGH=60u;"));
        assert!(code.contains("const FINE=240u;"));
        assert!(code.contains("fn stone_local("));
        assert!(code.contains("1.12") && code.contains("0.62") && code.contains("0.58"));
    }
}
