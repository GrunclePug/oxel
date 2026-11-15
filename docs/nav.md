# Navigation meshes

`oxel-nav` turns a level's walkable geometry into a tiled navigation mesh
for one kind of character, and finds paths along it. It knows nothing of
physics or rendering: it takes triangles with area marks and returns
tiles of convex polygons.

## Use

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

Terrain chunks from `oxel-terrain` become a grid of two triangles per
sample square, plus a water quad at the water level over every wet
square, as the `evidence` test in `crates/oxel-nav/src/evidence.rs` does.

## Parameters

`Config` holds the character and voxel sizes. All tiles of one mesh must
be built with the same config.

| Field | Default | Meaning |
|-------|---------|---------|
| `tile_size` | 64 m | Tile side: one chunk (SPEC section 4). A whole number of cells. |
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

## Method

The Recast method, step by step (`crates/oxel-nav/src`):

1. **Heightfield** (`heightfield.rs`). Each triangle is clipped into the
   cells it covers, and each cell keeps a sorted list of solid spans. A
   span's top is walkable when its triangle is flat enough; spans that
   touch merge, and the larger area wins within one step of the top. Then
   closed-shell occupancy (after opposite half-edge matching and
   rejection of open or zero-volume boundaries) fills the gaps, independently of open surface
   coverage. Crossings retain exact heights, shared diagonals count once,
   and exits precede entries at equal heights. Three filters run: low unwalkable spans just
   above walkable ones become walkable (kerbs), spans next to a drop
   deeper than a step become unwalkable (ledges), and spans without
   headroom become unwalkable.
2. **Compact heightfield and erosion** (`compact.rs`). The open space
   above each walkable span becomes a node with links to the four
   neighbours it can step to. A chamfer distance transform erodes the
   walkable area by the radius. Erosion works against unwalkable space
   only: the border between two walkable areas (floor and a pool's water
   surface within one step) is not eroded, so a path that excludes water
   may run along the water's edge with the character's body over it.
3. **Regions.** Monotone partitioning sweeps the rows and gives each run of
   spans a region, merging with the row before when the overlap is
   unambiguous. Connected regions smaller than `min_region_cells` are
   dropped, unless they reach the tile's border (an island across a tile
   edge may continue in the neighbour).
   Spans in the tile's border get a border region and produce no
   polygons.
4. **Contours** (`contour.rs`). Each region's outline is traced around its
   cells, simplified to within `edge_max_error`, and long wall edges are
   split. Vertices keep their cell coordinates, so tiles agree on shared
   edges.
5. **Polygons** (`polymesh.rs`). Contours are triangulated by ear clipping,
   vertices are welded, and triangles are merged into convex polygons of up
   to 6 vertices. Edges on the tile's boundary are marked as portals to
   the neighbour on that side.
6. **Detail mesh** (`detail.rs`). Each polygon gets sample points along
   its edges and on a grid inside it, at the heightfield's height, and a
   Delaunay triangulation with points added greedily where the surface
   strays more than `detail_max_error`. Queries read heights from it.

The steps follow Recast; one difference is that contours keep the
vertices on a tile's border edge, so neighbouring tiles' portal edges can
be matched without moving vertices.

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

## Determinism

The same geometry and config give the same tile bytes on every machine:
collections are `Vec` and `BTreeMap` walked in a fixed order, polygon and
vertex order follow the cell order, arithmetic is plain f32 and f64 with
`libm` for the one cosine, and nothing reads the clock. `Tile::to_bytes`
serializes a tile and `Tile::hash` hashes it (FNV-1a); a test pins the hash
of the test level's four tiles.

## Images and timings

`cargo test --release -p oxel-nav -- --ignored --nocapture evidence`
writes these images and prints the timings. Each image is a plan view:
input surfaces in grey (shaded by height), steep surfaces red, water blue;
navmesh polygons tinted green (walkable) or cyan (water), wall edges dark,
inner edges light, tile edges magenta; paths yellow with red waypoints.

* `docs/nav/level.png`: the test level across the corner of four tiles:
  two rooms joined by a 1.4 m doorway, a pillar, a pool, stairs up to a
  3 m platform and a 50 degree ramp. The path from the west room to the
  platform goes round the pillar, through the doorway, round the pool and
  up the stairs.
