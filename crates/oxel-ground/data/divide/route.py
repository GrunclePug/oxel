"""The line of the track over Divide, from the metre data. Writes route.bin.

From the ford it looks for the way that climbs, tilts and bends least, in rows of
4 m to both sides. The line is smoothed, and its grade follows the smoothed ground
10 cm above it. route.bin holds x and height as f32 for each 8 m of z from -288 m.
Run with `python3 -I -B route.py`, it needs NumPy.
"""

from pathlib import Path

import numpy as np

HERE = Path(__file__).parent
N, FORD, STAGE, STEP, END = 769, 16.2, 0.455, 8, 288


def blur(a, sigma, axis):
    r = int(4 * sigma)
    k = np.exp(-0.5 * (np.arange(-r, r + 1) / sigma) ** 2)
    pad = [(r, r) if i == axis else (0, 0) for i in range(a.ndim)]
    a = np.pad(a, pad, mode="edge")
    return np.apply_along_axis(np.convolve, axis, a, k / k.sum(), "valid")


def at(m, x, z):
    u, v = np.asarray(x) + N // 2, np.asarray(z) - FORD + N // 2
    i, j = np.floor(u).astype(int), np.floor(v).astype(int)
    a, b = u - i, v - j
    top = m[j, i] * (1 - a) + m[j, i + 1] * a
    return top * (1 - b) + (m[j + 1, i] * (1 - a) + m[j + 1, i + 1] * a) * b


def walk(ground, tilt, start, end):
    step = 4 * np.sign(end - start)
    rows = np.arange(start, end + step / 2, step)
    xs, turns = np.arange(-110, 111), np.arange(-5, 6)
    cost = np.full((len(xs), len(turns)), np.inf)
    cost[xs == 0, turns == 0] = 0
    back = []
    for a, b in zip(rows[:-1], rows[1:]):
        new, via = np.full(cost.shape, np.inf), np.zeros(cost.shape, int)
        low, high = at(ground, xs, a), at(ground, xs, b)
        lean = np.abs(at(tilt, xs, b))
        for j, k in enumerate(turns):
            source = np.arange(len(xs)) - k
            inside = (source >= 0) & (source < len(xs))
            source = source.clip(0, len(xs) - 1)
            length = np.hypot(4, k)
            grade = np.abs(high - low[source]) / length
            way = 0.25 + (grade / 0.10) ** 2 + (grade - 0.13).clip(0) * 60
            way = length * (way + (lean / 0.35) ** 2)
            before = cost[source] + 2.2 * (turns - k) ** 2
            via[:, j] = before.argmin(1)
            new[:, j] = np.where(inside, before.min(1) + way, np.inf)
        back.append(via)
        cost = new
    i, j = np.unravel_index(cost.argmin(), cost.shape)
    line = [xs[i]]
    for via in back[::-1]:
        i, j = i - turns[j], via[i, j]
        line.append(xs[i])
    return rows, np.array(line[::-1], float)


raw = np.fromfile(HERE / "relief.bin", "u1", count=2 * N * N)
relief = raw.view("<i2").reshape(N, N) * 0.005
ground = blur(blur(relief, 2.5, 0), 2.5, 1)
tilt = np.gradient(ground, axis=1)
north, south = walk(ground, tilt, 30, 326), walk(ground, tilt, -10, -326)
z = np.arange(-320, 321)
x = np.interp(z, np.r_[south[0][::-1], north[0]], np.r_[south[1][::-1], north[1]])
# Straight through the ford and past the start.
away = np.where(z > 0, (z - 19) / 22, (-6 - z) / 24).clip(0, 1)
x = blur(x, 10, 0) * away**2 * (3 - 2 * away)
x = blur(x, 5, 0)
shore = (np.abs(z - FORD) - 2.5).clip(0)
bank = STAGE + 0.04 + (0.06 * shore).clip(0, 0.3)
bank[shore > 14] = -np.inf
y = blur(np.maximum(blur(at(ground, x, z), 5, 0) + 0.1, bank), 2, 0)
grade = np.gradient(y) / np.hypot(1, np.gradient(x))
print(f"steepest {np.abs(grade[32:-32]).max():.3f}")
posts = np.isin(z, np.arange(-END, END + 1, STEP))
np.stack([x[posts], y[posts]], 1).astype("<f4").tofile(HERE / "route.bin")
