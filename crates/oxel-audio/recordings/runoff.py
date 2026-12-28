"""Pack the car wash recording in NOTICES.md from 685236/source.raw (24 kHz mono f32le)."""
from pathlib import Path

import numpy as np
from scipy import signal

RATE = 24000


def runoff():
    x = np.fromfile("685236/source.raw", "<f4", count=49 * RATE).astype(float)
    assert x.size == 49 * RATE and np.isfinite(x).all()
    # Below the splashes is passing traffic. A cricket calls around 5 kHz.
    for band, kind in [((680, 9200), "bandpass"), ((4450, 5500), "bandstop")]:
        x = signal.sosfiltfilt(signal.butter(4, band, kind, fs=RATE, output="sos"), x)
    f, t, z = signal.stft(x, RATE, nperseg=384, noverlap=288)
    power = abs(z)**2
    # The traffic changes over seconds, the drops over milliseconds. Estimate
    # the background in a moving 260 ms window and keep the short arrivals.
    padded = np.pad(power, ((0, 0), (32, 32)), mode="reflect")
    windows = np.lib.stride_tricks.sliding_window_view(padded, 65, axis=1)[:, ::16]
    floor = np.median(windows, axis=2)
    local = np.array([np.interp(t, t[::16], row) for row in floor])
    high = np.clip((f[:, None] - 1200) / 2600, 0, 1)
    z *= (power / (power + (8 - 5 * high) * local + 1.e-18))**2
    # Suppress low traffic peaks between the bright attacks.
    upper = power[f > 5600].sum(axis=0)
    bursts = np.minimum(1., upper / (4 * np.median(upper)))
    gate = signal.convolve(bursts, signal.windows.hann(9) / 4, mode="same")
    z *= high + (1 - high) * gate**2
    return signal.istft(z, RATE, nperseg=384, noverlap=288)[1]


def pack(name, cuts, fade):
    data = bytearray()
    offsets = [0]
    ramp = np.sin(np.linspace(0, np.pi / 2, round(fade * RATE)))**2
    for start, end in cuts:
        a = round(start * RATE)
        y = clean[a:round(end * RATE)].copy()
        assert len(y) == round((end - start) * RATE)
        y[:len(ramp)] *= ramp
        y[-len(ramp):] *= ramp[::-1]
        y *= min(.068 / np.sqrt(np.mean(y*y)), .88 / max(abs(y)))
        data.extend(np.rint(y * 32767).astype("<i2").tobytes())
        offsets.append(len(data))
    header = bytes([48000 // RATE, len(cuts)]) + np.array(offsets, "<u4").tobytes()
    Path(__file__).with_name(name + ".bank").write_bytes(header + data)


clean = runoff()
# Brighter, smaller drops first. Leave the approach to each strike in the take.
peaks = [3.004, 36.812, 37.702, 39.880, 42.928, 38.272,
         21.752, 34.350, 40.602, 45.964, 46.574, 37.906]
pack("drips", [(peak - .046, peak + .094) for peak in peaks], .020)
# Follow the natural gaps between the small cascades, each of a different length.
pack("trickles", [(35.53, 36.02), (36.39, 36.92), (37.04, 37.54), (37.60, 38.18),
                  (39.04, 39.49), (39.76, 40.28), (40.90, 41.46), (41.48, 42.02),
                  (43.08, 43.55), (43.58, 44.04), (46.32, 46.89)], .045)