* `docs/nav/level-rebuilt.png`: the same after a crate is added in tile
  (1, 1) and only that tile is rebuilt, with a ladder link up the
  platform's side; one path walks round the crate, one takes the ladder.
* `docs/nav/town.png` and `docs/nav/town-tile.png`: a generated town of
  5 by 5 tiles, houses with doorways, inner walls and crates, and a path
  through its streets across four tiles.
* `docs/nav/terrain.png`: a terrain tile of the small test world with a
  river, and paths to random points around one spot.

Release timings on the shared build machine use one bake thread. Reproduce
the evidence with:

```sh
cargo test --release -p oxel-nav --lib evidence::evidence -- --ignored --nocapture
cargo test --release -p oxel-nav stage_profile -- --ignored --nocapture
```

Sequential paired evidence runs compare pre-WP-0084 `df276b4` with the current
code, using the same configuration, seed and 25 town coordinates. Current
whole-town times include cold classification, source validation and selection.
Load averages were read immediately after each pair:

| Baseline (ms) | Current (ms) | Current / baseline | Load (1 / 5 / 15 minutes) |
|--------------:|-------------:|-------------------:|--------------------------|
| 761.825 | 774.246 | 1.0163 | 54.53 / 39.66 / 27.98 |
| 858.545 | 822.116 | 0.9576 | 51.85 / 39.35 / 27.94 |

Both ratios meet the 1.10 threshold. The last run measured tile (2, 2),
1630 input triangles and 477 polygons, at 29.111 / 31.210 ms minimum / median.
The 10378-triangle terrain tile produced 300 polygons in 72.066 / 72.853 ms.
The town route remains 367.1 m through 74 polygons and 26 waypoints; path
queries took 0.819 / 1.077 ms minimum / median.

Test-only stage timers account for 888.649 ms of an 888.975 ms complete town
bake. Nested topology subphases are excluded from the stage sum:

| Stage | Milliseconds |
|-------|-------------:|
| Cold snapshot and topology | 39.563 |
| Warm source validation / selection | 16.051 / 6.393 |
| Surface rasterization | 231.035 |
| Crossing generation / fill | 51.995 / 24.322 |
| Filtering | 142.529 |
| Compact field, erosion and regions | 223.155 |
| Contours, polygons and detail | 106.100 |
| Initialization / assembly / scratch destruction | 4.192 / 1.136 / 42.178 |

Cold topology splits into welding and canonical faces (8.049 ms), sorted
edge indexing (7.409 ms), opposite-edge resolution and unsupported propagation
(12.133 ms), and shell recovery (10.939 ms). Following measured costs,
opposite-edge slices replace repeated tree lookups, crossings above the last
queried gap are omitted, and horizontal triangle interiors bypass polygon
clipping. Boundary cells retain conservative clipping; a reference test compares
all spans against the full clipping path.

For a fixed terrain tile (0, 0), soups of side 66, 128 and 256 m already
cover its positive padded extent through 65.2 m. Growing them adds only distant
geometry. `scaling_padded_tile_input_is_identical` asserts exact equality of the
selected input, including vertices, triangles and closed-face flags. One release
run of `evidence::scaling_timings` measured:

| World triangles | Cold preparation (ms) | Warm selection (ms) | Complete warm bake (ms) |
|----------------:|----------------------:|--------------------:|------------------------:|
| 8712 | 6.046 | 0.809 | 18.992 |
| 32768 | 21.287 | 0.774 | 18.025 |
| 131072 | 108.224 | 0.777 | 18.040 |

Preparation includes classification and the spatial index and grows with the
world. Warm selection visits overlapping tree nodes and remaps local vertices;
it performs no full-source validation or culling scan. Values are medians of
3 preparations and 31 selections/bakes per row. Bake minima were 17.662 / 16.956 /
17.234 ms; the medians show no rise with distant geometry beyond measurement
noise. Linux load averages (1/5/15 minutes) were 19.70 / 8.85 / 4.06 both
before and after this run. Cold preparation is paid once.
Use `Geometry::prepare` for repeated large-world baking;
the convenience `Geometry::tile_input` still compares the complete source exactly
and scans it, so its warm cost grows with world size.
