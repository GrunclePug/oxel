"""Rebuild chevy.bank with NumPy and SciPy from the two mono 48 kHz f32le previews in NOTICES.md."""
import struct
from pathlib import Path
import numpy as np
from scipy import signal

RATE = 48000


def track(audio, anchors):
    """Refine the observed RPM trace with the first twenty engine orders."""
    seconds, rpm = np.array(anchors).T
    times = np.arange(seconds[0], seconds[-1], .025)
    rates = []
    for t, r in zip(times, np.interp(times, seconds, rpm)):
        half = int(RATE * min(.235, 230 / r))
        i = int(t * RATE)
        spectrum = abs(np.fft.rfft(audio[i-half:i+half] * np.hanning(2*half), 65536))[:1350]
        choices = r * np.linspace(.94, 1.06, 81)
        bins = choices[:, None] / 120 * np.arange(2, 23) * 65536 / RATE
        power = np.sqrt(np.interp(bins, np.arange(len(spectrum)), spectrum)).sum(axis=1)
        rates.append(choices[np.argmax(power / power.mean() - 22 * (choices/r - 1)**2)])
    begin, end = int(times[0] * RATE), int(times[-1] * RATE)
    rate = np.interp(np.arange(begin, end) / RATE, times, signal.savgol_filter(rates, 9, 2))
    return audio[begin:end], np.cumsum(rate / (120 * RATE))


def grains(source, anchors):
    audio, phase = track(np.fromfile(f"{source}.raw", "<f4").astype(float), anchors)
    # Keep the air around the engine but tame the close microphone on the 350.
    low = signal.sosfilt(signal.butter(2, 600, fs=RATE, output="sos"), audio)
    filtered = .43 * audio + .77 * low if source == 238847 else audio
    filtered = signal.sosfilt(signal.butter(6, 10000, fs=RATE, output="sos"), filtered)
    return cycles(audio, phase, filtered)


def cycles(audio, phase, filtered):
    pulse = signal.sosfilt(signal.butter(2, 260, fs=RATE, output="sos"), audio)
    first = phase[np.argmax(pulse[:phase.searchsorted(1)])]
    for centre in np.arange(first + 1, phase[-1] - 1):
        lo, hi = phase.searchsorted([centre-1, centre+1])
        if max(abs(audio[lo:hi+1])) >= .99:
            continue
        rpm = round(240 * RATE / (hi-lo))
        # Include both endpoints for linear interpolation. Compand signed
        # pressure before quantising so quiet flow survives at eight bits.
        half = round(120 * 24000 / rpm)
        x = np.interp(np.linspace(-1, 1, 2*half+1), phase[lo:hi+1]-centre, filtered[lo:hi+1])
        x -= x.mean()
        x /= np.sqrt(np.mean(x*x))
        yield rpm, half, np.rint(np.sign(x) * np.sqrt(abs(x)) * 46).clip(-127,127).astype('i1').tobytes()


def pack(name, drive, coast):
    with Path(__file__).with_name(name).open("wb") as f:
        f.write(struct.pack("<HH", len(drive), len(coast)))
        offset = 4 + 8 * (len(drive) + len(coast))
        for rpm, half, data in drive + coast:
            f.write(struct.pack("<HHI", rpm, half, offset))
            offset += len(data)
        for _, _, data in drive + coast:
            f.write(data)


if __name__ == "__main__":
    idle = grains(391671, [(47.5,605),(48,604),(49,685),(51,660),(52.7,675),(53.5,798),
                           (54.25,855),(55,825),(55.75,960),(58,980),(59.75,1010)])
    pull = grains(238847, list(zip(np.arange(3.25, 28), [
        1240,1460,1500,1635,1635,1725,1785,1875,1940,2020,2160,2260,2290,
        2410,2560,2640,2770,2930,3270,3550,3920,4270,4570,4800,5080])))
    top = grains(238847, [(28.55,4800),(29.25,5160),(30,5410),(31,5560),(32.2,5670)])
    lift = grains(391671, [(12.85,1560),(13.25,1500),(13.75,1425),(14.25,1320),
                           (14.75,1230),(15.25,1050),(15.75,975),(16.25,885),(17.25,890)])
    # The 350 falls from 5700 rpm to the top of the Caprice coast in under
    # two seconds. Follow the third order at the top and the fourth lower down.
    decel = grains(238847, [(32.4,5670),(32.55,5120),(32.7,4680),(32.85,4240),
                            (33,3840),(33.15,3440),(33.3,3080),(33.45,2775),
                            (33.6,2470),(33.75,2180),(33.9,1920),(34.05,1640),(34.2,1440)])
    drive = sorted([*idle, *pull, *top])
    coast = sorted([*lift, *decel])
    pack("chevy.bank", drive, coast)
