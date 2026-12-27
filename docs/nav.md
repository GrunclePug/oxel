# Navigation meshes

`oxel-nav` turns a level's walkable geometry into a tiled navigation mesh
for one kind of character, and finds paths along it. It knows nothing of
physics or rendering: it takes triangles with area marks and returns
tiles of convex polygons.

## Use

Pathfinding needs only `oxel-nav`. Enable its `doors` feature to synchronize
links with `oxel-world` doors. For an NPC that walks a route, enable
`movement` on `oxel-npc` and call `oxel_npc::movement::step`. This adds
the walker, Rapier collisions and door support. For a creature, pass the
radius and height from `CreatureEnvelope::clearance()` to
`Config::for_creature(radius, height)`.

```rust
use oxel_nav::{Area, Config, Filter, Geometry, NavMesh, OffMeshLink, build_tile};

let cfg = Config::default();
let mut geometry = Geometry::new();
geometry.add_mesh(&verts, &indices, Area::WALK); // f64 world positions
geometry.add_mesh(&pond_verts, &pond_indices, Area::WATER);

let mut mesh = NavMesh::new(&cfg);
let prepared = geometry.prepare();
for coord in geometry.tiles(&cfg) {
    mesh.add_tile(build_tile(&prepared.tile_input(coord, &cfg), &cfg)?);
}
mesh.add_link(OffMeshLink { start, end, radius: 0.5, bidirectional: true, area: Area::GAME, id: 7 });

let path = mesh.path(from, to, &Filter::walking()).expect("both ends near the mesh");
for w in &path.waypoints { /* w.pos, w.kind: Start, Corner, LinkStart(id), LinkEnd(id), End */ }
```

When geometry changes, build again every tile whose area plus border
(`border_cells`, about 1 m by default) the change reaches, and `add_tile`
each: the old tile is replaced, its neighbours are reconnected to it, and
their bytes don't change. A change more than the border from a tile's
edges needs only that one tile; a change near an edge also changes the
neighbour's erosion, so the neighbour must be rebuilt too.
`Geometry::tiles` on a geometry holding just the changed triangles lists
the tiles to rebuild.

For repeated baking, `Geometry::prepare` classifies once and builds a spatial
index. Its borrowed view prevents edits to the source until it is dropped;
prepare again after changing geometry. Selection visits spatially overlapping
nodes and remaps only candidate vertices, preserving source triangle order.
The convenience `Geometry::tile_input` still checks public vectors exactly on
each request and scans the source. Use the prepared view for large worlds.

## Input

* **Triangles** in world space with f64 positions. `Geometry::tile_input`
  takes the triangles reaching a tile and its border and converts them to
  f32 relative to the tile's corner, so precision is the same everywhere
  in a large world.
* **Areas** per triangle: `Area::NONE` (0) is solid and never walkable,
  `Area::WALK` (1) is ground, `Area::WATER` (2) is a water surface, and
  `Area::GAME` (3) to `Area::MAX` (63) are classes a game names itself
  (road, mud, a ladder link). Where two surfaces lie within one step in a
  cell, the larger area wins, so a water surface just above a river bed
  marks the cell as water.
* **Closed solids.** Exact-position welded boundaries are recovered before
  tile selection by matching opposite directed half-edges into closed shells.
  Shells require bit-identical shared positions, matching edges without
  T-junctions, and nonzero-area triangles. Invalid boundaries may recover no
  shell, leaving the interior walkable. Classification is cached per geometry;
  additions and direct edits to its public vectors invalidate the cached result
  on the next tile request. Validation compares the source data exactly and
  retains a copy of it; tile selection still scans the input triangles.
  Candidate partners follow signed angular order around the edge, with
  canonical vertex coordinates breaking ties. Backtracking rejects incomplete
  boundaries and nonpositive enclosed volume, including coincident sheets.
  Exact same-facing triangles count once; alternate triangulations may supply
  a shell boundary but unused sheets contribute no crossings. Attached open
  terrain and decks therefore retain surface coverage without opening a shell.
  Only recovered boundaries contribute signed column-centre crossings:
  downward entries and upward exits use the same symmetric normal test.
  Positive occupancy fills gaps between conservative surface spans; overlapping
  shells retain their occupied union. Crossings precede height clipping, so
  a slab extending below the bake range remains solid.
