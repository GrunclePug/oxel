# One place, several formats

## 1. What a simulation owns

A cube has an address even when nothing is stored there. Use `Address::flat(level, [i,j,h])` on a signed lattice. The first two indices run across the ground and h goes up. Subtract integer origins before converting to metres. Octant bits 0, 1 and 2 select the upper halves of i, j and h. An absent cube costs no job, allocation or index entry. Evaluate the generator at the requested coordinates, returning one `Contents::Uniform` value for solid or empty space.

`Address::planet(face, level, [i,j,h])` uses the six frames and equal angles of planet's sphere. For n = 2^level, the inner radius is R(1+h/n). At h = −n there is no further down. Above h = 0 the same grid carries air. These are topological cubes. Tangential widths shrink with radius. Choose a parent level at R/2, R/4 and each further halving where parent boundaries align, stopping at level zero. This halves the count per face axis and doubles radial spacing. Planet supplies physical areas, volumes and gravity. `neighbour` gives the reverse side and quarter turns for horizontal vectors. Balance adjacent levels to differ by at most one. Use `touching_children` for the four fine faces covering one coarse face.

**Register every adjacent pair.** The law implements `Formats` with its own coarse and fine types, residual detail and totals in common units. `Pair::register` runs down and up on a fixture and rejects changed totals or changed fine state. Keep any rut, overhang or torn cloud the coarse law cannot represent in the residual. Include it in the totals once. The [proof](tests/simulation.rs) uses four columns, eight voxels and a sparse list of upper voxels. Ground can stay in columns until digging creates a second surface. Preserve the volume while the tunnel exists. Soil needs a support and collapse rule, hydro needs connected cavities and wetted face areas.

**Own each exchange once.** Integrate over the open systems `Border` span using actual subface area. Intersect tangential cell intervals for unequal sampling steps. Rotate into a common frame, then call `exchange` for each overlap. Sum those transfers on the coarse side. Both signed ledgers change together, even for a sleeping peer. Include mass by material, heat and relevant momentum. Apply a sleeping law over the elapsed `Span` once. `Snapshot::catch_up` rejects a changed address, version or reversed time. An edit outside the catch-up law invalidates outstanding work. The proof has zero error under unequal steps and delayed completion. Each real law must set its own error bound.

**Schedule on changes of interest, contact and activity.** Pass `Settings` to the host. Scene overrides world, then game. One row switches streaming off, with no pool or pass. A half-open `Place` box can replace the table and pin a minimum tier. Last match wins. Each row has three radii in metres, three sampling steps and limits for time and bytes. The finest demand from any observer or awake law wins. Keep the old tier through the margin. Velocity sweeps ahead only to preload.

Reserve live and in-flight bytes first. `Loader::try_schedule` charges the remaining budget only on acceptance. Workers fill exclusive pages. `poll` returns the same allocation in arbitrary order. Publish matching results by address at a simulation boundary. Keep a coarse answer under every contact and report `late` while waiting. Return the page after its last consumer or GPU fence. Create and join workers off the tick.

## 2. What crosses a boundary

**One array per quantity.** A `Slice` names a half-open box and three positive steps. `Layout` orders each sample once, starting with all block origins, then the additional children at each halving in Morton order. A whole aligned power-of-two request reads a contiguous prefix. `between` appends just the extra bytes at the same version. Other boxes return i-fastest rows. A one-layer extent selects columns. `Layout::slice` accepts a seekable source plus sparse replacements. With the `disk` feature, use `store.field(root, address, quantity, layout).slice(...)`. Only intersected bands are opened. For all quantities at one address, `read_prefix(root, address, step)` reads only that step and wider bands in a single transaction. Finer objects can be absent from a partial cache. Hash a bounded band, fill the final output directly and discard it on error. For amounts, add checked offsets to generated samples. A referenced but missing object needs fetching.

A renderer sends `Feedback` with address, brick, projected pixels and known version. Choose the coarsest covering level with at most one pixel per texel. While waiting, use a ready ancestor. `Upload` borrows the decoded array in the law's layout and names its actual source. Map (address, brick) to atlas slot and version. Invalidate old slots on reset. Pixels decide drawing and local effects only.

