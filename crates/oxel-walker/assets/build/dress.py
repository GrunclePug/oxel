"""Pack, straps, zips and shovel around the draped jacket, and the colours.

    blender -b jacket.blend --python dress.py -- <out.blend>

Leaves one fine object for each part in the collection "Fine". Corner colour
"tint" and point colour "finish" (nothing, roughness, metal) go into the
textures, together with what the custom properties of an object name.
"""
import math
import os
import sys

import bmesh
import numpy as np
from mathutils import Vector, noise
from mathutils.kdtree import KDTree

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import export as X
from parts import *

OUT = sys.argv[sys.argv.index("--") + 1]
BONE = {b.name: np.array(b.head_local) for b in O["Bones"].data.bones}
AT_SHOVEL = np.array([2.0, 0, 0])


SHELL, YOKE = colour("#1f434f"), colour("#36393c")
CLOTH, KNEES, DUST = colour("#54544c"), colour("#3b3b38"), colour("#9c8160")
LEATHER, RUBBER = colour("#553722"), colour("#262423")
GLOVE, PALM = colour("#35363a"), colour("#97703f")
WOOL, PACK, WEB, PLASTIC = colour("#713a22"), colour("#525a45"), colour("#2b2c2a"), colour("#1d1e1f")
STEEL, WOOD = colour("#8b8c8c"), colour("#b98a55")


# The jacket ------------------------------------------------------------------
jacket = O["jacket"]
jacket.data.uv_layers[0].name = "src"
FRONT_L, FRONT_R, BACK, SLEEVE_L, SLEEVE_R, NECK = range(6)


def panels():
    out = np.empty(len(jacket.data.polygons), "i4")
    jacket.data.attributes["panel"].data.foreach_get("value", out)
    return out


# Edges where one cloth meets the next in another colour.
def score(planes):
    b = bmesh.new()
    b.from_mesh(jacket.data)
    for at, out, near in planes:
        faces = [f for f in b.faces if near(f.calc_center_median())]
        parts_ = set(faces) | {e for f in faces for e in f.edges} | {v for f in faces for v in f.verts}
        bmesh.ops.bisect_plane(b, geom=list(parts_), dist=2e-4, plane_co=Vector(at), plane_no=Vector(out))
    b.to_mesh(jacket.data)
    b.free()


CHEST_LINE, SLOPE, CUFF_LINE = 1.375, 0.30, 0.875
planes = []
for s, x in (("L", 1), ("R", -1)):
    planes.append(((0, 0, CHEST_LINE), (-SLOPE * x, 0, 1), lambda c, x=x: c.x * x > -0.001 and 1.33 < c.z < 1.52))
    a, b_ = BONE["Forearm" + s], BONE["Hand" + s]
    planes.append((a + (b_ - a) * CUFF_LINE, b_ - a, lambda c, x=x: c.x * x > 0.22 and c.z < 1.05))
score(planes)
p, n, e = X.positions(jacket), normals_of(jacket), edges_of(jacket)
count, panel = len(p), panels()
touch = [set() for _ in range(count)]
for f, k in zip(jacket.data.polygons, panel):
    for v in f.vertices:
        touch[v].add(int(k))
seam = np.array([len(t) > 1 for t in touch], float) * (np.abs(p[:, 0]) > 0.004)
sleeves = np.array([bool(t & {SLEEVE_L, SLEEVE_R}) for t in touch])
trunks = np.array([bool(t & {FRONT_L, FRONT_R, BACK}) for t in touch])

# A sleeve belongs to the arm and the trunk to the chest, a few centimetres
# away from the seam between them.
w = smooth(X.weights(jacket), e, count, 10)
ARM = [J[k + s] for k in ("UpperArm", "Forearm", "Hand") for s in "LR"] + X.FINGERS["L"] + X.FINGERS["R"]
rest = [j for j in range(len(X.NAMES)) if j not in ARM]
hole = np.flatnonzero(sleeves & trunks)
kd = KDTree(len(hole))
for i, k in enumerate(hole):
    kd.insert(Vector(p[k]), i)
