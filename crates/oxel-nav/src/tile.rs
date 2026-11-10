//! Built tiles: polygons, their detail meshes, and their bytes.

use oxel_core::glam::{DVec3, Vec3};

use crate::detail::Detail;
use crate::polymesh::{NULL_IDX, PORTAL, PolyMesh, count};
use crate::{Area, Config, MAX_POLY_VERTS, TileCoord};

/// A side of a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    /// The edge at local x = 0.
    NegX = 0,
    /// The edge at local z = tile size.
    PosZ = 1,
    /// The edge at local x = tile size.
    PosX = 2,
    /// The edge at local z = 0.
    NegZ = 3,
}

impl Side {
    /// All four sides.
    pub const ALL: [Self; 4] = [Self::NegX, Self::PosZ, Self::PosX, Self::NegZ];

    /// The side facing this one on the neighbouring tile.
    pub fn opposite(self) -> Self {
        match self {
            Self::NegX => Self::PosX,
            Self::PosZ => Self::NegZ,
            Self::PosX => Self::NegX,
            Self::NegZ => Self::PosZ,
        }
    }

    /// Tile offset `(dx, dz)` towards this side.
    pub fn offset(self) -> (i32, i32) {
        match self {
            Self::NegX => (-1, 0),
            Self::PosZ => (0, 1),
            Self::PosX => (1, 0),
            Self::NegZ => (0, -1),
        }
    }

    fn from_bits(b: u16) -> Self {
        Self::ALL[usize::from(b & 3)]
    }
}

/// What lies across one polygon edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// Nothing walkable: a wall, a ledge or the mesh's edge.
    Wall,
    /// Another polygon of the same tile.
    Poly(u16),
    /// The tile boundary on `Side`; the [`crate::NavMesh`] links it to the neighbour.
    Portal(Side),
}

/// A convex navmesh polygon. Vertices run so that the interior lies to
/// the left of each edge seen from above with x right and z down
/// (Detour's convention).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Poly {
    /// Vertex indices into [`Tile::verts`]; the first `count` are used.
    pub verts: [u16; MAX_POLY_VERTS],
    /// Number of vertices, 3 to [`MAX_POLY_VERTS`].
    pub count: u8,
    /// Per edge `i` (from vertex `i` to `i + 1`): 0 for a wall, polygon
    /// index + 1, or `0x8000 | side` for a tile boundary.
    pub neis: [u16; MAX_POLY_VERTS],
    /// Surface class.
    pub area: Area,
}

impl Poly {
    /// The vertex indices in use.
    pub fn vertex_indices(&self) -> &[u16] {
        &self.verts[..usize::from(self.count)]
    }

    /// What lies across edge `i`.
    pub fn edge(&self, i: usize) -> Edge {
        let n = self.neis[i];
        if n == 0 {
            Edge::Wall
        } else if n & PORTAL != 0 {
            Edge::Portal(Side::from_bits(n))
        } else {
            Edge::Poly(n - 1)
        }
    }
}

/// Where one polygon's detail mesh sits in [`Tile::detail_verts`] and
/// [`Tile::detail_tris`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolyDetail {
    /// First detail vertex.
    pub vert_base: u32,
    /// Detail vertex count; the polygon's own vertices come first.
    pub vert_count: u32,
    /// First detail triangle.
    pub tri_base: u32,
    /// Detail triangle count.
    pub tri_count: u32,
}

/// One built navmesh tile. It depends only on the geometry of its own
/// area and border, never on its neighbours, so rebuilding one tile
/// leaves the others untouched.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    /// The tile's coordinates.
    pub coord: TileCoord,
    /// World position of the tile's corner; vertices are relative to it.
    pub origin: DVec3,
    /// Polygon vertices in metres relative to `origin`.
    pub verts: Vec<Vec3>,
    /// Polygons.
    pub polys: Vec<Poly>,
    /// Detail mesh ranges, one per polygon.
    pub details: Vec<PolyDetail>,
    /// Detail vertices in metres relative to `origin`.
    pub detail_verts: Vec<Vec3>,
    /// Detail triangles; indices are relative to the polygon's `vert_base`.
    pub detail_tris: Vec<[u8; 3]>,
}

