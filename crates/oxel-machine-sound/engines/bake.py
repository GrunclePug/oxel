"""Expand the fleet into single-bank, even-firing dyno descriptions."""
import argparse
import json
import math
import struct
import subprocess
import wave
from pathlib import Path

import numpy as np

# Litres, cylinders, compression, inertia (kg m²), idle, limit (rpm),
# approximate exhaust path (m) and speeds with whole 44.1 kHz cycles.
# See oxel-vehicle/src/fleet, oxel-burn/src/piston and oxel-boat/src/designs.
ENGINES = {
    "pickup": (4.3, 6, 11, .25, 600, 5800, 4.5, [600, 1000, 1500, 2100, 3000, 4000, 4900, 5600]),
    "rally": (1.998, 4, 12.5, .07, 1500, 8800, 3.9, [1500, 2100, 3000, 4000, 5400, 7000, 8400]),
    "motorcycle": (.689, 2, 11.5, .035, 1300, 10000, 1.08, [1350, 2000, 3000, 4200, 6000, 7350, 9800]),
    "buggy": (2.457, 4, 10, .15, 800, 6500, .98, [800, 1200, 1800, 2700, 3600, 4900, 6300]),
    "sixwheeler": (5.967, 8, 9.4, .32, 650, 5400, 4.6, [700, 1050, 1500, 2100, 3000, 4000, 5250]),
    "outboard": (2.785, 4, 9, .25 * 2.785 / 4.3, 700, 6200, .8, [700, 1050, 1500, 2250, 3150, 4500, 6000]),
}


def describe(name, litres, count, compression, inertia, idle, limit, pipe, speeds):
    d = json.loads(Path(__file__).with_name("common.json").read_text())
    d["name"] = name
    rpm = math.tau / 60
    d["engine"].update(starter_torque_nm=160 * litres / 4.3, redline_rad_s=limit * rpm,
                       dyno_min_rad_s=idle * rpm, dyno_max_rad_s=limit * rpm)
    d["ignition"]["rev_limit_rad_s"] = limit * rpm
    # Estimate a square bore and stroke, with a rod 1.6 strokes long.
    swept = litres * .001 / count
    bore = (4 * swept / math.pi) ** (1 / 3)
    d["connecting_rod"]["length_m"] = 1.6 * bore
    d["cylinder_bank"].update(bore_m=bore, deck_height_m=2.1 * bore + d["piston"]["compression_height_m"])
    d["cylinder_head"]["chamber_volume_m3"] = swept / (compression - 1)
    d["intakes"][0]["plenum_volume_m3"] = .0014 * litres
    d["exhausts"][0]["volume_m3"] = pipe * d["exhausts"][0]["collector_cross_section_area_m2"]
    d["kernel"]["reflection_spacing_s"] = pipe / 480
    angles = [2 * math.tau * i / count for i in range(count)]
    d["crankshaft"].update(throw_m=bore / 2, moment_of_inertia_kg_m2=inertia,
                           rod_journal_angles_rad=[a % math.tau for a in angles])
    # Lobe offsets are subtracted from the centreline in the baker.
    # Each valve event follows its plug around the crank.
    d["camshaft"]["lobe_fractions"] = [(-i % count) / count for i in range(count)]
    d["firing_order"] = [dict(cylinder=i, angle_rad=a) for i, a in enumerate(angles)]
    d["cylinders"] = [dict(intake_index=0, exhaust_index=0, sound_attenuation=1.,
                           header_primary_length_m=.03 * (i % 3)) for i in range(count)]
    d["bands"]["rpm"] = speeds
    return d


def track(path, rpm, cycles, cylinders, loaded):
    with wave.open(str(path)) as source:
        if (source.getnchannels(), source.getframerate(), source.getsampwidth()) != (1, 44100, 2):
            raise ValueError(f"Expected 44.1 kHz mono PCM16 in {path}")
        samples = np.frombuffer(source.readframes(source.getnframes()), dtype="<i2").astype(float)

    # Leave the ignition transient and the baker's original seam outside
    # the loop. Crossfade over one complete four-stroke cycle at equal phase.
    period, remainder = divmod(44100 * 120, rpm)
    stop = len(samples) - 441
    start = stop - cycles * period
    if remainder or start < period:
        raise ValueError(f"Insufficient whole cycles in {path}")
    x = samples[start:stop].copy()
    fade = .5 - .5 * np.cos(np.linspace(0, math.pi, period))
    x[-period:] += fade * (samples[start - period:start] - x[-period:])

    # A periodic resample keeps the seam intact. Trim subsonic drift and
    # reduce the broadband hiss of the synthetic impulse response.
    spectrum = np.fft.rfft(x)
    hz = np.fft.rfftfreq(len(x), 1 / 44100)
    spectrum *= np.minimum(hz / 25, 1) ** 2 / np.sqrt(1 + (hz / 950) ** 2)
    # At speed the collector resonance can carry almost all the power.
    # Bring out exhaust harmonics above that resonance, especially under load.
    firing = cylinders * rpm / 120
    shelf = np.clip((hz - 300) / 600, 0, 1)
    spectrum *= 1 + (1.4 if loaded else .6) * shelf * np.clip((firing - 60) / 100, 0, 1)
    # The simulated response overstates both sub-bass and air noise at
    # idle. Keep the low orders audible above the first firing harmonic.
    idle = np.clip((85 - firing) / 55, 0, 1)
    spectrum *= 1 - idle * .7 * np.clip((85 - hz) / 55, 0, 1)
    spectrum *= 1 - idle * .64 * np.clip((hz - 900) / 1200, 0, 1)
    frames = round(len(x) * 24000 / 44100)
    y = np.fft.irfft(spectrum, frames)
    # Put the firing fundamental in phase across both throttle layers and
    # all speeds. Each band contributes its own higher orders and noise.
    pulses = cylinders * cycles
    offset = round(np.angle(spectrum[pulses]) * frames / (math.tau * pulses))
    y = np.roll(y, offset)
    rms = np.sqrt(np.mean(y * y))
    if not rms > 0:
        raise ValueError(f"Silent or invalid band in {path}")
    return y * min(.19 / rms, .98 / np.max(np.abs(y)))


def pack(name, spec, root):
    folder = root / f"fleet-{name}" / "engines" / name
    cylinders = spec[1]
    bank = bytearray()
    for rpm in spec[-1]:
        cycles = round(.64 * rpm / 120)
        pair = [track(folder / f"{load}_{rpm}.wav", rpm, cycles, cylinders, load == "100")
                for load in ("000", "100")]
        bank.extend(struct.pack("<HBBH", rpm, cycles, cylinders, len(pair[0])))
        bank.extend(np.rint(np.column_stack(pair) * 32767).astype("<i2").tobytes())
    Path(__file__).with_name(f"{name}.pcm").write_bytes(bank)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path, help="directory for dyno captures")
    parser.add_argument("--bake", nargs=2, type=Path, metavar=("BAKER", "INPUTS"))
    parser.add_argument("--only", choices=ENGINES)
    args = parser.parse_args()
    for name, spec in ENGINES.items():
        if args.only and name != args.only:
            continue
        if args.bake:
            baker, inputs = args.bake
            path = inputs / f"{name}.json"
            with path.open("x") as file:
                json.dump(describe(name, *spec), file, indent=2)
            subprocess.run([baker, path, "--out", args.root.resolve() / f"fleet-{name}"], check=True)
        pack(name, spec, args.root)


if __name__ == "__main__":
    main()
