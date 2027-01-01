//! The pieces of the ground that a picture shows, and what their vertices hold.
use super::{Cache, HALF_CELL, Level, asks::Bits, pack_coverage, pack_plants, unit, unpack_plants};
use crate::{CELL, Location, Mesh, Vertex};
use std::ops::Range;

/// Squares along a side of a piece. At a vertex per cell it is as large as a tile.
pub const QUADS: usize = 16;
const SIDE: usize = QUADS + 1;
/// Vertices of a piece, row by row along Z.
pub const POSTS: usize = SIDE * SIDE;

/// A square of the ground that a picture shows, [`QUADS`] by [`QUADS`] of a level. It lies
/// still. While it is there it keeps its number and its vertices, and those change only
/// when the ground does, see [`Mesh::changed`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    /// Its number. Its vertices are the [`POSTS`] from `POSTS * slot` on in
    /// [`Mesh::vertices`], relative to its corner.
    pub slot: u32,
    pub level: u32,
    /// Its lowest corner from the anchor of the mesh, and how far its vertices are apart [m].
    pub corner: [f32; 2],
    pub step: f32,
    /// The piece of the next level that it turns into, and which vertex of that lies in its
    /// corner. `None` where it does not turn at all.
    pub parent: Option<(u32, [u32; 2])>,
    /// How far its corner is from the observer, in its own steps.
    pub away: [f32; 2],
    /// It begins to turn at the first of these distances from the observer, and has become
    /// the parent after the second one more. The coarsest level never does.
    pub turns: [f32; 2],
    /// Sides beside a coarser piece: 1 and 2 for the low and the high one along X, 4 and 8
    /// along Z. Every other vertex there falls together with the one before it, so that
    /// both pieces have the same edges.
    pub sides: u32,
    /// Its quarters that show, a bit for each, along X first. Finer pieces lie on the others.
    pub quarters: u32,
    /// Its quarters in which some vertex has water.
    pub wet: u32,
    /// The first and the last of its vertices along both axes that count. Only the rim of
    /// the mesh cuts anything off.
    pub rim: [[u32; 2]; 2],
    /// Between which heights over the anchor all of it lies, and its parent there [m].
    pub reach: [f32; 2],
}

/// A place in the list of all pieces.
#[derive(Clone)]
pub(super) struct Held {
    pub level: u32,
    /// The piece that is there now, in widths of a piece from the origin.
    pub key: Option<[i128; 2]>,
    new: bool,
    /// Its vertices that the latest picture has changed, by row.
    rows: [u32; SIDE],
    wet: u32,
    reach: [f32; 2],
}
impl Held {
    pub fn of(level: usize) -> Self {
        Self {
            level: level as u32,
            key: None,
            new: false,
            rows: [0; SIDE],
            wet: 0,
            reach: [0.; 2],
        }
    }
}

/// Quarters that hold a vertex.
fn quarters(x: usize, z: usize) -> u32 {
    const HALF: usize = QUADS / 2;
    let along = |v: usize| u32::from(v <= HALF) | (u32::from(v >= HALF) << 1);
    let (x, z) = (along(x), along(z));
    (x * (z & 1)) | ((x * (z >> 1)) << 2)
}

