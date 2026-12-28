"""Grows twigs and draws them from above: `blender -b --python twigs.py -- LEAVES OUT NAME`.

LEAVES holds what `leaves.py` made. A twig stands on its foot, its tip up in the
picture, and is a real thing in three dimensions: thin stems, bent leaves, needles
all round. Two pictures without any light come out: NAME-colour.png with what is
covered as alpha, and NAME-normal.png. NAME.json says where each twig is.
"""

import json
import math
import sys

import bpy
import numpy as np

UP = np.array([0.0, 1.0, 0.0])
Z = np.array([0.0, 0.0, 1.0])


def unit(v):
    return v / max(np.linalg.norm(v), 1e-9)


def about(v, axis, a):
    """`v` turned around `axis`."""
    return v * math.cos(a) + np.cross(axis, v) * math.sin(a) + axis * (axis @ v) * (1 - math.cos(a))


class Heap:
    """Corners, faces and colours of one twig. Leaves have a place on their picture."""

    def __init__(self, seed):
        self.rng = np.random.default_rng(seed)
        self.p, self.f, self.c, self.uv, self.leafy = [], [], [], [], []
        self.n = 0

    def add(self, p, f, c, uv=None):
        p = np.asarray(p, float)
        self.p.append(p)
        self.f.append(np.asarray(f) + self.n)
        self.c.append(np.broadcast_to(np.asarray(c, float), (len(p), 3)))
        self.uv.append(np.zeros((len(p), 2)) if uv is None else uv)
        self.leafy.append(np.full(len(f), uv is not None))
        self.n += len(p)

    def tube(self, way, r0, r1, colour, sides=7, rough=0.12, flat=1.0):
        """A stem along the points of `way`, thinner towards its end."""
        way = np.asarray(way)
        t = np.gradient(way, axis=0)
        t /= np.linalg.norm(t, axis=1, keepdims=True)
        a = np.cross(t, Z + 0.01)
        a /= np.linalg.norm(a, axis=1, keepdims=True)
        b = np.cross(t, a)
        s = np.linspace(0, 1, len(way))[:, None]
        r = (r0 + (r1 - r0) * s) * (1 + self.rng.normal(0, rough * 0.6, (len(way), 1)))
        turn = np.arange(sides) / sides * 2 * math.pi
        rings = way[:, None] + r[..., None] * (np.cos(turn)[None, :, None] * a[:, None] + flat * np.sin(turn)[None, :, None] * b[:, None])
        f = [(i * sides + j, i * sides + (j + 1) % sides, (i + 1) * sides + (j + 1) % sides, (i + 1) * sides + j) for i in range(len(way) - 1) for j in range(sides)]
        c0, c1 = (np.asarray(colour[0], float), np.asarray(colour[1], float)) if np.ndim(colour) == 2 else (np.asarray(colour, float),) * 2
        c = (c0 + (c1 - c0) * s)[:, None] * (1 + self.rng.normal(0, rough, (len(way), sides, 1)))
        self.add(rings.reshape(-1, 3), f, np.clip(c.reshape(-1, 3) / 255, 0, 1))

    def way(self, at, to, long, bend=0.25, droop=0.0, steps=None, zigzag=0.0):
        """A line that wanders as twigs do, and sinks towards its end."""
        steps = steps or max(4, int(long / 0.012))
        to, out, at = unit(np.asarray(to, float)), [np.asarray(at, float)], np.asarray(at, float)
        turn = self.rng.normal(0, bend)
        for i in range(steps):
            turn += self.rng.normal(0, bend * 0.45) - 0.15 * turn
            to = about(to, Z, turn / steps * 2)
            if zigzag:
                to = about(to, Z, zigzag * (1 if i % 2 else -1))
            to = unit(to + np.array([0, 0, -droop / steps]))
            at = at + to * long / steps
            out.append(at)
        return np.array(out)

    def leaf(self, at, to, long, cell, cells, tint=(1, 1, 1), roll=0.0, fold=0.3, curl=0.5, wide=1.0, slim=1.0):
        """A bent leaf of picture `cell`: folded along its rib and curled along its length.

        `slim` is the share of the cell that a narrow leaf needs."""
        to = unit(np.asarray(to, float))
        side = np.cross(to, Z)
        side = unit(side) if np.linalg.norm(side) > 1e-3 else np.array([1.0, 0, 0])
        side = about(side, to, roll)
        up = np.cross(side, to)
        rows, cols = 7, 5
        half = long * 320 / 752 * wide
        p, uv = [], []
        here, way = np.asarray(at, float), to
        twist = self.rng.normal(0, 0.25)
        for i in range(rows + 1):
            v = i / rows
            s = about(side, way, twist * v)
            u = np.cross(s, way)
            for j in range(cols):
                x = (j / (cols - 1) * 2 - 1) * slim
                p.append(here + s * half * x * math.cos(fold) + u * (half * abs(x) * math.sin(fold)))
                uv.append(((cell + (x + 1) / 2 * 0.996 + 0.002) / cells, (8 + v * 752) / 768))
            here = here + way * long / rows
            way = about(way, s, -curl / rows)
        f = [(i * cols + j, i * cols + j + 1, (i + 1) * cols + j + 1, (i + 1) * cols + j) for i in range(rows) for j in range(cols - 1)]
        self.add(p, f, tint, np.array(uv))

    def needle(self, at, to, long, r, colour, bend=0.15):
        """A needle: a slim prism that bends a little and ends in a point."""
        to = unit(to)
        a = unit(np.cross(to, unit(self.rng.normal(size=3))))
        b = np.cross(to, a)
        off = a * self.rng.normal(0, bend) * long
        p = []
        for s, k in ((0, 0.7), (0.35, 1.0), (0.8, 0.8), (1.0, 0.15)):
            m = at + to * long * s + off * s * s
            p += [m + r * k * (math.cos(q) * a + math.sin(q) * b) for q in (0, 2.094, 4.189)]
        f = [(i * 3 + j, i * 3 + (j + 1) % 3, i * 3 + 3 + (j + 1) % 3, i * 3 + 3 + j) for i in range(3) for j in range(3)]
        shade = np.repeat([0.82, 1.0, 1.04, 1.1], 3)[:, None]
        self.add(p, f, np.clip(np.asarray(colour) / 255 * shade, 0, 1))

    def bud(self, at, to, long, r, colour):
        to = unit(to)
        way = [at + to * long * s for s in np.linspace(0, 1, 6)]
        a = unit(np.cross(to, Z + 0.01))
        b = np.cross(to, a)
        p = [m + r * k * (math.cos(q) * a + math.sin(q) * b) for m, k in zip(way, (0.5, 0.95, 1.0, 0.8, 0.45, 0.05)) for q in np.arange(6) * math.pi / 3]
        f = [(i * 6 + j, i * 6 + (j + 1) % 6, i * 6 + 6 + (j + 1) % 6, i * 6 + 6 + j) for i in range(5) for j in range(6)]
        self.add(p, f, np.clip(np.asarray(colour) / 255 * (1 + self.rng.normal(0, 0.12, (36, 1))), 0, 1))


