# One world for the driver and the passenger

This is the design. The [headless proof](../crates/oxel-server/README.md)
measures a straight drive, shared contacts, eight drivers, background saves
and joining a changed world.

## Authority and control

One server steps the world by elapsed time. Replaying input on every machine
would require identical steps, arithmetic and neighbours. Players send
controls and get back the resulting state. A solo game runs the same host
in process, borrowing snapshots directly. Networking off costs no sockets,
buffers or extra passes. Resolve settings game, world, then scene.

`oxel-server` runs without a window. Games supply rules. `oxel_server::net` owns
[the messages](../crates/oxel-server/src/net.rs) and transport. Datagrams carry
replaceable motion, at most 1,200 B or the negotiated limit. Keep reliable
action, checkpoint and bulk streams independent. Announce each origin
change reliably. Extend the velocity field before exceeding ±327.67 m/s.

Aim for 60 simulation steps per second. Take the last wall interval, up
to 1/15 s. Vehicle still integrates at 1/240 s or finer. If a step takes
longer than the cap, slow the whole world together and discard the excess
wall time. Never accumulate catch-up steps. Send a reliable 17 B `Pace`
with each publication (tag 6, simulation time as u64 µs, step and observed
wall interval as u32 µs). Report the ratio to the players and clear the
warning at normal speed. Keep 20 Hz as a simulation-time target, publishing
once when a step crosses one or more deadlines.

Each seat has one latest command and one pending view. Its worker owns
the connection, sends the difference from its last installed view and
checks the result. The host takes available inputs at the start of each
step and never waits for a client to finish a frame. Ignore older sequences,
renew the seat before wrap and brake after 250 ms of simulation without
input. Number one-shot actions and apply once. At 20 Hz send
time, last applied input and newest mover state as a difference from the
last acknowledged pose. On a missing base send an absolute pose. Keep movers
out of terrain history. Estimate clock offset from round trips. Interpolate
others two snapshots behind. In the proof, extrapolate up to 200 ms
before holding. At 150 ms RTT, two missing or reordered poses readily
outlast a 100 ms horizon. Keep that horizon configurable per kind of mover.

**Driving.** Respond within a frame. Keep 500 ms of dated controls, step
lengths, suspension, wheel spin, drivetrain and contact bricks. Restore the
authoritative rig and ground at the same instant. Replay unacknowledged
inputs on a private overlay. Discard predicted ruts before applying confirmed
ones. If a brick arrives late, replay from coarse contact again with the new
data. Correct physics immediately. Blend the view over 80 ms below 25 cm,
snap on teleports or broken joints. Target p95 corrections below 10 cm.
At 100 km/h a 30, 80 or 150 ms round trip covers 0.83, 2.22 or 4.17 m,
plus up to 1.39 m between snapshots.

One solver owns both impulses and all shared soil for touching cars, pushing,
towing and riding on deck. Predict against remote proxies, or replay both
rigs from a common checkpoint when they push. Send a joint correction on
contact or release. Show passengers relative to the deck at the same time.
Only the host attaches, breaks, damages or transfers control.

### Traffic per interested peer

These are budgets before transport overhead.

| Source | Assumption | Bytes/s |
| --- | --- | ---: |
| Controls | tag + sequence + throttle, steering, brake = 8 B × 60 | 480 up |
| Vehicle, person, boat or loose body | 4 B id, 12 position, 8 quaternion, 6 velocity, 6 spin, plus 13 B per snapshot packet | 980 alone at 20 Hz, 245 at 5 Hz far, asleep 0 |
| Four tyres at 100 km/h | 27.78 m/s ÷ 0.140625 m × 4 × 2 cells across × 4 B of height and packing | 6,321 new payload, before resending earlier cells |
| Boat wake | 64 active samples × 6 B height and two flow components, 10 Hz | 3,840 payload |
| Falling tree | 32 B break event, 2 moving pieces at 20 Hz in pairs | 1,700 while falling, then one resting record |
| Smoke | one 24 B source update at 5 Hz | 120 plus shared air changes if physical |