impl Level {
    /// Where a piece is in the list of the level.
    fn slot(&self, [x, z]: [i128; 2]) -> usize {
        let wide = self.shape.wide;
        let [x, z] = [x, z].map(|k| k.rem_euclid(wide as i128) as usize);
        self.first + z * wide + x
    }
    /// The piece that belongs into a place of the list, if any.
    fn wanted(&self, slot: usize) -> Option<[i128; 2]> {
        let wide = self.shape.wide;
        let at = [(slot - self.first) % wide, (slot - self.first) / wide];
        let [x, z] = [0, 1].map(|axis| {
            let [first, last] = self.pieces[axis];
            let k = first + (at[axis] as i128 - first).rem_euclid(wide as i128);
            // Nobody needs one of which all lies under finer levels.
            let hidden = self
                .hole(axis)
                .is_some_and(|[a, b]| a <= k * QUADS as i128 && (k + 1) * QUADS as i128 <= b);
            (k <= last).then_some((k, hidden))
        });
        let ((x, a), (z, b)) = (x?, z?);
        (!(a && b)).then_some([x, z])
    }
    /// The vertex for a place that is known, in a row and a column of the tables.
    fn vertex(&self, [tx, tz]: [usize; 2], position: [f32; 2]) -> Vertex {
        let i = tz * self.stride() + tx;
        let (s, water, square) = (&self.samples[i], &self.waters[i], &self.squares[i]);
        let a = &s.attrs;
        let liquid = water.liquid as f32;
        let row = &self.rows[tz];
        let (depth, water_normal) = if row.wet.has(tx) {
            self.shows(tx, tz)
        } else {
            self.bank(tx, tz).unwrap_or((0., water.normal))
        };
        Vertex {
            position: [position[0], s.height as f32, position[1]],
            water: depth,
            normal: s.normal,
            asphalt: a[0],
            water_normal,
            bedrock: a[1],
            material: square.material,
            soil: [a[6], a[7], a[8], a[9]],
            sediment: if liquid > 0.0 {
                water.sediment
            } else {
                [0.; 4]
            },
            transport: [a[10], a[11], a[12]],
            overburden: a[13],
            snow: a[14],
            plants: pack_plants([a[15], a[25], a[26], a[27], a[28]]),
            snow_swe: a[16],
            moisture: square.wet,
            flow: water.flow,
            compaction: a[18],
            rut: a[19],
            substrate: square.rock,
            snow_transport: [a[22], a[23]],
            label_normal: s.packed_label,
            coverage: pack_coverage(square.snow),
            liquid,
            weather: a[24],
        }
    }
    /// Bring the vertices of a piece up to date.
    fn show(&self, held: &mut Held, posts: &mut [Vertex]) {
        held.rows = [0; SIDE];
        let Some(key) = held.key else { return };
        let grid = self.grid();
        let step = (unit(self.finer) * (1_u64 << self.level) as f64) as f32;
        let first = key.map(|k| k * QUADS as i128);
        let columns = grid.span(first[0], first[0] + QUADS as i128);
        for (z, (posts, changed)) in posts
            .as_chunks_mut::<SIDE>()
            .0
            .iter_mut()
            .zip(&mut held.rows)
            .enumerate()
        {
            let at = |x: usize| [x, z].map(|k| k as f32 * step);
            let row = grid.row(first[1] + z as i128);
            let (known, due) = row.map_or(Default::default(), |tz| {
                (self.rows[tz].known, self.rows[tz].due)
            });
            if held.new {
                // What nobody knows is under finer levels or beyond the rim.
                for (x, post) in posts.iter_mut().enumerate() {
                    let [x, z] = at(x);
                    *post = Vertex {
                        position: [x, 0., z],
                        ..Default::default()
                    };
                }
                *changed = (1 << SIDE) - 1;
            }
            let Some(tz) = row else { continue };
            for tx in if held.new { known } else { known.and(due) }.and(columns) {
                let x = (grid.origin[0] + grid.along(0, tx) as i128 - first[0]) as usize;
                let new = self.vertex([tx, tz], at(x));
                if posts[x] != new {
                    posts[x] = new;
                    *changed |= 1 << x;
                }
            }
        }
        held.new = false;
        if held.rows != [0; SIDE] {
            (held.wet, held.reach) = (0, [f32::INFINITY, f32::NEG_INFINITY]);
            let known: [Bits; SIDE] = std::array::from_fn(|z| {
                grid.row(first[1] + z as i128)
                    .map_or(Bits::default(), |tz| self.rows[tz].known.and(columns))
            });
            for (z, known) in known.into_iter().enumerate() {
                for tx in known {
                    let x = (grid.origin[0] + grid.along(0, tx) as i128 - first[0]) as usize;
                    let v = &posts[z * SIDE + x];
                    let (low, high) = (v.position[1], v.position[1] + v.water.max(0.));
                    held.reach = [held.reach[0].min(low), held.reach[1].max(high)];
                    if v.water > super::WET_EPS {
                        held.wet |= quarters(x, z);
                    }
                }
            }
        }
    }
}

