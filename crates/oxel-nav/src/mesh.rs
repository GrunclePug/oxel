//! The tiled navmesh: tiles by coordinate, the links across their shared
//! edges, and off-mesh links.

use std::collections::BTreeMap;

use oxel_core::glam::DVec3;

use crate::{Area, Config, Edge, Filter, Side, Tile, TileCoord};

/// A polygon of a [`NavMesh`]: its tile and its index there. Ordering
/// (tile x, tile z, index) is the tie-break of every query.
///
/// Rebuilding a tile renumbers its polygons, so refs into it go stale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PolyRef {
    /// The tile.
    pub tile: TileCoord,
    /// Polygon index within the tile.
    pub poly: u32,
}

/// A connection the mesh doesn't cover: a ladder, a jump down, a gap to
/// leap. Paths that use it get [`crate::WaypointKind::LinkStart`] and
/// [`crate::WaypointKind::LinkEnd`] waypoints so the character can play
/// the right move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OffMeshLink {
    /// Start point, on or near the mesh.
    pub start: DVec3,
    /// End point, on or near the mesh.
    pub end: DVec3,
    /// How far (horizontally) the endpoints may be from the mesh.
    pub radius: f64,
    /// Whether it can be used from end to start too.
    pub bidirectional: bool,
    /// Area class, for [`Filter`] costs and exclusion.
    pub area: Area,
    /// The game's own id for the link.
    pub id: u32,
}

/// A link from one polygon edge to a polygon of the neighbouring tile,
/// covering the part `tmin..tmax` of the edge (from vertex `edge` to
/// `edge + 1`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ExtLink {
    pub edge: u8,
    pub to: PolyRef,
    pub tmin: f64,
    pub tmax: f64,
}

/// How one step of a path goes from a polygon to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Via {
    /// Across an edge; `left` and `right` are the crossing's ends, seen
    /// walking across.
    Edge { left: DVec3, right: DVec3 },
    /// Along off-mesh link `link` from `from` to `to`.
    Link { link: usize, from: DVec3, to: DVec3 },
}

/// Navigation tiles, connected along their shared edges and by off-mesh
/// links. Tiles are stored as built; connections are kept beside them.
#[derive(Clone, Debug)]
pub struct NavMesh {
    pub(crate) tile_size: f64,
    pub(crate) climb: f64,
    pub(crate) height: f64,
    pub(crate) tiles: BTreeMap<TileCoord, Tile>,
    pub(crate) ext: BTreeMap<TileCoord, Vec<Vec<ExtLink>>>,
    pub(crate) links: Vec<OffMeshLink>,
    /// Whether each link may be used now; a closed door's is not.
    pub(crate) enabled: Vec<bool>,
    /// Outgoing off-mesh steps per polygon: (link index, target polygon, from, to).
    pub(crate) link_steps: BTreeMap<PolyRef, Vec<(usize, PolyRef, DVec3, DVec3)>>,
}

impl NavMesh {
    /// An empty navmesh for tiles built with `cfg`.
    pub fn new(cfg: &Config) -> Self {
        Self {
            tile_size: cfg.tile_size,
            climb: f64::from(cfg.climb),
            height: f64::from(cfg.height),
            tiles: BTreeMap::new(),
            ext: BTreeMap::new(),
            links: Vec::new(),
            enabled: Vec::new(),
            link_steps: BTreeMap::new(),
        }
    }

    /// Tile side in metres.
    pub fn tile_size(&self) -> f64 {
        self.tile_size
    }

    /// Adds or replaces a tile and reconnects it and its four neighbours.
    /// Returns the tile it replaced.
    pub fn add_tile(&mut self, tile: Tile) -> Option<Tile> {
        let c = tile.coord;
        let old = self.tiles.insert(c, tile);
        self.reconnect(c);
        old
    }

    /// Removes a tile and disconnects its neighbours from it.
    pub fn remove_tile(&mut self, coord: TileCoord) -> Option<Tile> {
        let old = self.tiles.remove(&coord);
        self.reconnect(coord);
        old
    }