impl Tile {
    pub(crate) fn assemble(
        coord: TileCoord,
        cfg: &Config,
        pm: &PolyMesh,
        detail: Vec<Detail>,
    ) -> Self {
        let ch = cfg.cell_height;
        let verts = pm
            .verts
            .iter()
            .map(|v| {
                Vec3::new(
                    cfg.cell_pos(i32::from(v[0])),
                    cfg.min_height + f32::from(v[1]) * ch,
                    cfg.cell_pos(i32::from(v[2])),
                )
            })
            .collect();
        let polys = pm
            .polys
            .iter()
            .zip(&pm.neis)
            .zip(&pm.areas)
            .map(|((p, n), a)| {
                let nv = count(p);
                let mut neis = [0u16; MAX_POLY_VERTS];
                for j in 0..nv {
                    neis[j] = match n[j] {
                        NULL_IDX => 0,
                        x if x & PORTAL != 0 => x,
                        x => x + 1,
                    };
                }
                Poly {
                    verts: *p,
                    count: nv as u8,
                    neis,
                    area: Area(*a),
                }
            })
            .collect();
        let mut t = Self {
            coord,
            origin: coord.origin(cfg.tile_size),
            verts,
            polys,
            details: Vec::new(),
            detail_verts: Vec::new(),
            detail_tris: Vec::new(),
        };
        for d in detail {
            t.details.push(PolyDetail {
                vert_base: t.detail_verts.len() as u32,
                vert_count: d.verts.len() as u32,
                tri_base: t.detail_tris.len() as u32,
                tri_count: d.tris.len() as u32,
            });
            t.detail_verts.extend(d.verts);
            t.detail_tris.extend(d.tris);
        }
        t
    }

    /// World position of vertex `v` of polygon `p`.
    pub fn vert_world(&self, p: &Poly, v: usize) -> DVec3 {
        self.origin + self.verts[usize::from(p.verts[v])].as_dvec3()
    }

    /// The detail triangles of polygon `i` as tile-local points.
    pub fn detail_triangles(&self, i: usize) -> impl Iterator<Item = [Vec3; 3]> + '_ {
        let d = self.details[i];
        let base = d.vert_base as usize;
        self.detail_tris[d.tri_base as usize..(d.tri_base + d.tri_count) as usize]
            .iter()
            .map(move |t| t.map(|k| self.detail_verts[base + usize::from(k)]))
    }

    /// The tile as little-endian bytes: every field in order.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend(self.coord.x.to_le_bytes());
        b.extend(self.coord.z.to_le_bytes());
        for c in self.origin.to_array() {
            b.extend(c.to_bits().to_le_bytes());
        }
        let v3 = |b: &mut Vec<u8>, v: &Vec3| {
            for c in v.to_array() {
                b.extend(c.to_bits().to_le_bytes());
            }
        };
        b.extend((self.verts.len() as u32).to_le_bytes());
        for v in &self.verts {
            v3(&mut b, v);
        }
        b.extend((self.polys.len() as u32).to_le_bytes());
        for p in &self.polys {
            for v in p.verts {
                b.extend(v.to_le_bytes());
            }
            b.push(p.count);
            for n in p.neis {
                b.extend(n.to_le_bytes());
            }
            b.push(p.area.0);
        }
        for d in &self.details {
            for x in [d.vert_base, d.vert_count, d.tri_base, d.tri_count] {
                b.extend(x.to_le_bytes());
            }
        }
        b.extend((self.detail_verts.len() as u32).to_le_bytes());
        for v in &self.detail_verts {
            v3(&mut b, v);
        }
        b.extend((self.detail_tris.len() as u32).to_le_bytes());
        for t in &self.detail_tris {
            b.extend(t);
        }
        b
    }

    /// FNV-1a hash of [`Tile::to_bytes`].
    pub fn hash(&self) -> u64 {
        fnv(&self.to_bytes())
    }
}

pub(crate) fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &x in bytes {
        h ^= u64::from(x);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}
