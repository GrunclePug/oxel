"""Makes a picture that tiles out of scans that do not.

Large patches of the scan are laid over a torus. Neighbours meet along the line
where they differ least (Efros and Freeman 2001, "Image quilting"). Colour,
normal and height move together, so the relief stays that of the scan.
"""

import cv2
import numpy as np


def smooth(a, sigma):
    """A Gaussian blur that goes around the edges, for pictures that tile."""
    n = int(np.ceil(sigma * 3))
    n = min(n, a.shape[0] - 1, a.shape[1] - 1)
    # A wide blur does not need every pixel.
    k = max(1, int(sigma / 5))
    n = min(-(-n // k) * k, a.shape[0] - 1, a.shape[1] - 1)
    pad = [(n, n), (n, n)] + [(0, 0)] * (a.ndim - 2)
    b = np.pad(a, pad, mode="wrap").astype(np.float32)
    if k > 1:
        whole = b.shape[1::-1]
        b = cv2.resize(b, (whole[0] // k, whole[1] // k), interpolation=cv2.INTER_AREA)
        b = cv2.GaussianBlur(b, (0, 0), sigma / k)
        b = cv2.resize(b, whole, interpolation=cv2.INTER_LINEAR)
    else:
        b = cv2.GaussianBlur(b, (0, 0), sigma)
    return b[n:-n, n:-n]


def seam(cost):
    """The cheapest way down through `cost`, one column for each row."""
    c = cost.copy()
    for y in range(1, len(c)):
        up = np.pad(c[y - 1], 1, constant_values=np.inf)
        c[y] += np.minimum(np.minimum(up[:-2], up[1:-1]), up[2:])
    x = int(np.argmin(c[-1]))
    way = [x]
    for y in range(len(c) - 2, -1, -1):
        lo = max(0, x - 1)
        x = lo + int(np.argmin(c[y, lo : x + 2]))
        way.append(x)
    return np.array(way[::-1])


def quilt(sources, size, step, lap, seed, bad=None, bad_weight=0.0, again=0.02):
    """Lays patches of `step + lap` on a torus of `size` pixels.

    `sources` are arrays of (h, w, channels), of which the first four are compared.
    `bad` says for each pixel of a source from 0 to 1 how little it is wanted.
    Returns the picture, and for each pixel the number of the patch it came from.
    """
    rng = np.random.default_rng(seed)
    p, deep, q = step + lap, sources[0].shape[2], 4
    out = np.zeros((size, size, deep), np.float32)
    have = np.zeros((size, size), np.float32)
    whose = np.zeros((size, size), np.int32)
    # The search runs at a quarter of the size and is made exact around the best places.
    small = [cv2.resize(s[..., :4], (s.shape[1] // q, s.shape[0] // q), interpolation=cv2.INTER_AREA) for s in sources]
    m = p // q
    used = [np.zeros((s.shape[0] - m + 1, s.shape[1] - m + 1), np.float32) for s in small]

    def window(a):
        """The mean of each square of the size of a piece."""
        sums = cv2.integral(a)
        return ((sums[m:, m:] - sums[:-m, m:] - sums[m:, :-m] + sums[:-m, :-m]) / (m * m)).astype(np.float32)

    little_of = lambda a, n: cv2.resize(a.astype(np.float32), small[n].shape[1::-1], interpolation=cv2.INTER_AREA)
    dull = [0.0] * len(sources) if bad is None else [bad_weight * window(little_of(b, n)) for n, b in enumerate(bad)]
    count = 0
    for gy in range(size // step):
        for gx in range(size // step):
            ys, xs = np.arange(gy * step, gy * step + p) % size, np.arange(gx * step, gx * step + p) % size
            here, mask = out[np.ix_(ys, xs)], have[np.ix_(ys, xs)]
            little = cv2.resize(here[..., :4], (m, m), interpolation=cv2.INTER_AREA)
            open_ = cv2.resize(mask, (m, m), interpolation=cv2.INTER_NEAREST)
            best = []
            for n, s in enumerate(small):
                cost = again * used[n] + dull[n]
                if mask.any():
                    cost = cost + cv2.matchTemplate(s, little, cv2.TM_SQDIFF, mask=np.repeat(open_[..., None], 4, 2)) / (open_.sum() * 4)
                flat = np.argpartition(cost.ravel(), 12)[:12]
                best += [(float(cost.ravel()[i]), n, int(i)) for i in flat]
            best.sort()
            near = [b for b in best if b[0] <= max(best[0][0], 1e-6) * 1.08 + 1e-5]
            _, n, i = near[rng.integers(len(near))]
            y, x = np.unravel_index(i, used[n].shape)
            # A place that was used is dear for all pieces that would show much of it again.
            a, b = max(0, y - m * 3 // 4), max(0, x - m * 3 // 4)
            used[n][a : y + m * 3 // 4, b : x + m * 3 // 4] += 1.0
            y, x = min(y * q, sources[n].shape[0] - p), min(x * q, sources[n].shape[1] - p)
            if mask.any():
                a, b = max(0, y - q), max(0, x - q)
                near = sources[n][a : y + q + p, b : x + q + p, :4]
                tried = [(float((((near[j : j + p : 2, k : k + p : 2] - here[::2, ::2, :4]) ** 2).sum(2) * mask[::2, ::2]).sum()), j, k) for j in range(near.shape[0] - p + 1) for k in range(near.shape[1] - p + 1)]
                _, j, k = min(tried)
                y, x = a + j, b + k
            patch = sources[n][y : y + p, x : x + p]
            gap = ((patch[..., :4] - here[..., :4]) ** 2).sum(2)
            keep = np.ones((p, p), bool)
            cols = np.arange(lap)
            for turn in range(4):
                there = np.rot90(mask, turn)
                if there[:, 0].mean() > 0.6:
                    way = seam(np.rot90(gap, turn)[:, :lap] + 1e-4)
                    np.rot90(keep, turn)[:, :lap] &= cols[None] >= way[:, None]
            keep |= mask < 0.5
            soft = cv2.GaussianBlur(keep.astype(np.float32), (0, 0), 1.2)
            soft = np.where(mask < 0.5, 1.0, soft)[..., None]
            out[np.ix_(ys, xs)] = here * (1 - soft) + patch * soft
            have[np.ix_(ys, xs)] = 1.0
            count += 1
            w = whose[np.ix_(ys, xs)]
            w[keep] = count
            whose[np.ix_(ys, xs)] = w
    return out, whose


def slopes(height, metres, deep):
    """Normals of a height that tiles. `deep` is its span in metres."""
    k = deep * height.shape[1] / metres
    dx = (np.roll(height, -1, 1) - np.roll(height, 1, 1)) * 0.5 * k
    dy = (np.roll(height, 1, 0) - np.roll(height, -1, 0)) * 0.5 * k
    n = np.dstack([-dx, -dy, np.ones_like(dx)])
    return n / np.linalg.norm(n, axis=2, keepdims=True)
