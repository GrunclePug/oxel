"""Pack the mono 24 kHz f32le takes listed in NOTICES.md. Run from their parent directory."""
from pathlib import Path
import numpy as np
from scipy import signal


def pack(name, source, start, seconds, high_pass, rate, low_pass=None):
    samples = np.fromfile(f"{source}/source.raw", "<f4")
    x = samples[start * 24000:(start + seconds) * 24000].astype(float)
    assert x.size == seconds * 24000 and max(abs(x)) < .99
    # Trim handling rumble, leaving the time course of the gusts and waves intact.
    x = signal.sosfilt(signal.butter(2, high_pass, fs=24000, btype="highpass", output="sos"), x)
    if low_pass is not None:
        x = signal.sosfilt(signal.butter(2, low_pass, fs=24000, output="sos"), x)
    x = signal.resample_poly(x, rate, 24000)
    # Linear interpolation in the mixer softens the treble. Compensate
    # the first term of its frequency response before quantising.
    x -= (1 - (rate / 48000)**2) / 12 * np.diff(x, n=2, prepend=x[0], append=x[-1])
    x /= np.sqrt(np.mean(x*x))
    # Square-root companding preserves quiet passages between the loudest bubbles.
    pressure = np.rint(np.sign(x) * np.sqrt(abs(x)) * 24)
    assert max(abs(pressure)) <= 127 and 48000 % rate == 0
    output = Path(__file__).with_name(f"{name}.bank")
    output.write_bytes(bytes([48000 // rate]) + pressure.astype("i1").tobytes())


pack("gusts", 474894, 2, 28, 25, 6000)
# The early gusts have sharp clicks. The clear stretch is brighter,
# so roll off its top end to match the original wind at the ears.
pack("field", 553733, 39, 24, 35, 8000, 1700)
pack("leaves", 573207, 48, 24, 65, 12000)
pack("grass", 666175, 50, 24, 65, 24000)
pack("brook", 639128, 25, 24, 70, 24000)
pack("river", 454154, 74, 24, 35, 24000)
pack("rocks", 365621, 20, 24, 70, 16000)
pack("shore", 523392, 53, 24, 50, 16000)
pack("pond", 399281, 13, 24, 350, 12000)
pack("rain", 584272, 9, 24, 250, 16000)