    /// The tile at `coord`.
    pub fn tile(&self, coord: TileCoord) -> Option<&Tile> {
        self.tiles.get(&coord)
    }

    /// All tiles in coordinate order.
    pub fn tiles(&self) -> impl Iterator<Item = &Tile> {
        self.tiles.values()
    }

    /// Adds an off-mesh link, enabled; returns its index.
    pub fn add_link(&mut self, link: OffMeshLink) -> usize {
        self.links.push(link);
        self.enabled.push(true);
        self.resolve_links();
        self.links.len() - 1
    }

    /// Enables or disables link `index` without rebuilding anything: a
    /// disabled link stays attached but no path uses it (a closed door).
    /// Returns false, changing nothing, when there is no such link.
    pub fn set_link_enabled(&mut self, index: usize, enabled: bool) -> bool {
        match self.enabled.get_mut(index) {
            Some(e) => {
                *e = enabled;
                true
            }
            None => false,
        }
    }

    /// Whether link `index` exists and is enabled.
    pub fn link_enabled(&self, index: usize) -> bool {
        self.enabled.get(index).copied().unwrap_or(false)
    }

    /// The off-mesh links.
    pub fn links(&self) -> &[OffMeshLink] {
        &self.links
    }

    /// The polygon `r` refers to, if it exists.
    pub fn poly(&self, r: PolyRef) -> Option<(&Tile, &crate::Poly)> {
        let t = self.tiles.get(&r.tile)?;
        Some((t, t.polys.get(r.poly as usize)?))
    }

    fn reconnect(&mut self, c: TileCoord) {
        let mut affected = vec![c];
        affected.extend(Side::ALL.map(|s| c.neighbour(s)));
        for t in affected {
            if self.tiles.contains_key(&t) {
                let links = self.connect(t);
                self.ext.insert(t, links);
            } else {
                self.ext.remove(&t);
            }
        }
        self.resolve_links();
    }

    /// Links from each portal edge of tile `c` to the polygons across it.
    fn connect(&self, c: TileCoord) -> Vec<Vec<ExtLink>> {
        let tile = &self.tiles[&c];
        let mut out = vec![Vec::new(); tile.polys.len()];
        for side in Side::ALL {
            let Some(other) = self.tiles.get(&c.neighbour(side)) else {
                continue;
            };
            let theirs = portal_edges(other, side.opposite());
            // Along the edge, x for z sides and z for x sides.
            let u = |p: DVec3| {
                if matches!(side, Side::NegX | Side::PosX) {
                    p.z
                } else {
                    p.x
                }
            };
            for (pi, p) in tile.polys.iter().enumerate() {
                let nv = usize::from(p.count);
                for e in 0..nv {
                    if p.edge(e) != Edge::Portal(side) {
                        continue;
                    }
                    let (a, b) = (tile.vert_world(p, e), tile.vert_world(p, (e + 1) % nv));
                    let (ua, ub) = (u(a), u(b));
                    for &(qi, c0, c1) in &theirs {
                        let (uc, ud) = (u(c0), u(c1));
                        let lo = ua.min(ub).max(uc.min(ud));
                        let hi = ua.max(ub).min(uc.max(ud));
                        if hi - lo < 0.01 {
                            continue;
                        }
                        let y_on = |p0: DVec3, p1: DVec3, uu: f64| {
                            let (u0, u1) = (u(p0), u(p1));
                            if (u1 - u0).abs() < 1e-12 {
                                p0.y
                            } else {
                                p0.y + (p1.y - p0.y) * (uu - u0) / (u1 - u0)
                            }
                        };
                        let dlo = (y_on(a, b, lo) - y_on(c0, c1, lo)).abs();
                        let dhi = (y_on(a, b, hi) - y_on(c0, c1, hi)).abs();
                        if dlo > self.climb || dhi > self.climb {
                            continue;
                        }
                        let t0 = (lo - ua) / (ub - ua);
                        let t1 = (hi - ua) / (ub - ua);
                        out[pi].push(ExtLink {
                            edge: e as u8,
                            to: PolyRef {
                                tile: other.coord,
                                poly: qi,
                            },
                            tmin: t0.min(t1).clamp(0.0, 1.0),
                            tmax: t0.max(t1).clamp(0.0, 1.0),
                        });
                    }
                }
            }
        }
        out
    }

