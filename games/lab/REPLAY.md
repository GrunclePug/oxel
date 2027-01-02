# Replays

`oxel-lab --headless` plays scripted input at a fixed 60 ticks per second and renders each of them offscreen. So two builds can be compared frame by frame. `--ticks 144` takes another number of ticks, and the script then still counts sixtieths of a second. It steps the world in line with the frames, while the window steps the same code on a thread of its own.

```sh
cargo run --profile play --locked -p oxel-lab -- --headless --no-hud \
  --map divide --scenario route --script games/lab/replays/field.json --frames 361 \
  --capture target/captures/field --every 60 --metrics target/captures/field.json
```

`--map` takes divide, lake, grounds, playground, snow, planet or hall. `--site`, or `--scenario`, picks where on it to begin, and `--help` lists the names. `--craft` picks what the player is in.

`--headless --craft person --base-body` shows the adult reference in fitted
boxer shorts. Use it for pictures of a pose, including a driver in a seat.
It loads the reference in place of the usual models for this replay only.
Deposits belonging to the outdoor clothes stay out of these pictures.

`--map hall --site dam-break-box` shows one scene of `oxel_validation::scenes`, which begins at frame 0. `rescue` begins it again, and `--no-hud` leaves out the board with its curve.

`--map grounds` has a strip each of dry dirt, gravel, dry sand, wet sand, mud and flooded mud: `--site` dirt, gravel, sand, wet-sand, mud or flooded.

`--map playground` starts on foot at a [measured obstacle course](PLAYGROUND.md).

`--map snow` has a strip for each kind of snow: `--site` powder, settled, old, slab, wet or deep, and a slope and a bank. The script `snow.json` is one drive for all of them: a pass at full throttle, the same way back, and rear wheels that spin from a standstill. To compare two builds, or two kinds:

```sh
for site in powder settled old slab wet deep; do
  target/play/oxel-lab --headless --map snow --site $site --script games/lab/replays/snow.json \
    --frames 961 --every 40 --capture target/captures/snow/$site --trace target/captures/snow/$site.jsonl
done
```

`--capture` writes a PNG every `--every` frames and always the last one. `--from` leaves out all pictures before that frame, which is quicker. `--every` counts from frame 0 and not from `--from`: `--from 50 --every 40` saves frame 80 first. `--metrics` summarises frame times and the final state. `--timings` writes one JSON line per frame with wall times, what each system of the tick took and the graphics card's time per pass, and `--trace` one with the physical state, on a map with trees also the force in the cable and what became of the tree. Its `unrest` lists the tiles that have not come to rest, and why. Leave out `--capture` when timing, and run nothing else on the machine. `--blind` with `--trace` or `--timings` draws nothing, so a script can be tried, and its ticks measured, where there is no graphics card. `--sparse` draws only the frames that `--capture` saves, which makes a film at `--every 2` nearly twice as fast. A tick that has not ended after 20 s ends the replay with an error that names it.

The trace and the window session log include a `driver` record for the craft
under control. Heading and lean are in radians, positive to the left. An engine
adds rpm and firing state, a gearbox adds the selected gear, and `reason`
carries any dashboard warning. The top-level wheel and pose records continue
to describe the pickup.

`draw_cpu_ms` in the timing log breaks down the wall time of each rendered frame after building the mesh. `submit` measures the queue call, `wait` the time until the submitted work finishes. With the HUD, `submit` includes painting the panels and finishing the command encoder. Use `--no-hud` to see `finish` separately. The wait overlaps the times in `gpu_ms`, so do not add them. The desktop runs the simulation in parallel and does not wait on the card after each frame.

`tools/lab/compare.py` plays every script in `replays/` on two builds and says where they part:

```sh
python3 tools/lab/compare.py old/oxel-lab target/play/oxel-lab
```

