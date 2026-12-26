"""Makes the pages of bark: `python bark.py DOWNLOADS OUT [name...]`.

DOWNLOADS is filled by `fetch.sh`. Every page is 1024 by 1024 and tiles, but for
`sawn`. `NAME.json` in OUT says how many metres
a page covers and how deep it is.
"""

import glob
import json
import os
import sys
import traceback

import cv2
import numpy as np

from quilt import quilt, slopes, smooth

SIZE = 1024
FROM = OUT = ""


def read(path):
    a = cv2.imread(glob.glob(os.path.join(FROM, path))[0], cv2.IMREAD_UNCHANGED | cv2.IMREAD_ANYDEPTH)
    a = a.astype(np.float32) / (65535 if a.dtype == np.uint16 else 255)
    return a[..., 2::-1] if a.ndim == 3 else a


def scan(colour, normal, height, scale, up=True, wide=60):
    """Colour, normal and height of a scan as nine channels, at `scale` of its size.

    Height comes first, without what is wider than `wide` pixels: that is the
    round of the stem and not its bark."""
    c, n, h = read(colour), read(normal), read(height)
    if h.ndim == 3:
        h = h[..., 0]
    if h.shape != c.shape[:2]:
        h = cv2.resize(h, c.shape[1::-1], interpolation=cv2.INTER_AREA)
    if n.shape != c.shape:
        n = cv2.resize(n, c.shape[1::-1], interpolation=cv2.INTER_AREA)
    n = n * 2 - 1
    if not up:
        n[..., 1] *= -1
    size = (round(c.shape[1] * scale), round(c.shape[0] * scale))
    c, n, h = (cv2.resize(a, size, interpolation=cv2.INTER_AREA) for a in (c, n, h))
    for k in range(2):
        n[..., k] -= smooth(n[..., k], wide)
    h = h - smooth(h, wide)
    h = h / (np.percentile(np.abs(h), 99) * 2) + 0.5
    return np.dstack([c, h, n]).astype(np.float32)


def round_and_round(a, pad):
    """A scan that tiles, with a border so that patches may cross its edges."""
    return np.pad(a, ((0, pad), (0, pad), (0, 0)), mode="wrap")


def grey(c):
    return c @ np.array([0.3, 0.59, 0.11], np.float32)


def even(c, sigma, share=1.0):
    """Takes wide stains and what is left of light out of a colour."""
    low = smooth(c, sigma)
    return np.clip(c * (c.mean((0, 1)) / np.maximum(low, 0.02)) ** share, 0, 1)


def level(s, sigma):
    """Takes the wide swells out of the height of a scan, so that pieces of it meet without a step."""
    h = s[..., 3] - smooth(s[..., 3], sigma)
    low, high = np.percentile(h[::4, ::4], (0.5, 99.5))
    s[..., 3] = np.clip((h - low) / (high - low), 0, 1)
    return s


def curve(x, points):
    """Colours along a line: `points` are (place, (r, g, b) of 0 to 255)."""
    at = [p[0] for p in points]
    return np.dstack([np.interp(x, at, [p[1][k] / 255 for p in points]) for k in range(3)]).astype(np.float32)


def rank(x):
    """Each pixel's place among all, from 0 to 1."""
    r = np.empty(x.size, np.float32)
    r[np.argsort(x, axis=None, kind="stable")] = np.linspace(0, 1, x.size, dtype=np.float32)
    return r.reshape(x.shape)


def noise(seed, *scales):
    """Smooth noise that tiles, mean 0 and spread 1. A scale is (across, up) in pixels."""
    rng = np.random.default_rng(seed)
    out = np.zeros((SIZE, SIZE), np.float32)
    fy, fx = np.fft.fftfreq(SIZE)[:, None], np.fft.rfftfreq(SIZE)[None]
    for sx, sy in scales:
        w = np.fft.rfft2(rng.standard_normal((SIZE, SIZE)))
        a = np.fft.irfft2(w * np.exp(-2 * np.pi**2 * ((fx * sx) ** 2 + (fy * sy) ** 2)), (SIZE, SIZE))
        out += (a / a.std()).astype(np.float32)
    return out / np.sqrt(len(scales))


def mix(a, b, t):
    return a + (b - a) * (t[..., None] if np.ndim(a) == 3 and np.ndim(t) == 2 else t)


def step(lo, hi, x):
    t = np.clip((x - lo) / (hi - lo), 0, 1)
    return t * t * (3 - 2 * t)