kd.balance()
away = np.array([kd.find(Vector(q))[2] for q in p])
arm_share = np.where(sleeves, 0.5 + 0.5 * ease_in(away / 0.085), 0.5 - 0.5 * ease_in(away / 0.085))
arm_share = smooth(arm_share, e, count, 12)
of_arm, of_rest = w[:, ARM], w[:, rest]
bare = of_arm.sum(1) < 0.02
for s, x in (("L", 1), ("R", -1)):
    of_arm[bare & (p[:, 0] * x > 0), ARM.index(J["UpperArm" + s])] = 1
bare = of_rest.sum(1) < 0.02
of_rest[bare, rest.index(J["Chest"])] = 1
w = np.zeros_like(w)
w[:, ARM] = of_arm / of_arm.sum(1, keepdims=True) * arm_share[:, None]
w[:, rest] = of_rest / of_rest.sum(1, keepdims=True) * (1 - arm_share)[:, None]
w[:, [J["HandL"], J["HandR"]]] *= 0.25
w /= w.sum(1, keepdims=True)
# The skirt of the jacket goes where the trousers under it go.
legs, leg_weights = tree(O["trousers"]), X.weights(O["trousers"])
corners_of = [list(f.vertices) for f in O["trousers"].data.polygons]
leg_weights = smooth(leg_weights, edges_of(O["trousers"]), len(leg_weights), 6)
for i in np.flatnonzero((p[:, 2] < 1.04) & ~sleeves):
    _, _, face, _ = legs.find_nearest(Vector(p[i]))
    share = float(np.clip((1.04 - p[i, 2]) / 0.10, 0, 1))
    near_ = leg_weights[corners_of[face]].mean(0)
    w[i] = w[i] * (1 - share) + near_ / near_.sum() * share
w = smooth(w, e, count, 3)
X.set_weights(jacket, w / w.sum(1, keepdims=True))

# Welded seams lie a little deeper, with a ridge on both sides.
near = smooth(seam, e, count, 2)
p = p - n * (0.0016 * seam - 0.0006 * near * (1 - seam))[:, None]
move(jacket, p)
mid = np.array([f.center[:] for f in jacket.data.polygons])
dark = (mid[:, 2] > CHEST_LINE + SLOPE * np.abs(mid[:, 0])) | (panel == NECK)
for s, x in (("L", 1), ("R", -1)):
    a, b_ = BONE["Forearm" + s], BONE["Hand" + s]
    dark |= (mid[:, 0] * x > 0.22) & ((mid - a) @ (b_ - a) / ((b_ - a) @ (b_ - a)) > CUFF_LINE) & np.isin(panel, (SLEEVE_L, SLEEVE_R))
tint = np.where(dark[:, None], YOKE, SHELL)
wear = 1 + 0.09 * rough_noise(p, 9) + 0.05 * rough_noise(p, 40, 3)
tone = corners(jacket, wear * (1 - 0.22 * near))
dusty = corners(jacket, np.clip(0.05 + 0.12 * rough_noise(p, 6, 7), 0, 0.16))[:, None]
tint = faces_to_corners(jacket, tint) * tone[:, None] * (1 - dusty) + DUST * dusty * 0.8
paint(jacket, tint, 0.74)
part(jacket, kind="body", lip=True, budget=8600, size=1.0, bump=0.00022, bump_scale=1100.0, reuse=True)
skin = tree(jacket)


def down_front(x0, z0, x1, z1, count):
    pts, nrm = [], []
    for t in np.linspace(0, 1, count):
        q, m = on(skin, (x0 + (x1 - x0) * t, -1, z0 + (z1 - z0) * t), (0, 1, 0))
        pts.append(q), nrm.append(m)
    pts, nrm = resample(pts, count), np.array(nrm)
    for _ in range(4):
        nrm[1:-1] = (nrm[:-2] + 2 * nrm[1:-1] + nrm[2:]) / 4
    return pts, nrm


def zip_up(name, path, width, budget):
    """A coil under two taped lips."""
    lips = ribbon(name + "-lips", *path, width, 0.0022, cols=11)
    coil = ribbon(name + "-coil", path[0] + path[1] * 0.0021, path[1], width * 0.30, 0.0012, cols=5, sink=0.001)
    paint(lips, YOKE * 0.8, 0.5)
    paint(coil, PLASTIC * 1.6, 0.35)
    for o in (lips, coil):
        unfold(o)
    o = X.join([lips, coil], name)
    follow(o, jacket)
    return part(o, kind="body", budget=budget, size=0.9)


