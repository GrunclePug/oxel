//! Meshes of simple things, for rigs and tests.
use std::f32::consts::TAU;

/// Corners and triangles, against the clock seen from outside.
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub corners: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}
impl Mesh {
    /// A patch of `n` by `m` squares through `at`, which goes against the clock from
    /// (0, 0) to (1, 0) seen from outside.
    fn patch(&mut self, [n, m]: [usize; 2], at: impl Fn(f32, f32) -> ([f32; 3], [f32; 3])) {
        let first = self.corners.len() as u32;
        for j in 0..=m {
            for i in 0..=n {
                let (corner, normal) = at(i as f32 / n as f32, j as f32 / m as f32);
                self.corners.push(corner);
                self.normals.push(normal);
            }
        }
        let row = n as u32 + 1;
        for j in 0..m as u32 {
            for i in 0..n as u32 {
                let a = first + j * row + i;
                self.triangles.push([a, a + 1, a + row + 1]);
                self.triangles.push([a, a + row + 1, a + row]);
            }
        }
    }
    /// A box around its origin with corners no farther apart than `fine`, m.
    pub fn block(size: [f32; 3], fine: f32) -> Self {
        let mut mesh = Self::default();
        for k in 0..3 {
            for sign in [1., -1.] {
                let (u, v) = ((k + 1) % 3, (k + 2) % 3);
                let parts = [size[u], size[v]].map(|s| (s / fine).ceil().max(1.) as usize);
                mesh.patch(parts, |s, t| {
                    let (mut p, mut n) = ([0.; 3], [0.; 3]);
                    p[k] = 0.5 * sign * size[k];
                    p[u] = sign * (s - 0.5) * size[u];
                    p[v] = (t - 0.5) * size[v];
                    n[k] = sign;
                    (p, n)
                });
            }
        }
        mesh
    }
    /// A drum about X with flat ends, m.
    pub fn drum(radius: f32, wide: f32, fine: f32) -> Self {
        let mut mesh = Self::default();
        let around = (TAU * radius / fine).ceil().max(8.) as usize;
        let across = (wide / fine).ceil().max(1.) as usize;
        let rim = |t: f32, r: f32| {
            let (s, c) = (TAU * t).sin_cos();
            [0., r * c, r * s]
        };
        mesh.patch([across, around], |s, t| {
            let [_, y, z] = rim(-t, radius);
            ([(s - 0.5) * wide, y, z], [0., y / radius, z / radius])
        });
        let rings = (radius / fine).ceil().max(1.) as usize;
        for sign in [1., -1.] {
            mesh.patch([around, rings], |s, t| {
                let [_, y, z] = rim(sign * s, radius * (1. - t));
                ([0.5 * sign * wide, y, z], [sign, 0., 0.])
            });
        }
        // The middle of an end is a single corner.
        mesh.triangles.retain(|t| {
            let [a, b, c] = t.map(|i| mesh.corners[i as usize]);
            a != b && b != c && a != c
        });
        mesh
    }
}
