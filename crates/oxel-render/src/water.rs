//! Opaque-scene copies and exact simulation-water ribbons for the water pass.

use bytemuck::{Pod, Zeroable};
use oxel_core::glam::{DVec2, DVec3};
use oxel_core::water::{Area, Water, WaterBody};

use crate::{Gpu, terrain::WaterVertex};

// Exact bodies replace sampled patches in the 64 m columns they occupy.
// Keep distant sampled water, including between disconnected resident bodies.
// `columns` comes from `column_rects`, computed once per frame.
pub(crate) fn replaces_patch(
    columns: &[(DVec2, DVec2)],
    key: crate::terrain::NodeKey,
    quadrant: u8,
) -> bool {
    let [x, z] = key.origin();
    let half = key.size() / 2.0;
    let start = DVec2::new(
        x + f64::from(quadrant & 1) * half,
        z + f64::from(quadrant >> 1) * half,
    );
    let end = start + half;
    // A coarse quadrant may extend beyond the resident bodies. Suppress it
    // only if every 64 m column it draws has exact replacement geometry.
    let mut x = (start.x / 64.0).floor() * 64.0;
    while x < end.x {
        let mut z = (start.y / 64.0).floor() * 64.0;
        while z < end.y {
            if !columns
                .iter()
                .any(|(min, max)| x >= min.x && x < max.x && z >= min.y && z < max.y)
            {
                return false;
            }
            z += 64.0;
        }
        x += 64.0;
    }
    true
}

// Each body's bounds rounded out to 64 m columns, in body order.
pub(crate) fn column_rects(water: &Water) -> Vec<(DVec2, DVec2)> {
    water
        .bodies
        .iter()
        .map(|body| {
            let (min, max) = match body {
                WaterBody::Pool(pool) => match &pool.area {
                    Area::Rect { min, max } => (*min, *max),
                    Area::Polygon(points) => points.iter().fold(
                        (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
                        |(min, max), p| (min.min(*p), max.max(*p)),
                    ),
                },
                WaterBody::River(river) => {
                    let a = DVec2::new(river.from.x, river.from.z);
                    let b = DVec2::new(river.to.x, river.to.z);
                    (a.min(b) - river.half_width, a.max(b) + river.half_width)
                }
            };
            let min = (min / 64.0).floor() * 64.0;
            let max = (max / 64.0).ceil() * 64.0;
            (min, max)
        })
        .collect()
}

// Matches WaterFrame in terrain.wgsl and composite.wgsl. Positions are relative to the eye;
// the eye restores world-aligned wave coordinates, time is simulation time.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct WaterFrame {
    eye_time: [f32; 4],
    submerged: [f32; 4],
    absorption: [f32; 4],
    scatter: [f32; 4],
}

// Match Water::at: highest surface wins, and the first body wins ties.
pub(crate) fn eye_look(
    water: &Water,
    looks: &[oxel_core::water::WaterLook],
    eye: DVec3,
) -> oxel_core::water::WaterLook {
    let mut depth = 0.0;
    let mut look = Default::default();
    let p = DVec2::new(eye.x, eye.z);
    for (i, body) in water.bodies.iter().enumerate() {
        let surface = match body {
            WaterBody::Pool(pool) if pool.area.contains(p) => pool.surface,
            WaterBody::River(river) => {
                let a = DVec2::new(river.from.x, river.from.z);
                let b = DVec2::new(river.to.x, river.to.z);
                let ab = b - a;
                if ab.length_squared() <= 0.0 {
                    continue;
                }
                let t = (p - a).dot(ab) / ab.length_squared();
                if !(0.0..=1.0).contains(&t) || (p - (a + ab * t)).length() > river.half_width {
                    continue;
                }
                river.from.y + (river.to.y - river.from.y) * t
            }
            _ => continue,
        };
        let d = surface - eye.y;
        if d > depth {
            depth = d;
            look = looks.get(i).copied().unwrap_or_default();
        }
    }
    look
}

pub(crate) struct WaterPass {
    pub layout: wgpu::BindGroupLayout,
    pub group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    copies: [wgpu::Texture; 4],
}

impl WaterPass {
    pub fn new(device: &wgpu::Device, size: (u32, u32)) -> Self {
        let copies = [
            wgpu::TextureFormat::Rgba16Float,
            wgpu::TextureFormat::Rgba16Float,
            wgpu::TextureFormat::R32Float,
            wgpu::TextureFormat::Rgba16Float,
        ]
        .map(|format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("opaque scene for water"),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("water frame"),
            size: size_of::<WaterFrame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }];
        for binding in 1..=4 {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            });
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water"),
            entries: &entries,
        });
        let views = copies
            .each_ref()
            .map(|t| t.create_view(&Default::default()));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&views[0]),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&views[1]),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&views[2]),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&views[3]),
                },
            ],
        });
        Self {
            layout,
            group,
            uniform,
            copies,
        }
    }

    pub fn copy(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        lit: &wgpu::Texture,
        ambient: &wgpu::Texture,
        dist: &wgpu::Texture,
        normal: &wgpu::Texture,
    ) {
        for (src, dst) in [lit, ambient, dist, normal].into_iter().zip(&self.copies) {
            encoder.copy_texture_to_texture(src.as_image_copy(), dst.as_image_copy(), src.size());
        }
    }

    pub fn write(
        &self,
        gpu: &Gpu,
        eye: DVec3,
        tick: f64,
        depth: f32,
        look: oxel_core::water::WaterLook,
    ) -> WaterFrame {
        let data = frame(eye, tick, depth, look);
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&data));
        data
    }
}