* Triangles steeper than `max_slope_deg` are solid but not walkable.

Terrain chunks from `oxel-landscape` become a grid of two triangles per
sample square, plus a water quad at the water level over every wet
square, as the `evidence` test in `crates/oxel-nav/src/evidence.rs` does.

## Parameters

`Config` holds the character and voxel sizes. All tiles of one mesh must
be built with the same config.

| Field | Default | Meaning |
|-------|---------|---------|
| `tile_size` | 64 m | Tile side: one chunk. A whole number of cells. |
| `cell_size` | 0.2 m | Voxel width and depth. Smaller resolves narrower gaps and costs more. Keep it at most half the radius: at 0.25 m a 1.4 m door with a 0.4 m radius erodes shut. |
| `cell_height` | 0.1 m | Voxel height. Steps and clearances are measured in it. |
| `min_height`, `max_height` | -1000 m, 5000 m | Height range the heightfield covers. |
| `radius` | 0.4 m | Character radius. The mesh keeps this far from walls and drops, rounded up to whole cells (2 cells by default). |
| `height` | 1.8 m | Character height: the headroom a span needs; lower ceilings (a 2.2 m lintel is fine) are not walkable. |
| `climb` | 0.4 m | Highest step the character climbs; deeper drops are ledges. |
| `max_slope_deg` | 45 | Steepest walkable slope. |
| `min_region_cells` | 16 | Islands smaller than this are dropped (tables, wall tops), unless they reach the tile's border. |
| `edge_max_error` | 0.6 cells | How far a simplified outline may stray from the voxel outline. |
| `edge_max_len` | 12 m | Wall edges longer than this are split, which keeps polygons from becoming long slivers. |
| `detail_sample_dist` | 1.5 m | Spacing of height samples inside polygons; 0 uses edges only. |
| `detail_max_error` | 0.1 m | Samples further than this from the detail surface are added to it. |

Each tile also voxelizes a border of `radius_cells + 3` cells of its
neighbours' geometry, so erosion and ledges at its edges match theirs.

## Tiles and links

A tile (`tile.rs`) holds its polygons, vertices relative to its corner,
and its detail mesh, and is never changed after it is built: connections
across tile edges are stored beside the tiles in the `NavMesh`. Two
polygons connect across a tile edge where their portal edges overlap
along it, within one step in height. Adding, replacing or removing a tile
recomputes the connections of that tile and its four neighbours only.

An `OffMeshLink` joins two points the mesh doesn't (a ladder, a jump
down). Each end attaches to the nearest polygon within the link's radius,
preferring dry ground to water so walkers can use links near a shore;
a one-way link only goes from start to end. Paths that take a link get
`LinkStart(id)` and `LinkEnd(id)` waypoints, so the character can play the
right move between them. Links are re-attached whenever tiles change.

## Queries

`Filter` decides which areas a query may use and what each costs per
metre: `Filter::walking()` excludes water, `Filter::all()` allows it, and
`with_cost` makes, say, mud cost 3 per metre.

* **`nearest(pos, extents, filter)`**: the closest point on any polygon
  within a box around `pos`.
* **`find_path`**: A* over polygons. A step's cost is the distance between
  edge midpoints times the area's cost; ties are broken by polygon
  reference, so the same query always gives the same corridor. When the
  goal can't be reached the corridor ends at the polygon nearest to it and
  `complete` is false.
* **`straight_path`**: the funnel algorithm (string pulling) over the
  corridor's portals, broken at off-mesh links.
* **`path(start, end, filter)`**: `nearest` for both ends, then the two
  above.
* **`raycast`**: walks the mesh in a straight line and reports where it
  leaves the walkable area, with the wall's normal.
* **`random_point`** and **`random_point_around`**: a point weighted by
  polygon area, anywhere or among the polygons reachable within a radius,
  drawn from a seeded `oxel_core::Rng`. As in Detour, the radius limits
  which polygons are visited, not the point: a large polygon at the
  circle's edge can give a point outside it.
