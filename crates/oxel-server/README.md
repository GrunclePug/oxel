# Headless multiplayer proof

Run each case from the workspace root. No graphics device is required.
During the drive each client has its own disk cache. Both share a process
with the host until the restart. Quinn binds only to `127.0.0.1`.

```sh
cargo run --profile play --locked -p oxel-server
cargo run --profile play --locked -p oxel-server -- --contacts trace.csv
cargo run --profile play --locked -p oxel-server -- --saves
cargo run --profile play --locked -p oxel-server -- --eight
cargo run --profile play --locked -p oxel-server -- --hour
cargo run --profile play --locked -p oxel-server -- --bursts
```

Use a fresh output path for the trace. `--measure` runs bursts and the
synthetic hour. Put `TMPDIR` on the disk being measured. `--saves` writes
a temporary file on the working volume. See the [design](../../docs/server.md)
and the [world store](../oxel-chunks/src/world.rs).

## The connection

[Quinn](../oxel-net/src/transport.rs) carries game messages. The rig pins
a fresh certificate and verifies the first reliable stream against a local
test issuer. Never use these deterministic seat labels as Internet credentials.
Motion uses datagrams. Each reliable message uses a unidirectional stream.
The harness drives the two ends serially, imposing ordering and deadlines
at the application boundary. It measures application bytes including
retries. UDP, QUIC, TLS and ticket overhead are excluded.

The drive and contact cases add half the selected RTT in each direction,
drop every 19th attempt on each link and delay every 11th movement packet
by another 65 ms. A reliable retry costs one extra RTT. All of this happens
after loopback delivery, so these cases measure the game under delayed
inputs and updates. They do not measure QUIC congestion control under loss.

The [tests](src/host.rs) charge three malformed messages and 240 valid
commands against a seat's 120/s allowance. They admit 117 valid commands.
Another seat retains its allowance. A wrong ticket fails admission.
A fetch that mixes the granted root with an old root still on disk
gets zero reply bytes. [Grants](src/join.rs) expand only through links in
authorised objects. The rig limits messages to 1,200 B, queued frames
to 64 per link and each join to 8,192 object reads.

## What a player sees

A pickup drives straight across mud for six simulated seconds. Both sides
step the real vehicle at alternating intervals of 15, 20 and 15 ms.
Every 50 ms the host sends a pose and a numbered publication containing
the changed height rectangles. The driver anchors local displacement and
velocity to the latest received pose. The observer extrapolates for up to
200 ms. Each error is the 3D distance from the host at the same instant.
Input age ends at receipt of the echo. Correction measures the shift in
presented position caused by a new pose. One drive per RTT.

Error and bytes give driver / observer. Counts cover the six seconds of
play. Ruts measure the time from the first 10 mm pair on the host to the
observer seeing them. Age, error and correction are p95.

| RTT ms | Travel m | Ruts ms | Input age ms | Error cm | Correction cm | Up B | Down B |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 30 | 15.44 | 15 | 65 | 0.20 / 0.84 | 0.34 | 2880 / 0 | 335276 / 333740 |
| 80 | 15.28 | 70 | 125 | 0.51 / 1.45 | 0.70 | 2880 / 0 | 324946 / 326756 |
| 150 | 15.28 | 125 | 190 | 1.04 / 2.53 | 1.41 | 2880 / 0 | 317599 / 319127 |

Each client applies every slice to a private copy before switching views.
The host and clients build the same in-memory octree of millimetre heights.
A gap triggers a hash walk from the current live tree. An offline join uses
the durable tree. Live versions and durable versions are independent.
Clean shutdown drains the writer and updates both caches. A fresh process
checks all 6,144 heights against the observer, verifies the final durable
OXCB records are present and requires zero missing objects in both caches.
This covers surface heights. Full simulation restart still needs the state
described below.

## Two players in contact

[Explore the time series](contacts.html) or generate a fresh CSV with
`--contacts`. The CSV has 4,200 position errors over twelve three-second
runs, starting when both poses are available. The last field marks ticks
where the constraint acted, the pickup touched the deck or soil was removed.
Each pair below gives the two players' p95 error in centimetres across the
run, including the approach and release.

| Players in order | 30 ms | 80 ms | 150 ms | Peak at 150 ms |
| --- | ---: | ---: | ---: | ---: |
| Pusher / front pickup | 0.63 / 0.28 | 1.58 / 1.29 | 4.22 / 2.80 | 7.49 / 5.73 |
| Towed pickup / tractor | 0.30 / 0.78 | 1.17 / 1.47 | 2.19 / 3.70 | 3.82 / 7.88 |
| Car / boat | 0.38 / 0.65 | 0.88 / 1.27 | 1.57 / 1.78 | 1.90 / 2.72 |
| Driver / digger | 0.88 / 0.20 | 1.70 / 0.46 | 3.22 / 0.94 | 5.54 / 2.63 |

