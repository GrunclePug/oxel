# One world for the driver and the passenger

This is the target design. The [loopback proof](../crates/oxel-server) exercises
a straight drive, persistent heights and a small shared excavation.

## 1. Who drives what

The server advances the world once by elapsed time. Players send controls. The
server returns the state it reached, including which input it used. Replaying
inputs everywhere would require identical steps, floating point and loaded
neighbours. Waiting for the slowest peer would also put its delay in the
steering wheel. The driver can respond immediately by predicting locally.

`oxel-server` hosts the simulation without a window. A solo game runs the same
host inside its process, passing commands and borrowing snapshots directly.
With networking off there are no sockets, packet buffers, prediction or network
passes. Resolve settings in game, world, scene order, last override wins.
`oxel-net` owns [the messages](../crates/oxel-net/src/lib.rs) and transport.
Games supply their rules. No engine crate imports a game.

**Two clocks.** A variable step of 1/240 to 1/15 s advances physics. Split
long gaps. Independently, send held controls at 60 Hz and nearby state at
20 Hz. Renew a seat before its sequence wraps. Drop older samples, hold for
at most 250 ms, then brake. Send one-shot actions reliably with an action
number and apply once. Tag each snapshot with server time and the last applied
sequence. Keep movers out of the place log. Send only the newest pose, delta
coded against the last acknowledged pose. On a missing base request a fresh
absolute pose. Interpolate others about two snapshots behind, extrapolate for at
most 100 ms, then hold. Estimate clock offset from repeated round trips.

**At the wheel.** Step the local rig immediately. Keep 500 ms of dated controls,
step lengths, suspension, wheel spin, drivetrain and changed contact bricks.
Restore authoritative rig state and ground at the same time, discard acknowledged
inputs, replay the rest on a private overlay. Never add a predicted rut to a
received rut. If a brick is late, use coarse contact and replay again on arrival.
Correct physics immediately. Blend the view over 80 ms below 25 cm, snap on a
teleport or a broken joint. At 100 km/h, round trips of 30, 80 and 150 ms mean
0.83, 2.22 and 4.17 m of travel before a reply, plus up to 1.39 m between
snapshots. Target first response within one frame and p95 corrections below
10 cm in solo driving at all three delays. Measure before enabling.

Treat touching cars, a push, a tow and a rider on a moving deck as one contact
island. One solver owns both impulses and all shared soil. Predict against
remote proxies, send a joint correction for the island on contact or release,
and show passengers relative to their deck at the same time. Only the server
can attach, break, transfer control, damage or permanently deform anything.

## 2. Traffic and storage

All figures here are budgets per interested peer, before transport overhead.
Datagrams carry replaceable motion. Keep them below the negotiated limit and
1,200 bytes. Reliable streams carry admission, births, deaths, origin changes,
interactions, rig checkpoints and bounded batches of cubes. Keep bulk traffic
off the control stream. Rebase positions at a reliable origin barrier. Send a
wide velocity extension before exceeding ±327.67 m/s.

| Source | Assumption | Bytes/s |
| --- | --- | ---: |
| Controls | tag + sequence + throttle, steering, brake = 8 B × 60 | 480 up |
| Vehicle, person, boat or loose body | 4 B id, 12 position, 8 quaternion, 6 velocity, 6 spin, plus 13 B per snapshot packet | 980 alone at 20 Hz, 245 at 5 Hz far, asleep 0 |
| Four tyres at 100 km/h | 27.78 m/s ÷ 0.140625 m × 4 × 2 cells across × 4 B of height and packing | 6,321 new payload, before resending earlier cells |
| Boat wake | 64 active samples × 6 B height and two flow components, 10 Hz | 3,840 payload |
| Falling tree | 32 B break event, 2 moving pieces at 20 Hz in pairs | 1,700 while falling, then one resting record |
| Smoke | one 24 B source update at 5 Hz | 120 plus shared air changes if physical |

For example a 16 × 16 height brick at 2 B per cell costs 612 B including
the cube envelope. Two strips of such cubes at 100 km/h cross 24.7 cubes/s,
about 15.1 kB/s if sent once each, 30.2 kB/s if sent twice. Measure actual
replacements. Seed grass and distant cloud detail locally. Derive dust and
spray from confirmed emissions. Never transmit individual cosmetic particles.
Water, obscuring smoke, heat and wind that affect play stay authoritative.

### What the server needs from oxel-chunks

