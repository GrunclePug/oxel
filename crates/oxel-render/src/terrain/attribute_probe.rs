//! Bounded representation screens; not frame-time acceptance tests.

use super::*;
use std::hint::black_box;
use std::time::Instant;

struct Bowl;

impl TerrainField for Bowl {
    fn sea_level(&self) -> Option<f64> {
        None
    }
    fn ocean_domain(&self) -> Option<crate::terrain::OceanDomain> {
        None
    }
    fn sea_look(&self) -> oxel_core::water::WaterLook {
        Default::default()
    }
    fn water_geometry(&self) -> Option<oxel_core::water::WaterScene> {
        None
    }

    fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        ([-256.0; 2], [256.0; 2])
    }

    fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
        let mut out = TerrainSamples {
            side,
            heights: Vec::new(),
            normals: Vec::new(),
            weights: Vec::new(),
            water: Vec::new(),
        };
        for j in 0..side {
            for i in 0..side {
                let x = origin[0] + i as f64 * spacing;
                let z = origin[1] + j as f64 * spacing;
                out.heights.push(((x * x + z * z) * 0.25) as f32);
                out.normals.push([0.0, 1.0, 0.0]);
                let mut weights = [0; TERRAIN_MATERIALS];
                weights[0] = 255;
                out.weights.push(weights);
                out.water.push(f32::NAN);
            }
        }
        out
    }
}

fn points(mesh: &PatchMesh, eye: [f32; 2]) -> Vec<[f32; 16]> {
    let (start, end) = morph_range(0);
    mesh.vertices[..SIDE * SIDE]
        .iter()
        .map(|v| {
            let dx = v.pos[0] - eye[0];
            let dz = v.pos[2] - eye[1];
            let k = ((f64::from((dx * dx + dz * dz).sqrt()) - start) / (end - start))
                .clamp(0.0, 1.0) as f32;
            let mut p = [0.0; 16];
            p[0] = v.pos[0];
            p[1] = v.pos[1] * (1.0 - k) + v.target * k;
            p[2] = v.pos[2];
            p[3] = 1.0;
            p[4] = f32::from(v.normal[3]) / 32767.0;
            for i in 0..10 {
                p[6 + i] = f32::from(v.weights[i]) / 255.0;
            }
            p
        })
        .collect()
}

fn at(vertices: &[[f32; 16]], x: f32, z: f32) -> [f32; 16] {
    let ix = x.floor() as usize;
    let iz = z.floor() as usize;
    let a = iz * SIDE + ix;
    let (fx, fz) = (x - x.floor(), z - z.floor());
    let (b, c, w) = if fz > fx {
        (a + SIDE, a + SIDE + 1, [1.0 - fz, fz - fx, fx])
    } else {
        (a + SIDE + 1, a + 1, [1.0 - fx, fz, fx - fz])
    };
    std::array::from_fn(|i| vertices[a][i] * w[0] + vertices[b][i] * w[1] + vertices[c][i] * w[2])
}

#[test]
fn a_patch_build_bake_is_stale_when_the_eye_moves() {
    let mesh = build_patch(
        &Bowl,
        NodeKey {
            level: 0,
            ix: 0,
            iz: 0,
        },
    );
    let before = points(&mesh, [0.0, 0.0]);
    let after = points(&mesh, [90.0, 0.0]);
    let a = at(&before, 1.25, 1.5);
    let b = at(&after, 1.25, 1.5);
    let error = (a[1] - b[1]).abs();
    println!("static bake height error after eye move: {error:.6} m");
    assert!(
        error > 0.1,
        "the fixture must exercise changing morph weights"
    );
}

