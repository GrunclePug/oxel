"""Run from the parent of the mono 24 kHz f32le sources in NOTICES.md."""

from pathlib import Path

import numpy as np
from scipy import signal


def pack(name, source, band, rate, phrases, noise=0, fade=.035):
    x = np.fromfile(f"{source}/source.raw", "<f4").astype(float)
    assert np.isfinite(x).all() and 48000 % rate == 0
    x = signal.sosfiltfilt(signal.butter(4, band, "bandpass", fs=24000, output="sos"), x)
    if noise:
        # The distant whistles stand out in narrow bands above the steady
        # background. Estimate its level separately for each frequency.
        _, _, z = signal.stft(x, 24000, nperseg=768, noverlap=576)
        power = abs(z)**2
        floor = np.percentile(power, 20, axis=1, keepdims=True)
        z *= np.maximum(0, 1 - noise * floor / (power + 1.e-18))
        _, x = signal.istft(z, 24000, nperseg=768, noverlap=576)

    data = bytearray()
    offsets = [0]
    for start, end in phrases:
        a, b = round(start * 24000), round(end * 24000)
        assert 0 <= a < b <= len(x)
        y = signal.resample_poly(x[a:b], rate, 24000)
        # Compensate some of the treble loss of linear interpolation.
        y -= (1 - (rate / 48000)**2) / 12 * np.diff(y, n=2, prepend=y[0], append=y[-1])
        ramp = np.sin(np.linspace(0, np.pi / 2, round(fade * rate)))**2
        y[:len(ramp)] *= ramp
        y[-len(ramp):] *= ramp[::-1]
        # Match the stronger syllables, preserving pauses and quieter notes.
        width = round(.030 * rate)
        rms = np.sqrt(np.mean(y[:len(y)//width*width].reshape(-1, width)**2, axis=1))
        y *= min(.16 / np.percentile(rms, 95), .93 / max(abs(y)))
        data.extend(np.rint(y * 32767).astype("<i2").tobytes())
        offsets.append(len(data))
    header = bytes([48000 // rate, len(phrases)]) + np.array(offsets, "<u4").tobytes()
    Path(__file__).with_name(name + ".bank").write_bytes(header + data)
    print(f"{name:14} {len(phrases)} phrases  {len(data) / (2 * rate):5.2f} s  {len(data):7d} B")


pack("blackbird", 811988, (1050, 8800), 24000,
     [(4.55, 8.32), (14.2, 17.45), (27.2, 29.19), (33.1, 35.97), (46.69, 48.97), (55.6, 57.48)])
pack("great-tit", 849589, (1500, 6800), 16000,
     [(1.2, 3.1), (5.22, 6.39), (9.68, 10.93), (13.21, 14.82)])
pack("robin", 784986, (1500, 9900), 24000,
     [(1.45, 3.94), (7.43, 11.05), (28.55, 31.5), (36.5, 39.03), (48.95, 52.2)])
pack("american-robin", 616969, (1500, 5500), 16000,
     [(.54, 3.35), (4.09, 7.94), (10.72, 12.88), (26.18, 29.55), (31.33, 33.94)], noise=3)
pack("white-crown", 616968, (2600, 6800), 16000,
     [(1.32, 3.78), (41, 43.2), (49.74, 51.75), (64.78, 67.16)], noise=6)
pack("chickadee", 568804, (3200, 4450), 16000,
     [(10.46, 11.77), (12.07, 13.22), (14.31, 15.47), (16.31, 17.42), (19.89, 21.1)], noise=15)
pack("raven", 170654, (320, 6000), 16000,
     [(1, 2.5), (2.81, 4.62), (7.8, 9.4), (18, 21.1), (26.15, 28.91)])
pack("mallard", 456770, (240, 6100), 16000,
     [(6.72, 8.21), (8.23, 9.76), (9.79, 11.93), (12, 14.25)], noise=3)
pack("tawny", 745208, (320, 2300), 8000,
     [(.17, 7.4), (11.35, 18.65), (22.19, 28.55), (30.08, 37.49)])
pack("horned", 363472, (215, 1100), 8000,
     [(7.6, 10.9), (26.95, 30.1), (60.29, 63.64), (72.51, 75.72)], noise=4)
pack("frog", 475782, (800, 5800), 16000,
     [(1.83, 2.92), (3.29, 4.34), (5.32, 6.43), (7.15, 8.48), (10.22, 11.93), (12.2, 13.88)])
pack("chorus-frog", 108743611, (2650, 3900), 12000,
     [(.17, 1.43), (1.53, 2.35), (3.24, 3.98), (4.94, 5.57)], noise=3)
pack("cricket", 568820, (3200, 5550), 12000,
     [(.32, 2.28), (2.6, 4.75), (5, 6.99), (7.31, 9.28), (9.53, 12.46)])
pack("grasshopper", 264505, (2200, 10000), 24000,
     [(2.4, 3.6), (19.5, 21.3), (28.8, 30.7), (41, 43.4)], fade=.085)
pack("wings", 655322, (300, 8400), 24000,
     [(.97, 1.47), (1.67, 2.28), (5.14, 5.72), (5.92, 6.41)], fade=.016)