top = max(q[2] for q in p[(np.abs(p[:, 0]) < 0.012) & (p[:, 1] < 0)]) - 0.002
zip_up("zip", down_front(0, 0.884, 0, top - 0.004, 90), 0.017, 260)
zip_up("pocket-chest", down_front(0.052, 1.345, 0.058, 1.205, 24), 0.012, 60)
for s, x in (("L", 1), ("R", -1)):
    zip_up("pocket" + s, down_front(0.088 * x, 1.085, 0.128 * x, 0.955, 24), 0.013, 60)
    # A tab closes the cuff on the back of the hand.
    a, b = BONE["Forearm" + s], BONE["Hand" + s]
    axis = (b - a) / np.linalg.norm(b - a)
    middle = a + (b - a) * 0.905
    pts, nrm = [], []
    for angle in np.linspace(-55, 45, 14):
        out = np.array([x * math.cos(math.radians(angle)), -math.sin(math.radians(angle)), 0])
        out -= axis * (out @ axis)
        q, m = on(skin, middle + out * 0.3, -out)
        pts.append(q), nrm.append(m)
    tab = ribbon("tab" + s, resample(pts, 14), nrm, 0.024, 0.0025)
    paint(tab, YOKE * 0.75, 0.7)
    unfold(tab)
    follow(tab, jacket)
    part(tab, kind="body", budget=60, size=0.7)

# The hood lies on the shoulders behind the collar.
line, up = [], []
for angle in np.linspace(-100, 100, 60):
    r = math.radians(angle)
    full = math.cos(r * 0.88) ** 1.5
    # Around the collar, further out and lower behind the neck.
    q = np.array([(0.083 + 0.012 * full) * math.sin(r), 0.010 + (0.055 + 0.005 * full) * math.cos(r)])
    out = np.array([math.sin(r), math.cos(r), 0])
    while True:
        # Outside the collar, whose walls stand almost upright.
        hit, m, _, _ = skin.ray_cast(Vector((q[0], q[1], 1.9)), Vector((0, 0, -1)))
        if hit is not None and abs(m.z) > 0.24 and hit.z < 1.55:
            hit, m = np.array(hit), np.array(m) * math.copysign(1, m.z)
            break
        q = q + out[:2] * 0.003
        if np.hypot(*q) > 0.2:
            raise SystemExit("no shoulder for the hood")
    line.append(hit), up.append(np.array(m) + 0.5 * out)
line, up = resample(line, 60), np.array(up)
for _ in range(10):
    up[1:-1] = (up[:-2] + 2 * up[1:-1] + up[2:]) / 4
up /= np.linalg.norm(up, axis=1, keepdims=True)
along = np.gradient(line, axis=0)
along /= np.linalg.norm(along, axis=1, keepdims=True)
side = np.cross(along, up)
side /= np.linalg.norm(side, axis=1, keepdims=True)
rings, around = len(line), 28
q, uv = [], []
for i in range(rings):
    t = 2 * i / (rings - 1) - 1
    full = (1 - abs(t) ** 2.6) ** 0.5 if abs(t) < 1 else 0.0
    wide, thick = 0.008 + 0.034 * full * (0.45 + 0.55 * math.cos(1.5 * t)), 0.005 + 0.021 * full * (0.5 + 0.5 * math.cos(1.5 * t))
    for k in range(around):
        a = 2 * math.pi * k / around
        # Two rolls of cloth with a valley between them.
        c, d = math.cos(a), math.sin(a)
        valley = 1 - 0.32 * math.exp(-((c - 0.05) / 0.28) ** 2) * (d > 0) * full
        q.append(line[i] + side[i] * (wide * c) + up[i] * (thick * (d * valley + 0.55)))
        uv.append((i / rings, k / around))
faces = [(i * around + k, i * around + (k + 1) % around, (i + 1) * around + (k + 1) % around, (i + 1) * around + k)
         for i in range(rings - 1) for k in range(around)]