Restricting the samples to the shaded interaction steps in the plot gives
these p95 errors in centimetres. The pusher's error is more pronounced
during impact. The towed pickup also moves after the rope goes slack.

| Players in order | 30 ms | 80 ms | 150 ms |
| --- | ---: | ---: | ---: |
| Pusher / front pickup | 0.71 / 0.20 | 2.56 / 0.46 | 6.63 / 4.23 |
| Towed pickup / tractor | 0.25 / 1.37 | 0.72 / 1.87 | 0.78 / 5.14 |
| Car / boat | 0.38 / 0.65 | 0.88 / 1.27 | 1.57 / 1.78 |
| Driver / digger | 0.86 / 0.10 | 2.08 / 0.26 | 4.00 / 0.43 |

The [server](src/contacts.rs) runs both vehicles on one mud patch. A straight
bumper and a tension-only rope apply equal and opposite longitudinal impulses.
At 150 ms these acted on 73 and 78 of 180 steps respectively. The pickup
on a flat deck loads the moving landing craft at each contact point, including
the moment. The hull moves in still water. The vehicle follows its acceleration
in deck coordinates. It stayed on deck for 180 steps and travelled 10.27 m.
The digger uses the second seat's tool control to excavate under a wheel
for 46 steps. This is a stationary operator in a second pickup.

Each client advances its own pose against a stand-in from received state.
For digging it estimates loss of one wheel's support from two dated height
samples. For the deck it transports the last relative position with hull
velocity and spin. These are short kinematic predictions, with a flat berth
and straight-line vehicle constraints. They do not cover arbitrary joint
geometry, the edge of a deck, large rotations or full rig rollback.

## When the save falls behind

The tick merges final values or resets by address, quantity and step.
The worker reads the durable parent, prepares one atomic batch and publishes
it once a second when available. Later changes have their own dirty map.
On a failure the host retains the latest values, reports failure at shutdown
and leaves receipt reconciliation to recovery. It never retries blindly.
The [stall test](src/save.rs) holds the worker inside a real sync while
eight players each change one of sixteen bands per simulated second for
an hour. After 28,800 edits the host has shed its replay history. It holds
**65,536 B** of dirty values and **65,536 B** in the frozen snapshot.
The test releases the sync and checks all 128 bands after reopening. These
counts exclude keys, allocator overhead, the simulation and store staging.
Distinct places touched determine the bound.

The warning test sees no warning at 5,000 ms and both players see it at
5,050 ms. A further excavation reaches both of them. The warning clears
after acknowledgement. A separate test preserves the newest edit when an
older save finishes late. A clean stop drains both batches. A power cut
loses changes after the last durable root, possibly the whole stall. Purchases
and transfers between accounts must wait for that durable acknowledgement.

`--saves` drives one mud pickup for 240 steps at 60 Hz. Every third step
also merges eight balanced changes of 512 B and polls the writer. The time
is for physics and that handoff, excluding pacing, network and shutdown.
The [backend](src/sync.rs) sleeps inside every redb `sync_data` call before
syncing the real file. Creation and reopening are outside the delay.
Each run drains, reopens and checks the last value in all 128 bands.

The measurements below used the memory and file backends at `0403860`.
The next chunks change only affected ray queries. These are three full
sets in execution order. Each repeats the four
delays in reverse. Ages use the simulation clock. Step, deadline and
drain times use wall time. The last column includes the final syncs.

