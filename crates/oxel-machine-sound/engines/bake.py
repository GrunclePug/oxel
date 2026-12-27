"""Expand the fleet into crank and manifold dyno descriptions."""
import argparse
import json
import math
import struct
import subprocess
import wave
from pathlib import Path

import numpy as np

# Litres, cylinders, compression, inertia (kg m²), idle, limit (rpm),
# and speeds with whole 44.1 kHz cycles.
# See oxel-vehicle/src/fleet, oxel-burn/src/piston and oxel-boat/src/designs.
ENGINES = {
    "pickup": (4.3, 6, 11, .25, 600, 5800, [600, 1000, 1500, 2100, 3000, 4000, 4900, 5600]),
    "rally": (1.998, 4, 12.5, .07, 1500, 8800, [1500, 2100, 3000, 4000, 5400, 7000, 8400]),
    "motorcycle": (.689, 2, 11.5, .035, 1300, 10000, [1350, 2000, 3000, 4200, 6000, 7350, 9800]),
    "buggy": (2.457, 4, 10, .15, 800, 6500, [800, 1200, 1800, 2700, 3600, 4900, 6300]),
    "sixwheeler": (5.967, 8, 9.4, .32, 650, 5400, [700, 1050, 1500, 2100, 3000, 4000, 5250]),
    "outboard": (2.785, 4, 9, .25 * 2.785 / 4.3, 700, 6200, [700, 1050, 1500, 2250, 3150, 4500, 6000]),
}


# Firing order (one-based), collector lengths to the merge, primary
# lengths by cylinder (m) and relative filling. Odd and even cylinders
# belong to opposite heads on the V engines and the opposed four.
HEADERS = {
    "pickup": ((1, 6, 5, 4, 3, 2), (.93, .51),
               (.42, .37, .32, .29, .20, .22), (.94, 1.04, .99, 1.06, .96, 1.01)),
    "rally": ((1, 3, 4, 2), (.54,),
              (.57, .60, .65, .71), (.92, .96, 1.04, 1.08)),
    "motorcycle": ((1, 2), (.28,), (.55, .46), (.96, 1.04)),
    "buggy": ((1, 3, 2, 4), (.33, .76),
              (.35, .37, .24, .26), (.95, 1.02, 1.06, .97)),
    "sixwheeler": ((1, 8, 7, 2, 6, 5, 4, 3), (1.09, .61),
                   (.51, .53, .38, .39, .26, .30, .18, .22),
                   (.95, .97, 1.03, 1.06, 1.04, 1.02, .94, .99)),
    "outboard": ((1, 3, 4, 2), (.35,),
                 (.34, .24, .16, .10), (.97, 1.05, 1.02, .96)),
}


def describe(name, litres, count, compression, inertia, idle, limit, speeds):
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
    order, collectors, lengths, fill = HEADERS[name]
    assert sorted(order) == list(range(1, count + 1))
    # The dyno solves one equivalent vertical row. Journal phases are
    # relative to each bore's TDC. Split gas dynamics by physical head.
    angles = [2 * math.tau * order.index(i + 1) / count for i in range(count)]
    if name == "motorcycle":
        angles[1] = math.radians(270)
    d["crankshaft"].update(throw_m=bore / 2, moment_of_inertia_kg_m2=inertia,
                           rod_journal_angles_rad=[a % math.tau for a in angles])
    d["camshaft"]["lobe_fractions"] = [(-a / (2 * math.tau)) % 1 for a in angles]
    d["firing_order"] = [dict(cylinder=i-1, angle_rad=angles[i-1]) for i in order]

    # Each collector feeds the same silencer. The dyno uses inverse
    # square spreading even inside the runner. Undo that term and model
    # the extra bend and wall losses on the long branch separately.
    template = d["exhausts"][0]
    area = math.pi * (.026 if count > 4 else .022) ** 2
    d["exhausts"] = [dict(template, collector_cross_section_area_m2=area,
                          volume_m3=area * length) for length in collectors]
    d["cylinders"] = []
    for i, primary in enumerate(lengths):
        branch = i % len(collectors)
        distance = primary + collectors[branch]
        through = math.exp(-.32 * distance)
        d["cylinders"].append(dict(intake_index=0, exhaust_index=branch,
                                   sound_attenuation=fill[i] * distance**2 * through,
                                   header_primary_length_m=primary))
    d["bands"]["rpm"] = speeds
    return d