def at(way, s):
    """Place and direction at a share of a line."""
    x = min(max(s, 0), 0.9999) * (len(way) - 1)
    i = int(x)
    return way[i] + (way[i + 1] - way[i]) * (x - i), unit(way[i + 1] - way[i])


def aside(h, to, side, angle, lift=0.3):
    """A direction that leaves a stem to one side, somewhat up or down."""
    d = about(unit(np.array([to[0], to[1], 0.0])), Z, -side * angle)
    return unit(d + Z * h.rng.normal(0, lift))


def tint(h, tip=0.0):
    """How one leaf differs: brighter or darker, young and pale, or turning yellow."""
    r = h.rng
    c = np.array([1.0, 1.0, 1.0]) * r.normal(1, 0.11) * np.array([r.normal(1, 0.045), 1, r.normal(1, 0.06)])
    if r.random() < tip:
        c = c * np.array([1.30, 1.22, 1.10])
    if r.random() < 0.02:
        c = c * np.array([1.62, 1.22, 0.85])
    elif r.random() < 0.14:
        # The under side: paler, and less green.
        c = c * np.array([1.24, 1.13, 1.45])
    return np.clip(c, 0.4, 2.2)


BIRCH, OAK, HAZEL = ((74, 50, 42), (112, 62, 44)), ((92, 84, 72), (106, 92, 68)), ((104, 88, 66), (124, 98, 66))
SPRUCE, PINE = ((96, 72, 50), (150, 104, 62)), ((104, 80, 60), (168, 116, 68))
DEAD = ((112, 104, 94), (134, 126, 114))
LICHEN = (150, 160, 136)


def broken(way, r):
    return way[: max(3, int(len(way) * r.uniform(0.35, 0.95)))]


def crust(h, way, r, share):
    """Lichen on old wood."""
    for i in range(1, len(way) - 1):
        if h.rng.random() < share:
            h.bud(way[i] + Z * r * 0.6, h.rng.normal(size=3), r * h.rng.uniform(1.5, 3), r * h.rng.uniform(0.6, 1.3), LICHEN)