| Set | Added ms/sync | Syncs | Step p50 ms | Step p99 ms | Late | Commits before → after stop | Oldest ms | Stop ms |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 0 | 13 | 11.340 | 19.505 | 2/80 | 3 → 4 | 1150 | 161.6 |
| 1 | 50 | 13 | 11.966 | 19.401 | 3/80 | 3 → 4 | 1300 | 497.1 |
| 1 | 200 | 13 | 12.019 | 20.255 | 5/80 | 3 → 4 | 1950 | 879.0 |
| 1 | 1000 | 8 | 12.055 | 17.595 | 4/80 | 0 → 2 | 3950 | 5381.2 |
| 1 | 1000 | 8 | 11.694 | 19.583 | 4/80 | 0 → 2 | 3950 | 5556.6 |
| 1 | 200 | 13 | 13.012 | 47.311 | 40/80 | 3 → 4 | 1900 | 992.6 |
| 1 | 50 | 13 | 11.334 | 17.691 | 3/80 | 3 → 4 | 1450 | 552.6 |
| 1 | 0 | 13 | 11.735 | 17.757 | 3/80 | 3 → 4 | 1050 | 438.6 |
| 2 | 0 | 13 | 13.358 | 22.438 | 20/80 | 3 → 4 | 1550 | 114.5 |
| 2 | 50 | 13 | 14.409 | 20.362 | 29/80 | 3 → 4 | 1300 | 250.7 |
| 2 | 200 | 13 | 14.484 | 21.167 | 25/80 | 3 → 4 | 1850 | 895.1 |
| 2 | 1000 | 8 | 14.899 | 21.753 | 36/80 | 0 → 2 | 3950 | 5723.4 |
| 2 | 1000 | 10 | 27.477 | 175.635 | 80/80 | 1 → 3 | 2950 | 3144.9 |
| 2 | 200 | 13 | 24.745 | 147.038 | 80/80 | 3 → 4 | 1850 | 898.4 |
| 2 | 50 | 13 | 20.131 | 43.984 | 75/80 | 3 → 4 | 1200 | 411.8 |
| 2 | 0 | 13 | 15.409 | 33.505 | 58/80 | 3 → 4 | 1450 | 123.2 |
| 3 | 0 | 13 | 22.720 | 130.823 | 80/80 | 3 → 4 | 1800 | 389.6 |
| 3 | 50 | 13 | 18.810 | 117.479 | 74/80 | 3 → 4 | 1300 | 332.0 |
| 3 | 200 | 13 | 21.636 | 183.745 | 69/80 | 3 → 4 | 1750 | 871.6 |
| 3 | 1000 | 8 | 16.208 | 130.771 | 77/80 | 0 → 2 | 3950 | 5149.4 |
| 3 | 1000 | 10 | 23.647 | 140.151 | 80/80 | 1 → 3 | 3000 | 4650.0 |
| 3 | 200 | 13 | 15.912 | 112.998 | 80/80 | 3 → 4 | 1700 | 1031.3 |
| 3 | 50 | 13 | 15.566 | 193.035 | 80/80 | 3 → 4 | 1600 | 341.6 |
| 3 | 0 | 13 | 11.714 | 51.428 | 24/80 | 3 → 4 | 2100 | 103.4 |

Sync delays are visible at shutdown. The step times also reflect contention.
In set 1, the 47.31 ms tail coincided with a compiler using over five cores.
The VM averaged 67%, 12% and 4% idle across the three sets. Even without
added delay, set 3 missed all 80 deadlines in one run. These measurements
cannot rule out small timing effects. All 24 runs verified every band after
286 syncs with 71.5 s of added delay in total. The blocked-sync test above
isolates whether the step waits for the writer.

The test with a failed sync keeps the newer dirty value, preserves the
last acknowledged version and returns
an error on shutdown. Reopen and compare the store receipt before retrying
a publication with an uncertain outcome.

## Eight drivers

Eight real pickups have separate wheel numbers. In one patch they travel
in parallel lanes 4.5 m apart. In eight active patches the lanes are 1,152 m
apart and the domains advance concurrently. Each seat sends one 8 B input
per 60 Hz step and receives every nearby pose and change at 20 Hz. A shared
view includes eight strips. A separate view includes one. Each client applies
the received records and checks its own view before installing a frame.
No synthetic loss or delay is added in this capacity case.

All frames missed the 50 ms budget in both layouts. In the shared patch,
a single physics step already takes more than a whole frame. Start by
profiling contact and ground work per guest there. Move the serial delivery
and client validation out of the host loop before setting a player limit.
The table gives median / p99 in milliseconds and bytes per seat. All eight
seats had the same rates within each run.

