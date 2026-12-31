"""Pack wet boots from the mono 24 kHz f32le previews in NOTICES.md."""
from functools import lru_cache
from pathlib import Path

import numpy as np
from scipy import signal

RATE = 24000


@lru_cache(maxsize=None)
def clean(source, highpass):
    x = np.fromfile(f"{source}/source.raw", "<f4").astype(float)
    assert len(x) and np.isfinite(x).all()
    # Reduce handling noise, leaving the movement of the water intact.
    sos = signal.butter(4, highpass, fs=RATE, btype="highpass", output="sos")
    x = signal.sosfiltfilt(sos, x)
    # Offset some of the loss at the top of the band to interpolation.
    return x - np.diff(x, n=2, prepend=x[0], append=x[-1]) / 12


def pack(name, source, highpass, cuts, attack, fade):
    x = clean(source, highpass)
    # Keep some of the recorded variation between gestures. A 6 dB
    # difference between takes becomes 3 dB before the peak ceiling.
    typical = np.median([
        np.sqrt(np.mean(x[round(a*RATE):round(b*RATE)]**2)) for a, b in cuts
    ])
    data = bytearray()
    offsets = [0]
    for begin, end in cuts:
        a, b = round(begin * RATE), round(end * RATE)
        y = x[a:b].copy()
        assert 0 <= a < b <= len(x)
        if attack < .01:
            # Align distinct impacts to the moment the boot touches water.
            # Keep a few milliseconds of lead-in before the first transient.
            n = RATE // 200
            power = np.convolve(y*y, np.ones(n), mode="valid")
            onset = np.argmax(power >= .01 * power.max())
            y = y[max(0, onset - round(.012*RATE)):]
        for edge, seconds in ((y, attack), (y[::-1], fade)):
            n = round(seconds * RATE)
            edge[:n] *= np.sin(np.linspace(0, np.pi / 2, n))**2
        # Keep the complete attack, including high-crest splashes.
        rms = np.sqrt(np.mean(y*y))
        y *= min(.078 / np.sqrt(typical * rms), .90 / np.max(abs(y)))
        data.extend(np.rint(y*32767).astype("<i2").tobytes())
        offsets.append(len(data))
    header = bytes([48000 // RATE, len(cuts)]) + np.array(offsets, "<u4").tobytes()
    Path(__file__).with_name(name + ".bank").write_bytes(header + data)


# Individual boot slaps in a thin film, then larger, hollow ankle entries.
pack("puddle", 670304, 90, [
    (51.790, 51.997), (52.213, 52.591), (53.695, 53.963),
    (54.405, 54.685), (54.746, 55.265), (56.185, 56.480),
    (56.849, 57.228), (57.565, 57.805), (58.430, 58.841),
    (59.725, 60.105), (60.406, 60.825), (63.030, 63.449),
], .006, .040)
pack("wading", 342932, 80, [
    (3.844, 4.228), (4.842, 5.480), (5.855, 6.340), (7.605, 8.225),
    (9.107, 9.570), (12.389, 12.985), (13.578, 14.116),
    (14.735, 14.984), (15.479, 16.102), (18.820, 19.453),
], .006, .045)

# The longer surge between submerged legs has no hard leading edge.
pack("slosh", 803663, 125, [
    (6.280, 6.965), (7.290, 7.835), (8.220, 8.820),
    (9.260, 9.915), (10.280, 10.925), (11.340, 11.940),
    (12.070, 12.790), (16.250, 16.885), (17.470, 18.015),
], .035, .075)

# Water breaking away, and separate runs of drops for the fall back.
pack("lift", 861369, 250, [
    (.715, .890), (1.240, 1.456), (1.795, 2.131), (2.340, 2.544),
    (2.912, 3.261), (3.500, 3.830), (4.125, 4.425), (5.068, 5.285),
    (5.637, 5.866),
], .008, .035)
pack("cloth", 518475, 550, [
    (4.105, 4.515), (4.515, 4.960), (4.960, 5.385), (5.550, 5.925),
    (5.925, 6.270), (6.275, 6.590), (6.590, 6.980),
], .030, .062)
