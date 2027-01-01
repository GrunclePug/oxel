"""Make mono PCM gesture banks from 24 kHz f32le source directories."""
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
            # Align impacts with the physical contact.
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