| Set | Patches | Step ms | Publish ms | Frame ms | Over 50 ms | Late | Slices | Up B/s | Down B/s |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 1 | 142.10/195.31 | 104.18/191.24 | 541.33/671.35 | 40/40 | 40 | 1615 | 480 | 289627 |
| 1 | 8 | 50.31/400.01 | 52.28/415.46 | 205.65/1294.03 | 40/40 | 40 | 1568 | 480 | 36534 |
| 1 | 8 | 45.53/113.16 | 56.86/120.17 | 196.31/354.30 | 40/40 | 40 | 1568 | 480 | 36534 |
| 1 | 1 | 138.37/220.94 | 105.19/175.31 | 514.68/744.53 | 40/40 | 40 | 1615 | 480 | 289627 |
| 2 | 1 | 191.25/1197.63 | 144.40/458.65 | 729.64/3469.87 | 40/40 | 40 | 1615 | 480 | 289627 |
| 2 | 8 | 49.31/335.85 | 55.16/238.70 | 199.48/950.49 | 40/40 | 40 | 1568 | 480 | 36534 |
| 2 | 8 | 75.28/353.01 | 56.37/324.63 | 313.68/958.26 | 40/40 | 40 | 1568 | 480 | 36534 |
| 2 | 1 | 133.84/428.02 | 86.99/510.08 | 512.17/1359.85 | 40/40 | 40 | 1615 | 480 | 289627 |

One frame includes three simulation steps plus sampling, encoding, loopback
delivery and validation on all eight clients. Each step includes receiving
eight controls. Publication includes the serial work of the local test
clients. This capacity case hashes each visible set of strips and checks
every slice. It excludes the persistent tree and the save worker. Rates
are application bytes per simulated second. A late frame finishes after
its original 50 ms deadline, including any previous overrun. Each run warms
up for six steps before measuring 120 steps and 40 frames. With 40 samples
the nearest-rank p99 frame is the slowest frame.

The timing cases used the play profile, four ground workers and an
eight-CPU affinity mask on a shared 16-processor Linux VM with ext4.
Each set runs the cases in both orders. In the first set the VM was
99.91% busy during part of the first eight-patch drive, with a compiler
using over 13 cores. Across the two sets CPU idle averaged 43% and 15%.
This limits conclusions about the slowest steps. Even the lowest median
step, 45.53 ms, exceeds the 16.67 ms budget for 60 Hz. These measurements
cannot establish capacity on a dedicated game server.

## Two players digging

Eight cubes each contain a coarse band and a finer suffix. A player opens
the coarse view, closes the cache and then requests only the eight finer
bands (3,444 B down in one round trip). That player leaves again.
Two digs move 5 kg across a boundary.
The returning player requests two changed bands (262 B up and 1,798 B
down). A fresh player needs 16 bands (1,030 B up and 7,230 B down).

Both players then dig at the same cell against the same parent. The server
checks the two seats, merges the signed transfers of 3,000 and 2,000 g and
publishes both cubes together. After reopening, the pit holds 10,000 g
and the pile 30,000 g. The tests also reject a missing credit, stale
versions, retries, insufficient stock and a wrong advertised root.

The separate live transaction case starts with the same root in RAM and on
disk. Four simultaneous pairs of shovels move 20 kg in four live frames.
With 50 ms added to each real sync, two durable batches suffice. After drain
and reopen the root matches the live tree, with 0 g and 40,000 g.

## Return after an hour

The synthetic world starts with 1,024 distinct 512 B bands. Each of eight
players moves one unit a second among 16 adjacent cubes in a separate area.
One publication per simulated second gives 3,600 commits, 28,800 edits
and 128 changed cubes. This measures storage and joining at that edit rate.
There are no vehicle physics steps in this workload. The hour and burst
measurements used tree-only commits with `oxel-chunks` at `cca56a1`. The
server uses `prepare_live` to keep the slices belonging to a durable height
commit. Live updates can advance several frames between saves.

Two offline caches close before play. After the hour the server removes
the original root, keeps the last ten seconds and one root per minute,
then closes and reopens a checkpoint. All 1,024 bands must match after
each join. The host sends one 76 B advertisement followed by replies to
requests for missing hashes. The client batches siblings in each wave.

| Client | Levels per reply | Bands | Bytes up | Bytes down | Waves | At 100 ms RTT |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Returning | 1 | 128 | 13,076 | 109,398 | 13 | 1,300 ms |
| Returning | 4 | 128 | 4,903 | 122,774 | 4 | 400 ms |
| Fresh | 4 | 1,024 | 37,186 | 845,846 | 4 | 400 ms |

The times model 50 ms each way after the advertisement, without a bandwidth
limit, loss or disk delay. Deeper replies can repeat tree metadata. They
never speculate on value bands. The complete working set fits in a single
import in this proof. Large worlds will need bounded batches and explicit
coverage for the regions a player can see.

The writer prepared 46,893,600 B before deduplication. The database file
grew from 2,232,320 to 142,610,432 B. Retaining 69 roots freed 263,209
objects for reuse. The file stayed at its high-water mark after close.

## Can every publication wait for disk?

