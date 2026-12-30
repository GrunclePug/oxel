"""What the person carries: a rucksack, its straps, and a shovel."""
import math

import bpy
import numpy as np
from mathutils import Vector, noise
from mathutils.bvhtree import BVHTree
from mathutils.interpolate import poly_3d_calc

import export as X
from parts import *

AT_SHOVEL = np.array([2.0, 0, 0])
CANVAS, EDGE, LEATHER = colour("#a68a5f"), colour("#5b4330"), colour("#4a2f20")
STEEL, WOOD = colour("#8b8c8c"), colour("#b98a55")


def mount(o, centres, normals):
    """Store the intended cross section while the ribbon still has regular rows.
    The jacket and the webbing are reduced independently in bake.py."""
    p = X.positions(o).reshape(len(centres), -1, 3)
    facing = np.repeat(normals[:, None, :], p.shape[1], axis=1)
    high = ((p - centres[:, None, :]) * facing).sum(2)
    o.data.attributes.new("outward", "FLOAT_VECTOR", "POINT").data.foreach_set("vector", facing.astype("f4").reshape(-1))
    o.data.attributes.new("height", "FLOAT", "POINT").data.foreach_set("value", high.astype("f4").reshape(-1))


def panels(parts):
    """The jacket, lapels and pockets, excluding the sleeves."""
    points, weights, triangles = [], [], []
    arms = [J[k + s] for k in ("UpperArm", "Forearm", "Hand") for s in "LR"]
    for o in parts:
        o.data.calc_loop_triangles()
        w = X.weights(o)
        sleeves = w[:, arms].sum(1)
        faces = np.array([t.vertices[:] for t in o.data.loop_triangles])
        triangles.extend(len(points) + faces[sleeves[faces].mean(1) < 0.5])
        points.extend(Vector(q) for q in X.positions(o))
        weights.extend(w)
    cloth = BVHTree.FromPolygons(points, triangles, all_triangles=True)
    weights = np.array(weights)

    def fit(o):
        """Seat both edges as well as the middle on the finished jacket. Follow
        its three corners in the same proportions as the point of contact."""
        p = X.positions(o)
        w = np.empty((len(p), len(X.NAMES)))
        outward, height = o.data.attributes["outward"].data, o.data.attributes["height"].data
        for i, q in enumerate(p):
            axis = outward[i].vector.normalized()
            h = height[i].value
            origin = Vector(q) - h * axis
            at, _, face, _ = cloth.ray_cast(origin + 0.024 * axis, -axis, 0.062)
            if at is None:
                at, _, face, _ = cloth.find_nearest(origin)
            tri = triangles[face]
            share = poly_3d_calc([points[j] for j in tri], at)
            p[i] = at + h * axis
            w[i] = np.array(share) @ weights[tri]
        move(o, p)
        X.set_weights(o, w)
    return fit