def birch(h, kind, long, sides, thick=0.0024):
    r = h.rng
    main = h.way((0, 0, 0), UP, long, 0.22, 0.1)
    if kind == "dead":
        main = main[: int(len(main) * r.uniform(0.75, 0.9))]
    wood = DEAD if kind == "dead" else BIRCH
    lines = [(main, thick, 0.0007)]
    side = r.choice([-1, 1])
    for s in np.linspace(0.10, 0.84, sides) + r.normal(0, 0.025, sides):
        side = -side if r.random() < 0.85 else side
        p, d = at(main, s)
        way = h.way(p, aside(h, d, side, r.uniform(0.30, 0.58), 0.25), long * (0.46 * (1 - s) + 0.09) * r.uniform(0.7, 1.25), 0.45, 0.2)
        if kind == "dead":
            way = broken(way, r)
        lines.append((way, 0.0013, 0.0006))
        if kind != "leafy" or r.random() < 0.3:
            q, e = at(way, r.uniform(0.3, 0.6))
            lines.append((h.way(q, aside(h, e, r.choice([-1, 1]), 0.6), 0.07 * r.uniform(0.6, 1.8), 0.25), 0.0009, 0.0005))
    for way, r0, r1 in lines:
        h.tube(way, r0, r1, wood)
        length = np.linalg.norm(np.diff(way, axis=0), axis=1).sum()
        if kind == "dead":
            crust(h, way, r0, 0.05)
            if r.random() < 0.25:
                p, d = at(way, 0.8)
                h.leaf(p, aside(h, d, 1, 0.5), 0.036, r.integers(6), 6, (1.5, 0.92, 0.95), r.normal(0, 1), 0.9, 2.0)
            continue
        count = max(2, int(length / (0.026 if kind == "leafy" else 0.03)))
        flip = r.choice([-1, 1])
        for i in range(count + 1):
            s = (i + r.uniform(0.2, 0.7)) / (count + 0.6)
            if way is main and s < 0.12 or s > 1:
                continue
            flip = -flip
            p, d = at(way, s)
            if kind == "bare":
                h.bud(p, aside(h, d, flip, 0.5, 0.2), 0.006, 0.0012, (96, 66, 48))
                continue
            if r.random() < 0.10:
                continue
            to = aside(h, d, flip, r.uniform(0.4, 1.15), 0.45)
            stalk = h.way(p, to, r.uniform(0.012, 0.022), 0.3, 0.2, 4)
            h.tube(stalk, 0.0006, 0.0005, (112, 122, 58), 4)
            # Birch leaves hang, so they fall in with the way of the twig.
            to = unit(to + 0.7 * d * r.uniform(0.2, 1.2) + Z * r.normal(0, 0.35))
            size = r.uniform(0.038, 0.058) * (0.62 + 0.38 * min(1, (1 - s) * 4))
            h.leaf(stalk[-1], to, size, r.integers(6), 6, tint(h, 0.6 if s > 0.85 else 0.05), r.normal(0, 0.65), r.uniform(0.05, 0.4), r.normal(0.3, 0.5))
        if kind == "bare" and r.random() < 0.55:
            p, d = at(way, 0.999)
            for k in range(r.integers(1, 4)):
                cat = h.way(p, unit(d + r.normal(0, 0.45, 3)), r.uniform(0.018, 0.03), 0.4, 0, 6)
                h.tube(cat, 0.0019, 0.0014, (112, 82, 54), 6, 0.22)


def oak(h, kind, long, sides, thick=0.0042):
    r = h.rng
    main = h.way((0, 0, 0), UP, long, 0.36, 0.05)
    if kind == "dead":
        main = main[: int(len(main) * r.uniform(0.75, 0.9))]
    wood = DEAD if kind == "dead" else OAK
    lines = [(main, thick, 0.0017)]
    side = r.choice([-1, 1])
    for s in np.linspace(0.13, 0.86, sides) + r.normal(0, 0.035, sides):
        side = -side
        p, d = at(main, s)
        way = h.way(p, aside(h, d, side, r.uniform(0.6, 1.05)), long * (0.42 * (1 - s) + 0.13) * r.uniform(0.7, 1.2), 0.42, 0.1)
        if kind == "dead":
            way = broken(way, r)
        lines.append((way, 0.0024, 0.0014))
        if kind != "leafy" or r.random() < 0.6:
            q, e = at(way, r.uniform(0.35, 0.65))
            lines.append((h.way(q, aside(h, e, r.choice([-1, 1]), 0.8), 0.09 * r.uniform(0.5, 1.4), 0.35), 0.0016, 0.0011))
    for way, r0, r1 in lines:
        h.tube(way, r0, r1, wood, rough=0.18)
        if kind != "leafy" or r.random() < 0.4:
            for i in range(1, len(way) - 1):
                if r.random() < 0.22:
                    h.bud(way[i], aside(h, at(way, i / len(way))[1], r.choice([-1, 1]), 0.7), 0.004, 0.0015, (120, 88, 58))
        p, d = at(way, 0.999)
        if kind == "dead":
            crust(h, way, r0, 0.14)
        if kind != "leafy":
            for k in range(4 if kind == "bare" else 0):
                h.bud(p, unit(d + r.normal(0, 0.5, 3)), 0.006, 0.0018, (124, 86, 54))
            # Oaks keep some dry leaves through the winter.
            for k in range(r.integers(0, 3)):
                h.leaf(p, aside(h, d, r.choice([-1, 1]), r.uniform(0.2, 1.3), 0.6), r.uniform(0.06, 0.09), r.integers(8), 8, np.array([1, 1, 1]) * r.uniform(0.8, 1.2) + 10, r.normal(0, 0.9), r.uniform(0.2, 0.8), r.normal(0.8, 0.9))
            continue
        count = r.integers(6, 9)
        for k in range(count):
            back = r.uniform(0, 0.035) * (k > 1)
            q, e = at(way, 1 - back / max(np.linalg.norm(way[-1] - way[0]), 0.05))
            a = (k / (count - 1) * 2 - 1) * 1.75 + r.normal(0, 0.18)
            to = aside(h, e, 1, a, 0.4)
            h.leaf(q, to, r.uniform(0.075, 0.125) * (1 - 0.18 * abs(a)), r.integers(6), 6, tint(h, 0.12), r.normal(0, 0.5), r.uniform(0.0, 0.35), r.normal(0.35, 0.5))
        for s in r.uniform(0.3, 0.85, 2 + (way is main) * 2):
            q, e = at(way, s)
            h.leaf(q, aside(h, e, r.choice([-1, 1]), r.uniform(0.6, 1.3), 0.4), r.uniform(0.06, 0.105), r.integers(6), 6, tint(h), r.normal(0, 0.5), r.uniform(0, 0.35), r.normal(0.3, 0.5))