**This disk missed the target.** The rig schedules a deadline every 50 ms.
It processes one batch at a time, waiting for all eight readers before
starting the next. Each changes one 512 B band per cube. After five
warmups, 100 samples include building and hashing the tree, checking
stock totals, writing the objects and head,
syncing and waking eight readers. Each reader verifies one changed band.
The deadline includes any accumulated backlog. The table gives one monitored
run on a shared 16-processor Linux VM with ext4. CPU idle stayed at or above
65%. Times are wall milliseconds, median / p95 within each column.

| Cubes | Prepare | Publish and sync | Wake and read | Total | Late |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 10 | 0.17 / 0.30 | 32.56 / 82.17 | 0.26 / 0.47 | 32.91 / 82.65 | 56/100 |
| 100 | 1.22 / 1.93 | 75.98 / 209.30 | 0.25 / 0.47 | 77.45 / 210.93 | 100/100 |
| 1,000 | 14.14 / 22.96 | 182.98 / 363.51 | 0.29 / 0.53 | 198.55 / 379.93 | 100/100 |

The disk was variable. In an earlier run median totals were 251, 251 and
333 ms. The writer was sampled in `jbd2_log_wait_commit`, waiting for the
filesystem journal. These are observations on one worker. Only this older
stress case waits for each durable commit before starting the next one.

## What an exact restart needs

Take a coherent cut after a fixed solver step. Stop mutating those pages,
then encode on the worker. Use a versioned little-endian row format and
preserve floating-point bits for solver state. Name shared assets by a
stable build or content ID. Load all entities before resolving links.
Test by saving mid-contact, advancing for another 120 ticks and comparing
each resumed tick with the uninterrupted run, including amounts by material.

| Owner and source | State to keep and gap |
| --- | --- |
| [Ground](../oxel-ground/src/tick.rs) | `Domain`, `Land` and `GroundCell` need the chart and origin, tile addresses, refinement and active masks, terrain rows, substrate, asphalt, plants, snow drift, thrown material, contacts, weather, forcing and solver clocks. `Land::keep` and `Held::keep` panic. The private [archive](../oxel-ground/src/archive.rs) quantises settled cells and omits active lanes. |
| [Soil](../oxel-soil/src/lib.rs) | `Layer` carries bed, four mineral stocks, velocity, travel, moisture, compaction, passes, rut and confinement. Reconstruct `Profile` from the same pore, front, frost, table, load and rock inputs. [Snow](../oxel-soil/src/snow.rs) needs bed, depth, ice equivalent, liquid, temperature, velocity, pressing, bonds and grain. Preserve the age clock in the owner column. Public values lack a versioned exact codec. |
| [Hydro](../oxel-hydro/src/column.rs) | `Column` owns pore water, soak, front, damp, snow age and state, stress, compaction, roughness, present and previous displacement and incident level. `Cell<16>` holds bed, depth, both speeds, air, three optical channels and twelve mineral loads. Only the last twelve count as transported soil. Store duplicated bed and mineral stocks once. [Flow](../oxel-hydro/src/flow/chunk.rs) also needs active rows, deferred face transfers, cargo, body occupancy, relief, swell, step limits, time and agenda. Loading cargo alone misses pending flux. |
| [Vehicle](../oxel-vehicle/src/rigid/mod.rs) | `Vehicle` needs build and contact IDs, origin, transform, twist, brake and rider state, all wheel, suspension, slip, cargo and tread state. [Power](../oxel-vehicle/src/rigid/power.rs) hides low range, wet timer, pull and previous wheel speed. Save these with engine, gearing, controller and air. A pose cannot resume wheel contact. |
| [Boat](../oxel-boat/src/craft.rs) | `Boat` and `Vessel` need origin, motion, mass and load, engine and shaft state, propeller wakes, waves, accumulated impulses, fuel, trim and sleep. The pose omits internal hull and drive state. |
| [Walker](../oxel-walker/src/person.rs) | `Person` needs build, intent, origin, hip and velocity, feet and supports, gait phase, jump and fall timers, stamina, wind, swimming, carried velocity, prints and grasps. The public pose omits private gait state and contact history. |
| [Lab](../../games/lab/src/craft/person.rs) | `Walk` owns the person, hands, ordered floor references and placement counter. A foot uses the floor index. Rebuild that order and resolve stable deck, hand, joint and seat identities after loading the entities. |

The host must bind these rows to one tick and durable root with the clock,
generator, input acknowledgements, entity allocator and schema. Rebuild
derived caches from those rows. Do not count the same mass twice when
material moves from ground to tyre or bucket. The proof currently persists
the sampled heights and the separate integer transfer fixture.