/// Bring all pieces up to date, and tell which vertices have changed.
pub(super) fn show(cache: &mut Cache, vertices: &mut [Vertex], changed: &mut Vec<Range<usize>>) {
    crate::workers::each(&mut cache.levels, 1, |_, level| level.settle_water());
    let levels = &cache.levels;
    for level in levels {
        for (slot, held) in cache
            .held
            .iter_mut()
            .enumerate()
            .skip(level.first)
            .take(level.shape.wide.pow(2))
        {
            let wanted = level.wanted(slot);
            held.new = wanted.is_some() && held.key != wanted;
            held.key = wanted;
        }
    }
    crate::workers::halves(
        (&mut cache.held[..], &mut *vertices),
        &|(held, vertices)| {
            if held.len() <= 8 {
                return Err((held, vertices));
            }
            let half = held.len() / 2;
            let ((a, b), (c, d)) = (held.split_at_mut(half), vertices.split_at_mut(half * POSTS));
            Ok([(a, c), (b, d)])
        },
        &|(held, vertices)| {
            for (held, posts) in held.iter_mut().zip(vertices.as_chunks_mut::<POSTS>().0) {
                levels[held.level as usize].show(held, posts);
            }
        },
    );
    for (slot, held) in cache
        .held
        .iter()
        .enumerate()
        .filter(|(_, h)| h.rows != [0; SIDE])
    {
        for (z, &row) in held.rows.iter().enumerate() {
            let (first, mut row) = (slot * POSTS + z * SIDE, row);
            while row != 0 {
                let from = row.trailing_zeros();
                let long = (row >> from).trailing_ones();
                push_joined(
                    changed,
                    first + from as usize..first + (from + long) as usize,
                );
                row &= !(((1 << long) - 1) << from);
            }
        }
    }
}

/// Append to sorted ranges, joining what touches or overlaps the last one.
pub(super) fn push_joined(ranges: &mut Vec<Range<usize>>, next: Range<usize>) {
    match ranges.last_mut() {
        Some(last) if next.start <= last.end => last.end = last.end.max(next.end),
        _ => ranges.push(next),
    }
}