def save(name, colour, height, normal, metres, deep):
    """Writes both pictures, and what covers how much into a file of its own."""
    lo, hi = np.percentile(height, [0.1, 99.9])
    height = np.clip((height - lo) / (hi - lo), 0, 1)
    n = normal / np.linalg.norm(normal, axis=2, keepdims=True)
    relief = np.dstack([n[..., 0] * 0.5 + 0.5, n[..., 1] * 0.5 + 0.5, height])
    for what, a in ("colour", colour), ("relief", relief):
        path = f"{OUT}/{name}-{what}.png"
        cv2.imwrite(path + ".part.png", (np.clip(a, 0, 1) * 255 + 0.5).astype(np.uint8)[..., ::-1])
        os.replace(path + ".part.png", path)
    with open(f"{OUT}/{name}.json", "w") as f:
        json.dump({"metres": metres, "deep": deep}, f)
    print(name, "metres", metres, "deep", deep, "mean colour", np.round(colour.mean((0, 1)) * 255), flush=True)


def photo(path, box, across, wide, tall=1.0):
    """A photo of bark as the channels of `scan`. `box` is left, top, right, bottom in
    shares, `across` the pixels that its width becomes. What is dark lies deep."""
    c = read(path)
    h, w = c.shape[:2]
    c = c[int(box[1] * h) : int(box[3] * h), int(box[0] * w) : int(box[2] * w)]
    c = cv2.resize(c, (across, round(across * c.shape[0] / c.shape[1] * tall)), interpolation=cv2.INTER_AREA)
    # Light changes slowly over the stem, colour does not have to: only the grey is evened.
    low = cv2.GaussianBlur(grey(c), (0, 0), wide)
    c = np.clip(c * (np.median(low) / np.maximum(low, 0.03))[..., None], 0, 1)
    g = cv2.GaussianBlur(grey(c), (0, 0), 0.8)
    h = 0.6 * (cv2.GaussianBlur(g, (0, 0), 2) - cv2.GaussianBlur(g, (0, 0), 14)) + 0.4 * (cv2.GaussianBlur(g, (0, 0), 6) - cv2.GaussianBlur(g, (0, 0), 40)) + 0.1 * g
    h -= h.mean()
    h = h / (np.percentile(np.abs(h), 99) * 2) + 0.5
    return np.dstack([c, h, np.zeros_like(c)]).astype(np.float32)


def lay(s, step_, lap, seed, **more):
    a, whose = quilt(s, SIZE, step_, lap, seed, **more)
    return a[..., :3], a[..., 3], a[..., 4:7], whose


def bent(normal, height, metres, deep, share=1.0):
    """Normals of a scan, made to agree with the height that the page says it has."""
    n = slopes(smooth(height, 0.7), metres, deep)
    out = np.dstack([n[..., 0] + share * normal[..., 0], n[..., 1] + share * normal[..., 1], n[..., 2]])
    return out / np.linalg.norm(out, axis=2, keepdims=True)


def birch_scan(px, wide=0.04):
    s = scan("cgb/4k/*BaseColor.png", "cgb/4k/*Normal.png", "cgb/4k/*Height.png", px / 2048, up=False, wide=px * wide)
    c = s[..., :3]
    # What is cork and not paper: dark or coloured over more than a lenticel is thick.
    b = smooth(grey(c), px * 0.004)
    tint = smooth(c.max(2) - c.min(2), px * 0.004)
    return s, np.maximum(1 - step(0.44, 0.60, b), step(0.10, 0.2, tint))


def wrapped(s, *more, pad=360):
    return [round_and_round(s, pad)] + [np.pad(m, ((0, pad), (0, pad)), mode="wrap") for m in more]