#[test]
fn a_raster_triangle_payload_does_not_cover_a_neighbour_texel() {
    // Illustrative arithmetic only; real-island accuracy is measured below.
    // h=x*z sampled on a metre grid. A four-metre top texel holds
    // both the raster point (0.75,0.25) and its centre (2,2).
    // The raster triangle (0,0),(1,1),(1,0) has plane h=z.
    // The centre is a grid vertex with height 4, outside that triangle.
    let centre = [2.0f32, 2.0];
    let canonical = centre[0] * centre[1];
    let extrapolated = centre[1];
    assert_eq!(canonical - extrapolated, 2.0);
    println!(
        "own-triangle payload height error: {:.6} m",
        canonical - extrapolated
    );
    // Side projection discards x: a ridge intersects (y,z) at two x's.
    let side_heights = [0.0f32, 2.0, 0.0, 2.0];
    assert_eq!(
        side_heights[0] + 0.5 * (side_heights[1] - side_heights[0]),
        1.0
    );
    assert_eq!(
        side_heights[2] + 0.5 * (side_heights[3] - side_heights[2]),
        1.0
    );
    println!(
        "side projected (height=1,z=0) has two same-facing contained intersections: x=0.5 and x=2.5"
    );
}

struct Island(oxel_terrain::World);

impl TerrainField for Island {
    fn sea_level(&self) -> Option<f64> {
        Some(self.0.recipe.sea_level_m)
    }
    fn ocean_domain(&self) -> Option<crate::terrain::OceanDomain> {
        None
    }
    fn sea_look(&self) -> oxel_core::water::WaterLook {
        Default::default()
    }
    fn water_geometry(&self) -> Option<oxel_core::water::WaterScene> {
        None
    }

    fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        (
            [-self.0.half_x, -self.0.half_z],
            [self.0.half_x, self.0.half_z],
        )
    }

    fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
        let p = self.0.patch(origin[0], origin[1], spacing, side);
        // Only geometry and normals are measured; weights/water do not enter
        // the shader's primary projection or mip selection.
        TerrainSamples {
            side,
            heights: p.heights,
            normals: p.normals,
            weights: vec![[0; TERRAIN_MATERIALS]; side * side],
            water: vec![f32::NAN; side * side],
        }
    }
}