**One version per world.** Zero is generated. A `Commit` names the parent root and new root. BLAKE3 names each canonical OXO object. The root binds world, seed, generator version, quantity rules and a sparse octree per chart and level. A cube links disjoint bands by quantity and step. `Edit` replaces one band's complete state or removes it. Additive bands contain little-endian i64 offsets from generated amounts. For each such quantity, the sum of all offsets changed since the parent must equal signed named `Supply` entries in i128. Check both sides of a crossing in one commit. The server validates rights, physical bounds, codecs and the result of Add, Replace, Minimum or Maximum.

`WorldStore::prepare` builds changed paths. `publish` rechecks the parent and writes objects, changed bands, sources and head in one redb transaction. `commit` does both. `prepare_live` also takes the server's validated OXCB records for that step. The store checks their common base, time, schema and cube/quantity coverage. The law checks that their slices produce the edited values. `live` returns the very same bytes for distribution. Stage the complete frame against its parent before installing it. An empty record resets a whole cube. Publish all headers to `Changes` together.

OXCB v1 is little endian. Its 84-byte header holds magic, major, minor, face (255 for flat), level, three i128 indices, world u64, generator u32, version u64 and systems time i64. Sorted unique bricks hold quantity u16, codec u16, index u32, length u32 and payload. DIFF holds prior version u64, rule u8, start/end/step triples of u32 and values. CRC32 ends the record. Bound and authenticate frames outside the codec. Preserve unknown minor additions verbatim or stay read-only. A new major requires migration.

### Saving during play

The lab and host use `WORLD_FILE_VERSION = 2`. Key 0 of the redb
`oxel-world` table holds a little-endian u32 version and the 32-byte digest
of the generated root. It binds the world, seed, generator and ordered
quantity rules even after collecting old commits. The earlier unmarked
files, a new version or a different generator fail a strict open. This
change leaves OXO objects, OXCB frames and commit records untouched.

For a local slot, `open_slot` holds a stable path lock and probes the file
read-only. If the last writer crashed, a private overlay lets redb recover
enough to check identity before making any repair on disk. A replacement
is initialized beside the slot, then installed after securing a unique
`.previous-N` link to the old file. Busy slots and I/O failures are errors.
The volume must support hard links for backups. For an explicit fresh
start, close the world before calling `put_aside_store`. The ceiling applies
to the active file, including free pages and temporary space for commits.
Read the current cube through `read_head_cube` to keep head lookup and
data in one transaction across collection.

With the `disk` feature, `WorldStore::memory(world, seed, generator, schema)` runs the live tree entirely in RAM. It checks the same balances and produces the same roots as a file. Its commits last only for this session. Use a separate file-backed `Writer` for durable acknowledgements. Tests can pass a redb backend with delayed or failing syncs to `WorldStore::open_with_backend(backend, world, seed, generator, schema)`.

Play never pauses for disk. The host keeps one merged dirty state per band touched since the last durable commit. Submit a pooled snapshot to `Writer` at most once a second initially. On a durable acknowledgement, clear only the changes that snapshot covered. Keep newer edits to the same band.

When save lag exceeds five seconds, notify the host so it can warn players and keep play running. Under memory pressure, thin retained history first. Only purchases and account transfers that require durability wait for confirmation.

After I/O errors close off-tick, reopen and compare the prepared receipt at that version before retrying. On suspected damage use `open_checked` on a copy and restore from a verified backup or authority. A stalled or full disk cannot guarantee a save deadline.

Read `at(version)` and pin its root across requests. On a gap, `walk` skips equal subtrees. For one subscription call `changes(old_root, new_root, low, high, visit)` with inclusive cube corners on one face and level. Split a seam into one box per face. Each `BandChange` gives the address, band and old and new values-object digests. An absent new digest resets the band to generated. Fetch only missing objects with `object(id)`. Pin both roots through delivery and discard a partial list on error. For a moving window, compare newly covered space against the generated root. Clients can `import_many` verified objects and `adopt` an authenticated root with partial coverage. Keep ten seconds of roots, one per minute for an hour, active readers and named saves. Between import batches, `collect` retains the head and supplied pins. Parent links alone do not retain history.

See [measurements, sources and migration](MEASUREMENTS.md) and [ray queries, storage costs and the graphics probe](RAYS.md).