faces += [tuple(range(around))[::-1], tuple((rings - 1) * around + k for k in range(around))]
hood = make("hood", q, faces)
bm = bmesh.new()
bm.from_mesh(hood.data)
bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
bm.to_mesh(hood.data)
bm.free()
X.apply(hood, ("SUBSURF", {"levels": 1, "render_levels": 1}))
q, m = X.positions(hood), normals_of(hood)
crease = rough_noise(q * np.array([1, 1, 2.2]), 21, 5)
q = q + m * (0.0055 * crease - 0.004 * np.abs(rough_noise(q, 34, 9)))[:, None]
move(hood, q)
hood.data.shade_smooth()
unfold(hood)
paint(hood, YOKE * (1 + 0.1 * rough_noise(q, 12, 2) + 0.12 * np.clip(crease, -1, 1))[:, None], 0.62)
follow(hood, jacket, 6)
part(hood, kind="body", budget=900, size=0.8, bump=0.0002, bump_scale=1100.0)

# The pack --------------------------------------------------------------------
back = max(on(skin, (x, 1, z), (0, -1, 0))[0][1] for x in (-0.08, 0, 0.08) for z in (1.1, 1.25, 1.38))
wall = back + 0.004


def baggy(o, amount, scale, seed):
    q, m = X.positions(o), normals_of(o)
    move(o, q + m * (amount * rough_noise(q * np.array([1, 1, 0.7]), scale, seed))[:, None])
    return o


deep = 0.078
bag = pillow("bag", (0, wall + deep, 1.205), (0.132, deep, 0.205), 4.5, 26)
q = X.positions(bag)
high = (q[:, 2] - 1.0) / 0.41
q[:, 0] *= 1.0 - 0.10 * np.clip(high, 0, 1) ** 2
q[:, 1] = wall + (q[:, 1] - wall) * (1.05 - 0.22 * np.clip(high, 0, 1) ** 1.5)
move(bag, q)
baggy(bag, 0.006, 11, 1)
lid = baggy(pillow("lid", (0, wall + 0.066, 1.402), (0.128, 0.076, 0.040), 3.6, 18), 0.005, 14, 2)
pocket = baggy(pillow("pocket", (0, wall + 2 * deep - 0.004, 1.145), (0.100, 0.034, 0.115), 4.2, 18), 0.005, 14, 3)
sides_ = [baggy(pillow(f"side{x}", (0.133 * x, wall + 0.070, 1.085), (0.024, 0.052, 0.078), 3.4, 12), 0.004, 16, 4 + x) for x in (1, -1)]
for o, tone, z in ((bag, 1.0, 0.68), (lid, 0.86, 0.66), (pocket, 0.93, 0.68), *((o, 0.72, 0.72) for o in sides_)):
    q = X.positions(o)
    grime = np.clip(0.16 + 0.25 * rough_noise(q, 9, 11), 0, 0.5)[:, None]
    base = PACK * tone * (1 + 0.10 * rough_noise(q, 25, 6))[:, None]
    paint(o, base * (1 - grime) + DUST * 0.8 * grime, z)
    unfold(o)
trim_parts = []
around_bag = {o.name: tree(o) for o in (bag, lid, pocket)}


def webbing(name, target, starts, directions, width, thick, count, tone=WEB):
    pts, nrm = zip(*(on(target, s, d) for s, d in zip(starts, directions)))
    nrm = np.array(nrm)
    for _ in range(6):
        nrm[1:-1] = (nrm[:-2] + 2 * nrm[1:-1] + nrm[2:]) / 4
    o = ribbon(name, resample(pts, count), nrm, width, thick)
    paint(o, tone, 0.6)
    unfold(o)
    trim_parts.append(o)
    return o


# Two bands down the lid and the front, piping, and bands across the sides.
for x in (0.062, -0.062):
    webbing(f"band{x}", around_bag["bag"], [(x, 2, k) for k in np.linspace(1.265, 1.375, 10)], [(0, -1, 0)] * 10, 0.020, 0.003, 14)
    angle = np.linspace(5, 85, 16)
    middle = np.array([x, wall + 0.066, 1.40])
    outs = [np.array([0, math.cos(math.radians(a)), math.sin(math.radians(a))]) for a in angle]
    webbing(f"over{x}", around_bag["lid"], [middle + v * 0.4 for v in outs], [-v for v in outs], 0.020, 0.003, 18)
    q, m = on(around_bag["bag"], (x, 2, 1.30), (0, -1, 0))
    buckle = pillow(f"buckle{x}", q + np.array([0, 0.004, 0]), (0.016, 0.006, 0.020), 5, 5)
    paint(buckle, PLASTIC, 0.38)
    unfold(buckle)
    trim_parts.append(buckle)
