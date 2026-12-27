# Engine recordings

Each bank contains only sound generated on a simulated dyno. See
[NOTICES.md](NOTICES.md) for the simulator, solver and header licences.
The simulation uses engine-sim at `85f7c3b959a908ed5232ede4f1a4ac7eafe6b630`
and simple-2d-constraint-solver at `e009f4ff1c9c4c5874e865e893cdb62e208fb2b3`.

[bake.py](bake.py) lists the stock road engines and the 2.785 L outboard.
[common.json](common.json) supplies the shared petrol, flow, cam, ignition
and acoustic settings. Displacement, cylinders, compression, crank inertia,
idle, redline and manifold volume come from the simulator designs in Oxel.
The following acoustic layouts are estimates where the designs omit details.
Cylinder numbers start at one. Opposite heads carry odd and even numbers.

| Engine | Layout | Firing order |
| --- | --- | --- |
| Pickup | Even-fire V6 | 1 6 5 4 3 2 |
| Rally | Inline four | 1 3 4 2 |
| Motorcycle | Parallel twin | 1 2 at 0° and 270° |
| Buggy | Opposed four | 1 3 2 4 |
| Six-wheeler | Cross-plane V8 | 1 8 7 2 6 5 4 3 |
| Outboard | Inline four | 1 3 4 2 |

The dyno solves pistons in one equivalent row, with journal and cam angles
relative to each bore. Each physical head has its own exhaust collector.
The runner lengths and losses differ before the merge. Bore and stroke
are equal. Estimated filling differences of up to 8% scale the pressure
contribution of each cylinder. They do not change the car's torque.
The player varies strength and timing at each ignition. Its idle strength
spread of 5.5% RMS uses the scale of [measured charge variation at idle](https://doi.org/10.1016/S0082-0784(98)80059-3).

The dyno's air noise and jitter are zero. The one-microsecond decay in
[common.json](common.json) leaves just one nonzero tap after quantization.
The game computes the exhaust response at 48 kHz from travelling waves in
the pipe, two expansion chambers and an open end. Separate damped modes
radiate induction at the air box and combustion, valve and injector impacts
at the head. All estimates describe stock vehicles. The lab places the
three sounds independently and applies the cabin filter only inside.

## Rebuilding

The offline dyno executable is external and is not distributed here. With
that executable, Python 3 and NumPy, run the following from this directory.
Use fresh input filenames and a new output directory within the baker's
configured roots. Omit the `--bake` pair to repack existing captures.

```sh
python3 -I bake.py "$CAPTURES" --bake "$BAKER" "$INPUTS"
```

Each speed holds two mono tracks, throttle closed and open. The packer takes
whole cycles after at least a second of ignition, checks the pressure
level cycle by cycle, crossfades at matching crank angles and lines up
the firing fundamental across speeds. Of the possible whole-firing shifts
it picks the pair that best preserves the other orders across load and
speed blends. This gives relative phase. The external recorder supplies
no absolute crank reference for the first cylinder.

Each dry track stores about 1.5 s at 11.025 kHz. A weak cycle in either
take shortens both layers together, leaving at least one second of steady
pressure. The player uses the exact length in firings to recover the speed
at 48 kHz, including between anchor speeds.

Each record starts with rpm (u16), cycles (u8), cylinders (u8) and frame
count (u16), followed by pairs of signed 16-bit samples, closed then open.
All multi-byte values are little-endian. Records are in ascending speed order.

## Listening check

The recordings below serve only as references. The exterior
3.2 L V6 [front](https://freesound.org/people/EvanBoyerman/sounds/754778/),
[exhaust](https://freesound.org/people/EvanBoyerman/sounds/754777/) and
[acceleration](https://freesound.org/people/EvanBoyerman/sounds/754775/)
recordings by EvanBoyerman are CC BY 4.0. The shotgun microphone faces
the engine. The lavalier above the tailpipe favours exhaust over induction.
The public MP3 previews limit comparisons at the highest frequencies.

To check half orders, sum whole cycles in crank coordinates and compare
the two turns. Subtracting retains the half orders, adding retains the
whole orders. The bank test checks both loads and blend midpoints. A separate
mixer test guards the power above 2 kHz. The acceleration take measured
about −20 dB relative to total power over its first 65 one-second windows
(median), and −11 to −13 dB during the hard pull at 7–15 s.

Run `cargo run --profile play -p oxel-machine-sound --example drive -- OUTPUT`
to render five pickup drives and an isolated sweep to stereo float WAV offline. For
listening comparisons, match whole takes to −20 dBFS RMS with a 0.97 peak
ceiling before converting to 16-bit PCM.
