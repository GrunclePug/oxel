# Headless multiplayer proof

Run each case from the workspace root. No graphics device is required.
In the default drive each client has its own disk cache. Both share a
process with the host until the restart. Quinn binds only to `127.0.0.1`.
See [Two pickups on Grounds](#two-pickups-on-grounds) for a standalone
host and two lab processes.

```sh
cargo run --profile play --locked -p oxel-server
cargo run --profile play --locked -p oxel-server -- --contacts trace.csv
cargo run --profile play --locked -p oxel-server -- --saves
cargo run --profile play --locked -p oxel-server -- --eight
cargo run --profile play --locked -p oxel-server -- --profile-eight
cargo run --profile play --locked -p oxel-server -- --profile-traffic
cargo run --profile play --locked -p oxel-server -- --late
cargo run --profile play --locked -p oxel-server -- --rollback push.csv
cargo run --profile play --locked -p oxel-server -- --hour
cargo run --profile play --locked -p oxel-server -- --bursts
cargo run --profile play --locked -p oxel-server -- --restart
cargo run --profile play --locked -p oxel-server -- --restart --shared-keys
cargo run --profile play --locked -p oxel-server -- --sizes
```

Use a fresh output path for each trace. `--measure` runs bursts and the
synthetic hour. Put `TMPDIR` on the disk being measured. `--saves` writes
a temporary file on the working volume. See the [design](../../docs/server.md)
and the [world store](../oxel-chunks/src/world.rs).

## The connection

[Quinn](../oxel-net/src/transport.rs) carries game messages. The rig pins
a fresh certificate and verifies the first reliable stream against a local
test issuer. Never use these deterministic seat labels as Internet credentials.
Motion uses datagrams. Each reliable message uses a unidirectional stream.
Each connection drives its two ends serially. In the eight-driver cases
each connection has a separate thread. The harness sets ordering and
deadlines at the application boundary. It measures application bytes including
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

A retry at 150 ms RTT can keep ordered records in flight for 225 ms.
Before sending a header the two-seat drive checks that all its records
fit in the remaining slots. If they do not fit, the sender waits for space
while physics continues. It keeps one unsent publication and the latest
save warning per seat. A newer pending publication replaces the old one.
The client resolves a skipped parent by walking the live hash tree. The
drive counts any such recovery traffic separately and in the byte totals.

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
| 30 | 15.42 | 15 | 65 | 0.26 / 0.74 | 0.49 | 2880 / 0 | 334756 / 334526 |
| 80 | 16.02 | 40 | 125 | 0.61 / 1.53 | 0.93 | 2880 / 0 | 314459 / 314045 |
| 150 | 15.44 | 125 | 190 | 1.08 / 2.47 | 1.62 | 3619 / 739 | 330094 / 329928 |

On ground-4 the 150 ms case filled the 64 slots. Each seat deferred
three publications. The live tree recovery used 739 B up and 11,902 B
down per seat, included above. The synchronous tree walk has its own
test clock. Its delay is excluded from the simulated drive. Neither
shorter RTT required recovery.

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

These are the earlier three-second tests with stand-ins. For two full
pickups see [the longer push](#rewinding-one-pickup).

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

At the start of a step the host takes one plain control per seat. Each
[client worker](src/eight/peers.rs) owns both ends of its loopback Quinn
connection. It validates input, delivers poses and records and verifies the
new root before installing a view. It holds no mailbox lock during that work.
A seat has room for one requested sample, one received control and one
pending view. A new view replaces a waiting one. After a gap, the worker
sends one difference from the last view it actually installed. Only startup
and final drain wait for workers.

Eight pickups drive through mud in parallel lanes. One patch has 4.5 m
between lanes and each driver sees all eight strips. In eight simultaneous
patches, lanes are 1,152 m apart and each driver sees one strip. Each car
has its own wheel numbers. No artificial delay or loss here. Rates count
application bytes per simulated second. Each input is 8 B. The workers
start with an input ready and can sample once ahead.

### Deadlines

On ground-4 at `9b8f2269`, before changing the host, step medians were
168.81 and 135.90 ms together, 53.65 and 51.70 ms apart. Publication,
including serial delivery and checking, took 140.48 and 106.91 ms together,
84.91 and 77.60 ms apart. All 160 frames were late.

The following are new measurements with the workers. Step includes taking
the inputs and advancing physics. Commit includes capturing the solid bed
at 49,152 cell centres, poses, hashing visible sets and posting one shared
immutable frame. It excludes disk and the persistent tree. Workers deliver
and check it concurrently with later steps. The capacity case uses physics
cells directly. The ordinary restart test still samples the pictured ruts.
Input is sampled at the beginning of the interval here, at the end in the
baseline. The two workloads and the shared VM preclude a speedup estimate.

| Patches | Step ms | Commit ms | Three steps and commit ms | Late | Up B/s per seat | Down B/s per seat |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 129.84/206.76 | 14.53/42.55 | 402.84/596.25 | 40/40 | 484 | 278,290 |
| 8 | 48.28/70.84 | 13.26/22.92 | 162.63/187.35 | 40/40 | 484 | 36,005 |
| 8 | 46.13/63.18 | 13.63/23.05 | 145.83/195.13 | 40/40 | 484 | 36,005 |
| 1 | 132.85/208.00 | 19.85/28.61 | 432.99/640.09 | 40/40 | 484 | 278,290 |

Times are median / p99. Each row warms for six steps and times 120 steps at
1/60 s and 40 publications at 20 Hz. A late frame missed its original
50 ms deadline. With 40 frames the nearest-rank p99 is the maximum.
All eight clients installed all 40 publications each time. The 484 B/s
include the initial input and 120 requests for the next sample. Even the
fastest step median, 46.13 ms apart, misses the 16.67 ms physics target.
Each shared view costs more than the proposed 256 KiB/s allowance. Test
interest filtering or a lower rate for distant strips before admitting
eight closely spaced drivers.

### Where the time goes

`--profile-eight` is a separate run. Mean elapsed milliseconds per fixed
tick, summed across patches or workers. The last row is wall time on the
host. Parallel rows overlap, so their sum can exceed it. Each publication
is charged across three steps.

| Pass | Together | Apart |
| --- | ---: | ---: |
| Contact, support samples | 61.05 | 62.51 |
| Contact, fitting wheel patches | 26.60 | 27.00 |
| Contact, press and roll | 18.08 | 17.70 |
| Fine patches | 1.71 | 6.36 |
| Coats, cargo exchange | 1.26 | 1.30 |
| Coats, tread settlement | 26.38 | 28.22 |
| Water | 0.92 | 1.83 |
| Bodies, remaining guest work | 15.65 | 15.51 |
| Prints and thrown material | 5.87 | 19.74 |
| Slides, skins and sources | 7.87 | 25.88 |
| Commit, poses, floor, hash and post | 6.66 | 5.56 |
| Network, eight workers | 29.98 | 4.10 |
| Physics wall time | 166.71 | 54.36 |

[Meter](src/profile.rs) times road callbacks inside the graph's guest pass.
Support includes samples made by tread pickup and release. Fitting runs
from the first wheel query batch of each substep, excluding nested road
calls. Press includes rolling. The coats rows cover mineral exchange and the
second wheel batch that settles loads. This rig has no separate character
coat pass. Bodies is the remaining guest time including the impulse solver,
engine, other tread work and instrumentation. These are pickup dynamics.
There is no independent rigid-body scene. Water covers ground passes and
vehicle callbacks on this mud course. Ground graph times are the last
completed invocation of each active system per tick. Network includes
encoding, loopback, applying slices and checking roots on eight workers.

Start with the support queries and wheel fitting. Isolate read-only work
per wheel before settling tread loads, then merge writes in wheel order.
Keep contact impulses between vehicles on one solver. This capacity case
drives in separate lanes and has no bumper impulses. The push below measures
a pair in contact.

### When a tick runs late

`--late` takes the last start-to-start interval, rounded to the ground
clock, from 16.67 ms to the 66.67 ms maximum. Vehicle integrates at most
4.17 ms at a time. Every patch takes the same step. Beyond the cap everyone
sees slow motion. The excess is discarded. One publication covers every
50 ms boundary just crossed. Its reliable 17 B [Pace](../oxel-net/src/lib.rs)
reports simulation time, step length and elapsed wall interval. Their ratio
tells each client how fast time is moving, including the return to normal.
The rig checks the received message against the host for every installed
frame. There is no graphical overlay in this headless test.

| Patches | Stalled seat | Simulation s | Wall s | Steps | Step median / p99 ms | Slow frames posted | Checked by seat 0 / each other |
| ---: | :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | None | 2.017 | 32.459 | 31 | 941.78 / 2,265.12 | 30 | 30 / 30 |
| 1 | 0 | 2.017 | 37.931 | 31 | 793.77 / 5,256.17 | 30 | 16 / 30 |
| 8 | None | 2.010 | 6.015 | 31 | 176.55 / 245.69 | 29 | 30 / 30 |
| 8 | 0 | 2.062 | 6.464 | 32 | 184.14 / 334.63 | 30 | 18 / 31 |

The stall suspends the first worker from 0.50 to 1.45 simulation seconds.
After 250 ms without fresh controls that pickup brakes independently.
In each layout it braked for 11 steps, missed 14 or 13 publications and
crossed the gap in one update. The other seven seats missed none. Every
seat checked the final root. The cap even held after a 5.26 s step.
These are overload tests. They include unrelated compiler and simulation
work on the host and cannot isolate the cost of a stalled seat.

All runs used the play profile with four ground workers, eight CPUs in
the affinity mask and 16 virtual processors on a shared Linux machine.
Mean CPU idle was 41% during the baseline, 50% in fixed runs, 42% in the
pass profile, 8% during overload and 54% during the paired push. The lowest
idle sample during the push was 0.06%. Treat the times, especially the
tails, as observations on this worker. The scripts advance simulation
time independently of processor speed for fixed and rollback measurements.

## Rewinding one pickup

[The 30-second push](contacts.html#rollback) uses two full pickups on
one moving mud patch. The one behind accelerates. The one in front sometimes
brakes early. This is a straight test lane. A guide applies lateral and yaw
impulses to each chassis. It leaves forward drive, suspension, pitch, roll
and soil work to the rigs. A unilateral bumper constraint exchanges equal
and opposite longitudinal impulses. The host checks lateral alignment.
Free-angle collision geometry remains outside this test.

The host advances both rigs at 60 Hz. Every third step it captures both
complete vehicles, controls and local origins plus the finest ground sheets
under and ahead of them. Outside resident sheets it reads dormant or
generated cells from the same world. Each [client](src/rollback.rs) replays
both vehicles from the latest received capture, using its last 32 dated
inputs and holding the other driver's last confirmed controls. The private
[road](src/rollback/road.rs) uses the copied layers for bearing, slip and rut
formation. It presses the cell at the contact centre and holds displaced
minerals separately until the next capture. It omits transport between
neighbours, tread exchange, thrown grains and evolving water. Only the
server advances the full ground. Prediction never writes back.

Quinn carries the real controls and **four-byte handles** into a ring of
12 in-process captures. Each direction loses every nineteenth datagram and
delays every eleventh by 65 ms in addition to the specified one-way delay.
These are simulated network times. The test does not send vehicle or
ground memory over a socket. That needs portable rig and patch codecs.
There was no existing SSH loopback forward, so the two-machine run was skipped.

| RTT ms | Seat | Samples | Error median / p95 / p99 cm | Peak cm | Pushing p95 cm | Correction p95 cm | Correction work median / p99 ms |
| ---: | :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| 80 | Pusher | 1,795 | 0.35 / 1.00 / 1.60 | 4.01 | 1.03 | 1.14 | 34.11 / 61.60 |
| 80 | Front | 1,795 | 0.12 / 0.42 / 0.75 | 1.36 | 0.44 | 0.59 | 33.17 / 51.88 |
| 150 | Pusher | 1,793 | 0.69 / 1.56 / 2.28 | 3.42 | 1.59 | 1.53 | 45.54 / 117.11 |
| 150 | Front | 1,793 | 0.26 / 0.68 / 1.01 | 1.61 | 0.70 | 0.78 | 43.69 / 103.95 |

Position error is 3D distance from the simultaneous server pose after each
prediction, starting at first receipt. Pushing counts ticks with a nonzero
bumper impulse. Correction measures the jump between the old forecast and
the restored forecast at the same time. Work includes advancing the old
forecast, cloning the capture and replaying the pair. It excludes capture
and network. CSV columns are RTT, simulation time, seat, error, impulse
flag and last confirmed tick.

At 80 and 150 ms respectively the pusher travelled 15.45 and 16.39 m,
with 1,370 and 1,377 impulses in 1,800 ticks. Lateral separation stayed
under 1 mm. Each player made 519 and 518 corrections including initial
receipt. The longest input replay on receipt was seven and nine steps.
Between receipts, clients continue from that forecast. Capturing both
rigs and up to 9,216 cells took 4.52 and 4.47 ms at the median.

Once per simulated second a separate test saves one rig and its private
patches, advances twelve scripted inputs without interruption, restores
the saved state and integrates those 200 ms again. Save copies the complete
vehicle including the engine, wheel state and loaded tread bins. Ground
sheets share storage until written. Restore consumes the saved copy. Since
this private road accepts no tread transfers, replay can skip asking for
them. Repeated queries at identical pressure and tyre width reuse a
cell's loaded height until the cell is pressed or that vehicle step ends.
The uninterrupted reference runs without this cache. Every trial compares
all vehicle fields, controls, origin, tick, soil rows and displaced
grains against the ordinary uninterrupted run.
It checks each of the four soil volumes within 1e-8 m³ including displacement.
All 60 restores matched. Across both runs the 7,176 CSV samples were
byte-identical with and without the loaded-height cache. This checks
repeatability of the private solver. The server has additional passes
that the predictor leaves out.

| RTT ms | Checkpoint ms | Uninterrupted 200 ms | Restore and replay ms | Within 16.67 ms | Changed soil |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 80 | 4.78 / 12.40 | 73.90 / 90.81 | 48.84 / 56.95 | 0/30 | 30/30 |
| 150 | 3.69 / 7.33 | 66.76 / 85.77 | 41.75 / 55.19 | 0/30 | 30/30 |

Checkpoint and replay times are median / p99 in milliseconds. No trial met
the 16.67 ms budget for one 60 Hz picture. The full uninterrupted solve
alone costs several pictures. Until replay fits the budget, run it off the
drawing thread, keep only the newest pending correction and show the last
completed estimate with its age. The headless rig measures work and error
at equal simulation times. It does not test a rendering schedule.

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

## Park overnight

`--restart` saves seven driving pickups on separate mud tracks, an eighth
asleep on concrete, a landing craft with 400 kg secured at its centre, a
walker and a falling crate. The cargo changes the mass the hull solver sees.
After two seconds the host drains its background writer and closes the file.
A new process opens the last root and resumes without replaying inputs from
before the save. It compares every row by BLAKE3 digest at that instant and
after each of the next 120 steps at 60 Hz against a world that kept running.
The test also reads the previous commit to check the ground, vehicle, boat,
person and crate all advanced together.

A disconnect clears the throttle and applies the brake. The truck keeps
its owner and stays where it settles. The pickup sleeps after 1.5 s below
its parking threshold (0.01 m/s and 0.01 rad/s) on stable support. Taking
the controls wakes it. A change under the wheels can wake it too. By
default only the owner can come back and drive. With `--restart --shared-keys`
anyone may borrow an empty sleeping truck. Borrowing never transfers the
title or displaces a driver. Both settings survive a restart. The test
tries a stranger's key again in the new process.

### What goes into a save

[Postcard](../oxel-systems/src/state.rs) uses Serde derives, compact integer
lengths and little-endian float bits. The files are independent of Rust
layout, addresses, pointer width and alignment. Each row carries a four-byte
kind, per-type revision, length and CRC32 of the payload. A different kind or revision,
an incomplete or trailing payload, a row over 64 MiB and incompatible shapes
are errors. These are local solver rows. Only the host can write them. Keep
them out of public subtree replies. Bump the revision when field order,
meaning, the asset set or the embedded Rapier format changes. Bitwise
continuation was tested with one build on one CPU.

| Owner | Stored between steps |
| --- | --- |
| [Vehicle](../oxel-vehicle/src/state.rs) | Build, engine, gears, controls, rider, brake, chassis, suspension, wheels, cargo, tread cells and sector sums, support and parking clock. Rebuild tyre moulds. Accept registered fleet names only. The server adds the origin, owner and driver. |
| [Boat](../oxel-boat/src/state.rs) | Guest and standalone vessel, load, shafts, wakes, wave grids, impulses, sleep and pending exchanges. Rebuild hull skins and FFT plans and scratch space. |
| [Walker](../oxel-walker/src/state.rs) | Person including gait, hands, stance, intent, stamina, deck indices and ordered supports. |
| [Bodies](../oxel-bodies/src/state.rs) | Shape and ballast, pose at the centre of mass, velocity, support, water, penetration, broken rod and sleep. An active contact also keeps the local Rapier world, including impulses and sleep timers. Save a touching group once with `encode_group` and restore it as a unit. Held, rooted, attached and driven bodies need their other endpoints. The town uses independent free bodies. |
| [Track](src/rollback/road.rs) | Full changed sheets of ground cells including soil, snow, water and displaced stock. Regenerate untouched sheets with the same generator. |

The [server](src/restart/store.rs) cuts the clock, policy, roster, actors and
tracks at one tick. It compares 64 KiB vehicle pages and 2 KiB other pages by kind,
slot and page. Each changed page has its own zlib stream so a change in
compressed length cannot shift its neighbours. It retires old tail pages
on a shrink or removal. The [writer](src/save.rs)
compares again with the durable parent and publishes all changes under one
world root. An unchanged save leaves the head alone. Load every row through
the same pinned root. A power cut can lose the latest unsaved seconds of
both truck and ruts together.

The host uses the SOIL row revision (3) as the generator number in the
world root. Both the full ground checkpoint and the road sheets store
`Inventory`. Generator 1 covered saves from before and after the removal
of five tyre amounts. The host refuses all of those saves at open and
leaves them in place. Use a new path for a new world. There is no
automatic migration.

This is a fixed roster with private tracks, a flat lake and a separate floor
for loose objects. The loopback drive still shares sampled heights. Running
a general lab world still needs these parts of the same cut.

* [Ground](../oxel-ground/src/tick.rs) owns the chart and origin, active
  tiles, refinement masks, asphalt, plants, thrown material, snow drift,
  contacts, weather and scheduler clocks. The settled-cell archive quantises
  its values. The track proof uses the full cell bits.
* [Water](../oxel-hydro/src/flow/chunk.rs) needs the active rows, deferred
  face transfers, body occupancy, relief, swell, time limits and agenda.
  Count material once as it moves between a cell, a wheel and a bucket.
* [Lab](../../games/lab/src/craft/person.rs) needs stable IDs for held
  objects, seats, joints and decks. Load the roster before resolving links
  and rebuild decks in saved order. Keep the allocator and input acknowledgements
  with the host clock.

The offline `--restart` comparison encodes all actors on the caller to
fingerprint every step. Live saves below use the background worker.

### Live saves and muddy tyres

The world stores its mover interval. Start with **5 s**. Ground and clock
stay on the one-second deadline. A disconnect, entry to sleep or shutdown
hands off the current pickup immediately. A forced save between deadlines
leaves the next deadline in place. The simulation hands over owned snapshots.
The [worker](src/save.rs) encodes, compresses, compares against the durable
parent, retires old tail pages and publishes one root. A stalled writer has
one cut in flight and the newest pending value per row. Only shutdown waits.

On a power cut the last published root survives. A moving truck can lag the
last saved ruts by up to one mover interval. The ground has no extra delay
from that interval. The still-unpublished part of the current second and any
outstanding disk lag can be lost for both. Sleep, departure and shutdown
cost an extra snapshot when they fall between saves.

In `RIGS` revision 3, each inventory is a column. A constant column needs
one exact value. Reuse the mould and the tyre solver for the five surface
dimensions. Keep the original bits wherever that reconstruction differs.
Sector sums and timers stay exact. Serde derives cover new fields directly.
Exhaustive patterns and struct literals make Rust reject an unclassified
field in the manual body, guest and tread conversions. Reinstall the ground
dispatcher on solver load and carry sleep age across the clock change.

Run `target/play/oxel-server --cadence`. Eight pickups in one mud domain,
60 ticks/s, 20 simulated seconds after the initial cut, 32 loaded wheels.
All three files receive the same drive. Read each saved rig back and compare
the uncompressed vehicle bits. The measurement waits between samples so no
cut can coalesce. The last column includes the clock, one physical ground
probe per driver per second and tree objects before deduplication. It is
neither a whole-map estimate nor a measurement of device traffic.

| Interval | Mover cuts | Mover B | Mover B/s | Staged B/s with probes |
| ---: | ---: | ---: | ---: | ---: |
| 2 s | 10 | 14,782,079 | 739,103 | 749,302 |
| 5 s | 4 | 5,186,271 | 259,313 | 264,881 |
| 10 s | 2 | 2,676,119 | 133,805 | 137,678 |

### Previous format, reference measurements

Before the new tread columns and cadence, `--sizes` measured four one-second saves after the initial snapshot, at
60 steps/s in the play profile. These are bytes per simulated second on a
Linux worker. The first two runs use the full ground solver and count the
pickups alone. Every wheel picked up mud. Each pickup then held four
448 × 32 grids. Dirty treads dominate the save even at modest speed.

| Pickups on mud | Full actor rows, mean B | Changed pages, mean B/s | Range, B/s | Staged, mean B/s |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 4,847,242 | 1,180,102 | 1,120,752–1,221,144 | 1,828,616 |
| 8 | 38,777,921 | 9,428,908 | 9,076,899–9,761,098 | 13,531,596 |

The other driving runs use the restart proof's tracks. These press soil
and cut ruts but never put mud in the tread. Mean compressed payloads
include the clock in the total. Do not add these to the full-solver runs.

| Pickups on tracks | Pickups, B/s | Soil, B/s | Total, B/s | Staged, B/s |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 5,029 | 25,963 | 31,016 | 101,668 |
| 8 | 40,192 | 207,660 | 247,876 | 557,900 |

A clean parked pickup took **13,187 B** before compression. Across 1,000
positions the mean was **5,140 B** after compression. A previously muddy
truck retains its tread even while asleep. The town also includes 2,500
each of crates, convex stones with ballast, logs and cut poles.

| Town | Full rows, B | Changed pages, B |
| --- | ---: | ---: |
| 1,000 clean parked pickups | 13,190,823 | 5,140,221 |
| 10,000 sleeping objects | 9,442,300 | 1,956,277 |
| First save including clock | 22,633,141 | 7,096,524 |
| Save the same tick after reopening | — | 0 |
| Drive pickup 23 for a second | — | 5,643 |

The last save changed seven pages of that pickup (5,617 B) and the clock
(26 B). All 999 other pickups and 10,000 loose bodies compared equal.
The writer staged 8,367,699 B for the first town save and 10,427 B for the
return. An unchanged tick created no commit.

Changed pages count zlib payloads at level 1. Staged bytes come from
`Prepared::bytes()` and include commit metadata and distinct objects in
the prepared tree before reuse of objects already on disk. Neither measure
includes database allocation, journaling or device traffic. These short
runs measure storage volume. They do not establish a sustained save rate.

## Play together on this computer

Choose Grounds or Lake in **Places**, then **Play together on this computer**.
Repeat in the other window on the same map. The first window starts a
background copy of the lab. Either window can leave first. Choose **Leave
the local game** to return to your own map. The first free seat is yours.
For a particular parking space pass `--seat 0` through `--seat 7`. This
is a game between local windows with no accounts. Any process with the
same access to the local files can take an unoccupied seat.

The equivalent commands for two windows on Lake are

```sh
target/play/oxel-lab --together --map lake --craft skiff --seat 0 &
target/play/oxel-lab --together --map lake --craft person --seat 1 &
wait
```

J and K row the skiff. On foot, F takes or drops a board within 1.7 m.
T cuts a held board in two and releases both pieces. A player gets a
board on first going on foot. Get out with E and use E beside a parked
vehicle to get back in. The vehicle menu also lets you change craft.
The six road builds are pickup, sedan, motorcycle, sixwheeler, buggy and
rally. The landing craft and rowing skiff need Lake. Space experiments,
the cargo demo and workshop displays stay in single player.

The lab keeps a separate `together/<map>.world` under its settings folder.
A startup lock elects one host per map and the host advertises a temporary
loopback address there. Reconnection reads the address again. The save
contains the map identity, the exact Domain checkpoint, the visible bands
and one ordered list of guest IDs, owners and builds. The rows belong to
the same world commit. Moving guests normally save every five simulated
seconds. Parking, changing the list and stopping force a save. A crash can
roll movement back to that last row. The ground follows its own one-second
schedule. Storage stalls can extend both intervals.

Vehicles carry the wheel coats and their physical loads. Loose boards
restore in contact groups with fresh solver slots. A board held at the
last save is released on restart. Remote controls are never restored.
The server takes the input of the connection assigned to each seat in
seat order and steps all the guests in one Domain. The server solves vehicle
contacts once. Only the driver predicts and gets gradual corrections.
Remote hand and oar animation are outside this demonstration.

A person on foot keeps the WALK row. For a person aboard a skiff, the
[passenger row](src/restart/world/guests/passenger.rs) wraps that same
walker and the stable boat id and seat number in PASS 1. The hull holds
the physical loads. Only the people identify the occupants. Restore checks
the places after all guests exist, so it accepts a person saved before
the boat and rejects a duplicate place or a missing skiff. A change of
place must mark the roster dirty so the hull and people save together.

### A pickup on its own

The hosted chassis stands in for the vehicle in contacts with bodies
and trunks. Its shell and fixed wheel shapes used to catch the soil
thrown by its moving tyres. A solo run on Grounds recorded 170 calls
to `shove` (164 nonzero) and no body impacts. The net longitudinal
impulse was −852 N s. Disabling airborne hits on these shapes alone
restored travel from 6.421 to 7.143 m. This also means they do not
intercept spray from a second truck. The tyres still exchange material
with the ground.

The [solo test](src/restart/world/guests/lone.rs) applies the traffic
controls with and without the collector. It compares the encoded rig,
including its wheels and coats, at every one of the 330 steps and checks
the final ground inventory. The [wrapper test](../oxel-bodies/tests/traffic.rs)
checks every guest call, including the first wheel number used to order
the road passes, and Clippy rejects any unforwarded `Guest` method on `Met`.

### Two pickups collide

```sh
RAYON_NUM_THREADS=6 cargo run --locked --profile play -p oxel-server -- --bumps
```

The [host](src/restart/world/guests.rs) registers the vehicle solids in
stable guest order before each step. The ground calls the contact collector
before the wheels. A hit wakes a parked chassis. Registering the collector
before restoring the clock also keeps a saved system list in order. Within
a compatible store, MAPS 4 worlds acquire the collector after loading.
SEAT 4 carries the remainder of a blow about the saved centre of mass.
SEAT 3 had no such blows. Boards keep their own solver groups.
A copied group drops registered
vehicle stand-ins so that restarting cannot add a second truck. The solver
rebuilds contacts with those stand-ins on the next step.

The [proof](src/restart/world/guests/impact.rs) uses two Quinn clients
on loopback, flat ground, 96 host steps and 33 snapshots at 20 Hz. One
driver gets out and the second truck goes to sleep in the push case.
In the other case both start at 30 km/h. The host holds the approaching
driver's reply across the blow for 12 steps (200 ms of simulation time).
The other driver gets all 33 replies. The delayed driver gets 29 and
cannot request a new frame during the stall. The 29 common snapshots
agree on both clients. Chassis position, rotation, velocity and sleep
match the host exactly. Hubs use the usual millimetre and quaternion
quantisation.

Replay follows the delivery schedule through the lab's
[prediction and drawing code](src/presentation.rs) at 60 pictures/s.
The local pickup keeps moving during the stall. At close range both
trucks share its remaining offset from the interpolated host frame.
As updates resume, the neighbour moves from its last displayed position.
The local correction is capped at half a picture of travel at 30 km/h
(6.94 cm). The neighbour can travel a picture at the approach speed plus
that correction (20.83 cm at 30 km/h). A faster vehicle can travel at its
own speed. Initial placement and clocked films use the host pose directly.

| Case | Speed before impact, km/h | Minimum centres on host / delayed screen, m | Worst driver error, m | Final driver error, m |
| --- | --- | --- | --- | --- |
| Push | 29.76 and 0 | 4.774 / 4.774 | 0.448 | 0.037 |
| Head-on | 29.85 each | 4.623 / 4.965 | 1.366 | <0.001 |

The parked truck woke and moved 2.735 m. Both trucks reversed velocity
in the head-on. The checks compare signed longitudinal separation at
every tick with the straight pickup shells, 4.77 m nose to tail and
4.56 m nose to nose. A driver who missed the hit can see the other
truck turn back with about 40 cm still between bumpers. Smoothing cannot
recreate missed pictures. These are straight passes and a single blocked
reply, measured on the simulation clock. They do not bound arbitrary
driving angles or a sustained network outage.

### What the other window draws

The pickup in each window uses the same meshes, finishes, lamps, glass,
shadows and driver. Paint follows the seat on both screens. Only painted
panels change colour. Each truck has its own pose buffers and motion
history. Wheel travel and compression use millimetres. The remote
tyre uses an upright contact normal and the build's radius. The driver
looks into the turn and disappears from the cab on getting out.

A lab window samples the visible coat of its current guest every half
second of world time. The picture has 256 boxes in the parts' local axes,
one byte per box for the dominant material and coverage. The pickup gives
128 boxes to the shell and 32 to each tyre. The driver keeps the full
coat while switching craft. A clean picture removes the marks. When getting
out, the driver sends one last sample tagged with the outgoing craft.
Only changed pictures cross the link. The host accepts pictures of the
guest the seat controls before or after a switch. It limits each nearby
observer to one change per 30 ticks per guest. A new observer gets the
latest picture right away. The receiving window reuses unchanged layers
and moves them with their parts.

This picture approximates the pattern a visitor sees. It cannot change
the server's tyre loads, terrain or saved quantities. A process restart
discards cosmetic pictures. The server saves the physical tyre coats.
When leaving a motorcycle, the host brakes and keeps the rider in the seat
until the side stand locks or the machine drops. Each pose carries the
travel of the hinge in one byte, even when the hubs are out of range.
A walker sends the raw stick and one [run mode](src/protocol.rs) byte
(0 walk, 1 distance, 2 sprint). The host and owner sample the ground
before deciding the requested pace. Other mode codes are errors.
These controls and views use version 13 of PLAY and VIEW. Rebuild both
ends together.

### Distant vehicles

The [host](src/restart/world/guests.rs) runs the full wheel solver for
every driver. For unattended vehicles it asks the engine's traffic policy
before requesting fine ground. Anyone within 60 m of a player, or about
to come that close within a second, gets full detail. The engine allows
an 8 m margin for vehicles already at full detail, plus two spare slots
for the nearest awake vehicles out to 180 m. Eligible distant vehicles
roll on coarse axles and leave coarse tracks. A shove, unsupported ground
or water can bring back full contact in the same step. The
[road test](src/restart/world/guests/distance.rs) checks a coarse track
across restart and four wheel supports when the driver returns.

The [view for each seat](src/protocol/distant.rs) keeps the exact moving
chassis. When the closest predicted distance over the next second exceeds
68 m, the host omits the remote hubs. The client draws straight wheels
from the build, with pickup spring travel in millimetres. Spin and steering
return with the next full picture on approach. A nearby vehicle with
missing hubs is an error. Other windows never run a second contact solver.

For a fallen walker the same field carries the 19 world pivots and
orientations from pelvis to boots, within the same predicted distance.
A walker leading a motorcycle sends the two grips. Other walkers send
none. A finger or toe follows its parent on the
receiving machine. At the change of support the viewer solves the
standing pose at its own endpoint before interpolating both skeletons.
The [picture test](src/protocol/picture.rs) fits eight nearby falls with
independently turning joints and no terrain changes in one compressed
VIEW of 2,579 bytes. The [local peer](../oxel-net/src/transport/local.rs)
allows 8 MiB. The walker decoder accepts only 0, 2 or 19 points and
rejects orientations of nonunit length.

In one compressed VIEW containing a pickup driver and one other vehicle
110 m away, without terrain changes, the [codec test](src/protocol/distant.rs)
measured these application bytes. The second vehicle is turned and its
wheels have different spin angles. Compression varies with the pose.

| Other vehicle | Full | Distant |
| --- | ---: | ---: |
| Pickup | 203 | 143 |
| Motorcycle | 188 | 155 |
| Six-wheeler | 260 | 157 |
| Sedan | 216 | 157 |
| Buggy | 215 | 156 |
| Rally | 217 | 156 |

### Film two pickups on Grounds

Start with a fresh file for each film. The world format has changed since
the first two-seat experiment. Use the same path again to resume play.

```sh
cargo build --locked --profile play -p oxel-server -p oxel-lab
target/play/oxel-server --serve 127.0.0.1:40860 target/grounds9.world 5
```

Run both games concurrently in another terminal. For a CPU-only replay
replace `--capture "target/seat-$i" --every 2` with `--blind`.

```sh
for i in 0 1; do
  target/play/oxel-lab --headless --join 127.0.0.1:40860 --seat "$i" \
    --players 2 --site mud --script games/lab/replays/grounds-join.json \
    --frames 241 --trace "target/seat-$i.jsonl" \
    --capture "target/seat-$i" --every 2 &
done
wait
```

The host waits for both film samples, applies them in seat order and takes
one step of 1/60 s. Picture zero is the starting pose. Each picture uses
the same host tick and ground root in both games. A missed tick fails the
film. With one camera use `--players 1`. A film waits up to 55 seconds for
a participant. Interactive games run independently of the camera at 20
updates per second and three physics steps per update.

Only 127.0.0.1 is accepted. The host publishes its temporary certificate
in the shared temporary directory. No accounts are involved. A transport
thread runs Quinn even when the game stops drawing. Keep-alives are two
seconds apart and the idle limit is 60 seconds. A second worker exchanges
interactive inputs, brakes stale controls after half a second and keeps
only the newest poses and outstanding ground changes. Loss hides the
previous view and displays a message. A redial reclaims the same seat
using a local reservation held for 30 seconds. A normal leave parks the
vehicle immediately. The host drains its saves on shutdown.

The exact `Domain` checkpoint and the guests share one durable world
root. The host freezes the ground between steps. It shares large cell
arrays until the next write, copies the remaining sheet state and encodes
the graph, clocks and dynamics at that boundary. The save worker encodes
the sheets, compresses and compares pages, publishes the root and releases
the snapshot. The session keeps the live atlas in memory. A caller with a
separate attached terrain store must still materialise its distant tiles
when making a portable checkpoint.

A late live turn skips the scheduled capture. The next turn can retry
before taking inputs, when it has a fresh time budget. If a sync is
outstanding the host keeps stepping and
merging changed bands until the writer is free. It captures any overdue
moving guests with that same ground. Parking, leaving and a clean stop
always capture both. A power loss returns to the last published root.
While the disk stalls, the unsaved interval can exceed the usual one
second of ground and five seconds of driving.

Each client sees a square of 11 by 11 tiles centred on its own
guest. A tile covers 16 by 16 cells. Five bands group samples by step.
Heights, snow, ruts and water use 2 mm offsets from the generator.
Compaction and moisture use 32 steps per unit. A cleared sample restores
the generated column. These values are only for drawing and prediction.

The solver marks base cells as it writes. One 256-bit mask per tile
accumulates those writes across all steps of a turn. A tile that leaves
memory gets a final check against the archive. These marks are independent
of the solver and renderer cursors and never enter saved state.

Once per picture the host rounds marked cells and publishes only bands
with visible changes to its memory store. A peer that acknowledges the
previous root without changing tiles gets the sorted changes inside its
window. Other peers catch up through `WorldStore::changes`, which skips
equal hashes and distant branches. Entering a new area also asks for the
newly visible strip even if its root is unchanged. Each compressed page has
at most 8,192 changes. The connection worker uses zlib level 6. Both
poses and edits belong to the same tick.

The same window carries the exposed [prints](src/protocol/marks.rs).
Each connection worker knows which revision the client has for every
tile. Leaving the window drops that history. On return, the first
sample starts with a blank tile. A change of exposed material or removal
of a shape also replaces the tile. A change of cover alone needs just
the address, flags and four cover bytes per cell.

While the samples travel, [contact ends](../oxel-ground/src/imprint/stroke.rs)
join successive positions at their actual times. Shape, speed and size
determine which contacts to join. Short or stationary presses can go
straight to exact samples. Between replies a live driver also sees the
local predicted contacts. The next reply replaces that prediction.
These temporary marks belong only to the picture. The receiver applies
each correction to its last host samples, never to the predicted marks.
Neither picture changes the ground solver or the save.

The first pass fixes marks and cover and gives heights within 1 mm.
A second pass restores the exact quarter-millimetre heights. Small
patches can fit in a single exact pass. The worker favours nearby tiles,
then brings overdue changes forward. It keeps one partial tile and one
cursor per subscribed tile. After one second a stalled change gives way
to a snapshot. Old pages cannot apply over a newer picture. The worker
charges the requests and the rest of the reply against 96 kB/s before
spending the remaining credit on corrections. The bucket holds 100 ms
of credit. A large ground view can still exceed that allowance by itself.

Wheel centres use millimetre offsets from their exact chassis position.
Wheel orientations use four signed 16-bit components, normalised on
receipt. The durable rows stay unrounded. The trace records guest ID,
kind, driver (−1 if unoccupied) and board length in `joined.guests`.
With another player present, `joined.drivers` counts visible seated
drivers and `joined.coated` counts guests with remote coat layers.
`joined.tick` counts host ticks and `joined.correction_m` measures the
translation applied during one local update. Unavailable positions are
omitted. The local seat number determines who can drive a parked vehicle.

### Film a skiff and a person on Lake

Use a fresh settings directory so the board starts at the player's feet.
The host starts automatically. Both cameras must use the same directory.
The boat starts offshore and the person starts on the quay. Substitute
`--blind` for the capture arguments to verify the traces on a CPU.

```sh
(
  export XDG_CONFIG_HOME="$(mktemp -d)"
  for i in 0 1; do
    if [ "$i" = 0 ]; then craft=skiff; script=lake-join; else craft=person; script=lake-board; fi
    target/play/oxel-lab --headless --together --map lake --craft "$craft" \
      --seat "$i" --players 2 --frames 181 --trace "target/lake-$i.jsonl" \
      --script "games/lab/replays/$script.json" --capture "target/lake-$i" --every 2 &
  done
  wait
)
```

### Measure the session

Run `target/play/oxel-server --traffic` for 2, 4 and 8 clients on the mud
strip in pairs 8 m apart. Every client uses the real Quinn link. Each run
starts with half a second of settling, one second with the brake held,
one second with 20 digs per person and three seconds at 65% throttle in the pickups.
The harness checks every acknowledgement, tick and dig. It rejects a
stationary driver, a drive at or above 100 kB/s, or digging at or above
300 kB/s in both directions together. The same run also launches a buggy
at 20 m/s along the dry dirt strip. A second eight-driver formation packs
four columns in two rows 6 m apart so that all drivers see one another's
changes. Both formations repeat under 20 mm/h of rain.

The connection workers code each ground field relative to the preceding
view. The first sample, a returning tile or a new connection starts from
the generator. A [range coder](../oxel-systems/src/state/range.rs)
counts small changes along sorted columns. Exceptional columns and
samples keep their full signed values. [Print lines](../oxel-ground/src/imprint/store/display/lines.rs)
use the same coder for differences in mark and height across changed
cells. A noisy tile can always fall back to dense words. Clients recover
the absolute samples before handing the view to the game.

The rig has no game renderer. During driving it changes all 256 cosmetic
bytes per guest twice a second with deterministic, poorly compressible
data to exercise the full coat budget. The game replays below use real
mud. Rates count compressed application payloads per simulated second,
excluding QUIC, TLS, UDP, IP and admission. Each of 20 batches per second
covers three 60 Hz steps. Timing runs from receipt of a complete batch
through the handoff of all replies, including preparation of the ground
checkpoint. Compression, network transit and disk sync run separately.
A batch over 50 ms is late. Costs below are batch times divided by three.

Each drive ends with a second of braking and then holds the marks still,
while the simulation and the ordinary traffic go on. An error is visible
if a print is off by more than a millimetre or shows the wrong mark or
cover. The whole subscription lies within 20 m of its viewer. These are
the worst seats of each drive, in simulated seconds, with the budget for
corrections at 96 kB/s. No texel is wrong at the end.

| Drive | Peak B/s, both ways | Longest unequal | Longest visible | Exact after the hold | Farthest corner |
| --- | ---: | ---: | ---: | ---: | ---: |
| One buggy at 20 m/s | 96,950 | 0.80 s | 0.80 s | 0.30 s | 18.99 m |
| Eight spread, dry | 95,299 | 7.95 s | 4.35 s | 4.20 s | 19.06 m |
| Eight spread, rain | 95,086 | 8.55 s | 5.15 s | 4.75 s | 19.07 m |
| Eight on 9 by 6 m, dry | 95,768 | 9.20 s | 6.35 s | 5.35 s | 19.07 m |
| Eight on 9 by 6 m, rain | 96,037 | 9.50 s | 6.55 s | 5.65 s | 19.07 m |

The earlier baseline below used a shared Linux worker with a Xeon E5-2680, the play profile
and six Rayon threads. The ranges cover all seats. Times are milliseconds
per simulation step.

| Seats | Activity | Down B/s each | Up B/s each | Median | p95 | Worst | Late batches |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 2 | idle | 7,339–7,340 | 2,160 | 14.97 | 18.88 | 128.54 | 3/20 |
| 2 | dig | 11,031–11,034 | 2,480 | 18.67 | 22.48 | 137.61 | 14/20 |
| 2 | drive | 27,351–27,358 | 2,676 | 71.15 | 99.80 | 244.57 | 60/60 |
| 4 | idle | 12,074–12,088 | 2,160 | 23.42 | 29.56 | 217.19 | 20/20 |
| 4 | dig | 18,176–18,186 | 2,480 | 38.42 | 46.51 | 198.70 | 20/20 |
| 4 | drive | 50,109–51,891 | 2,676 | 120.68 | 159.32 | 361.71 | 60/60 |
| 8 | idle | 21,075–21,172 | 2,160 | 48.61 | 56.42 | 149.39 | 20/20 |
| 8 | dig | 27,344–29,841 | 2,480 | 75.66 | 98.51 | 259.93 | 20/20 |
| 8 | drive | 61,838–81,028 | 2,676 | 203.72 | 282.02 | 427.33 | 60/60 |

The eight drivers travelled 6.76 to 7.36 m. Each completed all 20 digs.
Adding both directions, the busiest seat used 83,704 B/s driving and
32,321 B/s digging, within the 100 and 300 kB/s budgets respectively.
The worker missed real time in every driving batch. Ground checkpoint
creation still runs on the host thread. Across this short run the three
hosts handed 34.1, 48.0 and 75.6 MB of compressed rows and bands to
storage, including startup and drain. These totals include the complete
checkpoint and are separate from client traffic.

For live corrections start a fresh host with `--serve` as above, then run

```sh
OXEL_TEST_SERVER=127.0.0.1:40860 cargo test --locked --profile play \
  -p oxel-server -p oxel-lab --lib --bins join::tests::live_correction \
  -- --exact --ignored --nocapture
```

This drives two local predicted pickups on the interactive clock for
eight wall seconds and sums the actual correction distances in successive
one-second windows. The film mode corrects directly to each host tick,
so its traces answer a different question.

| Interactive run | Seat | Pictures in 8 s | Host distance | Median m/s | Worst m/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 | 0 | 240 | 3.99 m | 0.380 | 0.599 |
| 1 | 1 | 240 | 3.51 m | 0.328 | 0.552 |
| 2 | 0 | 250 | 4.04 m | 0.365 | 0.585 |
| 2 | 1 | 250 | 3.67 m | 0.347 | 0.519 |

Both predictors share a thread in this measurement. Neither run kept
up with 60 Hz. The median over all 32 driver-seconds was about 0.34 m
of cumulative correction, the worst 0.60 m. This measures many small
moves, including vertical motion. A single snap would be a separate measure.

The two CPU-only games agreed on both positions and all 15 digs per seat
at every tick from 0 to 240. Both traces had a seated driver throughout
and mud from tick 31. The games received 192,665 and 192,786 B in four
simulated seconds. In a separate 75-frame run a driver got out at tick
30 and returned at 52. The other window kept the marks on the parked
pickup while its cab was empty.

With `grounds-cruise.json` and 541 pictures the pickups drove 49.72 and
44.43 m. The two games still agreed on every tick. They received 518,199
and 519,427 B over nine simulated seconds and kept at most 5,678 changed
cells in view. These checks use game traces and do not compare pixels.

The independent `--grounds` run compared 52 shared pictures, a 138 mm
hole and 868 rut cells. The host restarted at tick 501 with both parked
pickups asleep and all 5,576 nearby samples identical. It also checked
the saved hole directly, since a pickup can coast out of sight of it
before parking.

### Where a driving tick goes

```sh
RAYON_NUM_THREADS=6 cargo run --profile play --locked -p oxel-server -- --profile-traffic
```

Run on a quiet machine when possible. This uses the same Grounds mud,
digging, controls and tyre loads as `--traffic`. For one pickup and then
eight it drives directly and through the loopback server. Each measured
drive lasts 180 physics ticks. The direct run needs no sockets and skips
views, ground updates for clients and saves during the drive. Both runs must dig 20 times
per driver, move forward and agree on all chassis and wheel poses after
each of the 60 batches.

The median and p95 are three-step batch times divided by three. The
pass breakdown uses arithmetic means per physics tick so small costs
and occasional saves both count. The indented graph systems are part of
the Domain time. In this workload `guests` runs the vehicles and their
wheel contacts. Coats measure `Domain::wear` on the tyres. Loads include
reading the resulting mass and tread coverage. Bands include reading
changed terrain, rounding samples and updating the memory tree. Checkpoint
includes taking the exact state and handing it to the save worker.
Views include comparing the nearby roots and queuing each response.

Three measurements run outside that host total. Packing adds the time
spent encoding and compressing the replies across parallel workers.
Waiting measures the remaining wall time until the next complete set of
inputs, including loopback transport, clients and input parsing. It uses
the 59 gaps inside the drive and can overlap packing. The save worker
reports the mean preparation and durable publish time per commit over
the whole run, including initialisation and shutdown.

#### Cost of hosting on the shared Xeon

One pass before and one after, six Rayon workers, in ms per physics tick.
The host column adds controls, band updates, checkpoint capture and views.
It excludes simulation work shared by both runs, in particular the tyre
loads, and the parallel reply workers. The generator cache holds at most
65,536 six-value references, about 6 MiB including their cell keys.

| Drivers | Run | Ground except guests | Guests | Wear | Loads | Bands | Capture | Views | Host | Pack | Wait | Mean tick |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | Direct before | 13.41 | 5.52 | 11.38 | 0.09 | — | — | — | — | — | — | 30.42 |
| 1 | Hosted before | 14.19 | 5.93 | 11.71 | 0.08 | 4.72 | 6.39 | 0.08 | 11.19 | 0.07 | 0.50 | 43.14 |
| 8 | Direct before | 45.41 | 47.62 | 98.46 | 0.79 | — | — | — | — | — | — | 192.32 |
| 8 | Hosted before | 45.67 | 47.84 | 99.12 | 0.82 | 17.92 | 12.13 | 1.99 | 32.04 | 1.95 | 0.45 | 225.55 |
| 1 | Direct after | 81.44 | 18.70 | 30.92 | 0.21 | — | — | — | — | — | — | 131.33 |
| 1 | Hosted after | 41.37 | 19.42 | 24.58 | 0.21 | 1.00 | 0.38 | 0.24 | 1.62 | 0.07 | 2.51 | 87.30 |
| 8 | Direct after | 91.97 | 71.03 | 129.58 | 1.04 | — | — | — | — | — | — | 293.66 |
| 8 | Hosted after | 66.12 | 60.00 | 110.96 | 0.95 | 2.71 | 0.72 | 0.68 | 4.11 | 2.11 | 1.30 | 242.20 |

Concurrent builds and simulations varied considerably during these passes.
The one-driver direct p95 went from 42 to 431 ms. Subtracting separate
wall times would give a misleading cost of hosting. Both hosted runs after
the change missed all 60 driving deadlines. The profiler charges all the
scheduled checkpoints, with no live deadline to defer them. Both driver
counts published eight durable commits over the complete run. All 60 sets
of chassis and wheel poses agreed with direct play. Every seat received
the same number of driving edits as before, including 8,107 for a single
driver and 35,780 to 58,395 per seat with eight.