fn frame(eye: DVec3, tick: f64, depth: f32, look: oxel_core::water::WaterLook) -> WaterFrame {
    WaterFrame {
        eye_time: [
            eye.x.rem_euclid(32.0) as f32,
            eye.y as f32,
            eye.z.rem_euclid(32.0) as f32,
            (tick / 60.0) as f32,
        ],
        submerged: [depth, 0.0, 0.0, 0.0],
        absorption: [
            look.absorption[0],
            look.absorption[1],
            look.absorption[2],
            0.0,
        ],
        // The default look keeps the original underwater radiance exactly;
        // an authored scatter reaches the composite as written.
        scatter: if look.scatter == oxel_core::water::WaterLook::default().scatter {
            [0.004, 0.035, 0.055, 0.0]
        } else {
            [look.scatter[0], look.scatter[1], look.scatter[2], 0.0]
        },
    }
}

/// Camera-relative triangles. Negative depth marks exact body vertices in
/// vs_water; terrain vertices retain their local instance transform.
pub(crate) fn mesh(water: &Water, eye: DVec3) -> Vec<WaterVertex> {
    mesh_with_looks(water, &[], eye)
}

pub(crate) fn mesh_with_looks(
    water: &Water,
    looks: &[oxel_core::water::WaterLook],
    eye: DVec3,
) -> Vec<WaterVertex> {
    let mut out = Vec::new();
    for (index, body) in water.bodies.iter().enumerate() {
        let look = looks.get(index).copied().unwrap_or_default();
        let (corners, flow) = match body {
            WaterBody::Pool(p) => {
                let corners = match &p.area {
                    Area::Rect { min, max } => vec![
                        *min,
                        DVec2::new(max.x, min.y),
                        *max,
                        DVec2::new(min.x, max.y),
                    ],
                    Area::Polygon(v) => v.clone(),
                };
                (
                    corners
                        .into_iter()
                        .map(|v| DVec3::new(v.x, p.surface, v.y))
                        .collect::<Vec<_>>(),
                    [0.0; 2],
                )
            }
            WaterBody::River(r) => {
                let d = DVec2::new(r.to.x - r.from.x, r.to.z - r.from.z);
                if d.length_squared() == 0.0 {
                    continue;
                }
                let d = d.normalize();
                let across = DVec3::new(-d.y, 0.0, d.x) * r.half_width;
                (
                    vec![
                        r.from - across,
                        r.to - across,
                        r.to + across,
                        r.from + across,
                    ],
                    [(d.x * r.speed) as f32, (d.y * r.speed) as f32],
                )
            }
        };
        // Ear clipping handles concave simple pool polygons in either winding.
        let mut indices: Vec<usize> = (0..corners.len()).collect();
        let cross =
            |a: DVec3, b: DVec3, c: DVec3| (b.x - a.x) * (c.z - a.z) - (b.z - a.z) * (c.x - a.x);
        let area: f64 = corners
            .iter()
            .zip(corners.iter().cycle().skip(1))
            .map(|(a, b)| a.x * b.z - b.x * a.z)
            .sum();
        if area < 0.0 {
            indices.reverse();
        }
        while indices.len() >= 3 {
            let ear = (0..indices.len()).find(|&i| {
                let a = indices[(i + indices.len() - 1) % indices.len()];
                let b = indices[i];
                let c = indices[(i + 1) % indices.len()];
                cross(corners[a], corners[b], corners[c]) > 0.0
                    && !indices.iter().any(|&j| {
                        j != a
                            && j != b
                            && j != c
                            && cross(corners[a], corners[b], corners[j]) >= 0.0
                            && cross(corners[b], corners[c], corners[j]) >= 0.0
                            && cross(corners[c], corners[a], corners[j]) >= 0.0
                    })
            });
            let Some(i) = ear else {
                break;
            };
            for j in [
                indices[(i + indices.len() - 1) % indices.len()],
                indices[(i + 1) % indices.len()],
                indices[i],
            ] {
                out.push(WaterVertex {
                    pos: (corners[j] - eye).as_vec3().to_array(),
                    depth: -1.0,
                    flow,
                    scatter: look.scatter,
                    absorption: look.absorption,
                    foam: [look.foam_depth, look.foam_strength],
                });
            }
            indices.remove(i);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_core::water::{Pool, River};

    #[test]
    fn containing_look_matches_highest_surface_and_first_tie() {
        use oxel_core::water::WaterLook;
        let body = |surface| {
            WaterBody::Pool(Pool {
                surface,
                area: Area::Rect {
                    min: DVec2::splat(-10.0),
                    max: DVec2::splat(10.0),
                },
            })
        };
        let a = WaterLook {
            absorption: [0.1, 0.2, 0.3],
            ..Default::default()
        };
        let b = WaterLook {
            scatter: [0.3, 0.2, 0.1],
            ..Default::default()
        };
        let mut water = Water {
            bodies: vec![body(1.0), body(2.0)],
        };
        assert_eq!(eye_look(&water, &[a, b], DVec3::ZERO), b);
        assert_eq!(eye_look(&water, &[a], DVec3::ZERO), WaterLook::default());
        water.bodies[1] = body(1.0);
        assert_eq!(eye_look(&water, &[a, b], DVec3::ZERO), a);
        assert_eq!(
            eye_look(&water, &[a, b], DVec3::splat(20.0)),
            WaterLook::default()
        );
        water.bodies = vec![WaterBody::River(River {
            from: DVec3::new(0.0, 3.0, 0.0),
            to: DVec3::new(0.0, 1.0, 10.0),
            half_width: 1.0,
            speed: 1.0,
        })];
        assert_eq!(eye_look(&water, &[b], DVec3::new(0.0, 1.0, 5.0)), b);
        assert_eq!(
            eye_look(&water, &[b], DVec3::new(0.0, 2.5, 5.0)),
            WaterLook::default()
        );
    }

    #[test]
    fn underwater_scatter_reaches_composite_as_authored() {
        use oxel_core::water::WaterLook;
        let brown = WaterLook {
            absorption: [0.12, 0.3, 0.6],
            scatter: [0.06, 0.025, 0.008],
            ..Default::default()
        };
        let f = frame(DVec3::ZERO, 0.0, 1.0, brown);
        assert_eq!(f.scatter, [0.06, 0.025, 0.008, 0.0]);
        assert_eq!(f.absorption, [0.12, 0.3, 0.6, 0.0]);
        // Pinned from before this change: the default look keeps its radiance.
        let f = frame(DVec3::ZERO, 0.0, 1.0, WaterLook::default());
        assert_eq!(f.scatter, [0.004, 0.035, 0.055, 0.0]);
    }

    #[test]
    fn exact_water_only_replaces_occupied_columns() {
        let water = Water {
            bodies: vec![WaterBody::Pool(Pool {
                surface: 0.0,
                area: Area::Rect {
                    min: DVec2::splat(-64.0),
                    max: DVec2::ZERO,
                },
            })],
        };
        for (ix, iz, expected) in [
            (-1, -1, true),
            (-2, -1, true),
            (0, 0, false),
            (-3, -1, false),
            (8, 8, false),
        ] {
            assert_eq!(
                replaces_patch(
                    &column_rects(&water),
                    crate::terrain::NodeKey { level: 0, ix, iz },
                    0
                ),
                expected
            );
        }
        assert!(!replaces_patch(
            &column_rects(&Water::new()),
            crate::terrain::NodeKey {
                level: 0,
                ix: -1,
                iz: -1
            },
            0
        ));
    }

    #[test]
    fn river_vertices_follow_slope_and_speed() {
        let water = Water {
            bodies: vec![WaterBody::River(River {
                from: DVec3::new(0.0, 3.0, 0.0),
                to: DVec3::new(6.0, 1.0, 0.0),
                half_width: 2.0,
                speed: 1.5,
            })],
        };
        let vertices = mesh(&water, DVec3::new(1.0, 1.0, 0.0));
        assert_eq!(vertices.len(), 6);
        for v in &vertices {
            assert_eq!(v.flow, [1.5, 0.0]);
            assert_eq!(v.pos[2].abs(), 2.0);
            assert_eq!(v.pos[1], if v.pos[0] == -1.0 { 2.0 } else { 0.0 });
        }
        for t in vertices.as_chunks::<3>().0 {
            let [a, b, c] = [t[0].pos, t[1].pos, t[2].pos].map(oxel_core::glam::Vec3::from_array);
            assert!((b - a).cross(c - a).y > 0.0);
        }
    }

    #[test]
    fn concave_pools_triangulate_in_either_winding() {
        let polygon = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(3.0, 0.0),
            DVec2::new(3.0, 1.0),
            DVec2::new(1.0, 1.0),
            DVec2::new(1.0, 3.0),
            DVec2::new(0.0, 3.0),
        ];
        let mut reversed = polygon.clone();
        reversed.reverse();
        for corners in [polygon, reversed] {
            let water = Water {
                bodies: vec![WaterBody::Pool(Pool {
                    surface: 2.0,
                    area: Area::Polygon(corners),
                })],
            };
            let triangles = mesh(&water, DVec3::ZERO);
            assert_eq!(triangles.len(), 12);
            let mut area = 0.0;
            for t in triangles.as_chunks::<3>().0 {
                let [a, b, c] =
                    [t[0].pos, t[1].pos, t[2].pos].map(oxel_core::glam::Vec3::from_array);
                area += (b - a).cross(c - a).y / 2.0;
                assert_eq!(a.y, 2.0);
            }
            assert_eq!(area, 5.0);
        }
    }
}