    fn resolve_links(&mut self) {
        self.link_steps.clear();
        // Prefer dry ground for the ends, so walkers can use a link that
        // starts near water; fall back to any surface.
        let (dry, any) = (Filter::walking(), Filter::all());
        for (k, l) in self.links.iter().enumerate() {
            let ext = DVec3::new(l.radius, self.climb.max(l.radius), l.radius);
            let attach = |p: DVec3| {
                self.nearest(p, ext, &dry)
                    .or_else(|| self.nearest(p, ext, &any))
            };
            let (Some((sr, sp)), Some((er, ep))) = (attach(l.start), attach(l.end)) else {
                continue;
            };
            let near = |a: DVec3, b: DVec3| {
                let (dx, dz) = (a.x - b.x, a.z - b.z);
                dx * dx + dz * dz <= l.radius * l.radius
            };
            if !near(sp, l.start) || !near(ep, l.end) {
                continue;
            }
            self.link_steps.entry(sr).or_default().push((k, er, sp, ep));
            if l.bidirectional {
                self.link_steps.entry(er).or_default().push((k, sr, ep, sp));
            }
        }
    }

    /// The steps from polygon `r` to its neighbours.
    pub(crate) fn steps(&self, r: PolyRef, out: &mut Vec<(PolyRef, Via)>) {
        self.steps_with_links(r, out, &[]);
    }

    pub(crate) fn steps_with_links(
        &self,
        r: PolyRef,
        out: &mut Vec<(PolyRef, Via)>,
        allowed: &[usize],
    ) {
        out.clear();
        let Some((tile, p)) = self.poly(r) else {
            return;
        };
        let nv = usize::from(p.count);
        for e in 0..nv {
            if let Edge::Poly(q) = p.edge(e) {
                out.push((
                    PolyRef {
                        tile: r.tile,
                        poly: u32::from(q),
                    },
                    Via::Edge {
                        left: tile.vert_world(p, e),
                        right: tile.vert_world(p, (e + 1) % nv),
                    },
                ));
            }
        }
        if let Some(ext) = self.ext.get(&r.tile).and_then(|e| e.get(r.poly as usize)) {
            for l in ext {
                let e = usize::from(l.edge);
                let (a, b) = (tile.vert_world(p, e), tile.vert_world(p, (e + 1) % nv));
                out.push((
                    l.to,
                    Via::Edge {
                        left: a.lerp(b, l.tmin),
                        right: a.lerp(b, l.tmax),
                    },
                ));
            }
        }
        if let Some(steps) = self.link_steps.get(&r) {
            for &(link, to, from_pos, to_pos) in steps {
                if !self.enabled[link] && !allowed.contains(&link) {
                    continue;
                }
                out.push((
                    to,
                    Via::Link {
                        link,
                        from: from_pos,
                        to: to_pos,
                    },
                ));
            }
        }
    }
}

/// Polygon edges of `tile` on `side`: (polygon, start, end) in world space.
fn portal_edges(tile: &Tile, side: Side) -> Vec<(u32, DVec3, DVec3)> {
    let mut out = Vec::new();
    for (qi, q) in tile.polys.iter().enumerate() {
        let nv = usize::from(q.count);
        for e in 0..nv {
            if q.edge(e) == Edge::Portal(side) {
                out.push((
                    qi as u32,
                    tile.vert_world(q, e),
                    tile.vert_world(q, (e + 1) % nv),
                ));
            }
        }
    }
    out
}
