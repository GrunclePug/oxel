use super::*;
use oxel_ground::{Mesh, POSTS, Piece, QUADS, Vertex};
use std::ops::Range;

pub(super) struct Land {
    indices: Buffer,
    masks: [Range<u32>; 16],
    vertices: Buffer,
    last: Option<(u64, u64, usize)>,
    scratch: Vec<Point>,
    slots: Vec<Option<Piece>>,
    dirty: Vec<bool>,
    draws: Vec<(Range<u32>, i32)>,
}

fn post(v: &Vertex) -> Point {
    let [gravel, sand, dirt, mud] = v.material;
    let mut ground = Vec3::new(0.32, 0.30, 0.27) * gravel
        + Vec3::new(0.70, 0.53, 0.31) * sand
        + Vec3::new(0.32, 0.19, 0.09) * dirt
        + Vec3::new(0.13, 0.074, 0.04) * mud
        + Vec3::new(0.34, 0.33, 0.32) * v.bedrock
        + Vec3::splat(0.10) * v.asphalt;
    let cover = |i: u32| ((v.plants >> (6 * i)) & 63u32) as f32 / 63.;
    let green = cover(0) + cover(2);
    let dry = cover(1) + cover(3);
    ground = ground * (1. - green - dry).max(0.)
        + Vec3::new(0.14, 0.28, 0.053) * green
        + Vec3::new(0.41, 0.32, 0.10) * dry;
    ground *= 1. - 0.45 * cover(4);
    let snow = v.coverage[0] as f32 / 65535.;
    let colour = ground.lerp(Vec3::new(0.86, 0.92, 1.), snow);
    Point {
        at: v.position,
        water: v.water,
        normal: v.normal,
        colour: colour.to_array(),
    }
}

impl Land {
    pub(super) fn new(gpu: &Gpu) -> Self {
        let mut indices = Vec::new();
        let masks = std::array::from_fn(|mask| {
            let start = indices.len() as u32;
            for z in 0..QUADS {
                for x in 0..QUADS {
                    let quarter = x / (QUADS / 2) + 2 * (z / (QUADS / 2));
                    if mask & (1 << quarter) == 0 {
                        continue;
                    }
                    let a = (x + z * (QUADS + 1)) as u16;
                    let b = a + (QUADS + 1) as u16;
                    indices.extend([a, b, b + 1, a, b + 1, a + 1]);
                }
            }
            start..indices.len() as u32
        });
        Self {
            indices: buffer(gpu, &indices, BufferUsages::INDEX),
            masks,
            vertices: buffer(
                gpu,
                &[0u8; 256],
                BufferUsages::VERTEX | BufferUsages::COPY_DST,
            ),
            last: None,
            scratch: Vec::new(),
            slots: Vec::new(),
            dirty: Vec::new(),
            draws: Vec::new(),
        }
    }

    pub(super) fn prepare(
        &mut self,
        gpu: &Gpu,
        mesh: &Mesh,
        anchor: Location,
        view: &oxel_ground_render::View,
        instances: &mut Vec<Instance>,
    ) {
        let key = (mesh.owner(), mesh.revision, mesh.vertices.len());
        let old = self.last.replace(key);
        let stride = size_of::<Point>();
        if self.vertices.size() < (stride * mesh.vertices.len()) as u64 {
            self.vertices = gpu.device.create_buffer(&BufferDescriptor {
                label: Some("First ground"),
                size: (stride * mesh.vertices.len()).next_power_of_two() as u64,
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if old != Some(key) {
            let full = old != Some((key.0, key.1.wrapping_sub(1), key.2));
            if full {
                self.slots.clear();
            }
            self.slots.resize(mesh.vertices.len() / POSTS, None);
            self.dirty.clear();
            self.dirty.resize(self.slots.len(), full);
            for slot in mesh.renewed() {
                self.dirty[slot as usize] = true;
            }
            // An edge can move to a different neighbour without the land changing.
            // Re-sample only those edges, leaving the interiors in their native LOD.
            for p in &mesh.pieces {
                let slot = p.slot as usize;
                let old = self.slots[slot].replace(*p);
                let changed = old
                    .is_none_or(|a| a.sides != p.sides || a.rim != p.rim || a.parent != p.parent);
                let parent = p.sides != 0 && p.parent.is_some_and(|(i, _)| self.dirty[i as usize]);
                self.dirty[slot] |= changed || parent;
            }
            // Adjacent slots share a queue write.
            let mut slot = 0;
            while slot < self.slots.len() {
                if !self.dirty[slot] {
                    slot += 1;
                    continue;
                }
                let start = slot;
                self.scratch.clear();
                while slot < self.slots.len() && self.dirty[slot] {
                    let first = self.scratch.len();
                    self.scratch
                        .extend(mesh.posts(slot as u32).iter().map(post));
                    if let Some(p) = &self.slots[slot]
                        && (p.sides != 0 || p.rim != [[0, QUADS as u32]; 2])
                    {
                        for (i, point) in self.scratch[first..].iter_mut().enumerate() {
                            let [x, z] = [i % (QUADS + 1), i / (QUADS + 1)];
                            let [[x0, x1], [z0, z1]] = p.rim;
                            let edge = (x == 0 && p.sides & 1 != 0)
                                || (x == QUADS && p.sides & 2 != 0)
                                || (z == 0 && p.sides & 4 != 0)
                                || (z == QUADS && p.sides & 8 != 0);
                            if !edge
                                && (x0..=x1).contains(&(x as u32))
                                && (z0..=z1).contains(&(z as u32))
                            {
                                continue;
                            }
                            *point = post(&mesh.post(p, [x, z]));
                            point.at[0] -= p.corner[0];
                            point.at[2] -= p.corner[1];
                        }
                    }
                    slot += 1;
                }
                gpu.queue.write_buffer(
                    &self.vertices,
                    (stride * start * POSTS) as u64,
                    bytemuck::cast_slice(&self.scratch),
                );
            }
        }
        self.draws.clear();
        let origin = offset(mesh.anchor, anchor);
        for p in &mesh.pieces {
            let position = origin + Vec3::new(p.corner[0], 0., p.corner[1]);
            let half = 0.5 * p.step * QUADS as f32;
            let [lo, hi] = p.reach;
            if !view.sees(oxel_ground_render::Ball {
                centre: position + Vec3::new(half, (lo + hi) * 0.5, half),
                radius: Vec3::new(half, (hi - lo) * 0.5, half).length(),
            }) {
                continue;
            }
            for (mask, mode) in [(p.quarters, 1.), (p.quarters & p.wet, 2.)] {
                if mask == 0 {
                    continue;
                }
                instances.push(Instance::new(position, mode));
                self.draws.push((
                    self.masks[mask as usize].clone(),
                    (p.slot as usize * POSTS) as i32,
                ));
            }
        }
    }

    pub(super) fn draw(&self, pass: &mut RenderPass<'_>) {
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.draw(0..3, 0..1);
        pass.set_index_buffer(self.indices.slice(..), IndexFormat::Uint16);
        for (i, (range, base)) in self.draws.iter().enumerate() {
            let first = i as u32 + 1;
            pass.draw_indexed(range.clone(), *base, first..first + 1);
        }
    }
}