z = 1.232
outs = [np.array([math.sin(math.radians(a)), 0.55 * math.cos(math.radians(a)), 0]) for a in np.linspace(-50, 50, 24)]
# The zip of the pocket.
webbing("pocket-zip", around_bag["pocket"], [np.array([0, wall + 2 * deep - 0.03, z]) + v * 0.5 for v in outs], [-v for v in outs], 0.010, 0.002, 26, PLASTIC * 1.5)
for x in (1, -1):
    webbing(f"tie{x}", around_bag["bag"], [(x, y, 1.275) for y in np.linspace(wall + 0.02, wall + 0.125, 10)], [(-x, 0, 0)] * 10, 0.016, 0.0025, 12)
loop = [np.array([0.030 * math.cos(a), wall + 0.004, 1.412 + 0.030 * math.sin(a)]) for a in np.linspace(0, math.pi, 14)]
trim_parts.append(ribbon("haul", resample(loop, 14), [np.array([math.cos(a), 0, math.sin(a)]) for a in np.linspace(0, math.pi, 14)], 0.018, 0.003))
paint(trim_parts[-1], WEB, 0.6)
unfold(trim_parts[-1])
pack = X.join([bag, lid, pocket, *sides_, *trim_parts], "pack")
low_share = lambda z: 0.28 * np.clip((1.22 - z) / 0.2, 0, 1)
rigid(pack, {"Chest": lambda z: 1 - low_share(z), "Spine": low_share})
part(pack, kind="body", budget=4300, size=0.72, bump=0.0004, bump_scale=700.0)

# Shoulder straps, padded over the shoulder and webbing below.
straps = []
for x in (1, -1):
    path = [(0.062 * x, 1.385, "back"), (0.092 * x, 1.44, "back"), (0.122 * x, 0.045, "top"), (0.130 * x, 0.01, "top"),
            (0.132 * x, -0.03, "top"), (0.130 * x, 1.40, "front"), (0.130 * x, 1.34, "front"), (0.134 * x, 1.27, "front"),
            (0.146 * x, 1.215, "front")]
    pts = []
    for a, b_, side_ in path:
        start, way = {"back": ((a, 1, b_), (0, -1, 0)), "front": ((a, -1, b_), (0, 1, 0)), "top": ((a, b_, 2), (0, 0, -1))}[side_]
        pts.append(on(skin, start, way)[0])
    # Under the arm back to the bottom of the pack.
    for angle, z in ((-38, 1.175), (-12, 1.145), (14, 1.12), (40, 1.10), (58, 1.085)):
        r = math.radians(angle)
        out = np.array([x * math.cos(r), math.sin(r), 0])
        w_ = X.weights(jacket)
        start = np.array([0, 0.0, z])
        # From inside, so that the sleeve is not in the way.
        hit, normal, _, _ = skin.ray_cast(Vector(start), Vector(out))
        pts.append(np.array(hit))
    pts = resample(pts, 120)
    nrm = []
    for i, q in enumerate(pts):
        at, m, _, d = skin.find_nearest(Vector(q))
        m = np.array(m)
        out = q - np.array([0, 0.01, min(q[2], 1.42)])
        m = m if m @ out > 0 else -m
        pts[i], _ = np.array(at), nrm.append(m)
    nrm = np.array(nrm)
    for _ in range(12):
        nrm[1:-1] = (nrm[:-2] + 2 * nrm[1:-1] + nrm[2:]) / 4
        pts[1:-1] = (pts[:-2] + 2 * pts[1:-1] + pts[2:]) / 4
    nrm /= np.linalg.norm(nrm, axis=1, keepdims=True)
    # Taut over the folds: nowhere under the cloth.
    lift = np.array([(np.array(skin.find_nearest(Vector(q))[0]) - q) @ m for q, m in zip(pts, nrm)])
    lift = np.maximum(lift, 0)
    for _ in range(6):
        lift[1:-1] = np.maximum(lift[1:-1], (lift[:-2] + lift[2:]) / 2)
    pts = pts + nrm * (lift + 0.002)[:, None]
    s = np.linspace(0, 1, len(pts))
    padded = s < 0.60
    pad = ribbon(f"pad{x}", pts[padded], nrm[padded], 0.030 + 0.030 * np.sin(np.clip((s[padded] + 0.12) / 0.72, 0, 1) * math.pi) ** 0.5, 0.011, sink=0.007)
    web = ribbon(f"web{x}", pts[~padded], nrm[~padded], 0.020, 0.003, sink=0.006)
    k = int(0.60 * len(pts)) - 2
    clip = pillow(f"clip{x}", pts[k] + nrm[k] * 0.009, (0.015, 0.007, 0.018), 5, 5)
    q = X.positions(pad)
    paint(pad, YOKE * 0.85 * (1 + 0.1 * rough_noise(q, 30))[:, None], 0.75)
    paint(web, WEB, 0.6)
    paint(clip, PLASTIC, 0.38)
    straps += [pad, web, clip]