Replays begin with generated terrain. `--store DIR` opens and updates slots under that directory. Use a new directory to record from scratch or reuse it to continue. `--no-store` explicitly disables saving. The [terrain film](README.md#watch-the-terrain-survive-a-restart) shows both runs.

The last `--blind` trace includes the terrain detail loaded by the final save. Use `--frames 1` with probes to check a slot without driving. Earlier traces show what the simulation could see on that tick, including any coarse previews.

A script is a list of changes. Each applies before its `tick` and holds until changed again.

```json
[
  {"tick":0,"yaw":-0.52,"pitch":0.32,"range":8.5,"throttle":1.0},
  {"tick":80,"throttle":0.0,"brake":true},
  {"tick":100,"target":[0,1,3],"range":5.0,"brush":{"tool":"soil","material":"sand","point":[0,0,3],"radius":1.2,"strength":1.0,"moisture":0.05}},
  {"tick":150,"brush":null},
  {"tick":160,"follow":true,"brake":false,"steer":0.3}
]
```

| Field | Meaning |
| --- | --- |
| `craft` | get into pickup, sedan, rally, buggy, sixwheeler, motorcycle, crate, boat, skiff, person, and on Lake lander, rocket or orbiter. One that is not on the map yet appears beside the last. The person looks out of their own eyes at a `range` below 0.5 |
| `throttle`, `steer` | −1 to 1, in every craft |
| `keys` | the keys of the craft that are held, `["ShiftLeft","B"]`. `[]` lets go |
| `press` | taps keys of the lab once, as a finger does: `["E"]` gets out, or into what is near |
| `place` | go to another place, as with a click in the panel of places: `{"map":"lake","site":"slip"}` |
| `restart` | `true` saves the terrain if a store is open, rebuilds this world and reopens its slot. Set `target`, `yaw`, `pitch` and `range` in the same line for the first view |
| `fly` | glide the detached camera to another target in seconds while keeping its viewing angle, e.g. `{"to":[0,1000,-2000],"seconds":2}`. A new target, follow command or place ends the flight |
| `drive` | steer through places at a speed in m/s and brake at the last: `{"to":[[0,20],[12,30]],"speed":8}`. A place may name the speed on the way to it, backwards when negative: `[12,30,-2]`. On foot, walk there. `null` lets go. A drive with a fixed `throttle` and `steer` ends elsewhere after each change to the ground, this one does not |
| `watch` | look at the craft from outside: `{"from":[20,4],"height":1.7}` stands at a place, `{"beside":[12,3,0]}` keeps to its left, above and ahead. `null` goes back behind it. The world does the same as without |
| `set` | turn parameters, by their path and in SI: `{"boat/engine/total power":1000000}`. `null` puts one back, or all below a path. `picture/finish/exposure`, `contrast` and `colour` are those of the picture. An unknown path ends the replay. One of an older version is converted, or named on the terminal if it is gone for good |
| `brake`, `fourWheelDrive`, `diffLock`, `lowGear` | true or false |
| `tyre` | highway, allTerrain, offRoad, mud, chains |
| `yaw`, `pitch`, `range` | camera angles in radians and distance in metres |
| `camera` | where to look from, by the name in the panel: `behind`, `orbit`, which does not turn behind, or out of the craft, `bonnet` and `cab` of the pickup and sedan, `bow` and `helm` of the boat. Out of it `yaw` counts from straight ahead and `pitch` from where the eye looks by itself, and `range` says nothing. A new `craft` or `place` starts looking ahead, so turn the view in a later line |
| `aboveWater` | hold the eye this many metres above the water, or below it when negative, on the side where `yaw` puts it. Over land it counts from the ground. `null` lets go |
| `target`, `follow` | detach the camera to a point, or follow the truck again |
| `brush` | tool (drive, excavate, soil, water, blast, grade) at a point, held until null, or one click of it with `"click":true` |
| `tree` | tie the cable of the pickup or the boat to a tree, or let go of it when it is tied. On foot, saw a tree through. `null` takes the nearest tree, and `[[x,y,z],[x,y,z]]` the first one on the way from one point to the other. The `keys` Q and Z wind the cable of the pickup in and out |
| `column` | release a cylinder of material once: point, radius, height, material |
| `rain`, `temperature`, `tide` | mm/h, °C, true or false |
| `fires` | replace the burning sources in this world. Each has `at` in metres from the anchor, `radius` in metres, `heat` in watts and `smoke` in kg/s. With clouds set to Store, `[{"at":[0,2,38],"radius":6,"heat":24000000,"smoke":0.3}]` starts a rising plume. Send `[]` to stop supplying it. Smoke already aloft keeps drifting |
| `wind`, `windTowards` | m/s at 10 m above the ground, and the way it blows in radians from +Z towards +X. Each map starts with its own |
| `sky` | weather that passes instead of the four above, but for the tide: `{"hour":17,"pace":60}` with the hour by the sun and the seconds of the planet in one of the game, and `day` since New Year unless the season of the map will do. `null` goes back |
| `skyPace` | another pace, without a new day |
| `relocate`, `rescue` | place the truck, or put it back on its wheels |
| `view` | 0 image, 1 materials, 2 moisture |
| `configuration` | turn every parameter as a saved configuration has it, by its name or from a file |
| `panel` | open sites, setup, help, telemetry, tyres or parameters, or null to close it |
| `search` | what stands in the search of the panel of parameters |
| `probe`, `probes` | points to include in the trace |
| `anchor`, `targetCell`, `relocateCell` | signed cell addresses, for places too far away for metres |

Distances are metres, Y is up and the truck starts facing +Z.

For a repeatable drive, set `"set":{"driving help":"full"}`, `"some"` or
`"off"`. With `"by device"` a replay starts on the keyboard setting, full.
At `--map lake --site slip`, [row the skiff](replays/skiff-row.json) for
560 frames or [stand at the rail and right it](replays/skiff-stand.json) for
610 frames. Hold J and K together to row, either one to turn. I stands up,
U and O shift weight to port and starboard, and B pulls the boat upright
and bails it. W and S run the outboard, A and D turn its tiller.

On wheeled vehicles `"keys":["B"]` holds the handbrake. Release it with
`"keys":[]`. The trace records the selected level in `input.drivingHelp`
and the brake in `input.handbrake`. A held handbrake or a double press of
the throttle suspends help without changing the selection. See
[the rally drive](replays/driving-help.json) and [the equipment on each
vehicle](../../crates/oxel-vehicle/DRIVING.md).

At `--map grounds --site gravel --craft sedan`, [the sedan drive](replays/sedan.json)
starts on road tyres with factory aids. It shows the gauges and bonnet, then
the brake lights as the car stops. The driver gets out and back in. Take 541
frames. At the same site [the night views](replays/sedan-lamps.json) show the
low beams from outside and inside, then the three stop lamps (241 frames).
For the engine sound from the cab and behind, set
`OXEL_SOUND` to an existing directory and run the lab test
`the_sedan_is_audible_from_the_cab_and_behind`. Its four-second drive records
`sedan.wav` independently of the silent replay.

At `--map divide --site route`, use `loose-ground.json` for the buggy
and motorcycle. They back away from the snow-covered rock and turn
around it. Use `loose-ground-run.json` for the rally car and six-wheeler,
which are already beyond the rock when the others need to reverse.
Both drives take 1141 frames.

## Desktop timings

Open Telemetry with `Tab`. Each clock keeps its own distribution until **Reset** or `F3`. The next picture sets the starting time. Counts are strictly over each budget, so a 60 ms interval appears in all three counts. The last long interval is over 16.7 ms, timed from reset. A CPU lap is named only if it took more than half the interval. The last GPU span over 16.7 ms and its longest measured pass are listed separately at the time that picture was submitted. CPU and GPU work overlap, and a queue can delay one picture with work from another.

- **Frame** measures the interval between successive returns from presenting a picture to the window. A compositor may show it later. **Draw CPU** covers the main thread from image acquisition through submission, including the panels and any driver wait in submission. It excludes waiting to acquire the image and the present call.
- **Step CPU** measures each simulation step in wall milliseconds. A picture may cross zero, one or several steps. **Sim** measures time between the two moments drawn, including the fraction between steps. It stops during a pause.
- **GPU** spans the scene and instruments on the card. It is blank without timestamp support. Results arrive in batches of eight without waiting for the GPU. Late samples from before reset are ignored. With the panel closed and no log, only the total is timed, using the first and last passes when the card lacks timestamps outside passes.
- **1% low** is frames per second over the slowest one percent of the intervals, rounding the count up. Means and maxima are exact. Medians, nearest-rank p95 and p99 and partial buckets for 1% low use the mean within each bucket. With just one frame in the tail, 1% low uses its exact time. Buckets are a microsecond wide up to 512 µs and at most 0.4% wide after that.

`--session-log FILE` writes one JSON line per picture. `timing` holds the same statistics, including `motion`, `over_ms` in budget order and, when present, `last_long` and `last_gpu_long`. `picture` continues across resets. `present_ms`, `simulated_ms`, `steps`, `step_cpu_ms` (one per step), `blend`, `jumped`, `acquire_ms`, `instruments_ms`, `submit_ms` and `present_call_ms` describe this picture. `dt` is the interval in seconds between acquisitions. When GPU results arrive, `gpu_samples` gives the earlier picture numbers with their spans and longest passes in milliseconds. The writer holds one line open for the final batch. On normal exit it waits up to 100 ms for remaining results. A late or failed measurement is omitted.

## Films

A still picture hides an effect that changes its shape with every movement of the camera. `--film` shows it. It draws eight neighbouring frames of each effect, or as many as `--length` says, while the camera glides, turns, orbits and comes nearer, at the pace of someone who walks (1.4 m/s, 40° a second) and of someone who drives (15 m/s, 120° a second).

```sh
target/play/oxel-lab --film target/captures/film
target/play/oxel-lab --film target/captures/film --effect dust,mist --moves turn,orbit --pace walk --rate 240
target/play/oxel-lab --film target/captures/film --alive
target/play/oxel-lab --film target/captures/film --effect ground --moves glide --length 240 --rays
target/play/oxel-lab --film target/captures/film --headless --script drive.json --frames 300
```

Each effect has a place of its own: dust, mist and powder are trails behind two tyres, drops and stones thin curtains in the air, and ground, snow-cover and water are places on the maps. waterline and under-water stand in the harbour of the lake with the eye at the surface and 0.8 m below it, and add a movement, dive, straight down through it. `--above-water -0.3` puts the eye of any film at that height over the water, and `--whole` saves every frame whole besides the sheets, as it comes. These clouds are made by hand, so the number says how they are drawn, whatever the tyres throw. With `--headless` the film is of whatever is in view where the replay ends, and nothing moves in it but the camera.

A sheet has three rows for each movement, cut out where most is wrong: the picture, what the effect adds to it, and what is left over between one frame and the next once the movement of the camera is taken out, four times as strong. A long film shows the six frames around its worst step, the one with most pixels that leap. Two shares of the effect stand beside them, and in `flicker.json` with a third number:

- **changes** is what differs from the next frame. The world stands still unless `--alive` is given, so all of it is wrong, but for the depth inside a cloud, which moves its near side past its far side, and for reflections, which do depend on the eye.
- **jitters** is what differs from the mean of the frames before and after. Even motion does not count. Use it with `--alive`.
- **leap** is how many pixels are more than 12 of 255 levels lighter or darker in the next frame, where there are most, and **after** is the frame before that. A shadow that turns into another all at once is lost in the shares, and shows here. Compare two films, for example with and without `--rays`.

The flicker of an effect is the worst of its movements, by the first in a still world and by the second in one that goes on. `still` must be exactly zero without `--alive`.

### Settings by place

Open Parameters with F2. Choose Game, World (the map) or Scene (the site on that map).
The controls edit the selected layer. Active shows which layer wins here, even if you
are editing a wider layer. Clear an override to inherit again. Saving keeps every map
and site in one configuration. Existing files with only `name` and `values` still work.

For example, load this file with `--configuration` to hide clouds everywhere except
on the lake, with a clear sky at its slip.

```json
{
  "name": "Clear slip",
  "values": {"features/clouds": false},
  "worlds": {
    "lake": {
      "values": {"features/clouds": true},
      "scenes": {"slip": {"features/clouds": false}}
    }
  }
}
```

A replay's `set` edits Game. Use `configuration` to change all layers together.
Low, Medium, High and Ultra set `drawing/detail` from 0 through 3, enable
`features/clouds` from Medium and `features/undergrowth` from High. They leave
`drawing/ray traced light` and `features/coats` alone. Rays require hardware support.
The light switch defaults to off. Turning it on selects one diffuse bounce,
sample reuse and filtering. For a single-frame reference, set
`picture/bounce samples` to 256 on the capture tick. See the
[ray lighting guide](../../crates/oxel-path/README.md) for replay overrides.

Turning coats off clears the material carried on vehicles. Turning clouds off leaves
rain and the day cycle running.

Under `features/distant vehicles`, set `enabled` to false to keep full wheel
physics everywhere. By default, an unattended car gets full detail within
60 m of a player or when it will come that close in the next second. The two
closest other awake cars within 180 m also get full detail. Change
`extra full vehicles` to budget those slots per scene. The margin keeps cars
from switching back and forth at the boundary. A detached camera has no vote.

Ground settings use the same layers. `ground/save limit` takes decimal GB.
`features/resolution/adaptive` selects graded or uniformly fine simulation.
Set each reach in metres under `features/resolution/{fine,half,quarter,eighth}/{x,z,above,below}`.
For example, `{"tick":0,"set":{"features/resolution/fine/x":9}}` extends the
finest tier east and west. Where ranges overlap, the finest tier wins.

On Lake, `{"tick":0,"set":{"features/launch pad/pin":true}}` keeps the
26 m square around the rocket pad at full resolution even from the beach.
Unpinned, give the pad its own rows under `features/launch pad/table`, for
example `features/launch pad/table/half/above`. Reset the group to follow
the map again. The [ground table](../../crates/oxel-ground/README.md)
lists the default distances and vertical limits.