/// List the pieces that show, the finest first, and tell whether anything of that is new.
pub(super) fn list(cache: &Cache, anchor: Location, pieces: &mut Vec<Piece>) -> bool {
    let mut count = 0;
    let mut new = false;
    for (l, level) in cache.levels.iter().enumerate() {
        let quads = QUADS as i128;
        let step = unit(level.finer) * (1_u64 << l) as f64;
        let inside = l.checked_sub(1).map(|l| cache.levels[l].pieces);
        let [[x0, x1], [z0, z1]] = level.pieces;
        for key in (z0..=z1).flat_map(|z| (x0..=x1).map(move |x| [x, z])) {
            let covered = |x: i128, z: i128| {
                inside.is_some_and(|[[a, b], [c, d]]| (a..=b).contains(&x) && (c..=d).contains(&z))
            };
            let hidden = (0..4)
                .filter(|q| covered(2 * key[0] + (q & 1), 2 * key[1] + (q >> 1)))
                .fold(0, |sum, q| sum | 1 << q);
            if hidden == 0b1111 {
                continue;
            }
            let slot = level.slot(key);
            let held = &cache.held[slot];
            debug_assert_eq!(held.key, Some(key), "level {l}");
            let next = cache.levels.get(l + 1).and_then(|next| {
                let slot = next.slot(key.map(|k| k >> 1));
                cache.held[slot]
                    .key
                    .is_some()
                    .then_some((slot, &cache.held[slot]))
            });
            let last = level.shape.rim.is_some();
            let corner = [0, 1].map(|axis| {
                let lattice = ((key[axis] * quads) << l) - (anchor.cell[axis] << level.finer);
                (lattice as f64 * unit(level.finer) + HALF_CELL) as f32
            });
            let mut reach = held.reach;
            if let Some((_, next)) = next {
                reach = [reach[0].min(next.reach[0]), reach[1].max(next.reach[1])];
            }
            let sides = [key[0] == x0, key[0] == x1, key[1] == z0, key[1] == z1];
            let piece = Piece {
                slot: slot as u32,
                level: l as u32,
                corner,
                step: step as f32,
                parent: next
                    .map(|(slot, _)| (slot as u32, key.map(|k| (k & 1) as u32 * QUADS as u32 / 2))),
                away: [0, 1].map(|axis| {
                    ((key[axis] * quads - level.at[axis].0) as f64 - level.at[axis].1) as f32
                }),
                turns: if last {
                    [1e9, 1.]
                } else {
                    [level.shape.start, level.shape.end - level.shape.start].map(|v| v as f32)
                },
                sides: if last {
                    0
                } else {
                    (0..4).fold(0, |sum, k| sum | u32::from(sides[k]) << k)
                },
                quarters: 0b1111 & !hidden,
                wet: held.wet,
                rim: match (level.shape.rim, level.middle) {
                    (Some(rim), Some(middle)) => [0, 1].map(|axis| {
                        [-1, 1].map(|side| {
                            (middle[axis] + side * rim as i128 - key[axis] * quads).clamp(0, quads)
                                as u32
                        })
                    }),
                    _ => [[0, QUADS as u32]; 2],
                },
                reach,
            };
            match pieces.get_mut(count) {
                Some(old) if *old == piece => {}
                Some(old) => (*old, new) = (piece, true),
                None => {
                    pieces.push(piece);
                    new = true;
                }
            }
            count += 1;
        }
    }
    new |= pieces.len() > count;
    pieces.truncate(count);
    new
}