A full 16 × 16 height brick costs 612 B including the cube envelope.
Two strips at 100 km/h cross 24.7 cubes/s, about 15.1 kB/s sent once.
Seed grass and distant clouds locally. Derive dust and spray from emissions.
Physical smoke, water, heat and wind stay authoritative.

## What the server needs from oxel-chunks

**One world commit.** When water crosses a border, publish both sides
together. The server stages a list of changes against one parent. Sum signed
integer differences across all cells in a wider checked accumulator per
quantity. Require equality with named sources and sinks such as rain, a
bucket or an outlet. Only the host grants sources and checks available stock.
Chunks verifies totals, stores immutable objects and advances the head
atomically if the parent still matches. Otherwise revalidate. Pin one root
per step. The store owns `Commit`, `Object`, `Band`, `Edit`, `Supply` and
[the octree](../crates/oxel-chunks/src/world.rs). The host owns permission,
merge order, interest and publication.

**Join.** Use the object model of [Scion](https://www.anthropic.com/engineering/redesigning-source-control)
and its [independent specification](https://github.com/CarterT27/scion/blob/main/SPEC.md#10-fetch-protocol-and-daemon-cache).
Both disks hold the same hashed octree. The root binds world, seed, generator
and schema. Generate absent cubes. A missing referenced object must be fetched.
Start at the advertised root, skip complete local subtrees and request missing
objects by hash. Batch siblings and send several tree levels together.
Verify before import. Switch roots only after required coverage arrives.
No chain replay or server-side client inventory. Bind one grant to the
ticket and a server-selected subtree. Only a verified parent opens access
to its children. A fetch at depth zero walks cached parent hashes without
sending those objects again. Discard the grant at the end of the join.

**Bands.** Cut a quantity's single ordered array into disjoint objects.
Step 64 first, then only samples added by 32, 16 and so on. Retain the hash
of each omitted band for later refinement. Contact, awake places and distance
to all observers decide physics. Pixels select drawing only. Tier flux and
visible seams remain separate problems.

**Live edits.** Predict privately. Propose numbered groups at a known parent.
Check seat, reach, rights, amounts and schema. Order by step, player and
action. Two shovels can debit 3 kg and 2 kg from one cell and credit 5 kg
to its neighbour. Reject a whole proposal on shortage. Deduplicate retries.
The registry selects addition, maximum for high-water marks or replacement
for recomputed compaction. Reject stale replacements.

Publish parent, new root, version and slice count. Each [OXCB](../crates/oxel-chunks/src/diff.rs)
diff carries world, cube, quantity, box, step, before and after versions, rule
and values. Push slices to nearby holders. For partial views include changed
ancestor hashes and proofs of the relevant bands. Stage all changes before
switching. On a gap pause that view and fetch the tree. Retire the guess.
For a durable frame the store can commit the exact OXCB bytes alongside
the changed keys and resulting bands. Use the same slices for network
and upload. An older client recovers from a snapshot without replay.

**History and durability.** Aim for 20 publications/s at contact, 10 nearby,
2 medium, 0.5 far and none asleep (3, 6, 30 or 120 steps at 60 Hz). Publish
interacting tiers together. Prioritise contact, distance then recency.
Keep 10 s of roots, one per minute for an hour, named saves and active
readers. Fork by pinning a root. Reclaim unreachable objects in the background.
At 20 Hz, 10 new 512 B bands per commit cost 368.64 MB/h before deduplication
and metadata. [One simulated hour](../crates/oxel-server/README.md#return-after-an-hour)
at eight changed bands/s grew the file by 140.38 MB before reuse.

**Play continues through a disk stall.** Number live frames at 20 Hz and
durable commits independently. In the proof, the host and each viewer use
`WorldStore::memory` for live roots. Repair a gap from this tree even when
the last disk save is several seconds old. Hand one immutable snapshot at a
time to the [save worker](../crates/oxel-server/src/save.rs) once a second.
While it writes, merge further changes by band. Preserve the latest replacement or
reset and the net signed source amounts, including both sides of a transfer.
Retire only the acknowledged prefix. Under pressure release old replay frames
and unpinned history first. Never discard the current dirty state.

For the eight-player hour, a stalled writer leaves 128 distinct changed
bands of 512 B, or 65,536 B of pending values. At most one frozen batch
can hold another 65,536 B, plus keys, source totals and allocator overhead.
The bound grows with the distinct places touched, even in an infinite world.
Send reliable `SaveLag(age_ms: u32)` above five seconds, then zero on
recovery. Keep driving and digging. Only confirm purchases and account
transfers after durable acknowledgement. Drain on a clean stop. A power cut
loses everything since the last successful sync, possibly the entire stall.
Reopen the last verified root, change epoch and rejoin by stable identity.

Save [entities and active ground](../crates/oxel-server/README.md#what-an-exact-restart-needs),
identities, joints, clock, allocator and game schema with the root.
Sync the manifest last and retain its predecessor. Preserve
unknown minor fields and migrate major changes into a new generation.
Refuse incompatible generators and clients.

## Capacity and integration

At 60 updates/s, reserving four of 16 processors leaves 200 core-ms per
update. Reference medians exclude drawing. If each island used one core,
the optimistic work ceilings would be as follows.

| Scene | ms per step | Independent islands at 60/s |
| --- | ---: | ---: |
| Grounds dirt | 1.7 | 117 |
| Divide route | 2.2 | 90 |
| Lake slip | 8.3 | 24 |
| Lake trees | 26.7 | 7 by work, misses deadline even alone |

Divide by actual cores occupied, then check serial paths and tails before
setting player limits. Nearby players share terrain, weather and water.
Add one rig per driver, up to 28 contact pairs among eight rigs and each
peer's visible set. Eight separate slips cost 66.4 ms combined. Taking a
quiet detached 1.5 ms water pass from 60 to 5 Hz would save 1.375 ms per
update on average. The 22.9 ms idle guest pass at the trees needs sleep.

**Admission.** An identity provider verifies a short-lived ticket over a
protected connection. Bind player and seat server-side. Accept bounded
controls and nearby actions only. Check ownership, reach, cooldown, schema,
sizes and rates before work. Cap each peer at 120 inputs/s, 16 actions/s,
64 pending actions and 256 KiB/s. Bound records to 1 MiB. Restrict hash
fetches to authorised subtrees. Reject arbitrary addresses, paths, saves,
poses and tuning. Limit dirty space per player and world, reserve checkpoint
space, rate-limit logs and disconnect repeat offenders.

**Transport.** The [local transport](../crates/oxel-server/src/net/transport.rs)
uses Quinn. The proof pins a fresh certificate and checks a test ticket
before handing out a seat. A production issuer supplies expiry, audience
and identity. Only loopback addresses are enabled in the rig. Quinn offers
congestion control, datagrams and independent reliable streams. Prefer
renet2 if browsers are required at launch. The Rust entries offer MIT or
Apache-2.0.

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

- Ground `domain.rs` already accepts guest rigs through `step_among`.
  The [eight-driver test](../crates/oxel-server/README.md#eight-drivers)
  measures contact and the rest of the guest pass separately. Both layouts
  miss the deadline before publication. Expose independent wheel work for
  guests at rank 25 in `tick.rs`. Extend `atlas.rs` beyond one driver and observer.
  The ground and pickup save hooks panic. Add active state to `archive.rs`.
  Vehicle needs a full rig checkpoint. Bodies owns joints.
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
  which lack cube contents. The landscape source regenerates clean cubes by address.
