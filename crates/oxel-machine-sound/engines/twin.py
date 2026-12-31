"""Rebuild twin.bank from the two mono 48 kHz f32le previews in NOTICES.md."""
from functools import lru_cache

import numpy as np
from scipy import signal

from grains import RATE, cycles, pack, track


@lru_cache(maxsize=None)
def take(source):
    return np.fromfile(f"{source}.raw", "<f4").astype(float)


def run(source, anchors):
    # Below the exhaust orders the moving microphone mostly gets wind.
    # Keep the stationary bike's low pulses when it is ticking over.
    audio, phase = track(take(source), anchors)
    cutoff = 27 if source == 432304 else 46
    band = signal.butter(5, [cutoff, 9800], fs=RATE, btype="bandpass", output="sos")
    filtered = signal.sosfiltfilt(band, audio)
    return cycles(audio, phase, filtered)


# Seconds and rpm measured from the harmonics of the whole two-turn
# cycle. The two firings fall 3/8 and 5/8 of that cycle apart.
idle = run(432304, [(0.35, 1340), (2., 1340), (4.1, 1340), (6.1, 1340)])
# Stay clear of the changes of ratio. Include an actual clutch take-up.
launch = run(881965, [
    (113.02, 1580), (113.28, 1620), (113.4, 1880), (113.6, 2720),
    (113.8, 3120), (114., 3480), (114.2, 3640), (114.75, 3600),
])
first = run(881965, [
    (35.28, 3180), (35.5, 3540), (36., 4300), (36.5, 5080), (36.82, 5600),
])
second = run(881965, [
    (37.25, 4260), (37.5, 4540), (38., 5160), (38.5, 5800), (38.75, 6020),
])
third = run(881965, [
    (39.4, 4960), (40., 5340), (40.5, 5580), (41., 5780), (41.5, 5880),
    (42., 6080), (42.5, 6160), (43., 6280), (43.65, 6400),
])
pull = run(881965, [
    (343., 6620), (344.4, 6840), (345.6, 6960), (346.8, 7080), (348., 7160),
    (349.2, 7240), (350.4, 7280), (351.6, 7320), (353.15, 7440),
])
# Two separate lifts give the quieter exhaust and mechanical overrun.
lift = run(881965, [
    (70.21, 7060), (70.5, 6900), (71., 6300), (71.5, 5600), (72., 4840),
    (72.5, 4380), (73., 3560), (73.5, 3120), (74., 2880), (74.5, 2540),
    (75., 2280), (75.5, 1940), (75.9, 1600),
])
coast = run(881965, [
    (367.53, 7180), (368., 6760), (368.4, 6180), (368.8, 5560), (369.2, 4880),
    (369.6, 4240), (370., 3640), (370.4, 3080), (370.8, 2580),
    (371.2, 2080), (371.6, 1840), (372., 1660),
])
pack("twin.bank", sorted([*idle, *launch, *first, *second, *third, *pull]),
     sorted([*lift, *coast]))