def rucksack(file, jacket, under):
    """The scan on the back, with straps of its own over the jacket. `under` is all they lie on."""
    with bpy.data.libraries.load(file) as (_, here):
        here.objects = ["pack", "pack-fine"]
    pack, fine = here.objects
    for o in (pack, fine):
        bpy.context.scene.collection.objects.link(o)
    cloth = tree(jacket)
    back = max(on(cloth, (x, 1, z), (0, -1, 0))[0][1] for x in (-0.09, 0, 0.09) for z in (1.12, 1.25, 1.36))
    for o in (pack, fine):
        # Not packed full: flatter than the scan, and close to the back.
        move(o, X.positions(o) * np.array([0.90, 0.66, 0.95]) + np.array([0, back - 0.030, 1.070]))
    pack.data.uv_layers.new(name="src")
    low_share = lambda z: 0.28 * np.clip((1.24 - z) / 0.2, 0, 1)
    rigid(pack, {"Chest": lambda z: 1 - low_share(z), "Spine": low_share})
    part(pack, kind="body", layer=2, budget=7300, size=1.0, detail="canvas", theirs=True, metal=0.0, fine="pack-fine", rough=0.86)

    # The sleeves hang over the straps, not under them.
    sleeves = X.weights(under)[:, [J[k + s] for k in ("UpperArm", "Forearm", "Hand") for s in "LR"]].sum(1)
    on_all = BVHTree.FromPolygons([Vector(q) for q in X.positions(under)],
                                  [f.vertices[:] for f in under.data.polygons if sleeves[list(f.vertices)].mean() < 0.5])
    for x in (1, -1):
        path = [(0.070 * x, 1.40, "back"), (0.098 * x, 1.455, "back"), (0.122 * x, 0.045, "top"), (0.132 * x, 0.01, "top"),
                (0.136 * x, -0.03, "top"), (0.140 * x, 1.42, "front"), (0.142 * x, 1.36, "front"), (0.144 * x, 1.29, "front"),
                (0.150 * x, 1.225, "front")]
        pts = []
        for a, b, side in path:
            start, way = {"back": ((a, 1, b), (0, -1, 0)), "front": ((a, -1, b), (0, 1, 0)), "top": ((a, b, 2), (0, 0, -1))}[side]
            pts.append(on(on_all, start, way)[0])
        # Under the arm back to the bottom of the bag. From inside, so that the sleeve is not in the way.
        for angle, z in ((-38, 1.18), (-12, 1.15), (14, 1.12), (40, 1.10), (56, 1.085)):
            r = math.radians(angle)
            hit = cloth.ray_cast(Vector((0, 0, z)), Vector((x * math.cos(r), math.sin(r), 0)))[0]
            pts.append(np.array(hit))
        pts = resample(pts, 120)
        nrm = []
        for i, q in enumerate(pts):
            at, m, _, _ = cloth.find_nearest(Vector(q))
            out = q - np.array([0, 0.01, min(q[2], 1.42)])
            m = np.array(m)
            nrm.append(m if m @ out > 0 else -m)
            pts[i] = np.array(at)
        nrm = np.array(nrm)
        for _ in range(12):
            nrm[1:-1] = (nrm[:-2] + 2 * nrm[1:-1] + nrm[2:]) / 4
            pts[1:-1] = (pts[:-2] + 2 * pts[1:-1] + pts[2:]) / 4
        nrm /= np.linalg.norm(nrm, axis=1, keepdims=True)
        # Taut over folds, lapels and pockets: nowhere under the cloth.
        lift = []
        for q, m in zip(pts, nrm):
            hit = on_all.ray_cast(Vector(q + m * 0.045), Vector(-m), 0.06)[0]
            lift.append(max(0.0, (np.array(hit) - q) @ m) if hit else 0.0)
        lift = np.array(lift)
        for _ in range(8):
            lift[1:-1] = np.maximum(lift[1:-1], (lift[:-2] + lift[2:]) / 2)
        pts = pts + nrm * lift[:, None]
        s = np.linspace(0, 1, len(pts))
        k = int(0.60 * len(pts))
        padded = s < 0.60
        wide = 0.034 + 0.020 * np.sin(np.clip((s[padded] + 0.12) / 0.72, 0, 1) * math.pi) ** 0.5
        pad = ribbon(f"pad{x}", pts[padded], nrm[padded], wide, 0.0085, cols=13, sink=0.001)
        mount(pad, pts[padded], nrm[padded])
        web = ribbon(f"web{x}", pts[k - 1:], nrm[k - 1:], 0.020, 0.0028, sink=0.0006)
        mount(web, pts[k - 1:], nrm[k - 1:])
        # A tongue of leather and a square ring of steel join the two.
        span = slice(k - 9, k + 1)
        tongue = ribbon(f"tongue{x}", pts[span] + nrm[span] * 0.0075, nrm[span], 0.026, 0.003, cols=7)
        mount(tongue, pts[span], nrm[span])
        ring = []
        d = np.gradient(pts, axis=0)[k]
        d /= np.linalg.norm(d)
        across = np.cross(d, nrm[k])
        for a in np.linspace(0, 2 * math.pi, 25):
            c, q = math.cos(a), math.sin(a)
            r = 1 / max(abs(c), abs(q)) ** 0.8
            ring.append(pts[k] + nrm[k] * 0.008 + across * 0.015 * r * c + d * 0.010 * r * q)
        ring = tube(f"ring{x}", ring, 0.0019)
        mount(ring, pts[k:k + 1], nrm[k:k + 1])
        paint(web, EDGE, 0.8)
        paint(tongue, LEATHER, 0.55)
        paint(ring, STEEL * 0.8, 0.38, 1.0)
        # Thread the end back through the buckle and trap it against the web
        # under a keeper. All three follow the same path under the arm.
        span = slice(k, k + 12)
        back = np.interp(np.arange(12), [0, 1, 3], [0.006, 0.009, 0.0025])
        end = ribbon(f"end{x}", pts[span] + nrm[span] * back[:, None], nrm[span], 0.018, 0.002, cols=5, sink=0.0006)
        mount(end, pts[span], nrm[span])
        span = slice(k + 7, k + 10)
        keeper = ribbon(f"keeper{x}", pts[span], nrm[span], 0.024, 0.0063, cols=5, sink=0.0004)
        mount(keeper, pts[span], nrm[span])
        paint(end, EDGE, 0.8)
        paint(keeper, LEATHER, 0.65)
        rows = len(pad.data.vertices) // 15
        col = np.abs(np.tile(np.arange(15), rows) - 7)
        q = X.positions(pad)
        tone = np.where((col > 4)[:, None], EDGE, CANVAS) * (1 + 0.12 * rough_noise(q, 30))[:, None]
        # A row of stitches inside the binding.
        paint(pad, tone * np.where((col == 5)[:, None], 0.75, 1.0), 0.85)
        for piece, o, budget in [(4, pad, 840), (5, web, 430), (6, tongue, 100), (7, ring, 170),
                                 (8, end, 120), (9, keeper, 40)]:
            unfold(o)
            part(o, kind="body", layer=2, budget=budget, size=0.9, piece=piece, detail="canvas" if o != ring else "",
                 bump=0.0003, bump_scale=900.0)
    attach = panels([under])
    for o in parts:
        if "outward" in o.data.attributes:
            attach(o)


