//! Where water leaves the bed at a sharp drop. The solver carries
//! discharge in horizontal cells. Between the lip and the pool a height
//! field has room for one very steep triangle, and none for air under it.
//! Draw that part of the flow along its free trajectory.
use super::{Changes, Ground, HALF, Mesh, Placed, QUADS, QUARTER, Seen, Vertex};
use oxel_ground::{CELL, POSTS};
use std::ops::Range;
use wgpu::RenderPass;

const SIDE: usize = QUADS + 1;
/// High bit of Placed.ids.z. Ordinary pieces use only the low 12 bits.
const STREAM: u32 = 1 << 31;
/// Along the trajectory. Four faces per interval in the vertex shader.
const SLICES: u32 = 16;

#[derive(Default)]
pub(super) struct Spills {
    slots: Vec<Option<Vec<Lip>>>,
}

struct Lip {
    /// Equal ends mark the cut beside a stream. Its wet edge falls
    /// with the stream, but there is no width to feed another strip.
    ends: [u32; 2],
    /// Direction of flow over the edge and the drop at either end.
    way: [f32; 4],
    square: [usize; 2],
    quarter: usize,
}

impl Spills {
    pub(super) fn changed(&mut self, mesh: &Mesh, changes: Changes) {
        if changes == Changes::All {
            self.slots.clear();
            self.slots.resize_with(mesh.vertices.len() / POSTS, || None);
        } else {
            for slot in mesh.renewed() {
                self.slots[slot as usize] = None;
            }
        }
    }
}

fn cell_stride(step: f32) -> usize {
    ((CELL as f32 / step).round() as usize).clamp(1, HALF)
}

/// The airborne stream replaces the triangles that would otherwise
/// stretch the wet height field down the wall behind it.
#[derive(Default)]
pub(crate) struct Falls {
    jets: Range<u32>,
    skipped: Vec<(u32, u32)>, // instance and first index of the square
}

fn lips(vertices: &[Vertex], step: f32) -> Vec<Lip> {
    let mut lips = Vec::new();
    // Subdividing a cell on a cliff adds intermediate heights. Only
    // the centres on either side carry the discharge of a whole cell.
    let stride = cell_stride(step);
    let steep = 3.2 * stride as f32 * step;
    for z in (0..QUADS).step_by(stride) {
        for x in (0..QUADS).step_by(stride) {
            let i = z * SIDE + x;
            let quarter = 1 + x / (QUADS / 2) + 2 * (z / (QUADS / 2));
            for axis in 0..2 {
                let (along, across) = if axis == 0 {
                    (stride, stride * SIDE)
                } else {
                    (stride * SIDE, stride)
                };
                let dry = |j: usize| vertices[j].water <= 0. && vertices[j + along].water <= 0.;
                // On either side of an open channel the dry ground may
                // be level. Find the lip on the wet side of the square.
                let j = if dry(i) { i + across } else { i };
                let rise = vertices[j + along].position[1] - vertices[j].position[1];
                if rise.abs() < steep {
                    continue;
                }
                let sign = -rise.signum();
                let upper = i + if rise > 0. { along } else { 0 };
                let lower = i + if rise > 0. { 0 } else { along };
                let fall = |offset: usize| {
                    let a = &vertices[upper + offset];
                    let b = &vertices[lower + offset];
                    let drop = a.position[1] + a.water - b.position[1] - b.water;
                    if a.water > 0.001 && b.water > 0. && drop > steep && sign * a.flow[axis] > 0. {
                        Some(drop)
                    } else {
                        None
                    }
                };
                let (mut ends, mut a, mut b) = match (fall(0), fall(across)) {
                    (Some(a), Some(b)) => ([upper as u32, (upper + across) as u32], a, b),
                    (Some(a), None) if dry(i + across) => ([upper as u32; 2], a, a),
                    (None, Some(b)) if dry(i) => ([(upper + across) as u32; 2], b, b),
                    _ => continue,
                };
                // Across, up and downstream form a right-handed frame.
                if (axis == 0) == (sign > 0.) {
                    ends.swap(0, 1);
                    std::mem::swap(&mut a, &mut b);
                }
                let mut way = [0., 0., a, b];
                way[axis] = sign;
                lips.push(Lip {
                    ends,
                    way,
                    square: [x, z],
                    quarter,
                });
            }
        }
    }
    lips
}