#[inline]
fn upright([x, y, z]: [f32; 3]) -> [f32; 3] {
    let long = x * x + y * y + z * z;
    if long > 1e-12 && long.is_finite() {
        let inv = long.sqrt().recip();
        [x * inv, y * inv, z * inv]
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// Which part of the way to the next level a vertex has gone, so many steps from the
/// observer. `turned` in `ground.wgsl` is the same.
fn turned(away: f32, [start, long]: [f32; 2]) -> f32 {
    let t = ((away - start) / long).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// A vertex on its way to the middle of two of the next level, which lie `delta` metres
/// before and after it. `blended` in `ground.wgsl` is the same.
pub(super) fn blend(a: &Vertex, [p, q]: [&Vertex; 2], w: f32, delta: [f32; 2]) -> Vertex {
    let one = |a: f32, p: f32, q: f32| a * (1. - w) + (p + q) * (0.5 * w);
    macro_rules! all {
        ($of:ident) => {
            std::array::from_fn(|k| one(a.$of[k], p.$of[k], q.$of[k]))
        };
    }
    let unit = |a: [f32; 3], p: [f32; 3], q: [f32; 3]| {
        let far = upright(std::array::from_fn(|k| p[k] + q[k]));
        upright(std::array::from_fn(|k| a[k] * (1. - w) + far[k] * w))
    };
    // Water is less than nothing on a dry bank, as far as that lies above it, and nothing
    // where none is near. There the water of the others goes on as it slopes.
    let mut depth = [a.water, p.water, q.water];
    let mut normal = [a.water_normal, p.water_normal, q.water_normal];
    let [on_a, on_p, on_q] = [a, p, q].map(|v| v.position[1]);
    let rise = |n: [f32; 3]| -(n[0] * delta[0] + n[2] * delta[1]) / n[1].max(0.05);
    match depth.map(|d| d != 0.) {
        [_, true, true] | [false, false, false] => {}
        [_, false, true] => {
            (depth[1], normal[1]) = (
                (on_q - on_p + depth[2] - 2. * rise(normal[2])).min(0.),
                normal[2],
            )
        }
        [_, true, false] => {
            (depth[2], normal[2]) = (
                (on_p - on_q + depth[1] + 2. * rise(normal[1])).min(0.),
                normal[1],
            )
        }
        [true, false, false] => {
            depth[1] = (on_a - on_p + depth[0] - rise(normal[0])).min(0.);
            depth[2] = (on_a - on_q + depth[0] + rise(normal[0])).min(0.);
            normal = [normal[0]; 3];
        }
    }
    if depth[0] == 0. && (depth[1] != 0. || depth[2] != 0.) {
        depth[0] = (0.5 * ((on_p - on_a + depth[1]) + (on_q - on_a + depth[2]))).min(0.);
        normal[0] = upright(std::array::from_fn(|k| normal[1][k] + normal[2][k]));
    }
    // What hangs in the water goes by its volume.
    let load = [
        a.liquid * (1. - w),
        p.liquid * (0.5 * w),
        q.liquid * (0.5 * w),
    ];
    let liquid = load[0] + load[1] + load[2];
    let carried = |k: usize| {
        (load[0] * a.sediment[k] + load[1] * p.sediment[k] + load[2] * q.sediment[k]) / liquid
    };
    let label = |v: &Vertex| unpack_label(v.label_normal);
    let (la, lp, lq) = (label(a), label(p), label(q));
    let share = |k: usize| [a, p, q].map(|v| f32::from(v.coverage[k]) / 65535.);
    Vertex {
        position: [a.position[0], one(on_a, on_p, on_q), a.position[2]],
        water: one(depth[0], depth[1], depth[2]),
        normal: unit(a.normal, p.normal, q.normal),
        asphalt: one(a.asphalt, p.asphalt, q.asphalt),
        water_normal: unit(normal[0], normal[1], normal[2]),
        bedrock: one(a.bedrock, p.bedrock, q.bedrock),
        material: all!(material),
        soil: all!(soil),
        sediment: if liquid > 0. {
            std::array::from_fn(carried)
        } else {
            [0.; 4]
        },
        transport: all!(transport),
        overburden: one(a.overburden, p.overburden, q.overburden),
        snow: one(a.snow, p.snow, q.snow),
        plants: {
            let [a, p, q] = [a, p, q].map(|v| unpack_plants(v.plants));
            pack_plants(std::array::from_fn(|k| one(a[k], p[k], q[k])))
        },
        snow_swe: one(a.snow_swe, p.snow_swe, q.snow_swe),
        moisture: one(a.moisture, p.moisture, q.moisture),
        flow: all!(flow),
        compaction: one(a.compaction, p.compaction, q.compaction),
        rut: one(a.rut, p.rut, q.rut),
        substrate: all!(substrate),
        snow_transport: all!(snow_transport),
        label_normal: super::pack_label(std::array::from_fn(|k| one(la[k], lp[k], lq[k]))),
        coverage: pack_coverage([0, 1].map(|k| {
            let [a, p, q] = share(k);
            one(a, p, q)
        })),
        liquid,
        weather: one(a.weather, p.weather, q.weather),
    }
}

fn unpack_label(v: u32) -> [f32; 3] {
    let part =
        |high: u32, bits: u32, scale: f32| ((v << high) as i32 >> (32 - bits)) as f32 / scale;
    [part(21, 11, 1023.), part(11, 10, 511.), part(0, 11, 1023.)]
}

impl Piece {
    /// How many metres it is from the observer to one of its quarters, along the longer axis.
    fn off_observer(&self, quarter: usize) -> f32 {
        const HALF: f32 = QUADS as f32 / 2.;
        let along = |axis: usize| {
            let low = self.away[axis] + HALF * (quarter >> axis & 1) as f32;
            low.max(-(low + HALF)).max(0.)
        };
        self.step * along(0).max(along(1))
    }
    /// Keep a feature that projects to more than a pixel until the outer
    /// part of the transition. The boundary still meets its parent exactly.
    fn relief_weight(&self, [x, z]: [usize; 2], fine: &Vertex, ends: [&Vertex; 2], w: f32) -> f32 {
        if self.step != CELL as f32 || self.turns[0] * self.step < 9.5 || w >= 1. {
            return w;
        }
        let coarse = 0.5 * (ends[0].position[1] + ends[1].position[1]);
        let error = (fine.position[1] - coarse).abs();
        let distance = (self.away[0] + x as f32).hypot(self.away[1] + z as f32) * self.step;
        // Three quarters of a pixel at 1440p with a vertical field of view of 48°.
        let pixel = distance * (1.5 * 0.4452287 / 1440.);
        let keep = (pixel / error.max(1e-6)).min(w);
        let seam = ((w - 0.45) / 0.55).clamp(0., 1.);
        let fade = seam * seam * (3. - 2. * seam);
        keep + (w - keep) * fade
    }

    /// The vertex of the grid that takes the place of another one, see [`Self::sides`] and
    /// [`Self::rim`], and which part of the way to the parent it has gone. `post_of` in
    /// `ground.wgsl` is the same.
    pub(super) fn post(&self, at: [usize; 2]) -> ([usize; 2], f32) {
        let [x, z] = [0, 1]
            .map(|axis| at[axis].clamp(self.rim[axis][0] as usize, self.rim[axis][1] as usize));
        let beside = |v: usize, low: u32| {
            v == 0 && self.sides & low != 0 || v == QUADS && self.sides & low << 1 != 0
        };
        let (across, along) = (beside(x, 1), beside(z, 4));
        let at = [
            if along { x & !1 } else { x },
            if across { z & !1 } else { z },
        ];
        let away = at
            .iter()
            .zip(self.away)
            .map(|(&k, d)| (d + k as f32).abs())
            .fold(0., f32::max);
        (
            at,
            if across || along {
                1.
            } else {
                turned(away, self.turns)
            },
        )
    }
}

impl Mesh {
    /// The vertices of a piece, relative to its corner.
    pub fn posts(&self, slot: u32) -> &[Vertex] {
        &self.vertices[slot as usize * POSTS..][..POSTS]
    }
    /// The number of each piece of which the latest call has written something, in order.
    pub fn renewed(&self) -> impl Iterator<Item = u32> + '_ {
        let mut last = None;
        let slots = self
            .changed
            .iter()
            .flat_map(|r| r.start / POSTS..r.end.div_ceil(POSTS));
        slots
            .filter(move |&s| last.replace(s) != Some(s))
            .map(|s| s as u32)
    }
    /// A vertex as the picture shows it, relative to the anchor.
    pub fn post(&self, piece: &Piece, at: [usize; 2]) -> Vertex {
        let (at, w) = piece.post(at);
        self.turned(piece, at, w)
    }
    fn turned(&self, piece: &Piece, [x, z]: [usize; 2], w: f32) -> Vertex {
        let own = &self.posts(piece.slot)[z * SIDE + x];
        let mut v = match piece.parent.filter(|_| w > 0.) {
            None => *own,
            Some((slot, [px, pz])) => {
                let next = self.posts(slot);
                let of = |up: usize| {
                    &next[(pz as usize + (z + up) / 2) * SIDE + px as usize + (x + up) / 2]
                };
                let delta = [x, z].map(|k| (k & 1) as f32 * piece.step);
                if w < 1. || (x | z) & 1 != 0 {
                    let ends = [of(0), of(1)];
                    let w = piece.relief_weight([x, z], own, ends, w);
                    blend(own, ends, w, delta)
                } else {
                    Vertex {
                        position: [own.position[0], of(0).position[1], own.position[2]],
                        ..*of(0)
                    }
                }
            }
        };
        v.position[0] += piece.corner[0];
        v.position[2] += piece.corner[1];
        v
    }
    /// All triangles that the picture shows, relative to the anchor. The diagonal of a
    /// square runs from its low to its high corner.
    pub fn triangles(&self) -> Vec<[Vertex; 3]> {
        let mut all = Vec::new();
        for p in &self.pieces {
            let mut posts = [Vertex::default(); POSTS];
            posts
                .iter_mut()
                .enumerate()
                .for_each(|(i, v)| *v = self.post(p, [i % SIDE, i / SIDE]));
            for (x, z) in (0..QUADS).flat_map(|z| (0..QUADS).map(move |x| (x, z))) {
                let quarter = x / (QUADS / 2) + z / (QUADS / 2) * 2;
                let square =
                    [[0, 0], [1, 0], [0, 1], [1, 1]].map(|[i, j]| posts[(z + j) * SIDE + x + i]);
                let [tl, tr, bl, br] = square;
                let level = |v: &Vertex, w: &Vertex| {
                    [v.position[0], v.position[2]] != [w.position[0], w.position[2]]
                };
                // Some fall together along the edges.
                let real = |t: &[Vertex; 3]| {
                    level(&t[0], &t[1]) && level(&t[1], &t[2]) && level(&t[2], &t[0])
                };
                if p.quarters >> quarter & 1 != 0 {
                    all.extend([[tl, bl, br], [tl, br, tr]].into_iter().filter(real));
                }
            }
        }
        all
    }
    /// Every vertex that the picture shows, once, relative to the anchor.
    pub fn shown(&self) -> Vec<Vertex> {
        let mut seen = std::collections::HashSet::new();
        let all = self.triangles().into_iter().flatten();
        all.filter(|v| seen.insert([v.position[0], v.position[2]].map(f32::to_bits)))
            .collect()
    }
    /// Elevation of the drawn land at a place, or `None` beyond the mesh.
    /// Unlike [`Domain::sample`](crate::Domain::sample) this needs no world,
    /// and it follows the drawn triangles, which are coarse in the distance.
    pub fn height_at(&self, at: Location) -> Option<f64> {
        let [land, _] = self.drawn_at(at)?;
        Some(self.anchor.local[1] + land)
    }
    /// Elevation of the drawn water at a place, or `None` where it is dry and
    /// beyond the mesh. Waves that ride on the drawn water are not in it.
    pub fn water_at(&self, at: Location) -> Option<f64> {
        let [land, depth] = self.drawn_at(at)?;
        (depth > 0.).then_some(self.anchor.local[1] + land + depth)
    }
    /// Water surface height and depth (m) from the drawn mesh at `at`, when wet.
    pub fn water_depth_at(&self, at: Location) -> Option<[f64; 2]> {
        let [land, depth] = self.drawn_at(at)?;
        (depth > 0.).then_some([self.anchor.local[1] + land + depth, depth])
    }
    /// Whether water is drawn within so many metres of the observer, or not much farther.
    pub fn is_wet_around(&self, reach_m: f64) -> bool {
        self.pieces.iter().any(|p| {
            let wet = p.wet & p.quarters;
            wet != 0 && (0..4).any(|q| wet >> q & 1 != 0 && f64::from(p.off_observer(q)) < reach_m)
        })
    }
    /// The height of the drawn land at a place, and how deep the water is there.
    fn drawn_at(&self, at: Location) -> Option<[f64; 2]> {
        let [x, _, z] = at.relative_to(Location {
            local: [0.; 3],
            ..self.anchor
        });
        // The first is the finest one, and those have no others under them.
        let (piece, [(x, u), (z, v)]) = self.pieces.iter().find_map(|p| {
            let along = |v: f64, axis: usize| {
                let q = (v - f64::from(p.corner[axis])) / f64::from(p.step);
                let [first, last] = p.rim[axis].map(f64::from);
                (q >= first && q < last).then_some((q as usize, q.fract()))
            };
            Some((p, [along(x, 0)?, along(z, 1)?]))
        })?;
        // Along a coarser piece every other vertex lies on the edge of that.
        let post = |x: usize, z: usize| {
            let v = self.turned(piece, [x, z], piece.post([x, z]).1);
            [v.position[1], v.water].map(f64::from)
        };
        let (tl, br) = (post(x, z), post(x + 1, z + 1));
        // The third corner, and how far it is away along both edges.
        let (mid, first, second) = if v >= u {
            (post(x, z + 1), v, u)
        } else {
            (post(x + 1, z), u, v)
        };
        Some([0, 1].map(|k| tl[k] + first * (mid[k] - tl[k]) + second * (br[k] - mid[k])))
    }
    /// An upper bound of the drawn land over a square, all of it relative to
    /// [`Self::anchor`] in metres, or `None` if the finest level does not cover that.
    pub fn max_height_xz(&self, centre: [f32; 2], radius: f32) -> Option<f32> {
        if !radius.is_finite() || radius < 0. {
            return None;
        }
        let mut found = 0;
        let mut peak = f32::NEG_INFINITY;
        let mut wanted = [0; 2];
        for p in self.pieces.iter().take_while(|p| p.level == 0) {
            // Two steps more on each side hold the vertices that those turn into.
            let [xs, zs] = [0, 1].map(|axis| {
                let along = |side: f64| {
                    (f64::from(centre[axis]) - f64::from(p.corner[axis]) + side * f64::from(radius))
                        / f64::from(p.step)
                };
                let [a, b] = [along(-1.).floor() - 1., along(1.).ceil() + 1.];
                wanted[axis] = (b - a) as usize;
                a.max(0.) as usize..b.min(QUADS as f64).max(0.) as usize
            });
            found += xs.len() * zs.len();
            if xs.is_empty() || zs.is_empty() {
                continue;
            }
            let posts = self.posts(p.slot);
            for z in zs.start..=zs.end {
                peak = posts[z * SIDE + xs.start..=z * SIDE + xs.end]
                    .iter()
                    .map(|v| v.position[1])
                    .fold(peak, f32::max);
            }
        }
        (found > 0 && found == wanted[0] * wanted[1]).then_some(peak)
    }
    /// Whether a piece touches one of some tiles of 16 cells.
    pub fn lies_on(&self, piece: &Piece, tiles: &[[i128; 2]]) -> bool {
        let wide = 16. * CELL;
        let long = f64::from(piece.step) * QUADS as f64;
        tiles.iter().any(|t| {
            (0..2).all(|axis| {
                let from = (t[axis] * 16 - self.anchor.cell[axis]) as f64 * CELL;
                let low = f64::from(piece.corner[axis]);
                low < from + wide && low + long >= from
            })
        })
    }
    /// The middle of the square that the mesh covers and half its width, from the anchor [m].
    /// Zeros without any mesh.
    pub fn covers(&self) -> [f32; 3] {
        let Some(last) = self.pieces.last() else {
            return [0.; 3];
        };
        let [x, z] = [0, 1].map(|axis| {
            self.pieces
                .iter()
                .rev()
                .take_while(|p| p.level == last.level)
                .fold([f32::INFINITY, f32::NEG_INFINITY], |sum, p| {
                    let [a, b] = p.rim[axis].map(|k| p.corner[axis] + k as f32 * p.step);
                    [sum[0].min(a), sum[1].max(b)]
                })
        });
        [
            0.5 * (x[0] + x[1]),
            0.5 * (z[0] + z[1]),
            0.5 * (x[1] - x[0]).min(z[1] - z[0]),
        ]
    }
}
