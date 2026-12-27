# A server, a driver and an observer

Run from the workspace root. These commands create temporary worlds, use
only UDP on `127.0.0.1` and require no window or graphics card. Both clients
and the server share a process until the restart. Each owns a separate
database. The restart launches a fresh copy of the executable.

```sh
cargo run --profile play --locked -p oxel-server
cargo run --profile play --locked -p oxel-server -- --hour
cargo run --profile play --locked -p oxel-server -- --bursts
```

`--measure` runs the last two workloads, bursts first. Use a writable working
directory and put `TMPDIR` on the disk being measured. The following examples
use the play profile and the [shared world store](../oxel-chunks/src/world.rs).
See [the design](../../docs/server.md) for the intended game integration.

## What a player sees

A pickup drives straight across mud for six simulated seconds. Both sides
step the real rig at alternating intervals of 15, 20 and 15 ms. The host
sends poses at 20 Hz and changed height rectangles at 10 Hz. Each datagram
crosses a socket before the rig applies delay and drops every 19th packet per
direction and stream. The ordered terrain stream charges one extra round
trip for retransmission and holds later records behind a gap. Poses and
controls expire. Times below use the simulation clock, excluding disk stalls.

| RTT | First two ruts seen after | Input age p95 | Driver / observer error p95 | Correction p95 | Driver / observer bytes down in 6 s |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 30 ms | 15 ms | 65 ms | 0.15 / 0.49 cm | 0.31 cm | 185,932 / 184,834 |
| 80 ms | 40 ms | 125 ms | 0.47 / 1.34 cm | 0.70 cm | 182,409 / 183,353 |
| 150 ms | 225 ms | 190 ms | 0.95 / 8.08 cm | 1.27 cm | 177,559 / 179,215 |

One drive per delay. The driver sent 2,880 B each time. Counts include
dropped attempts and terrain retries, excluding UDP/IP headers and the
leave handshake. Input age runs from sampling to receipt of the echo.
Position error is the 3D distance to the host at the same instant.
Correction is the change in presented position caused by a new pose.
The driver anchors local displacement and velocity to received snapshots.
The observer extrapolates for up to 100 ms. This checks straight driving.
Rig rewind, contact replay, towing and collisions remain untested.

Each client stages a whole publication and verifies the resulting root
before switching. After both leave, the new server builds a ground domain
from the saved strip. It samples all 6,144 heights again and compares them
with the observer's bytes across the process boundary. The server and both
client disks must also contain the same OXCB records for the last commit,
regardless of delivery order. The deepest ruts here were 60–68 mm deep.
The saved surface has millimetre precision. Soil layers, pore water and
the rig itself still need checkpoints.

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

## Return after an hour

The synthetic world starts with 1,024 distinct 512 B bands. Each of eight
players moves one unit a second among 16 adjacent cubes in a separate area.
One publication per simulated second gives 3,600 commits, 28,800 edits
and 128 changed cubes. This measures storage and joining at that edit rate.
There are no vehicle physics steps in this workload. The hour and burst
measurements used tree-only commits with `oxel-chunks` at `cca56a1`. Live
driving and digging also save the exact OXCB frames with `prepare_live`.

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
filesystem journal. These are observations on one worker. The proof commits
each batch synchronously. A playable host needs a bounded writer, a separately
acknowledged durable root and tests of recovery from a lost write.