impl Ground {
    /// Append to the same batch as the visible pieces. Only a changed
    /// piece that can carry a drop needs its vertices read again.
    pub(crate) fn spills(&mut self, mesh: &Mesh, seen: &Seen, gravity: f32) -> Falls {
        let mut skipped = Vec::new();
        let start = self.room.len() as u32;
        for (quarter, draws) in seen.0.iter().enumerate() {
            for i in draws.clone() {
                let land = self.room[i as usize];
                let p = &mesh.pieces[land.goes()];
                if p.reach[1] - p.reach[0] < 3.2 * p.step.max(CELL as f32) {
                    continue;
                }
                let vertices = mesh.posts(p.slot);
                let edges = self.spills.slots[p.slot as usize]
                    .get_or_insert_with(|| lips(vertices, p.step));
                for lip in edges
                    .iter()
                    .filter(|d| quarter == 0 || d.quarter == quarter)
                {
                    let [x, z, a, b] = lip.way;
                    let speed = |k: u32| {
                        let [u, v] = vertices[k as usize].flow;
                        u * x + v * z
                    };
                    // Until the throw clears the cliff the water still
                    // follows the inclined face that is already there.
                    let [u, v] = lip.ends.map(speed);
                    let reach = 2. * (a * u * u).min(b * v * v);
                    if reach <= gravity * p.step.max(CELL as f32).powi(2) {
                        continue;
                    }
                    let [x, z] = lip.square;
                    let stride = cell_stride(p.step);
                    let [[left, right], [top, bottom]] = p.rim;
                    if (x as u32) < left
                        || (z as u32) < top
                        || (x + stride) as u32 > right
                        || (z + stride) as u32 > bottom
                    {
                        continue;
                    }
                    for row in z..z + stride {
                        for col in x..x + stride {
                            let offset = (row % HALF) * HALF + col % HALF;
                            let index = (lip.quarter - 1) as u32 * QUARTER + 6 * offset as u32;
                            skipped.push((i, index));
                        }
                    }
                    if lip.ends[0] == lip.ends[1] {
                        continue;
                    }
                    self.room.push(Placed {
                        place: land.place,
                        away: lip.way,
                        ids: [p.slot, lip.ends[0], STREAM | lip.ends[1], land.ids[3]],
                    });
                }
            }
        }
        skipped.sort_unstable();
        skipped.dedup();
        Falls {
            jets: start..self.room.len() as u32,
            skipped,
        }
    }

    /// Keep the usual instanced draws everywhere except the few pieces
    /// with a stream. Their index ranges stop and resume around its lip.
    pub(crate) fn draw_wet(&self, p: &mut RenderPass<'_>, seen: &Seen, falls: &Falls) {
        if falls.skipped.is_empty() {
            self.draw(p, seen);
            return;
        }
        self.bind_terrain(p);
        let mut skip = falls.skipped.iter().copied().peekable();
        for (k, pieces) in seen.0.iter().enumerate() {
            let all = if k == 0 {
                0..4 * QUARTER
            } else {
                (k as u32 - 1) * QUARTER..k as u32 * QUARTER
            };
            let mut next = pieces.start;
            while let Some(&(piece, _)) = skip.peek().filter(|(i, _)| *i < pieces.end) {
                if next < piece {
                    p.draw_indexed(all.clone(), 0, next..piece);
                }
                let mut first = all.start;
                while let Some((_, corner)) = skip.next_if(|(i, _)| *i == piece) {
                    if first < corner {
                        p.draw_indexed(first..corner, 0, piece..piece + 1);
                    }
                    first = corner + 6;
                }
                if first < all.end {
                    p.draw_indexed(first..all.end, 0, piece..piece + 1);
                }
                next = piece + 1;
            }
            if next < pieces.end {
                p.draw_indexed(all, 0, next..pieces.end);
            }
        }
        p.draw(0..SLICES * 4 * 6, falls.jets.clone());
    }
}