def tube(name, points, r, around=8):
    points = np.asarray(points, float)
    along = np.gradient(points, axis=0)
    along /= np.linalg.norm(along, axis=1, keepdims=True)
    middle = points.mean(0)
    a = points - middle
    a -= along * (a * along).sum(1, keepdims=True)
    a /= np.linalg.norm(a, axis=1, keepdims=True)
    b = np.cross(along, a)
    t = np.linspace(0, 2 * math.pi, around, endpoint=False)
    q = [p + (u * math.cos(v) + w * math.sin(v)) * r for p, u, w in zip(points, a, b) for v in t]
    n = len(points)
    return make(name, q, [(i * around + k, i * around + (k + 1) % around, (i + 1) * around + (k + 1) % around, (i + 1) * around + k)
                          for i in range(n - 1) for k in range(around)])


def shovel():
    across, tall = 25, 31
    q = []
    for i in range(tall):
        t = i / (tall - 1)
        half = 0.120 * min(1.0, 0.42 + 0.95 * (t / 0.42) ** 0.62) if t < 0.42 else 0.120
        for k in range(across):
            x = 2 * k / (across - 1) - 1
            dish = 0.034 * (1 - x * x) * (0.55 + 0.45 * t) + 0.012 * math.sin(math.pi * t)
            rib = 0.010 * math.exp(-(x / 0.16) ** 2) * max(0.0, (t - 0.45) / 0.55)
            q.append((x * half, dish - rib - 0.028, 0.29 * t))
    faces = [(i * across + k, i * across + k + 1, (i + 1) * across + k + 1, (i + 1) * across + k) for i in range(tall - 1) for k in range(across - 1)]
    blade = make("blade", q, faces)
    X.apply(blade, ("SOLIDIFY", {"thickness": 0.0028, "offset": 0.0}))
    steps = [pillow(f"step{x}", (0.074 * x, -0.018 + 0.010, 0.291), (0.044, 0.010, 0.003), 4, 5) for x in (1, -1)]


    socket = turned("socket", [(z, 0.0125 + 0.0075 * min(1, (z - 0.20) / 0.14), 0.0) for z in np.linspace(0.20, 0.43, 12)] + [(0.432, 0.0165, 0.0)])
    heights = np.linspace(0.41, 1.185, 60)
    shaft = turned("shaft", [(z, 0.0163 + 0.0012 * math.sin(3 * (z - 0.4)), 0.0) for z in heights]
                   + [(1.185 + 0.015 * math.sin(a), 0.0170 * math.cos(a) + 0.0002, 0.0) for a in np.linspace(0.2, 1.5, 6)], 24)
    p = X.positions(blade)
    worn = np.clip(1 - p[:, 2] / 0.10 + 0.5 * rough_noise(p, 24, 2), 0, 1)
    rust = np.clip(0.25 + 0.9 * rough_noise(p, 17, 5), 0, 0.75) * (1 - worn)
    paint(blade, (STEEL * (1 - rust[:, None]) + colour("#5a4636") * rust[:, None]) * (0.75 + 0.5 * worn)[:, None], 0.52 - 0.17 * worn + 0.25 * rust, 1 - 0.85 * rust)
    for o in (*steps, socket):
        paint(o, STEEL * 0.5, 0.5, 0.9)
    p = X.positions(shaft)
    grain = np.array([noise.fractal(Vector((q[0] * 160, q[1] * 160, q[2] * 6)), 1.0, 2.0, 4) for q in p])
    held = np.exp(-((p[:, 2] - 1.02) / 0.10) ** 2) + np.exp(-((p[:, 2] - 0.62) / 0.12) ** 2)
    paint(shaft, WOOD * (0.85 + 0.35 * grain - 0.22 * held)[:, None], 0.62 - 0.12 * held)
    for o in (blade, *steps, socket, shaft):
        unfold(o)
    shovel = X.join([blade, *steps, socket, shaft], "shovel")
    p = X.positions(shovel)
    move(shovel, p - np.array([0, 0, p[:, 2].min()]) + AT_SHOVEL)
    return part(shovel, kind="shovel", layer=2, budget=1700, size=0.5)