def scar(wide, box, flip, paper):
    """What is left of a branch of a birch: black and cracked, with arms that hang down.

    Gives its colour, its height and where it is, `wide` pixels across, with some of the
    paper around it, which is brought to the colour `paper`."""
    s = photo("ref/full_birch.jpg", box, wide, wide * 0.5)
    c, high = s[..., :3], s[..., 3]
    cork = 1 - step(0.42, 0.60, cv2.GaussianBlur(grey(c), (0, 0), wide * 0.012))
    # Only what hangs together in the middle, not the lenticels around it.
    whole = cv2.morphologyEx((cork > 0.4).astype(np.uint8), cv2.MORPH_CLOSE, np.ones((9, 9), np.uint8))
    whole = cv2.morphologyEx(whole, cv2.MORPH_OPEN, np.ones((5, 5), np.uint8))
    _, label, stats, _ = cv2.connectedComponentsWithStats(whole)
    whole = (label == 1 + int(np.argmax(stats[1:, 4]))).astype(np.uint8)
    rims, _ = cv2.findContours(whole, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_NONE)
    whole = cv2.drawContours(np.zeros_like(whole), rims, -1, 1, -1)
    ring = int(wide * 0.045) * 2 + 1
    wider = cv2.dilate(whole, cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (ring, ring)))
    on = cv2.GaussianBlur(wider.astype(np.float32), (0, 0), wide * 0.012)
    h, w = on.shape
    y, x = np.mgrid[0:h, 0:w]
    edge = np.minimum(np.minimum(x, w - 1 - x) / (0.10 * w), np.minimum(y, h - 1 - y) / (0.10 * h))
    on = on * step(0, 1, edge)
    around = (wider > whole) & (grey(c) > 0.6)
    c = np.clip(c * np.array(paper, np.float32) / np.maximum(c[around].mean(0), 0.1), 0, 1)
    turn = (lambda a: a[:, ::-1].copy()) if flip else (lambda a: a)
    return turn(c), turn(high), turn(on)


# Scars of the scan that lie across the stem: left, top, right, bottom as shares of it, and where each goes, in pixels.
SCARS = [
    ((0.690, 0.473, 0.812, 0.514), (360, 440)),
    ((0.632, 0.583, 0.748, 0.632), (800, 560)),
    ((0.178, 0.722, 0.318, 0.770), (430, 860)),
]