for o in straps:
    unfold(o)
straps = X.join(straps, "straps")
follow(straps, jacket)
w = X.weights(straps)
w[:, [J[k + s] for k in ("UpperArm", "Forearm") for s in "LR"]] *= 0.15
X.set_weights(straps, w / w.sum(1, keepdims=True))
part(straps, kind="body", budget=1500, size=0.75, bump=0.0004, bump_scale=700.0)

# Garments from the library ----------------------------------------------------
trousers = O["trousers"]
p = X.positions(trousers)
library(trousers, p[:, 2] < 0.955, {"photo": "M_Trousers_02", "normal": "M_Trousers_02_NRM"})
p, n, e = X.positions(trousers), normals_of(trousers), edges_of(trousers)
# Wide enough over the boots.
p = p + n * np.array([1, 1, 0]) * (0.007 * ease_in((0.20 - p[:, 2]) / 0.10))[:, None]
move(trousers, p)
w = X.weights(trousers)
w = smooth(w, e, len(p), 5)
X.set_weights(trousers, w / w.sum(1, keepdims=True))
knee = np.clip(1 - np.abs(p[:, 2] - 0.55) / 0.125, 0, 1) * (n[:, 1] < 0.1)
patch = knee > 0.08
tint = np.where(patch[:, None], KNEES, CLOTH)
grime = np.clip((0.42 - p[:, 2]) / 0.42, 0, 1) ** 1.6 * 0.6 + 0.12 * np.clip(knee, 0, 1)
grime = np.clip(grime * (0.75 + 0.8 * rough_noise(p, 13, 4)) + 0.03, 0, 0.6)[:, None]
paint(trousers, tint * (1 - grime) + DUST * grime, 0.82)
part(trousers, kind="body", budget=6000, size=0.85, bump=0.0003, bump_scale=800.0, reuse=True)

boots = O["boots"]
p = X.positions(boots)
library(boots, p[:, 2] < 0.20, {"photo": "Shoes_Biker_Boots", "normal": "Shoes_Biker_Boots_NRM"})
p = X.positions(boots)
# A sole of 300 by 105 mm.
for x in (1, -1):
    own = p[:, 0] * x > 0
    q = p[own]
    foot = q[:, 2] < 0.05
    middle = 0.5 * (q[foot][:, :2].min(0) + q[foot][:, :2].max(0))
    size = q[foot][:, :2].max(0) - q[foot][:, :2].min(0)
    share = np.clip((0.16 - q[:, 2]) / 0.10, 0, 1)[:, None]
    wanted = middle + (q[:, :2] - middle) * (np.array([0.105, 0.300]) / size)
    q[:, :2] = q[:, :2] * (1 - share) + wanted * share
    p[own] = q
    print("boot was", size, "middle", middle)
# The shaft goes into the trouser leg.
for s, x in (("L", 1), ("R", -1)):
    own = p[:, 0] * x > 0
    slim = 0.20 * ease_in((p[own, 2] - 0.085) / 0.045)
    middle = BONE["Foot" + s][:2] + np.array([0, 0.012])
    p[own, :2] = middle + (p[own, :2] - middle) * (1 - slim)[:, None]