#[test]
#[ignore = "real generated island accuracy screen; CPU rasterizes selected patches"]
fn real_island_payload_accuracy() {
    use oxel_core::glam::{DQuat, DVec2};
    let recipe =
        oxel_terrain::Recipe::parse(include_str!("../../../oxel-terrain/recipes/small.ron"))
            .expect("committed walk recipe");
    let field = Island(oxel_terrain::World::generate(
        &recipe,
        oxel_terrain::default_threads(),
    ));
    let street = field
        .0
        .sites
        .iter()
        .find(|s| s.name == "Haven")
        .expect("walk town");
    let street = [street.centre.0, street.centre.1];
    // Pinned Spots::find outputs for the committed small.ron walk.
    let focal = crate::focal_length(60f64.to_radians(), 216);
    for (name, at) in [
        ("valley", [-48.0, -176.0]),
        ("ridge", [-752.0, -720.0]),
        ("street", street),
    ] {
        let height = field.0.patch(at[0], at[1], 1.0, 2).heights[0];
        let eye = DVec3::new(at[0], f64::from(height) + 1.62, at[1]);
        let patches: Vec<_> = select(at, &roots(field.bounds()), 6000.0)
            .into_iter()
            .map(|(key, mask)| {
                let mesh = build_patch(&field, key);
                let origin = key.origin();
                let (start, end) = morph_range(key.level);
                let verts: Vec<_> = mesh.vertices[..SIDE * SIDE]
                    .iter()
                    .map(|v| {
                        let x = origin[0] + f64::from(v.pos[0]);
                        let z = origin[1] + f64::from(v.pos[2]);
                        let k = ((oxel_core::libm::hypot(x - eye.x, z - eye.z) - start)
                            / (end - start))
                            .clamp(0.0, 1.0);
                        let y = f64::from(v.pos[1]) * (1.0 - k) + f64::from(v.target) * k;
                        let n = DVec3::from_array(std::array::from_fn(|i| {
                            f64::from(v.normal[i]) * (1.0 - k) + f64::from(v.normal_target[i]) * k
                        }));
                        (DVec3::new(x, y, z), n)
                    })
                    .collect();
                (key, mask, verts)
            })
            .collect();
        let mut errors = BTreeMap::new();
        let mut lods = BTreeSet::new();
        let mut outside = 0usize;
        let headings = if name == "street" {
            [-10.0f64, 14.0, 37.6]
        } else {
            [-10.0f64, 50.0, 109.6]
        };
        for yaw in headings {
            let rotation = DQuat::from_rotation_y(yaw.to_radians())
                * DQuat::from_rotation_x(-4f64.to_radians());
            // A bounded CPU z-buffer samples the walk's 384x216 display.
            // Skirts, water, secondary projections and non-terrain occluders
            // are excluded: this is a top-projection geometry accuracy screen.
            let mut hits = vec![None; 384 * 216];
            let mut depth = vec![f64::INFINITY; 384 * 216];
            for (pi, (_, mask, verts)) in patches.iter().enumerate() {
                for j in 0..QUADS {
                    for i in 0..QUADS {
                        let q = (i / 16) + 2 * (j / 16);
                        if mask & (1 << q) == 0 {
                            continue;
                        }
                        let a = j * SIDE + i;
                        for ids in [[a, a + SIDE + 1, a + 1], [a, a + SIDE, a + SIDE + 1]] {
                            let camera = ids.map(|v| rotation.conjugate() * (verts[v].0 - eye));
                            if camera.iter().any(|v| v.z >= -0.05) {
                                continue;
                            }
                            let screen = camera.map(|v| {
                                DVec2::new(192.0 + focal * v.x / -v.z, 108.0 - focal * v.y / -v.z)
                            });
                            let lo = screen
                                .iter()
                                .fold(DVec2::splat(f64::INFINITY), |a, &b| a.min(b))
                                .floor()
                                .max(DVec2::ZERO);
                            let hi = screen
                                .iter()
                                .fold(DVec2::splat(f64::NEG_INFINITY), |a, &b| a.max(b))
                                .ceil()
                                .min(DVec2::new(383.0, 215.0));
                            let cross = |a: DVec2, b: DVec2| a.x * b.y - a.y * b.x;
                            let area = cross(screen[1] - screen[0], screen[2] - screen[0]);
                            if area.abs() < 1e-10 {
                                continue;
                            }
                            for y in lo.y as usize..=hi.y.max(0.0) as usize {
                                for x in lo.x as usize..=hi.x.max(0.0) as usize {
                                    if x >= 384 || y >= 216 {
                                        continue;
                                    }
                                    let p = DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
                                    let b = [
                                        cross(screen[1] - p, screen[2] - p) / area,
                                        cross(screen[2] - p, screen[0] - p) / area,
                                        cross(screen[0] - p, screen[1] - p) / area,
                                    ];
                                    if b.iter().any(|&w| w < 0.0) {
                                        continue;
                                    }
                                    let weights =
                                        std::array::from_fn::<_, 3, _>(|k| b[k] / -camera[k].z);
                                    let sum: f64 = weights.iter().sum();
                                    let d = 1.0 / sum;
                                    let pixel = y * 384 + x;
                                    if d < depth[pixel] {
                                        depth[pixel] = d;
                                        hits[pixel] = Some((pi, ids, weights.map(|w| w / sum)));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            for (pi, ids, weights) in hits.into_iter().flatten() {
                let (key, mask, verts) = &patches[pi];
                let p: DVec3 = (0..3).map(|k| verts[ids[k]].0 * weights[k]).sum();
                let n: DVec3 = (0..3).map(|k| verts[ids[k]].1 * weights[k]).sum();
                let n = n.normalize();
                if n.y.abs() < n.x.abs() || n.y.abs() < n.z.abs() {
                    continue;
                }
                // terrain.wgsl terrain_lod, top projection, MIP_BIAS=.25.
                let rel = p - eye;
                let d = rel.length();
                let v = -rel / d;
                let dot = n.dot(v);
                let nv = dot.abs().max(0.1);
                let mut m = v - n * dot;
                if m.length_squared() < 1e-8 {
                    m = DVec3::X - n * n.x;
                }
                let m = m.normalize();
                let w = n.cross(m);
                let rho = (DVec2::new(m.x, m.z).length() * 128.0 * d / focal / nv)
                    .max(DVec2::new(w.x, w.z).length() * 128.0 * d / focal);
                let lod = ((oxel_core::libm::log2(rho.max(1e-6)) + 0.75)
                    .floor()
                    .max(0.0) as u32)
                    .min(9);
                let cell = f64::from(1u32 << lod) / 128.0;
                let cx = (p.x / cell).floor() * cell + cell * 0.5;
                let cz = (p.z / cell).floor() * cell + cell * 0.5;
                let origin = key.origin();
                let spacing = key.spacing();
                let gx = (cx - origin[0]) / spacing;
                let gz = (cz - origin[1]) / spacing;
                if !(0.0..32.0).contains(&gx) || !(0.0..32.0).contains(&gz) {
                    outside += 1;
                    continue;
                }
                let ix = gx.floor() as usize;
                let iz = gz.floor() as usize;
                if mask & (1 << ((ix / 16) + 2 * (iz / 16))) == 0 {
                    outside += 1;
                    continue;
                }
                let a = iz * SIDE + ix;
                let fx = gx - gx.floor();
                let fz = gz - gz.floor();
                let (ci, cw) = if fz > fx {
                    ([a, a + SIDE, a + SIDE + 1], [1.0 - fz, fz - fx, fx])
                } else {
                    ([a, a + SIDE + 1, a + 1], [1.0 - fx, fz, fx - fz])
                };
                let canonical: f64 = (0..3).map(|k| verts[ci[k]].0.y * cw[k]).sum();
                let normal =
                    (verts[ids[1]].0 - verts[ids[0]].0).cross(verts[ids[2]].0 - verts[ids[0]].0);
                let extrapolated = p.y - (normal.x * (cx - p.x) + normal.z * (cz - p.z)) / normal.y;
                let error = (canonical - extrapolated).abs();
                // Equal weight per primary texel; retain its worst observed
                // raster-triangle error, including across sampled headings.
                let worst = errors
                    .entry((
                        pi,
                        lod,
                        (cx / cell).floor() as i64,
                        (cz / cell).floor() as i64,
                    ))
                    .or_insert(0.0f64);
                *worst = worst.max(error);
                lods.insert(lod);
            }
        }
        let mut e: Vec<f64> = errors.into_values().collect();
        e.sort_by(f64::total_cmp);
        assert!(!e.is_empty(), "{name}: screen needs terrain");
        let over = e.iter().filter(|&&v| v > 0.001).count();
        println!(
            "{name}: samples={} lods={lods:?} max_m={:.9} p99_m={:.9} over_1mm={over}/{} ({:.4}%) crossing_excluded={outside}",
            e.len(),
            e[e.len() - 1],
            e[(e.len() - 1) * 99 / 100],
            e.len(),
            100.0 * over as f64 / e.len() as f64
        );
        assert!(
            over > 0,
            "{name}: own-triangle error must be reproduced on generated geometry"
        );
    }
}

#[test]
#[ignore = "representation screen: allocates up to 1 GiB; not frame-time acceptance"]
#[expect(
    clippy::disallowed_methods,
    reason = "This ignored profiling fixture measures construction cost; elapsed time never affects terrain data."
)]
fn baked_field_cost_screen() {
    let mesh = build_patch(
        &Bowl,
        NodeKey {
            level: 0,
            ix: 0,
            iz: 0,
        },
    );
    let vertices = black_box(points(&mesh, [70.0, 0.0]));
    for lod in [4u32, 2, 0] {
        let side = 4096usize >> lod;
        let start = Instant::now();
        let mut field = Vec::with_capacity(side * side);
        for z in 0..side {
            for x in 0..side {
                let u = (x as f32 + 0.5) * 32.0 / side as f32;
                let v = (z as f32 + 0.5) * 32.0 / side as f32;
                field.push(at(&vertices, u, v));
            }
        }
        let elapsed = start.elapsed();
        let bytes = field.len() * size_of::<[f32; 16]>();
        let p = field[side * (side / 2) + side / 2];
        assert!(p.iter().all(|v| v.is_finite()));
        black_box(&field);
        println!(
            "bake lod={lod} texels={} bytes={bytes} cpu_ms={:.3}",
            field.len(),
            elapsed.as_secs_f64() * 1000.0
        );
    }
}