def hazel(h, kind, long, sides, thick=0.0036):
    r = h.rng
    main = h.way((0, 0, 0), UP, long, 0.3, 0.1, int(long / 0.05), 0.16)
    if kind == "dead":
        main = main[: int(len(main) * r.uniform(0.75, 0.9))]
    wood = DEAD if kind == "dead" else HAZEL
    lines = [(main, thick, 0.0012)]
    side = r.choice([-1, 1])
    for s in np.linspace(0.16, 0.74, sides) + r.normal(0, 0.03, sides):
        side = -side
        p, d = at(main, s)
        size = long * (0.5 * (1 - s) + 0.12) * r.uniform(0.7, 1.15)
        way = h.way(p, aside(h, d, side, r.uniform(0.6, 0.95)), size, 0.3, 0.1, max(4, int(size / 0.04)), 0.18)
        if kind == "dead":
            way = broken(way, r)
        lines.append((way, 0.0019, 0.001))
        if kind != "leafy":
            q, e = at(way, r.uniform(0.3, 0.7))
            lines.append((h.way(q, aside(h, e, r.choice([-1, 1]), 0.7), r.uniform(0.05, 0.12), 0.4, 0, 4, 0.2), 0.0013, 0.0009))
    for way, r0, r1 in lines:
        fine = np.array([np.interp(np.linspace(0, len(way) - 1, len(way) * 4), np.arange(len(way)), way[:, k]) for k in range(3)]).T
        h.tube(fine, r0, r1, wood, rough=0.1)
        length = np.linalg.norm(np.diff(way, axis=0), axis=1).sum()
        if kind == "dead":
            crust(h, fine, r0, 0.05)
            continue
        flip = r.choice([-1, 1])
        count = max(2, int(length / 0.052))
        for i in range(count):
            s = (i + 0.75) / count
            flip = -flip
            p, d = at(way, s)
            if kind == "bare":
                h.bud(p, aside(h, d, flip, 0.5, 0.2), 0.0065, 0.0022, (128, 112, 62))
                if r.random() < 0.13:
                    for k in range(r.integers(2, 4)):
                        cat = h.way(p, unit(aside(h, d, flip, 0.7) + r.normal(0, 0.3, 3)), r.uniform(0.03, 0.05), 0.4, 0, 9)
                        h.tube(cat, 0.0026, 0.0021, (158, 138, 84), 7, 0.16)
                continue
            if way is main and s < 0.1:
                continue
            to = aside(h, d, flip, r.uniform(0.65, 1.15) * (0.25 if i == count - 1 else 1), 0.3)
            stalk = h.way(p, to, 0.008, 0.2, 0.2, 3)
            h.tube(stalk, 0.0009, 0.0009, (120, 116, 62), 5)
            size = r.uniform(0.078, 0.108) * (0.55 + 0.45 * min(1, (1 - s) * 2.6))
            h.leaf(stalk[-1], unit(to + 0.25 * d), size, r.integers(6), 6, tint(h, 0.55 if s > 0.8 else 0.04), r.normal(0, 0.42), r.uniform(0.0, 0.28), r.normal(0.45, 0.4))