def capture(path, rpm):
    with wave.open(str(path)) as source:
        if (source.getnchannels(), source.getframerate(), source.getsampwidth()) != (1, 44100, 2):
            raise ValueError(f"Expected 44.1 kHz mono PCM16 in {path}")
        samples = np.frombuffer(source.readframes(source.getnframes()), dtype="<i2").astype(float)

    period, remainder = divmod(44100 * 120, rpm)
    if remainder:
        raise ValueError(f"Nonintegral four-stroke period at {rpm} rpm")
    # Leave a second after ignition and 10 ms before the original seam.
    stop = len(samples) - 441
    count = min((stop - 44100) // period, round(1.50 * rpm / 120) + 1)
    if count < 2:
        raise ValueError(f"Insufficient whole cycles in {path}")
    # Cut after the last weak cycle, including a full cycle for overlap.
    turns = samples[stop - count * period:stop].reshape(count, period)
    levels = np.std(turns, axis=1)
    weak = np.flatnonzero(levels < .8 * levels.max())
    if weak.size:
        turns = turns[weak[-1] + 1:]
    if (len(turns) - 1) * period < 44100:
        raise ValueError(f"Unsettled pressure after ignition in {path}")
    return turns


def track(turns, cycles, cylinders):
    # Crossfade over one complete four-stroke cycle at equal phase.
    period = turns.shape[1]
    x = turns[-cycles:].flatten()
    fade = .5 - .5 * np.cos(np.linspace(0, math.pi, period))
    x[-period:] += fade * (turns[-cycles - 1] - x[-period:])

    # The dyno's one-sample impulse leaves the pressure dry. Keep the
    # runner harmonics and remove drift and aliasing before downsampling.
    # Higher frequencies come from impacts and induction at playback.
    spectrum = np.fft.rfft(x)
    hz = np.fft.rfftfreq(len(x), 1 / 44100)
    spectrum *= hz**2 / (hz**2 + 32**2)
    spectrum *= 1 / np.sqrt(1 + (hz / 3200)**8)
    frames = round(len(x) / 4)
    y = np.fft.irfft(spectrum, frames)
    # Put the firing fundamental in phase across both throttle layers and
    # all speeds. Each band contributes its own higher orders.
    pulses = cylinders * cycles
    offset = round(np.angle(spectrum[pulses]) * frames / (math.tau * pulses))
    y = np.roll(y, offset)
    rms = np.sqrt(np.mean(y * y))
    if not rms > 0:
        raise ValueError(f"Silent or invalid band in {path}")
    return y * min(.19 / rms, .98 / np.max(np.abs(y)))


def align(pair, cycles, cylinders, previous):
    # The firing fundamental leaves one possible rotation per cylinder.
    # Pick the rotations that preserve the other crank orders both when
    # opening the throttle and when blending with the preceding speed.
    orders = np.arange(1, cylinders * 2)
    orders = orders[orders != cylinders]
    shifts = np.arange(cylinders)[:, None] / cylinders
    rotate = np.exp(-1j * math.tau * shifts * orders)

    def choices(x):
        z = np.fft.rfft(x)[orders * cycles]
        return rotate * (z / np.linalg.norm(z))

    off, on = map(choices, pair)
    scores = (off.conj() @ on.T).real
    if previous is not None:
        scores += (off.conj() @ previous[0]).real[:, None]
        scores += (on.conj() @ previous[1]).real[None, :]
    i, j = np.unravel_index(scores.argmax(), scores.shape)
    frames_per_fire = len(pair[0]) / (cycles * cylinders)
    aligned = [np.roll(x, round(k * frames_per_fire)) for x, k in zip(pair, (i, j))]
    return aligned, (off[i], on[j])


def pack(name, spec, root):
    folder = root / f"dry_{name}" / "engines" / f"dry_{name}"
    cylinders = spec[1]
    bank = bytearray()
    previous = None
    for rpm in spec[-1]:
        takes = [capture(folder / f"{load}_{rpm}.wav", rpm) for load in ("000", "100")]
        cycles = min(map(len, takes)) - 1
        pair = [track(turns, cycles, cylinders) for turns in takes]
        pair, previous = align(pair, cycles, cylinders, previous)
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
            path = inputs / f"dry_{name}.json"
            with path.open("x") as file:
                json.dump(describe(name, *spec), file, indent=2)
            subprocess.run([baker, path, "--out", args.root.resolve() / f"dry_{name}"], check=True)
        pack(name, spec, args.root)


if __name__ == "__main__":
    main()
