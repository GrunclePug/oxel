# Legacy grounding retirement

Conventional grounding uses support probes without planner history or detail
scheduling. Retired planners, policy and motion adapters remain in physics test
support. Stairs retain their independent certificate and saved history. Numeric
support modes 0, 1 and 2 still deserialize into the current support modes.

`games/demo/tests/legacy_motion.rs` compares all 110,250 motion coefficients
bit for bit and evaluates 6,125 domain positions, including boundary cases.
The preserved original sole emitter retains its 2,631,231-byte length and
FNV-1a fingerprint `7379498428610215856`. These pins cover the original emitter.

`games/demo/tests/body_tables.rs` compares the complete baseline STAIRS
declaration, normalizing only the motion static name. Seven scaled skeletons
and their authored translations are checked against the preserved sole emitter
and stair baker, including clip indices, rest, frames and crossfades. Every pair of
scaled bodies must have different sole samples and reach geometry. The combined
source is compiled as Rust metadata.

The shared stair motion table is emitted once at the generated root. Measured
source sizes in bytes for the demo asset set are:

| Bodies | Before | After | Reduction |
| --- | ---: | ---: | ---: |
| One | 3,483,642 | 3,483,642 | 0 |
| Seven | 24,418,815 | 11,230,345 | 13,188,470 |

The shared declaration occupies 2,198,097 bytes; each module import grows by
16 bytes. Only declaration placement changes. Original per-table fingerprints
and the complete stair payload remain pinned.

Save fixtures in `games/demo/tests/fixtures/legacy-grounding` come from the
pre-retirement runtime at `958b76c`. Its serializer writes the old schema;
uninterrupted continuation supplies reference snapshots and world dumps.
`stairs.rs` loads three numeric modes at tick 239 with nonempty retired
histories, transition elapsed 4 and active stair certificates, comparing ticks
240–250. Only retired planner/detail values are removed from reference dumps.
Current-format stair coverage reloads at ticks 239, 247, 299 and 305 and compares
contacts, dumps and complete saves through tick 330.

`legacy_conventional.rs` loads an old yard save at tick 100 with numeric mode 1
and transition elapsed 4, and an old gallery save at tick 20. Each compares ten
subsequent snapshots and dumps with baseline outputs, and complete current saves
with repeated reloads. The yard capture places the body at the edge of the
fallen column before walking; the old typed walker sets the transition and mode
before serialization. Provenance is recorded beside the fixtures. These runs
exercise the conventional probe path absent from stairs. The first yard tick
retains mode 1, the authored markers and the transition clock advancing to 5.

Focused verification: body tables passed 2 tests; legacy motion passed 3 tests.
Workspace `make lint` and explicit `make test` passed on the final WP-0114 tree
with Rust/Cargo 1.100. The test run includes all workspace targets and doc tests;
goldens and legacy continuation checks passed. WPO verification also passed
format checking and scoped Clippy with warnings denied.