def spruce_shoot(h, way, r0, wood, kind, young):
    r = h.rng
    h.tube(way, r0, max(r0 * 0.55, 0.0007), wood)
    length = np.linalg.norm(np.diff(way, axis=0), axis=1).sum()
    if kind != "leafy":
        # Every needle leaves the peg that it sat on.
        for _ in range(int(length * 420)):
            p, d = at(way, r.random())
            a = r.uniform(0, 2 * math.pi)
            o = unit(math.cos(a) * unit(np.cross(d, Z)) + math.sin(a) * Z)
            h.needle(p, unit(o + 0.4 * d), 0.0022, 0.0004, wood[0])
        if kind == "bare":
            h.bud(way[-1], at(way, 1)[1], 0.005, 0.0017, (150, 98, 56))
        return
    base = np.array([50, 70, 36.0]) if not young else np.array([78, 100, 46.0])
    for i in range(int(length * 1250)):
        s = r.random()
        p, d = at(way, s)
        a = r.uniform(0, 2 * math.pi)
        out = unit(np.cross(d, Z))
        o = unit(math.cos(a) * out + math.sin(a) * unit(np.cross(out, d)))
        # Those on the upper side press forward, the lower ones part to the sides.
        lie = r.uniform(0.55, 1.15) * (1 + 0.55 * max(o[2], 0))
        to = unit(o * (1 if o[2] > -0.3 else 1.1) + d * lie)
        size = r.uniform(0.012, 0.0195) * (1 - 0.45 * max(0, s - 0.9) * 10)
        c = base * r.normal(1, 0.16) * np.array([r.normal(1, 0.09), 1, r.normal(1, 0.10)])
        if r.random() < 0.012:
            c = np.array([138, 104, 56.0])
        h.needle(p, to, size, 0.00066, c)


def spruce(h, kind, long, sides, thick=0.0035):
    r = h.rng
    main = h.way((0, 0, 0), UP, long, 0.22, 0.1)
    if kind == "dead":
        main = main[: int(len(main) * r.uniform(0.75, 0.9))]
    wood = DEAD if kind == "dead" else SPRUCE
    spruce_shoot(h, main, thick, wood, kind, False)
    side = 1
    # Side shoots stand in pairs, a little off, longest near the foot.
    for s in np.linspace(0.07, 0.9, sides) + r.normal(0, 0.014, sides):
        side = -side
        if kind == "dead" and r.random() < 0.3:
            continue
        p, d = at(main, s)
        size = long * (0.40 * (1 - s) ** 0.8 + 0.06) * r.uniform(0.65, 1.15)
        way = h.way(p, aside(h, d, side, r.uniform(0.72, 1.0), 0.22), size, 0.28, 0.35)
        if kind == "dead":
            way = broken(way, r)
        spruce_shoot(h, way, 0.0016, wood, kind, size < 0.1 * long and r.random() < 0.6)
        if size > 0.1:
            for t in r.uniform(0.25, 0.75, 1 + int(size > 0.16) * 2):
                q, e = at(way, t)
                spruce_shoot(h, h.way(q, aside(h, e, r.choice([-1, 1]), r.uniform(0.6, 0.9), 0.2), size * (1 - t) * 0.75 + 0.02, 0.25, 0.2), 0.0011, wood, kind, r.random() < 0.3)
        if kind == "dead":
            crust(h, way, 0.0018, 0.1)


def pine_tuft(h, way, kind, long):
    """Pairs of needles over the last years of a shoot, all round and forward."""
    r = h.rng
    length = np.linalg.norm(np.diff(way, axis=0), axis=1).sum()
    reach = min(long / length, 0.95)
    if kind == "dead" and r.random() < 0.6:
        return
    for i in range(int(long * (1150 if kind == "leafy" else 120))):
        back = r.random() ** 1.25
        p, d = at(way, 1 - back * reach)
        a = r.uniform(0, 2 * math.pi)
        out = unit(np.cross(d, Z))
        o = math.cos(a) * out + math.sin(a) * unit(np.cross(out, d))
        lie = r.uniform(0.5, 1.0) + 0.9 * (1 - back) ** 4
        to = unit(o + d * lie)
        c = np.array([72, 92, 64.0]) * r.normal(1, 0.14) * np.array([r.normal(1, 0.08), 1, r.normal(1, 0.10)])
        if back > 0.75 and r.random() < 0.12 or r.random() < 0.02:
            c = np.array([164, 124, 62.0])
        if kind == "dead":
            c = np.array([128, 84, 50.0]) * r.normal(1, 0.15)
        size = r.uniform(0.042, 0.062)
        for k in (-1, 1):
            h.needle(p, unit(to + k * 0.09 * unit(np.cross(to, Z))), size * r.normal(1, 0.03), 0.00078, c, 0.09)