def scars(s, dark, page):
    """Lays each scar once on a page of paper, in its own outline. Where a ridge crosses its end it runs out in a point."""
    c, h, n = page
    tall, long_ = s.shape[:2]
    for i, ((x0, y0, x1, y1), (u, v)) in enumerate(SCARS):
        cut = np.s_[int(y0 * tall) : int(y1 * tall), int(x0 * long_) : int(x1 * long_)]
        a, own = s[cut], smooth(dark[cut], 1.5)
        rows, cols = own.shape
        y, x = np.mgrid[-1 : 1 : rows * 1j, -1 : 1 : cols * 1j]
        ragged = 0.10 * noise(60 + i, (40, 5))[:rows, :cols]
        window = 1 - step(-0.12, 0.10, np.abs(y) - 1.15 * np.clip(1 - np.abs(x), 0, 1) ** 0.6 + ragged)
        window = window * step(0, 8, np.minimum(cols * (1 - np.abs(x)), rows * (1 - np.abs(y))) / 2)
        # Some of the paper around it comes along, so that its edge stays the edge it had.
        on = np.maximum(own, smooth(cv2.dilate(own, np.ones((9, 15), np.uint8)), 3)) * window
        at = np.ix_((np.arange(rows) + v - rows // 2) % SIZE, (np.arange(cols) + u - cols // 2) % SIZE)
        c[at], h[at], n[at] = mix(c[at], a[..., :3], on), mix(h[at], a[..., 3], on), mix(n[at], a[..., 4:7], on)
    return c, h, n


def curls(c, h):
    """Paper that has split across the stem and rolled up: a pale rim, and under it the tan of the skin below."""
    rng = np.random.default_rng(12)
    y, x = np.mgrid[:SIZE, :SIZE].astype(np.float32)
    bend, fray, fine = noise(24, (45, 45)), noise(25, (7, 30)), noise(26, (12, 1.2))
    for u, v in (110, 130), (330, 250), (820, 400), (180, 520), (560, 600), (930, 660), (300, 730), (700, 800), (90, 900), (860, 960), (480, 60):
        wide, tall = rng.uniform(45, 110), rng.uniform(7, 15)
        dx = ((x - u + SIZE / 2) % SIZE - SIZE / 2) / wide
        dy = (y - v + SIZE / 2) % SIZE - SIZE / 2 - 5 * bend - rng.uniform(-6, 6) * dx
        lens = np.sqrt(np.clip(1 - dx**2, 0, 1)) * (1 + 0.25 * fray)
        under = dy / (tall * np.maximum(lens, 1e-3))
        inside = step(0.0, 0.12, under) * (1 - step(0.80, 1.05, under + 0.12 * fray)) * step(0.05, 0.25, lens)
        tan = np.array([0.60, 0.46, 0.34], np.float32) * (1 + 0.10 * fine - 0.35 * (1 - step(0.0, 0.5, under)))[..., None]
        rim = np.exp(-(((dy + 2.2) / 2.4) ** 2)) * step(0.1, 0.4, lens)
        c = mix(c, tan, 0.75 * inside)
        c = mix(c, np.array([0.90, 0.86, 0.80], np.float32) * np.ones_like(c), 0.8 * rim)
        h = h - 0.12 * inside + 0.30 * rim
    return c, h


def birch_stem():
    metres, deep = 0.8, 0.005
    s, cork = birch_scan(SIZE / metres)
    # The stem of the scan was fluted. Laid side by side that would make waves.
    s = level(s, 24)
    s[..., 4:6] -= smooth(s[..., 4:6], 24)
    c = s[..., :3]
    paper = 1 - cork
    # The paper of an old tree has stains of every tint. They are evened out, so that pieces fit.
    share = smooth(paper, 14) + 0.02
    low = smooth(c * paper[..., None], 14) / share[..., None]
    middle = np.array([0.80, 0.77, 0.74], np.float32)
    even_ = np.clip(c * (middle / np.maximum(low, 0.15)) ** 0.85, 0, 1)
    c = mix(c * 0.8, even_, step(0.2, 0.7, smooth(paper, 5)))
    # Lichen speckles the paper everywhere, lenticels only here and there.
    specks = smooth((grey(even_) < 0.66).astype(np.float32) * paper, 11)
    # First paper alone, without any mark that would be known again, then the dark scars that lie across the stem.
    dark = 1 - step(0.45, 0.62, smooth(grey(even_), 5))
    marks = np.maximum(smooth(cork, 3), smooth(dark, 3))
    s = np.dstack([c, s[..., 3:]]).astype(np.float32)
    # Small marks are covered with the paper beside them.
    _, label, stats, _ = cv2.connectedComponentsWithStats((marks > 0.2).astype(np.uint8))
    small = ((stats[:, 4] < 2600) & (np.arange(len(stats)) > 0))[label].astype(np.uint8)
    small = smooth(cv2.dilate(small, np.ones((15, 15), np.uint8)).astype(np.float32), 3)
    clean = mix(s, np.roll(s, (-64, 24), (0, 1)), small)
    poor = 12.0 * marks * (1 - small) + 0.35 * step(0.12, 0.24, specks)
    tall, long_ = marks.shape
    poor[int(0.575 * tall) : int(0.64 * tall), int(0.61 * long_) : int(0.76 * long_)] = 12
    c, h, n, _ = lay([clean], 200, 104, 6, bad=[poor], bad_weight=1.0, again=0.08)
    c, h, n = scars(s, np.maximum(cork, dark), (c, h, n))
    # What is not paper is black on a birch.
    black = 1 - step(0.30, 0.46, smooth(grey(c), 1.2))
    c = mix(c, grey(c)[..., None] * np.array([0.80, 0.72, 0.65], np.float32), black)
    pink = np.clip(noise(21, (70, 34)), 0, 2)[..., None]
    c = c * (1 - np.array([0.0, 0.022, 0.035], np.float32) * pink)
    grey_ = step(0.7, 2.2, noise(22, (70, 9)) + 0.45 * noise(23, (16, 2.5)))
    c = c * (1 - np.array([0.26, 0.27, 0.28], np.float32) * grey_[..., None])
    c, h = curls(c, h)
    box = (0.24, 0.30, 0.79, 0.53)
    for wide, x, y, flip in (300, 560, 150, False), (190, 90, 640, True):
        cc, high, on = scar(wide, box, flip, c.mean((0, 1)))
        ys, xs = (np.arange(on.shape[0]) + y) % SIZE, (np.arange(on.shape[1]) + x) % SIZE
        at = np.ix_(ys, xs)
        c[at] = mix(c[at], cc, on)
        h[at] = mix(h[at], 0.60 + 0.8 * (high - 0.5), on)
        n[at] = n[at] * (1 - on)[..., None]
    save("birch-stem", c, h, bent(n, h, metres, deep), metres, deep)


def birch_foot():
    """Black cork in long diamonds, with the last of the white paper on its ridges."""
    metres, deep = 1.0, 0.04
    s = scan("ph/tree_bark_03_diff.jpg", "ph/tree_bark_03_nor_gl.jpg", "ph/tree_bark_03_disp.jpg", 0.9, wide=130)
    s = level(s, 26)
    c = s[..., :3]
    moss = step(0.10, 0.25, smooth(np.minimum(c[..., 0], c[..., 1]) - c[..., 2] - 0.12, 6))
    s, moss = wrapped(s, moss)
    c, h, n, _ = lay([s], 256, 128, 3, bad=[moss], bad_weight=1.0)
    g = grey(even(c, 40))
    c = curve(rank(0.55 * rank(g) + 0.45 * rank(h)), [(0, (14, 11, 10)), (0.3, (36, 30, 27)), (0.7, (68, 59, 52)), (0.93, (100, 90, 80)), (1, (140, 129, 116))])
    c = mix(c, c * np.array([1.15, 0.93, 0.80], np.float32), 0.6 * step(0.7, 2.0, noise(31, (16, 40))))
    # Where the birch of the scan still has its paper, torn as it tears.
    b, cork = wrapped(*birch_scan(SIZE / metres))
    b = np.dstack([b, cork])
    b, _ = quilt([b], SIZE, 256, 96, 8, [1 - cork], 0.25, 0.05)
    white, cork = b[..., :3], b[..., 7]
    left = 1 - cork + 1.6 * (smooth(h, 3) - 0.55) + 0.30 * noise(32, (60, 30)) - 0.30 * smooth(1 - cork, 40)
    on = step(0.70, 0.84, left) * (1 - step(0.3, 0.6, cork))
    # Crumbs of it would look like drops of paint.
    _, label, stats, _ = cv2.connectedComponentsWithStats((on > 0.4).astype(np.uint8))
    on = on * smooth((stats[:, 4] > 260)[label].astype(np.float32) * (label > 0), 1)
    white = mix(white, grey(white)[..., None] * np.array([1.03, 1.0, 0.96], np.float32), 0.6)
    c = mix(c, np.clip(white * 1.08, 0, 0.80), on)
    save("birch-foot", c, h + 0.03 * on, bent(n * (1 - 0.6 * on)[..., None], h, metres, deep, 0.7), metres, deep)


def spruce():
    metres, deep = 0.7, 0.006
    s = photo("ref/full_spruce.jpg", (0, 0, 0.78, 1), 960, 120)
    c, h, n, _ = lay([s], 128, 96, 2, again=0.03)
    c = curve(rank(grey(c)), [(0, (34, 26, 23)), (0.25, (76, 62, 54)), (0.6, (114, 98, 87)), (1, (164, 149, 136))]) * 0.6 + even(c, 80, 0.8) * np.array([0.98, 0.88, 0.80], np.float32) * 0.4
    warm = step(-0.8, 2.2, noise(4, (45, 70)) + 0.5 * noise(5, (12, 18)))
    c = mix(c, c * np.array([1.03, 0.90, 0.82], np.float32), warm)
    save("spruce", c, h, slopes(smooth(h, 1.1), metres, deep), metres, deep)


def pine_foot():
    metres, deep = 1.0, 0.035
    s, = wrapped(scan("ph/pine_bark_diff.jpg", "ph/pine_bark_nor_gl.jpg", "ph/pine_bark_disp.jpg", 0.5 * 2.0 / metres, wide=110))
    c, h, n, _ = lay([s], 256, 128, 1)
    g = grey(c)
    c = mix(np.dstack([g] * 3) * np.array([1.12, 0.99, 0.88], np.float32), c, 0.45)
    c = np.clip(c * 1.25, 0, 1)
    dark = 1 - step(0.18, 0.45, h)
    c = mix(c, c * np.array([0.42, 0.38, 0.36], np.float32), dark)
    save("pine-foot", c, h, bent(n, h, metres, deep, 0.6), metres, deep)


def pine_stem():
    """High on a Scots pine: smooth and orange, with papery flakes."""
    metres, deep = 1.0, 0.005
    s, = wrapped(scan("ph/japanese_sycamore_diff.jpg", "ph/japanese_sycamore_nor_gl.jpg", "ph/japanese_sycamore_disp.jpg", 0.55 / metres, wide=60))
    # Knots of the branches it had would be known again at every turn.
    knot = step(0.10, 0.22, np.abs(smooth(s[..., 3], 8) - smooth(s[..., 3], 70)))
    s = level(s, 24)
    # The bark of a plane sheds in the same way, so it lends its flakes. The colour is that of the pine.
    c, h, n, _ = lay([s], 256, 128, 6, bad=[knot], bad_weight=2.0, again=0.05)
    g = 0.65 * rank(grey(even(c, 90, 0.6))) + 0.35 * rank(h)
    warm = curve(g, [(0, (96, 58, 39)), (0.12, (136, 84, 54)), (0.45, (168, 107, 68)), (0.8, (187, 125, 82)), (0.97, (204, 149, 104)), (1, (222, 182, 140))])
    ash = grey(warm)[..., None] * np.array([1.10, 0.98, 0.88], np.float32)
    c = mix(warm, ash, 0.4 * step(0.6, 2.0, noise(8, (34, 60)) + 0.4 * noise(9, (6, 9))))
    save("pine-stem", c, h, bent(n, h, metres, deep), metres, deep)


def oak():
    metres, deep = 0.9, 0.035
    s, = wrapped(scan("acg/Bark001/*Color.jpg", "acg/Bark001/*NormalGL.jpg", "acg/Bark001/*Displacement.jpg", 0.6 / metres, wide=90))
    c, h, n, _ = lay([s], 256, 128, 7, again=0.05)
    g = grey(c)
    c = mix(np.dstack([g] * 3) * np.array([1.04, 0.99, 0.92], np.float32), c, 0.5) * 0.92
    save("oak", c, h, bent(n, h, metres, deep, 0.5), metres, deep)


def hazel():
    metres, deep = 0.68, 0.002
    s, = wrapped(scan("ph/fever_tree_bark_diff.jpg", "ph/fever_tree_bark_nor_gl.jpg", "ph/fever_tree_bark_disp.jpg", 1.0, wide=60))
    g = smooth(grey(s[..., :3]), 6)
    scar = np.abs(g - smooth(g, 90)) > 0.09
    c, h, n, _ = lay([s], 256, 96, 3, bad=[scar], bad_weight=1.0)
    # Hazel is smooth and even, grey-brown with a sheen. The scan gives the fine lines only.
    fine = np.clip(grey(c) - smooth(grey(c), 12), -0.12, 0.12)
    c = np.array([122, 109, 95], np.float32) / 255 * (1 + 1.9 * fine + 0.03 * noise(2, (30, 120)) + 0.022 * noise(3, (14, 2.5)) + 0.03 * noise(13, (1.0, 0.8)))[..., None]
    c = mix(c, c * np.array([0.95, 0.95, 0.93], np.float32), step(0, 2, noise(4, (30, 40))))
    # Thin skin that lifts across the stem, coppery beneath.
    skin = noise(5, (40, 3.2)) + 0.5 * noise(6, (5, 1.2))
    peel = step(2.35, 2.9, skin)
    c = mix(c, np.array([139, 97, 66], np.float32) / 255 * (1 + 0.9 * fine)[..., None], 0.55 * peel)
    # Lenticels stand in rows across the stem.
    spot = step(2.0, 2.5, noise(7, (5.5, 1.3)) + 0.75 * noise(27, (34, 2.6)) - 0.4)
    c = mix(c, np.array([178, 154, 124], np.float32) / 255 * np.ones_like(c), 0.75 * spot)
    h = smooth(h, 0.8) + 0.12 * spot - 0.10 * peel
    save("hazel", c, h, bent(n, h, metres, deep), metres, deep)


def palm():
    metres, deep = 1.0, 0.02
    s, = wrapped(scan("ph/palm_tree_bark_diff.jpg", "ph/palm_tree_bark_nor_gl.jpg", "ph/palm_tree_bark_disp.jpg", 0.325 / metres, wide=120))
    gash = 1 - step(0.26, 0.40, smooth(grey(s[..., :3]), 4))
    c, h, n, _ = lay([s], 256, 128, 1, bad=[gash], bad_weight=6.0)
    save("palm", c, h, bent(n, h, metres, deep, 0.6), metres, deep)


def root():
    metres, deep = 0.9, 0.008
    s, = wrapped(scan("ph/trident_maple_bark_diff.jpg", "ph/trident_maple_bark_nor_gl.jpg", "ph/trident_maple_bark_disp.jpg", 1.0, wide=80))
    c, h, n, _ = lay([s], 256, 128, 1)
    c = curve(rank(0.6 * even(c, 60).mean(2) + 0.25 * h), [(0, (38, 23, 17)), (0.3, (79, 49, 35)), (0.75, (110, 71, 51)), (1, (146, 106, 80))])
    # Earth stays in the hollows, and in crusts here and there.
    earth = step(0.1, 1.1, 0.35 * noise(3, (40, 60)) + 6 * (0.40 - smooth(h, 1.5)))
    c = mix(c, np.array([54, 40, 30], np.float32) / 255 * (1 + 0.16 * noise(4, (1.2, 1.2)))[..., None], 0.8 * earth)
    save("root", c, h, bent(n, h, metres, deep, 0.7), metres, deep)


def torn():
    metres, deep = 0.7, 0.018
    s = scan("ph/japanese_cedar_bark_diff.jpg", "ph/japanese_cedar_bark_nor_gl.jpg", "ph/japanese_cedar_bark_disp.jpg", 0.5 / metres, wide=80)
    # A knot would be seen again in every repeat.
    knot = step(0.10, 0.22, np.abs(smooth(s[..., 3], 9) - 0.5))
    s, knot = wrapped(s, knot)
    c, h, n, _ = lay([s], 256, 128, 1, bad=[knot], bad_weight=3.0)
    fibre = noise(5, (0.8, 60), (1.6, 140))
    c = curve(rank(0.5 * rank(grey(c)) + 0.5 * rank(h) + 0.13 * fibre), [(0, (92, 62, 38)), (0.15, (150, 110, 70)), (0.55, (203, 168, 120)), (0.9, (226, 198, 152)), (1, (240, 222, 188))])
    c = mix(c, c * np.array([0.9, 0.76, 0.62], np.float32), 0.7 * step(0.5, 1.7, noise(6, (12, 160))))
    save("torn", c, h, bent(n, h, metres, deep, 0.7), metres, deep)


def dead():
    metres, deep = 0.6, 0.008
    s = scan("ph/rough_wood_diff.jpg", "ph/rough_wood_nor_gl.jpg", "ph/rough_wood_disp.jpg", 0.42, wide=80)
    # It was a beam once. Its saw cuts stay out: left, top, right, bottom in shares.
    cut = np.zeros(s.shape[:2], np.float32)
    k = len(cut)
    for x0, y0, x1, y1 in (0.62, 0.0, 0.86, 0.12), (0.30, 0.32, 0.54, 0.44), (0.32, 0.86, 0.56, 0.98), (0.80, 0.48, 0.98, 0.60):
        cut[int(y0 * k) : int(y1 * k), int(x0 * k) : int(x1 * k)] = 1
    s, cut = wrapped(s, cut)
    c, h, n, _ = lay([s], 256, 128, 1, bad=[cut], bad_weight=4.0)
    c = mix(c, grey(c)[..., None] * np.array([1.04, 1.0, 0.94], np.float32), 0.4) * 1.08
    crust = noise(7, (5, 6)) + 0.9 * noise(8, (1.8, 1.8)) + 1.5 * noise(9, (60, 80))
    on = step(2.6, 3.6, crust) * step(0.3, 0.5, h)
    c = mix(c, np.array([139, 143, 126], np.float32) / 255 * (1 + 0.13 * noise(10, (1.2, 1.2)))[..., None], 0.75 * on)
    h = h + 0.05 * on
    save("dead", c, h, bent(n, h, metres, deep, 0.7), metres, deep)


def threads(seed, metres, plan):
    """Fine roots that wander over a page and go around its edges: how high they stand,
    from 0 to 1, and a tone for each. `plan` holds (how many, thickness m, length m)."""
    rng = np.random.default_rng(seed)
    px = SIZE / metres
    high, hue = np.zeros((SIZE, SIZE), np.float32), np.zeros((SIZE, SIZE), np.float32)

    def draw(at, way, thick, long, tone, level):
        n = int(long * px / 2)
        turn = 0.0
        for i in range(n):
            turn = 0.93 * turn + rng.normal(0, 0.012)
            way += turn + rng.normal(0, 0.05)
            at = at + 2 * np.array([np.cos(way), np.sin(way)])
            r = max(0.55, thick * px / 2 * (1 - 0.75 * i / n))
            # Now and then it dives under the earth.
            deep = 0.5 + 0.5 * np.sin(i * 0.035 + tone * 40)
            k = int(np.ceil(r)) + 1
            x, y = np.meshgrid(np.arange(-k, k + 1), np.arange(-k, k + 1))
            fx, fy = at - np.floor(at)
            d = np.hypot(x - fx, y - fy)
            up = np.sqrt(np.clip(1 - (d / (r + 0.5)) ** 2, 0, 1)) * min(1, 0.35 + deep) * min(1, 0.4 + r / 3)
            ys, xs = (y + int(np.floor(at[1]))) % SIZE, (x + int(np.floor(at[0]))) % SIZE
            more = up > high[ys, xs]
            high[ys[more], xs[more]] = up[more]
            hue[ys[more], xs[more]] = tone
            if level and rng.random() < 0.02:
                draw(at, way + rng.choice([-1, 1]) * rng.uniform(0.5, 1.2), thick * (1 - i / n) * 0.55, long * rng.uniform(0.15, 0.4), tone, level - 1)

    for count, thick, long in plan:
        for _ in range(count):
            draw(rng.uniform(0, SIZE, 2), rng.uniform(0, 2 * np.pi), thick * rng.uniform(0.6, 1.4), long * rng.uniform(0.5, 1.4), rng.random(), 2)
    return high, hue


def soil():
    metres, deep = 1.0, 0.03
    s, = wrapped(scan("ph/brown_mud_diff.jpg", "ph/brown_mud_nor_gl.jpg", "ph/brown_mud_disp.jpg", 0.65, wide=80))
    c, h, n, _ = lay([s], 256, 128, 1)
    # Earth under a wood is dark brown to black with humus.
    c = curve(rank(grey(even(c, 45))), [(0, (20, 14, 10)), (0.3, (42, 31, 23)), (0.75, (63, 48, 36)), (1, (98, 79, 61))])
    c = c * (1 + 0.10 * noise(9, (60, 60)))[..., None]
    high, hue = threads(6, metres, [(5, 0.009, 0.7), (16, 0.004, 0.5), (60, 0.0018, 0.3)])
    root = curve(hue, [(0, (92, 58, 38)), (0.5, (128, 88, 60)), (1, (158, 122, 88))]) * (0.72 + 0.4 * high)[..., None]
    on = step(0.05, 0.4, high)
    c = mix(c, root, on)
    h = h + 0.35 * high
    flat = n * (1 - 0.85 * on)[..., None]
    save("soil", c, h, bent(flat, h, metres, deep, 0.7), metres, deep)


def sawn():
    """The end of a log, drawn out so that its bark touches the edges all around."""
    metres, deep = 0.35, 0.004
    s = scan("acg/TreeEnd002/*Color.jpg", "acg/TreeEnd002/*NormalGL.jpg", "acg/TreeEnd002/*Displacement.jpg", 1.0, wide=60)
    mask = cv2.morphologyEx((read("acg/TreeEnd002/*Opacity.jpg") > 0.5).astype(np.uint8), cv2.MORPH_OPEN, np.ones((15, 15), np.uint8))
    _, label, stats, middle = cv2.connectedComponentsWithStats(mask)
    big = 1 + int(np.argmax(stats[1:, 4]))
    mask, (cx, cy) = label == big, middle[big]
    turn = np.linspace(0, 2 * np.pi, 720, endpoint=False)
    far = np.arange(len(mask))
    rim = []
    for t in turn:
        x, y = (cx + far * np.cos(t)).astype(int), (cy + far * np.sin(t)).astype(int)
        ok = (x >= 0) & (y >= 0) & (x < mask.shape[1]) & (y < mask.shape[0])
        rim.append(np.nonzero(mask[y[ok], x[ok]])[0][-1] - 5)
    rim = cv2.GaussianBlur(np.tile(np.array(rim, np.float32), 3)[None], (0, 0), 1.5)[0, 720:1440]
    y, x = np.mgrid[0:SIZE, 0:SIZE].astype(np.float32) + 0.5 - SIZE / 2
    r, t = np.minimum(np.hypot(x, y) / (SIZE / 2), 1), np.arctan2(y, x) % (2 * np.pi)
    # The rings follow the log, only the bark follows every notch of its edge.
    calm = cv2.GaussianBlur(np.tile(rim, 3)[None], (0, 0), 40)[0, 720:1440]
    around = lambda q: np.interp(t, np.append(turn, 2 * np.pi), np.append(q, q[0]))
    reach = mix(around(calm), around(rim), step(0.86, 1.0, r)) * r
    at = (cx + reach * np.cos(t)).astype(np.float32), (cy + reach * np.sin(t)).astype(np.float32)
    parts = [cv2.remap(cv2.GaussianBlur(p, (0, 0), 0.8), *at, cv2.INTER_LINEAR) for p in (s[..., :3], s[..., 3], s[..., 4:7])]
    parts[0] = parts[0] * np.array([1.04, 0.97, 0.90], np.float32)
    save("sawn", *parts, metres, deep)


PAGES = (birch_stem, birch_foot, spruce, pine_foot, pine_stem, oak, hazel, palm, root, torn, dead, soil, sawn)

if __name__ == "__main__":
    FROM, OUT = sys.argv[1:3]
    os.makedirs(OUT, exist_ok=True)
    failed = False
    names = {page.__name__.replace("_", "-"): page for page in PAGES}
    for name in sys.argv[3:] or names:
        # One page that fails does not cost the others.
        try:
            names[name]()
        except Exception:
            failed = True
            traceback.print_exc()
    sys.exit(failed)
