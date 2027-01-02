# Engine recordings

The pickup and motorcycle use the microphones credited in [NOTICES.md](NOTICES.md).
Their drivelines set crank speed. Pressure follows a pair of overlapping
720° cycles selected anew at each revolution pair, including on overrun.
The pickup counts six compression strokes per cycle. The twin counts two,
preserving the 270° and 450° gaps within each recording. Idle comes from
another Yamaha using the CP2. The on-road recording is of a smaller 270°
parallel twin. Above the top recorded speed, about 7400 rpm, the player
transposes the fastest cycles to the actual engine speed.

`Drive::recorded = false` selects the simulated engine described below.
The other engines use the simulated banks. The motorcycle's final drive
and tyres [play separately](../../oxel-audio/recordings/NOTICES.md).
Their speeds come from the wheel and contact patch. The ratio and
transmitted axle torque give the estimated power lost at the clutch.

Run `cargo run -p oxel-machine-sound --example twin -- DIRECTORY` for a
matched motorcycle and pickup on the same throttle course. It writes
telemetry and three microphones for each vehicle, including the rider's
seat and a stationary listener. It uses no output device.

The pickup closed-throttle bank runs from about 875 to 5540 rpm. Follow the
falling revs of the 350 into the slower Caprice, then the idle cycles.
Fuel can come back while the throttle is still shut. The pressure of
the last compressions falls with crank speed after ignition is off.

For the lift test, use the Caprice from 12.80 to 16.25 seconds in mono at
48 kHz. Measure RMS every 50 ms against the median of the 50 ms windows
from 48 to 52.5 seconds. The quietest interval is 0.82 dB below idle
and the largest step between adjacent intervals is 4.91 dB. Sliding the
same pair one sample at a time gives 1.45 and 5.07 dB respectively.

Generate all seven dry exhaust banks from the workspace root with

```sh
cargo run --locked --profile play -p oxel-machine-sound --bin engine-bake
```

Append `-- DIRECTORY` to write to an existing comparison directory.
The tool needs no audio device, recordings or external simulator.

The [Rust dyno](../src/bin/engine-bake/dyno.rs) uses the gas model,
flame front, valve flow and pressure pickup adapted from engine-sim
at `85f7c3b959a908ed5232ede4f1a4ac7eafe6b630` (MIT).
[NOTICES.md](NOTICES.md) includes its licence and the notices for the
solver and headers used for the original C++ reference captures.

The [fleet](../src/bin/engine-bake/fleet.rs) uses displacement,
compression, crank inertia and speed ranges from the stock road and
marine designs. The exhaust dimensions and filling differences are
estimates. Cylinder numbers start at one. Opposite heads carry odd
and even numbers.

| Engine | Layout | Firing order | Idle / limit (rpm) | Crank inertia (kg m²) |
| --- | --- | --- | ---: | ---: |
| Pickup | 4.3 L even-fire V6 | 1 6 5 4 3 2 | 600 / 5800 | 0.25 |
| Sedan | 2 L inline four | 1 3 4 2 | 700 / 6800 | 0.16 |
| Rally | 2 L inline four | 1 3 4 2 | 1500 / 8800 | 0.07 |
| Motorcycle | 689 cc parallel twin | 1 2 at 0° and 270° | 1300 / 10000 | 0.035 |
| Buggy | 2.5 L opposed four | 1 3 2 4 | 800 / 6500 | 0.15 |
| Six-wheeler | 6 L cross-plane V8 | 1 8 7 2 6 5 4 3 | 650 / 5400 | 0.32 |
| Outboard | 2.785 L inline four | 1 3 4 2 | 700 / 6200 | 0.162 |

The [road designs](../../oxel-vehicle/src/fleet/mod.rs) set idle and
limiter speeds independently of the nearest recorded band. Inertia
includes the flywheel and is estimated. Each head has one collector.
The live exhaust uses two chambers and a tailpipe scaled to the
distance from intake to outlet. The pickup uses a longer return path
and models the two chambers as lossy volumes. The outboard also has a
submerged
hub and an idle relief.

## What the dyno solves

Each cylinder has a square bore and a rod 1.6 strokes long. Slider-crank
geometry sets volume. The indicated work left after the dyno absorbs the
mean torque changes flywheel speed within each cycle. The dyno estimates
this ripple once during warm-up and holds the mean speed exactly.
Each time step contributes pressure for the fraction of each audio frame
it covers, so a constant pressure stays constant through speed changes.

[Gas volumes](../src/bin/engine-bake/gas.rs) exchange mass and
enthalpy through ports with choked flow and backflow. The cam curves
set effective area. The flame grows across the bore and towards the
moving piston. Wall heat transfer and the work of expansion cool the gas.
The two intake boundaries hold 38% and 100% of atmospheric pressure.
These approximate light and full load. Each primary feeds a collector
shared by its head. Runner pressure reaches the merge with a delay
based on length and an estimated hot-gas sound speed of 530 m/s.
The dry pickup combines pressure with 0.4 ms times its rate of change.
The game adds the downstream pipe, intake and mechanical sounds at 48 kHz.
The dyno does not set vehicle torque.

## Loops