def pine(h, kind, long, sides, thick=0.0052):
    r = h.rng
    main = h.way((0, 0, 0), UP + np.array([0, 0, 0.1]), long, 0.5, -0.1)
    if kind == "dead":
        main = main[: int(len(main) * r.uniform(0.75, 0.9))]
    wood = DEAD if kind == "dead" else PINE
    ends = [(main, thick, 0.0026)]
    # Side shoots stand in whorls, one for each year.
    whorls = [0.42, 0.72] if sides > 4 else [0.55]
    for n in range(sides):
        s = whorls[n % len(whorls)] + r.normal(0, 0.012)
        p, d = at(main, s)
        side = -1 if (n // len(whorls)) % 2 else 1
        way = h.way(p, aside(h, d, side, r.uniform(0.5, 0.95), 0.3), long * (0.62 * (1 - s) + 0.12) * r.uniform(0.75, 1.15), 0.5, -0.25)
        if kind == "dead":
            way = broken(way, r)
        ends.append((way, 0.0034, 0.0022))
        if long * (1 - s) > 0.28 and r.random() < 0.75:
            q, e = at(way, 0.55)
            ends.append((h.way(q, aside(h, e, r.choice([-1, 1]), 0.7, 0.2), long * 0.2 * r.uniform(0.7, 1.2), 0.4, -0.2), 0.0027, 0.002))
    for way, r0, r1 in ends:
        h.tube(way, r0, r1, wood, rough=0.2)
        for i in range(1, len(way) - 1):
            if r.random() < 0.6:
                h.bud(way[i], aside(h, at(way, i / len(way))[1], r.choice([-1, 1]), 0.4), 0.005, r0 * 0.5, wood[1])
        if kind == "bare":
            h.bud(way[-1], at(way, 1)[1], 0.013, 0.0034, (164, 106, 66))
            continue
        if kind == "leafy":
            h.bud(way[-1], at(way, 1)[1], 0.012, 0.0030, (168, 112, 70))
        pine_tuft(h, way, kind, r.uniform(0.13, 0.19))
        if kind == "dead":
            crust(h, way, r0, 0.08)


def palm(h, kind, long, sides, thick=0.03):
    """A whole frond, its rib and the curtain of leaflets on both sides."""
    r = h.rng
    main = h.way((0, 0, 0), UP, long, 0.10, 0.1, 80)
    wood = ((128, 122, 66), (120, 128, 58)) if kind == "leafy" else ((132, 108, 78), (140, 114, 80))
    h.tube(main, thick, 0.004, wood, 8, 0.06, 0.6)
    for side in (-1, 1):
        for i in range(sides):
            s = 0.16 + 0.835 * (i + r.uniform(-0.2, 0.2)) / sides
            if r.random() < (0.02 if kind == "leafy" else 0.22):
                continue
            p, d = at(main, s)
            t = (s - 0.16) / 0.84
            size = long * 0.165 * (0.45 + 1.0 * math.sin(math.pi * min(1, 0.18 + 0.80 * t)) ** 0.8) * r.uniform(0.9, 1.06)
            to = aside(h, d, side, 1.25 - 0.85 * t + r.normal(0, 0.05), 0.12)
            c = np.minimum(tint(h, 0.0), 1.3) * (1.0 if kind == "leafy" else np.array([1.42, 1.0, 1.3]) * r.uniform(0.8, 1.1))
            h.leaf(p + Z * 0.01, to, size, r.integers(8), 8, c, r.normal(0.5 * side, 0.35), 0.5, r.normal(0.5 if kind == "leafy" else 0.9, 0.3), 1.6, 0.16)


# Name, how it is grown, its kind, its length in metres and the number of its sides.
PLAN = {
    "birch": [(birch, "leafy", 0.86, 9), (birch, "leafy", 0.80, 7), (birch, "leafy", 0.72, 11), (birch, "leafy", 0.84, 5), (birch, "leafy", 0.40, 4), (birch, "bare", 0.84, 9), (birch, "bare", 0.74, 7), (birch, "dead", 0.70, 6)],
    "spruce": [(spruce, "leafy", 0.80, 18), (spruce, "leafy", 0.72, 13), (spruce, "leafy", 0.62, 16), (spruce, "leafy", 0.78, 11), (spruce, "leafy", 0.34, 9), (spruce, "bare", 0.76, 16), (spruce, "bare", 0.64, 12), (spruce, "dead", 0.70, 14)],
    "pine": [(pine, "leafy", 0.70, 7), (pine, "leafy", 0.62, 5), (pine, "leafy", 0.66, 4), (pine, "leafy", 0.56, 8), (pine, "leafy", 0.34, 3), (pine, "bare", 0.70, 7), (pine, "bare", 0.58, 5), (pine, "dead", 0.66, 6)],
    "oak": [(oak, "leafy", 0.64, 7), (oak, "leafy", 0.56, 5), (oak, "leafy", 0.60, 8), (oak, "leafy", 0.52, 4), (oak, "leafy", 0.28, 3), (oak, "bare", 0.72, 7), (oak, "bare", 0.62, 6), (oak, "dead", 0.66, 6)],
    "hazel": [(hazel, "leafy", 0.72, 4), (hazel, "leafy", 0.62, 3), (hazel, "leafy", 0.68, 5), (hazel, "leafy", 0.56, 2), (hazel, "leafy", 0.34, 1), (hazel, "bare", 0.78, 5), (hazel, "bare", 0.66, 4), (hazel, "dead", 0.70, 5)],
    "palm": [(palm, "leafy", 3.5, 96), (palm, "dead", 3.4, 86)],
}
GAP = 0.012


def pack(boxes, wide, order=None):
    """Lays boxes in a page of this breadth, in order (the tallest first), each as low as it goes.

    Gives their left lower corners and the height that they reach."""
    line, out, top = [(0.0, wide, 0.0)], {}, 0.0
    for i in order or sorted(range(len(boxes)), key=lambda i: -boxes[i][1]):
        w, h = boxes[i]
        best = None
        for x, _, _ in line:
            if x + w <= wide + 1e-9:
                y = max(up for a, b, up in line if a < x + w - 1e-9 and b > x + 1e-9)
                best = min(best or (np.inf, 0), (y, x))
        if best is None:
            return out, np.inf
        y, x = best
        out[i], top = (x, y), max(top, y + h)
        line = [(a, min(b, x), up) for a, b, up in line if a < x] + [(x, x + w, y + h)] + [(max(a, x + w), b, up) for a, b, up in line if b > x + w]
        line = sorted(p for p in line if p[1] - p[0] > 1e-9)
    return out, top


def grow(name):
    heaps = []
    for i, (how, kind, long, sides) in enumerate(PLAN[name]):
        h = Heap([sum(map(ord, name)), i])
        how(h, kind, long, sides)
        heaps.append((h, kind))
    gap = GAP * (2.5 if name == "palm" else 1)
    sizes = [np.vstack(h.p) for h, _ in heaps]
    # The foot has a card's lower edge right under it, so that no gap shows on the limb.
    low = [np.array([p[:, 0].min(), min(p[:, 1].min(), 0)]) for p in sizes]
    top = [p[:, :2].max(0) for p in sizes]
    boxes = [tuple(b - a + gap) for a, b in zip(low, top)]
    wide = max(max(b) for b in boxes)
    while pack(boxes, wide)[1] > wide:
        wide *= 1.004
    # Other orders often fit a smaller page, which is a sharper one.
    order, rng = None, np.random.default_rng(1)
    for _ in range(6000):
        other = rng.permutation(len(boxes)).tolist()
        while wide * 0.996 > max(max(b) for b in boxes) and pack(boxes, wide * 0.996, other)[1] <= wide * 0.996:
            wide, order = wide * 0.996, other
    spots, _ = pack(boxes, wide, order)
    cards = []
    for i, (h, kind) in enumerate(heaps):
        w, t = boxes[i]
        x, y = spots[i]
        move = np.array([x + gap / 2 - low[i][0], y + gap / 2 - low[i][1], 0])
        h.p = [p + move for p in h.p]
        e = gap / 4
        # Corners of the card, from the top left of the page.
        box = [x + e, wide - (y + t - e), x + w - e, wide - (y + e)]
        cards.append({"name": f"{name}-{kind}-{i}", "kind": kind, "at": [v / wide for v in box], "size": [box[2] - box[0], box[3] - box[1]], "foot": [(move[0] - box[0]) / (box[2] - box[0]), ((wide - move[1]) - box[1]) / (box[3] - box[1])]})
    return heaps, cards, wide


def picture(path, data=True):
    image = bpy.data.images.load(path)
    image.colorspace_settings.name = "Non-Color"
    return image


def material(leaves, name, mode):
    """Shows colour or normals as they are, without light."""
    m = bpy.data.materials.new(f"{name}-{mode}")
    m.use_nodes = True
    t, new = m.node_tree, m.node_tree.nodes.new
    t.nodes.clear()
    out, shine = new("ShaderNodeOutputMaterial"), new("ShaderNodeEmission")
    tone = new("ShaderNodeVertexColor")
    tone.layer_name = "tone"
    end = shine.outputs[0]
    if name:
        tex = new("ShaderNodeTexImage")
        tex.image = picture(f"{leaves}/leaf-{name}.png")
        clear, both = new("ShaderNodeBsdfTransparent"), new("ShaderNodeMixShader")
        t.links.new(tex.outputs["Alpha"], both.inputs[0])
        t.links.new(clear.outputs[0], both.inputs[1])
        t.links.new(shine.outputs[0], both.inputs[2])
        end = both.outputs[0]
    if mode == "colour":
        if name:
            mul = new("ShaderNodeVectorMath")
            mul.operation = "MULTIPLY"
            t.links.new(tex.outputs["Color"], mul.inputs[0])
            t.links.new(tone.outputs["Color"], mul.inputs[1])
            t.links.new(mul.outputs[0], shine.inputs["Color"])
        else:
            t.links.new(tone.outputs["Color"], shine.inputs["Color"])
    else:
        if name:
            bumps, norm = new("ShaderNodeTexImage"), new("ShaderNodeNormalMap")
            bumps.image = picture(f"{leaves}/leaf-{name}-normal.png")
            norm.uv_map = "uv"
            t.links.new(bumps.outputs["Color"], norm.inputs["Color"])
        else:
            norm = new("ShaderNodeNewGeometry")
        half = new("ShaderNodeVectorMath")
        half.operation = "MULTIPLY_ADD"
        half.inputs[1].default_value = half.inputs[2].default_value = (0.5, 0.5, 0.5)
        t.links.new(norm.outputs["Normal"], half.inputs[0])
        t.links.new(half.outputs[0], shine.inputs["Color"])
    t.links.new(end, out.inputs[0])
    return m


def main():
    leaves, folder, name = sys.argv[-3:]
    size = 2048
    bpy.ops.wm.read_factory_settings(use_empty=True)
    heaps, cards, wide = grow(name)
    scene = bpy.context.scene
    p, f, c, uv, leafy, n = [], [], [], [], [], 0
    for h, _ in heaps:
        p += h.p
        f += [x + n for x in h.f]
        c, uv, leafy = c + h.c, uv + h.uv, leafy + h.leafy
        n += h.n
    p, f, c, uv, leafy = np.vstack(p), np.vstack(f), np.vstack(c), np.vstack(uv), np.concatenate(leafy)
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(p.tolist(), [], f.tolist())
    # Dry oak leaves come from a picture of their own, and are marked by a high tone.
    dry = leafy & (c[f[:, 0], 0] > 5)
    c = np.where(c > 5, c - 10, c)
    tone = mesh.attributes.new("tone", "FLOAT_COLOR", "POINT")
    tone.data.foreach_set("color", np.hstack([c, np.ones((len(c), 1))]).ravel().astype(np.float32))
    layer = mesh.uv_layers.new(name="uv")
    layer.data.foreach_set("uv", uv[f.ravel()].ravel().astype(np.float32))
    mesh.polygons.foreach_set("material_index", np.where(dry, 2, np.where(leafy, 1, 0)).astype(np.int32))
    mesh.polygons.foreach_set("use_smooth", np.ones(len(f), bool))
    thing = bpy.data.objects.new(name, mesh)
    scene.collection.objects.link(thing)
    eye = bpy.data.objects.new("eye", bpy.data.cameras.new("eye"))
    eye.data.type, eye.data.ortho_scale = "ORTHO", wide
    eye.location = (wide / 2, wide / 2, 20)
    eye.data.clip_end = 100
    scene.collection.objects.link(eye)
    scene.camera = eye
    scene.render.engine = "CYCLES"
    prefs = bpy.context.preferences.addons["cycles"].preferences
    for kind in ("OPTIX", "CUDA"):
        try:
            prefs.compute_device_type = kind
            prefs.get_devices()
            for d in prefs.devices:
                d.use = d.type == kind
            if any(d.use for d in prefs.devices):
                scene.cycles.device = "GPU"
                break
        except TypeError:
            continue
    scene.cycles.samples, scene.cycles.use_denoising, scene.cycles.use_adaptive_sampling = 48, False, False
    scene.cycles.max_bounces, scene.cycles.transparent_max_bounces = 0, 64
    scene.cycles.filter_width = 1.1
    scene.render.film_transparent = True
    scene.render.resolution_x = scene.render.resolution_y = size
    scene.view_settings.view_transform = "Raw"
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGBA"
    scene.render.image_settings.color_depth = "8"
    own = {"birch": "birch", "oak": "oak", "hazel": "hazel", "palm": "palm"}.get(name)
    for mode in ("colour", "normal"):
        mesh.materials.clear()
        for kind in ("", own or "", "oak-dead" if name == "oak" else ""):
            mesh.materials.append(material(leaves, kind, mode))
        mesh.polygons.foreach_set("material_index", np.where(dry, 2, np.where(leafy, 1, 0)).astype(np.int32))
        mesh.update()
        scene.render.filepath = f"{folder}/{name}-{mode}.png"
        bpy.ops.render.render(write_still=True)
    with open(f"{folder}/{name}.json", "w") as out:
        json.dump({"metres": wide, "cards": cards}, out, indent=1)
    print(name, "metres", round(wide, 3), "corners", len(p), "faces", len(f), flush=True)


main()
