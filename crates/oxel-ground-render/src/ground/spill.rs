//! Where water leaves the bed at a sharp drop. The solver carries
//! discharge in horizontal cells. Between the lip and the pool a height
//! field has room for one very steep triangle, and none for air under it.
//! Draw that part of the flow along its free trajectory.
use super::{
    Changes, Ground, HALF, Mesh, Placed, QUADS, QUARTER, Vertex, WetSeen, full_quarter_rows,
};
use oxel_ground::{CELL, POSTS};
use std::ops::Range;
use wgpu::{IndexFormat, RenderPass};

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

/// Prepared water draws for the frame: fully-wet instanced batches on static `corners`,
/// per-cell draws for partially-wet or lip-cut pieces on `wet_corners`, and airborne jets.
#[derive(Default)]
pub(crate) struct Falls {
    full: Vec<(Range<u32>, Range<u32>)>,
    partial: Vec<(u32, Range<u32>)>,
    jets: Range<u32>,
}

impl Falls {
    pub(crate) fn is_empty(&self) -> bool {
        self.full.is_empty() && self.partial.is_empty() && self.jets.is_empty()
    }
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

/// Emit two triangles (matching `Ground::new`'s diagonal and winding) for each set bit in `rows`.
pub(super) fn emit_wet_cells(rows: &[u16; QUADS], out: &mut Vec<u16>) -> Range<u32> {
    let start = out.len() as u32;
    for (z, &row) in rows.iter().enumerate() {
        let mut bits = row;
        while bits != 0 {
            let x = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            let at = |i: usize, j: usize| ((z + j) * SIDE + x + i) as u16;
            out.extend([at(0, 0), at(0, 1), at(1, 1), at(0, 0), at(1, 1), at(1, 0)]);
        }
    }
    start..out.len() as u32
}

impl Ground {
    /// Collect active spill lips for `land` within `qmask`, push airborne jets into `self.room`,
    /// and clear skipped lip cells from `rows`. Returns whether any lip cell was cleared.
    fn cut_lips(
        &mut self,
        mesh: &Mesh,
        land: Placed,
        qmask: u32,
        gravity: f32,
        rows: &mut [u16; QUADS],
    ) -> bool {
        let p = &mesh.pieces[land.goes()];
        if p.reach[1] - p.reach[0] < 3.2 * p.step.max(CELL as f32) {
            return false;
        }
        let vertices = mesh.posts(p.slot);
        let edges =
            self.spills.slots[p.slot as usize].get_or_insert_with(|| lips(vertices, p.step));
        let mut cut = false;
        for lip in edges.iter().filter(|d| (qmask >> (d.quarter - 1)) & 1 != 0) {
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
            for row in rows[z..z + stride].iter_mut() {
                let mask = (((1u32 << stride) - 1) << x) as u16;
                *row &= !mask;
            }
            cut = true;
            if lip.ends[0] == lip.ends[1] {
                continue;
            }
            self.room.push(Placed {
                place: land.place,
                away: lip.way,
                ids: [p.slot, lip.ends[0], STREAM | lip.ends[1], land.ids[3]],
            });
        }
        cut
    }

    /// Append jets and pack exact wet-cell triangles for partially-wet or lip-cut pieces.
    /// Only a changed piece that can carry a drop needs its vertices read again.
    pub(crate) fn spills(&mut self, mesh: &Mesh, seen: &WetSeen, gravity: f32) -> Falls {
        let mut full = Vec::new();
        let mut partial = Vec::new();
        let jet_start = self.room.len() as u32;

        for (k, draws) in seen.full.0.iter().enumerate() {
            if draws.is_empty() {
                continue;
            }
            let all = if k == 0 {
                0..4 * QUARTER
            } else {
                (k as u32 - 1) * QUARTER..k as u32 * QUARTER
            };
            let qmask = if k == 0 { 0b1111 } else { 1u32 << (k - 1) };
            let mut run_start = draws.start;
            for piece in draws.clone() {
                let land = self.room[piece as usize];
                let mut rows = full_quarter_rows(qmask);
                if self.cut_lips(mesh, land, qmask, gravity, &mut rows) {
                    if run_start < piece {
                        full.push((all.clone(), run_start..piece));
                    }
                    let range = emit_wet_cells(&rows, &mut self.wet_indices);
                    if !range.is_empty() {
                        partial.push((piece, range));
                    }
                    run_start = piece + 1;
                }
            }
            if run_start < draws.end {
                full.push((all, run_start..draws.end));
            }
        }

        for (offset, piece) in seen.partial.clone().enumerate() {
            let land = self.room[piece as usize];
            let p = &mesh.pieces[land.goes()];
            let mut rows = self.wet_partial_scratch[offset].1;
            self.cut_lips(mesh, land, p.quarters, gravity, &mut rows);
            let range = emit_wet_cells(&rows, &mut self.wet_indices);
            if !range.is_empty() {
                partial.push((piece, range));
            }
        }

        Falls {
            full,
            partial,
            jets: jet_start..self.room.len() as u32,
        }
    }

    /// Draw fully-wet batches with static `corners`, partially-wet and lip-cut pieces with
    /// exact wet-cell triangles in `wet_corners`, and airborne waterfall jets.
    pub(crate) fn draw_wet(&self, p: &mut RenderPass<'_>, falls: &Falls) {
        if falls.full.is_empty() && falls.partial.is_empty() && falls.jets.is_empty() {
            return;
        }
        p.set_bind_group(3, &self.group, &[]);
        p.set_vertex_buffer(0, self.placed.buffer.slice(..));
        if !falls.full.is_empty() {
            p.set_index_buffer(self.corners.slice(..), IndexFormat::Uint16);
            for (indices, pieces) in &falls.full {
                p.draw_indexed(indices.clone(), 0, pieces.clone());
            }
        }
        if !falls.partial.is_empty() {
            p.set_index_buffer(self.wet_corners.buffer.slice(..), IndexFormat::Uint16);
            for (piece, indices) in &falls.partial {
                p.draw_indexed(indices.clone(), 0, *piece..*piece + 1);
            }
        }
        if !falls.jets.is_empty() {
            p.draw(0..SLICES * 4 * 6, falls.jets.clone());
        }
    }
}