The [packer](../src/bin/engine-bake/main.rs) discards eight complete
cycles before recording. Combustion efficiency varies slightly from spark
to spark with a fixed seed. The last cycle fades into the cycle preceding
the first at matching crank angles. Filtering and resampling happen on
the entire periodic trace. Both loads and all speeds share the same
firing phase. Of the possible whole-firing shifts, the packer picks the
pair that best preserves half orders across load and speed blends.

The dry tracks sample at 11.025 kHz. The sedan stores roughly 0.375 s per
track to fit eight speeds and both loads within the 3 MB fleet budget. The
other six banks keep their original 1.5 s tracks. The player uses the
exact length in firings to recover the speed between anchor speeds.

Each record starts with rpm (u16), cycles (u8), cylinders (u8) and frame
count (u16), followed by pairs of signed 16-bit samples, closed then open.
All multi-byte values are little-endian. Records are in ascending speed order.

## Comparison with the C++ dyno

Medians over the same 43 speeds and two loads, before the player adds
the exhaust pipe and other sources. The spectrum uses whole loops.
Firing power is the share at the bin for cycles times cylinders.

| Dry track | C++ | Rust |
| --- | ---: | ---: |
| RMS relative to full scale | 0.190 | 0.190 |
| Firing power | 52.6% | 51.7% |
| Power-weighted mean frequency | 169 Hz | 158 Hz |
| Power above 2 kHz relative to total | −39.2 dB | −35.5 dB |
| Half-order power divided by whole-order power | 0.103 | 0.227 |

The Rust banks have more energy above 2 kHz and a stronger difference
between successive revolutions. The largest step at a loop boundary was
3.37 times the RMS step within its track, against 3.45 for the reference.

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

## Between firings

Use the file-only engine stand to isolate starting, stalling, a governor
cut, an unloaded flare, rich lift-off, engine braking, immersion and a
full pull.

```sh
cargo run --locked --profile play -p oxel-machine-sound --example transients -- OUTPUT
```

The stand supplies a speed trace except where the starter, applied load
or unloaded crank sets the speed. It holds ignition off briefly while
cranking. The missed shift is a scripted neutral interval. There is no
gear rejection signal in the automatic transmission.

The player keeps turning the cam and ring gear when the crank turns
without firing. The fuel and air flows give an estimate of how many
charges to skip. A rich charge can leave fuel in the exhaust. A short
pressure front needs fresh oxygen and a hot header as well. The residence
time, wall cooling and ignition threshold are estimates. Under water the
boat splits the cooled gas between the hub and an above-water relief.

A fast pull drives short-lived structures in the jet leaving the pipe.
The pressure amplitude follows the fourth power of estimated discharge
speed, based on [subsonic jet power scaling](https://ntrs.nasa.gov/api/citations/19670024131/downloads/19670024131.pdf#page=14).
The [Strouhal number](https://ntrs.nasa.gov/citations/19790050524)
sets their rate. The effective shear layer scale of 18 mm, outlet area
and radiation gain are estimates. The model describes a turbulent
source at the outlet and leaves the rest of the mix alone.

## Truck comparisons

The pickup follows the [GM LV3](https://gmauthority.com/blog/gm/gm-engines/lv3/).
Its two heads alternate. The lateral reaction at the mounts repeats every
two firings, or 1.5 times crank speed. Both heads still excite the higher
casting modes in phase. The V8 and boxer follow their own bank sequences.
On the pickup a 78 Hz body mode carries this motion to the cab. The
outlet reflects a damped wave back through the pipe. Each of the two
chambers rolls off at about 140 Hz, leaving the faster flow fluctuations
audible above the exhaust note. Pressure pulses modulate the wake, and
the air box admits more of the turbulent sound with the throttle open.
These gains, losses and dimensions are estimates. An upshift changes
sound through the crank and the charge.
The gear number alone no longer cuts the sound during a loaded shift.

These Freesound recordings are listening references only. Each row gives
the median of one-second Hann windows of the high-quality MP3 preview
downmixed to mono at 48 kHz. Ignore frequencies below 20 Hz. The centroid
weights by power. Levels are relative to total power.

| Recording | Seconds | Below 200 Hz | Centroid | Above 2 kHz |
| --- | ---: | ---: | ---: | ---: |
| [Silverado 5.3 idle, Therancher01, CC0](https://freesound.org/people/Therancher01/sounds/610776/) | 5–11 | 75% | 245 Hz | −17 dB |
| [Dakota V6 cab, jodybruchon, CC0](https://freesound.org/people/jodybruchon/sounds/519577/) | 20–35 | 47% | 212 Hz | −30 dB |
| [Pickup passing under load, kyles, CC0](https://freesound.org/people/kyles/sounds/450825/) | 4–7 | 50% | 403 Hz | −17 dB |
| [V6 deceleration, EvanBoyerman, CC BY 4.0](https://freesound.org/people/EvanBoyerman/sounds/755997/) | 15–19 | 52% | 377 Hz | −18 dB |

The pass has −19 to −15 dB between 2 and 4 kHz. The earlier fast-pull
check used a sports car exhaust. The truck check includes the separate
paths from the block, intake and pipe. The idle reference is a V8, the
Dakota has an open window and a replacement exhaust, and the deceleration
mix combines two microphones. Road speed and crank speed are unknown.
Allow for these differences and for the 25 Hz bins of the listening tests.