**One world commit.** If water crosses a border, publish the debit and credit
together. A commit names its parent, the new root and the changed slices.
The host stages every edit against one parent. For each conserved quantity,
sum signed integer changes across **all** affected cells, including borders,
in a wider checked accumulator. Require equality to the net named sources
and sinks (rain, bucket, outlet). Reject an imbalance or negative stock.
Only the server can grant sources. Chunks verifies totals again, writes
immutable objects and atomically advances the head if the parent still
matches. On conflict, revalidate. Every reader pins one root for a whole step.

**Join.** Borrow the object model from [Scion](https://www.anthropic.com/engineering/redesigning-source-control)
and its [independent specification](https://github.com/CarterT27/scion/blob/main/SPEC.md#10-fetch-protocol-and-daemon-cache).
The root binds world, seed and generator. Missing cubes are generated.
Both disks hold the same hashed octree. A client starts at the announced
root, stops at verified local subtrees and requests missing objects by hash.
Batch siblings and prefetch several levels per round trip. Neither side needs
to replay a chain. The server keeps interest and permissions, no cache list.
Verify objects before import. Switch roots only once needed coverage is ready.

**Bands.** Split each quantity's single hierarchically ordered array into
disjoint bands. Step 64 first, then only samples added by 32, 16 and so on.
One object per band. A distant client can prove its coarse view and request
only finer bands later. Per-axis distance tables, local overrides, all
observers and awake contacts decide physics. Pixels select drawing only.
Tier flux and visible seams still need the physical and drawing adapters.

**Live edits.** A player predicts privately and proposes a numbered group
against a known parent. Check seat, reach, rights, amounts and schema. Order
concurrent proposals by step, player and action. Two shovels can debit 3 kg
and 2 kg from the same cell and credit 5 kg to its neighbour. Reject a whole
proposal on shortage. Deduplicate retries. The registry selects addition,
maximum for high-water marks or replacement for recomputed compaction.
Reject stale replacements. Publish the committed [OXCB](../crates/oxel-chunks/README.md)
diffs to nearby holders. Each gives world, cube, quantity, half-open box,
step, before and after versions, rule and values. The same slice feeds log,
wire and upload decoder. Stage every part before switching. On a missed parent
pause that view and fetch the target tree. Retire or undo the local guess.

**History.** Batch at 20 commits/s for contacts, 10 nearby, 2 medium, 0.5
far, none asleep (3, 6, 30 or 120 steps at 60 Hz). Publish interacting tiers
together. Prioritise contact, distance then recency. Cap each peer at
256 KiB/s and each record at 1 MiB. Keep 10 s of roots, one per minute for
an hour, named saves and active readers. Branch by pinning a root. Trace these
roots before background reclamation. At 20 Hz and 10 new 512 B bands per
commit the uncollected payload alone is 368.64 MB/h before deduplication,
tree nodes and metadata. [Measure the actual store](../crates/oxel-server).

**Leave and return.** Release the seat, brake unattended vehicles and save
player, entities, joints, world clock, generator, game schema and allocator
with the world root. Flush in the background every 2 s and drain on stop.
Publish a synced manifest last, retain the previous generation, check records
on read. Stop accepting edits if the writer falls behind or runs out of space.
After rollback start a fresh epoch and invalidate caches. Rejoin by stable
identity. Preserve unknown minor fields. Migrate major changes into a new
generation, retain the original and refuse incompatible clients or generators.

## 3. What fits and what must change

**Cost model.** Aim for 60 updates/s. Reserve four of 16 processors for I/O,
encoding and headroom. Twelve give 200 core-ms per update. Reference medians
at 2560 × 1440 exclude drawing below. These are elapsed times. If each island
occupied one core, the optimistic work ceilings would be as follows.

| Scene | ms per step | Independent islands at 60/s |
| --- | ---: | ---: |
| Grounds dirt | 1.7 | 117 |
| Divide route | 2.2 | 90 |
| Lake slip | 8.3 | 24 |
| Lake trees | 26.7 | 7 by work, **misses deadline even alone** |

Divide those ceilings by actual average cores occupied, then check the longest
serial path and tail times. They are not player limits. Nearby players share
terrain, weather and water. Add one rig per driver, contact pairs (up to 28 for
eight touching rigs), and each peer's visible set. Eight separate slips cost
66.4 ms combined. Taking a quiet, detached 1.5 ms water pass from 60 to 5 Hz
would save 1.375 ms per update on average at equal cost per call. Keep live
contacts near. The 22.9 ms idle guest pass at the trees needs sleep first.

**Admission.** An identity provider handles passwords and verifies a short-lived
ticket over a protected connection. Bind player and seat server-side. Accept
bounded controls and requests for nearby actions only. Check ownership, reach,
cooldown, schema, sizes and rates before work. Cap each peer at 120 inputs/s,
16 actions/s and 64 pending actions. Reject arbitrary addresses, paths, saves,
poses and tuning. Limit new dirty space per player and per world, reserve space
for the last checkpoint, rate-limit logs and disconnect repeat offenders.

**Transport choice.** Start with Quinn for native play. It separates expiring
datagrams from independent reliable streams and supplies congestion control.
Prefer renet2 if browser play is required at launch. The table records releases
checked for this design. The Rust entries offer MIT or Apache-2.0.

| Project | Release checked | Bevy | Browser path |
| --- | --- | --- | --- |
| [Quinn](https://docs.rs/crate/quinn/0.11.12) | 0.11.12, Sep 2026 | no | add WebTransport endpoint, raw QUIC unavailable |
| [Renet](https://docs.rs/crate/renet/2.0.1) | 2.0.1, Oct 2026 | optional | supply a web transport in place of UDP |
| [Renet2](https://docs.rs/crate/renet2_netcode/1.0.2) | 1.0.2, Dec 2026 | optional | built-in WebTransport and WebSocket, also memory |
| [Aeronet](https://docs.rs/crate/aeronet/0.22.0) | 0.22.0, Oct 2026 | yes | WebTransport and WebSocket |
| [Lightyear](https://docs.rs/crate/lightyear/0.31.0) | 0.31.0, Oct 2026 | yes, includes prediction | both through Aeronet |
| [GameNetworkingSockets](https://github.com/ValveSoftware/GameNetworkingSockets/releases) | v1.6.1, BSD-3-Clause | no, C++ binding upkeep | native, would need a bridge |

### SpacetimeDB 2.19.0

Keep the ground log in chunks. Borrow two ideas from SpacetimeDB. Its
[reducers](https://spacetimedb.com/docs/functions/reducers/) group mutations
in one transaction and its [log](https://github.com/clockworklabs/SpacetimeDB/tree/v2.19.0/crates/commitlog)
gives commits an order. Its [subscription protocol](https://github.com/clockworklabs/SpacetimeDB/blob/v2.19.0/crates/client-api-messages/src/websocket/v2.rs)
can register a batch at a single offset, then deliver later changes without a
gap. Subscribe at the announced root and buffer newer commits during a join.

The same protocol starts with matching rows and sends row inserts and deletes.
The [Rust SDK](https://spacetimedb.com/docs/clients/rust/) can keep a live
cache across a transient disconnect. I found no subscribe field for resuming
an on-disk cube list from a stored root. Packing a cube into a row
would resend the row. Splitting it into many rows still leaves us to implement
coverage, refinement and history. Rust reducers run under a
[WebAssembly fuel budget](https://github.com/clockworklabs/SpacetimeDB/blob/v2.19.0/crates/core/src/host/wasmtime/wasmtime_module.rs).
The native threaded solver would stay outside as a client.

The [server licence](https://github.com/clockworklabs/SpacetimeDB/blob/v2.19.0/LICENSE.txt)
is BSL 1.1. Its grant permits one production instance per application or
service and excludes the defined database service. It names 11 December 2031
for AGPLv3 with a linking exception, with an earlier fourth-anniversary clause.
Check licensing before scaling out. Keep it optional behind an account,
permissions, inventory or chat interface. Give each item one authoritative
owner so a dig never depends on two databases committing together.

**Integration by file** (paths relative to each crate's src directory)

- Ground `domain.rs`, `tick.rs`, `atlas.rs` and `archive.rs` need guest rigs
  at ranks 20/110, many foci and persistent differences. The pickup save
  currently panics. Vehicle needs a full rig checkpoint. Bodies owns joints.
- Ground `workers.rs` must budget its process pools across worlds. Keep
  `domain.rs` and `imprint.rs` atomic IDs and systems `graph.rs` names local.
  Allocate persistent IDs per world. Systems `clock.rs` needs bounded per-seat
  input and dated snapshots independent of the drawing thread.
- Lab `field.rs` needs one helm, taps and orders per player. Split trusted
  Reset, Tune, Step and Pack from checked Enter, Tree and Stroke requests.
  `desktop.rs` and `pilot.rs` should consume a client view. Keep the global
  replay counter in `replay.rs` out of world time.
- App `session.rs`, `router.rs` and `saves.rs` select local or remote play
  and route saves to the host. Core `save.rs` can import legacy RON entities,
  which lack chunk contents. Deprecate core `chunk.rs` and migrate terrain generators to cube addresses.