move(boots, p)
heel = p[:, 2] < 0.030
grime = np.clip(0.75 * np.clip((0.10 - p[:, 2]) / 0.10, 0, 1) ** 1.5 + 0.30 * rough_noise(p, 18, 8), 0.02, 0.6)[:, None]
tint = np.where(heel[:, None], RUBBER, LEATHER)
w = X.weights(boots)
X.set_weights(boots, w)
paint(boots, tint * (1 - grime) + DUST * grime, np.where(heel, 0.85, 0.6) + 0.2 * grime[:, 0])
part(boots, kind="body", budget=4300, size=1.0, reuse=True)

gloves = O["gloves"]
p = X.positions(gloves)
library(gloves, np.ones(len(p), bool), {})
X.apply(gloves, ("SUBSURF", {"levels": 1, "render_levels": 1}))
p, n = X.positions(gloves), normals_of(gloves)
side_ = np.sign(p[:, 0])
move(gloves, p + n * 0.0016)
hand = np.where(side_ > 0, 1, 0)
palm = (n[:, 0] * side_ < -0.15)
tint = np.where(palm[:, None], PALM, GLOVE)
grime = np.clip(0.05 + 0.12 * rough_noise(p, 30, 1), 0, 0.2)[:, None]
paint(gloves, tint * (1 - grime) + DUST * 0.8 * grime, 0.72)
part(gloves, kind="body", budget=3600, size=1.15, bump=0.0004, bump_scale=900.0, reuse=True)

beanie = O["beanie"]
library(beanie, np.ones(len(beanie.data.vertices), bool), {"photo": "Knitted_Hat_01", "normal": "Knitted_Hat_01_NRM"})
X.apply(beanie, ("SUBSURF", {"levels": 1, "render_levels": 1}))
paint(beanie, WOOL, 0.92)
part(beanie, kind="head", budget=1700, size=1.2, photo_gain=0.9, reuse=True)

# The head ----------------------------------------------------------------------
body = O["body"]
p, w = X.positions(body), X.weights(body)
low = 1.445 + 0.35 * np.clip(p[:, 1] + 0.02, 0, 0.06)
library(body, (p[:, 2] > low) & (np.abs(p[:, 0]) < 0.115) & (w[:, J["ClavicleL"]] + w[:, J["ClavicleR"]] < 0.75),
        {"photo": "Jartur_mid_old_Slavic_Male_with_Genitals_and_Beard_lsdif_lighter"})
body.name = "head"
# The beanie presses on what is under it.
hat = tree(beanie)
p, n = X.positions(body), normals_of(body)
for i, q in enumerate(p):
    if q[2] > 1.655:
        at, m, _, d = hat.find_nearest(Vector(q))
        out = (Vector(q) - Vector((0, 0.02, 1.69))).normalized()
        hit = hat.ray_cast(Vector((0, 0.02, 1.69)), out)[0]
        if hit is not None and (Vector(q) - Vector((0, 0.02, 1.69))).length > (hit - Vector((0, 0.02, 1.69))).length - 0.004:
            p[i] = np.array(hit) - np.array(out) * 0.004
move(body, p)
X.apply(body, ("SUBSURF", {"levels": 1, "render_levels": 1}))
p = X.positions(body)
lips = np.exp(-(((p[:, 0]) / 0.024) ** 2 + ((p[:, 2] - 1.605) / 0.010) ** 2)) * (p[:, 1] < -0.13)
paint(body, np.array([0.90, 0.79, 0.72]), 0.56 - 0.12 * lips)
part(body, kind="head", layer=1, budget=7200, size=1.0, bump=0.00025, bump_scale=1300.0, relief=0.0006, reuse=True)

eyes = O["eyes"]
library(eyes, np.ones(len(eyes.data.vertices), bool), {"photo": "brownlight_eye"})
paint(eyes, np.array([0.42, 0.40, 0.41]), 0.09)
part(eyes, kind="head", layer=1, budget=1200, size=1.6, reuse=True)
for name in ("brows", "lashes"):
    o = O[name]
    image = {"brows": "eyebrow010", "lashes": "eyelashes02"}[name]
    library(o, np.ones(len(o.data.vertices), bool), {"photo": image, "coverage": image})
    paint(o, np.ones(3), 0.7)
    part(o, kind="hair", layer=1, budget=600, size=1.5, reuse=True)

# The shovel -------------------------------------------------------------------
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
part(shovel, kind="shovel", budget=1500, size=0.55)

keep_parts(OUT)
