# Engine recordings

Each bank contains only sound generated on a simulated dyno. See
[NOTICES.md](NOTICES.md) for the simulator, solver and header licences.
The simulation uses engine-sim at `85f7c3b959a908ed5232ede4f1a4ac7eafe6b630`
and simple-2d-constraint-solver at `e009f4ff1c9c4c5874e865e893cdb62e208fb2b3`.

[bake.py](bake.py) lists the stock road engines and the 2.785 L outboard.
[common.json](common.json) supplies the shared petrol, flow, cam, ignition
and acoustic settings. Displacement, cylinders, compression, crank inertia,
idle, redline and manifold volume come from the simulator designs in Oxel.
The dyno has one bank of cylinders. It approximates each layout with even
firing, square bore and stroke and an estimated header. Its impulse response
is synthetic. There is no recorded impulse or game audio in these files.

## Rebuilding

The offline dyno executable is external and is not distributed here. With
that executable, Python 3 and NumPy, run the following from this directory.
Use fresh input filenames and a new output directory within the baker's
configured roots. Omit the `--bake` pair to repack existing captures.

```sh
python3 -I bake.py "$CAPTURES" --bake "$BAKER" "$INPUTS"
```

Each speed holds two mono tracks, throttle closed and open. The packer takes
whole cycles from the later part of the recording, crossfades at matching
crank angles and lines up the firing fundamental across speeds. It stores
about 0.64 s per track at roughly 24 kHz. The player uses the exact length
in firings to recover the speed at 48 kHz, including between anchor speeds.

Each record starts with rpm (u16), cycles (u8), cylinders (u8) and frame
count (u16), followed by pairs of signed 16-bit samples, closed then open.
All multi-byte values are little-endian. Records are in ascending speed order.

## Listening check

The comparison recording is [jodybruchon's pickup with the window open](https://freesound.org/people/jodybruchon/sounds/519577/)
(CC0). Over two-second windows of its high-quality preview, the fraction of
power above 2 kHz ranged from about −37 to −17 dB. This is a broad check
for missing upper harmonics and excessive hiss. The microphone is inside a
moving truck and also picks up the road. A second [idle and revving take](https://freesound.org/people/jodybruchon/sounds/433866/)
by the same recordist (CC0) checks the balance of low orders and air noise
at idle. Both recordings are for measurement only.

Run `cargo run --profile play -p oxel-machine-sound --example drive -- OUTPUT`
to render the five pickup drives to stereo float WAV without a device. For
listening comparisons, match whole takes to −20 dBFS RMS with a 0.97 peak
ceiling before converting to 16-bit PCM.
