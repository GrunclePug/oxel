"""A white pressure suit with a helmet, on the same bones.

    blender -b body.blend --python suit.py -- <out.blend>

The limbs are the body's own shape blown up, with bellows at the joints.
Everything that is hard is built here. Leaves the same collection as tailor.py.
"""
import math
import os
import sys

import bmesh
import numpy as np
from mathutils import Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import export as X
from parts import *

OUT = sys.argv[sys.argv.index("--") + 1]
BONE = {b.name: np.array(b.head_local) for b in O["Bones"].data.bones}
WHITE, GREY, DARK = colour("#d9d7d0"), colour("#8d9094"), colour("#33363a")
METAL, GOLD, STRIPE, DUST = colour("#a9adb2"), colour("#e0a23c"), colour("#b4472a"), colour("#8d8880")

# The soft suit -----------------------------------------------------------------
body = O["body"]
skin_group = body.vertex_groups["body"].index
trim(body, np.array([any(g.group == skin_group for g in v.groups) for v in body.data.vertices]))
suit = X.copy(body, "suit")
suit.data.materials.clear()
w = X.weights(suit)
hands = sum(w[:, [J["Hand" + s], *X.FINGERS[s]]].sum(1) for s in "LR")
p = X.positions(suit)


def along(p, a, b):
    a, b = BONE[a], BONE[b]
    return (p - a) @ (b - a) / ((b - a) @ (b - a))


wrist = np.maximum(np.where(p[:, 0] > 0.2, along(p, "ForearmL", "HandL"), 0), np.where(p[:, 0] < -0.2, along(p, "ForearmR", "HandR"), 0))
neck = p[:, 2] - 0.4 * p[:, 1]
trim(suit, (wrist < 0.97) & (p[:, 2] > 0.13) & ~((neck > 1.515) & (np.abs(p[:, 0]) < 0.13)))
X.apply(suit, ("SUBSURF", {"levels": 1, "render_levels": 1}))
p, w, e = X.positions(suit), X.weights(suit), edges_of(suit)
count = len(p)
uses = {}
for f in suit.data.polygons:
    for k in f.edge_keys:
        uses[k] = uses.get(k, 0) + 1
border = np.zeros(count, bool)
border[np.array([k for k, c in uses.items() if c == 1]).reshape(-1)] = True


def free(values, times):
    """Smooth that keeps the open edges round."""
    for _ in range(times):
        values = np.where(border[:, None], values, smooth(values, e, count, 1))
    return values


p = free(p, 60)
move(suit, p)
n = normals_of(suit)
arms = sum(w[:, J[k + s]] for k in ("UpperArm", "Forearm", "Hand") for s in "LR")
legs = sum(w[:, J[k + s]] for k in ("Thigh", "Shin", "Foot") for s in "LR")
ease = 0.050 * (1 - arms) * (1 - legs) + 0.027 * arms + 0.036 * legs
# A little room is left between the thighs and under the arms.
side = np.sign(p[:, 0])
towards = np.clip(-n[:, 0] * side, 0, 1)
ease *= 1 - towards * np.maximum(0.75 * legs, 0.9 * arms)
flank = np.clip(n[:, 0] * side, 0, 1) * (1 - arms) * (1 - legs) * ease_in((p[:, 2] - 1.12) / 0.08)
ease *= 1 - 0.55 * flank
p = p + n * smooth(ease, e, count, 12)[:, None]
# It hangs from the shoulders and has no waist.
trunk = (1 - arms) * np.clip((1.30 - p[:, 2]) / 0.10, 0, 1) * np.clip((p[:, 2] - 0.93) / 0.06, 0, 1)
r = np.hypot(p[:, 0] / 1.12, p[:, 1] - 0.005)
fuller = 1 + trunk * np.clip(0.172 / np.maximum(r, 1e-3) - 1, 0, 0.35)
p[:, 0], p[:, 1] = p[:, 0] * fuller, 0.005 + (p[:, 1] - 0.005) * fuller
p = free(p, 30)
# The shoulders fall away from the neck ring.
p[:, 2] -= 0.42 * np.maximum(p[:, 2] - 1.44, 0) * ease_in((0.26 - np.abs(p[:, 0])) / 0.10)
inner = (legs > 0.4) & (p[:, 2] < 0.93)
p[:, 0] = np.where(inner, side * np.maximum(np.abs(p[:, 0]), 0.012), p[:, 0])
move(suit, p)
X.apply(suit, ("SUBSURF", {"levels": 1, "render_levels": 1}))
p, w, n, e = X.positions(suit), X.weights(suit), normals_of(suit), edges_of(suit)
count = len(p)

# Bellows let the joints bend at constant volume.
rings, bellows = np.zeros(count), np.zeros(count)
arm_l = w[:, [J["UpperArmL"], J["ForearmL"], J["HandL"]]].sum(1)
arm_r = w[:, [J["UpperArmR"], J["ForearmR"], J["HandR"]]].sum(1)
leg_l = w[:, [J["ThighL"], J["ShinL"], J["FootL"]]].sum(1)
leg_r = w[:, [J["ThighR"], J["ShinR"], J["FootR"]]].sum(1)
for own, upper, lower, end, folds, reach, high in (
        (arm_l, "UpperArmL", "ForearmL", "HandL", 5, 0.075, 0.0050), (arm_r, "UpperArmR", "ForearmR", "HandR", 5, 0.075, 0.0050),
        (leg_l, "ThighL", "ShinL", "FootL", 6, 0.110, 0.0065), (leg_r, "ThighR", "ShinR", "FootR", 6, 0.110, 0.0065)):
    axis = BONE[end] - BONE[upper]
    axis = axis / np.linalg.norm(axis)
    d = (p - BONE[lower]) @ axis
    near = (own > 0.6) * np.clip(1.4 * (1 - np.abs(d) / reach), 0, 1)
    wave = np.abs(np.sin(math.pi * d / (2 * reach / folds)))
    rings += near * high * (wave - 0.5)
    bellows = np.maximum(bellows, near * (1 - wave) ** 2)
crumple = rough_noise(p * np.array([1, 1, 2.6]), 9, 3)
fine = rough_noise(p * np.array([1, 1, 3.0]), 26, 8)
soft = 1 - np.clip(bellows * 3, 0, 1)
p = p + n * (rings + soft * (0.0026 * crumple - 0.0010 * np.abs(fine)))[:, None]
move(suit, p)
suit.data.shade_smooth()
layer = suit.data.uv_layers
while layer:
    layer.remove(layer[0])
layer.new(name="src")
unfold(suit)
wrist_l, wrist_r = along(p, "ForearmL", "HandL"), along(p, "ForearmR", "HandR")
grime = np.clip((0.55 - p[:, 2]) / 0.55, 0, 1) ** 1.5 * 0.65 + 0.06 + 0.10 * rough_noise(p, 14, 5)
grime = np.clip(grime, 0, 0.8)[:, None]
tint = WHITE * (1 - 0.35 * bellows)[:, None] * (1 + 0.04 * rough_noise(p, 30, 2))[:, None]
paint(suit, tint * (1 - grime) + DUST * grime, 0.82)
w = smooth(w, e, count, 8)
X.set_weights(suit, w / w.sum(1, keepdims=True))
# The rings at the wrists and the collar cover these edges.
hole = (p[:, 0] / 0.135) ** 2 + ((p[:, 1] + 0.012) / 0.122) ** 2 < 1
trim(suit, (np.maximum(np.where(p[:, 0] > 0.2, wrist_l, 0), np.where(p[:, 0] < -0.2, wrist_r, 0)) < 0.93) & ~(hole & (p[:, 2] > 1.40)))
# The legs end in one level line each.
b = bmesh.new()
b.from_mesh(suit.data)
LOW = max(v.co.z for e in b.edges if e.is_boundary for v in e.verts if v.co.z < 0.3) + 0.002
bmesh.ops.bisect_plane(b, geom=b.verts[:] + b.edges[:] + b.faces[:], plane_co=(0, 0, LOW), plane_no=(0, 0, -1), clear_outer=True)
b.to_mesh(suit.data)
b.free()
part(suit, kind="body", budget=12000, size=1.0, bump=0.0003, bump_scale=800.0)
skin = tree(suit)


# Hard rings ----------------------------------------------------------------------
def ring_at(name, centre, axis, radii, half, tint, rough, metal, shares, around=48, deep=0.012):
    """A band with round edges about an axis, `radii` across its two sides."""
    axis = np.asarray(axis, float) / np.linalg.norm(axis)
    x = np.cross(axis, [0, 1, 0])
    x /= np.linalg.norm(x)
    y = np.cross(axis, x)
    section = [(-1, -0.012), (-1, 0.0), (-0.8, 0.004), (0.8, 0.004), (1, 0.0), (1, -deep)]
    q = [np.asarray(centre) + axis * (h * half) + (x * math.cos(a) * (radii[0] + r) + y * math.sin(a) * (radii[1] + r))
         for h, r in section for a in np.linspace(0, 2 * math.pi, around, endpoint=False)]
    rows = len(section)
    faces = [(i * around + k, i * around + (k + 1) % around, ((i + 1) % rows) * around + (k + 1) % around, ((i + 1) % rows) * around + k)
             for i in range(rows) for k in range(around)]
    o = make(name, q, faces)
    outward(o)
    paint(o, tint, rough, metal)
    unfold(o)
    rigid(o, shares)
    return o


def outward(o):
    b = bmesh.new()
    b.from_mesh(o.data)
    bmesh.ops.recalc_face_normals(b, faces=b.faces[:])
    b.to_mesh(o.data)
    b.free()


def reach_of(centre, axis):
    """How far the suit goes from a point, across an axis."""
    axis = np.asarray(axis, float) / np.linalg.norm(axis)
    x = np.cross(axis, [0, 1, 0])
    x /= np.linalg.norm(x)
    y = np.cross(axis, x)
    out = []
    for d in (x, y):
        far = []
        for s in (1, -1):
            hit = skin.ray_cast(Vector(centre), Vector(d * s))[0]
            far.append(np.linalg.norm(np.array(hit) - centre) if hit else 0.05)
        out.append(np.mean(far))
    return out


def fitted(name, centre, axis, half, lift, tint, rough, metal=0.0, around=64, deep=0.004):
    """A band that lies on the suit all the way round."""
    axis = np.asarray(axis, float) / np.linalg.norm(axis)
    x = np.cross(axis, [0, 1, 0])
    x /= np.linalg.norm(x)
    y = np.cross(axis, x)
    turn = np.linspace(0, 2 * math.pi, around, endpoint=False)
    rows = []
    for h in np.linspace(-1, 1, 5):
        at = np.asarray(centre) + axis * h * half
        hits = [skin.ray_cast(Vector(at), Vector(x * math.cos(t) + y * math.sin(t)))[3] or 0.0 for t in turn]
        # A ray that leaves through an open end finds nothing, or the other leg.
        usual = np.median(hits)
        hits = np.where((np.array(hits) == 0) | (np.array(hits) > 1.5 * usual), usual, hits)
        for _ in range(3):
            hits = 0.5 * hits + 0.25 * (np.roll(hits, 1) + np.roll(hits, -1))
        rows.append((at, hits + lift * (1 - 0.3 * h ** 4)))
    rows = [(rows[0][0], rows[0][1] - lift - deep), *rows, (rows[-1][0], rows[-1][1] - lift - deep)]
    q = [at + (x * math.cos(t) + y * math.sin(t)) * far for at, hits in rows for t, far in zip(turn, hits)]
    o = make(name, q, [(i * around + k, i * around + (k + 1) % around, (i + 1) * around + (k + 1) % around, (i + 1) * around + k)
                       for i in range(len(rows) - 1) for k in range(around)])
    outward(o)
    paint(o, tint, rough, metal)
    unfold(o)
    follow(o, suit, 2)
    return o


hard, hem = [], {}
for s in "LR":
    a, b = BONE["Forearm" + s], BONE["Hand" + s]
    hard.append(fitted("wrist" + s, a + (b - a) * 0.905, b - a, 0.014, 0.0055, METAL, 0.35, 0.9))
    u = BONE["UpperArm" + s]
    hard.append(fitted("armband" + s, u + (a - u) * 0.60, a - u, 0.017, 0.0018, STRIPE, 0.75))
    u, a, b = BONE["Thigh" + s], BONE["Shin" + s], BONE["Foot" + s]
    hard.append(fitted("legband" + s, u + (a - u) * 0.55, a - u, 0.020, 0.0018, STRIPE, 0.75))
    # The leg ends over the shaft of the boot.
    at = a + (b - a) * (a[2] - LOW - 0.018) / (a[2] - b[2])
    hem[s] = (at, reach_of(at, (0, 0, 1)))
    hard.append(fitted("hem" + s, at, (0, 0, 1), 0.017, 0.0035, GREY, 0.6))
hard.append(fitted("waist", (0, 0.0, 1.045), (0, 0, 1), 0.015, 0.005, GREY, 0.5, around=96))

# The helmet ------------------------------------------------------------------------
HEAD, R = np.array([0, -0.035, 1.672]), 0.158
globe = pillow("globe", HEAD, (R, R * 1.06, R * 1.03), 2.0, 40)
p = X.positions(globe)
d = (p - HEAD) / np.array([R, R * 1.06, R * 1.03])
angle = np.degrees(np.arctan2(d[:, 0], -d[:, 1]))
rise = np.degrees(np.arcsin(np.clip(d[:, 2] / np.linalg.norm(d, axis=1), -1, 1)))
high = np.where(rise > 4, 44, 38)
corner = ((np.abs(angle) / 78) ** 4 + (np.abs(rise - 4) / high) ** 4) ** 0.25
# Lines of the mesh follow the edge of the visor.
snap = np.where(np.abs(corner - 1) < 0.045, 1 / np.maximum(corner, 1e-6), 1)
a, h = np.radians(angle * snap), np.radians(4 + (rise - 4) * snap)
moved = np.stack([np.sin(a) * np.cos(h), -np.cos(a) * np.cos(h), np.sin(h)], 1)
d = np.where((snap != 1)[:, None], moved, d / np.linalg.norm(d, axis=1, keepdims=True))
corner = corner * snap
p = HEAD + d * (np.array([R, R * 1.06, R * 1.03]) + 0.006 * ease_in((corner - 1.0) / 0.05)[:, None])
# Flat below, where the neck ring closes it.
p[:, 2] = np.maximum(p[:, 2], 1.545)
move(globe, p)
outward(globe)
glass = np.array([corner[list(f.vertices)].max() < 1.001 for f in globe.data.polygons])
b = bmesh.new()
b.from_mesh(globe.data)
b.faces.ensure_lookup_table()
bmesh.ops.split_edges(b, edges=[e for e in b.edges if len(e.link_faces) == 2 and glass[e.link_faces[0].index] != glass[e.link_faces[1].index]])
b.to_mesh(globe.data)
b.free()
golden = np.zeros(len(globe.data.vertices), bool)
for f, g in zip(globe.data.polygons, glass):
    if g:
        golden[list(f.vertices)] = True
paint(globe, np.where(golden[:, None], GOLD, WHITE), np.where(golden, 0.07, 0.42), np.where(golden, 1.0, 0.0))
unfold(globe)
rigid(globe, {"Head": 1.0})
# A frame covers the joint of the visor.
around, section = 120, 10
t = np.linspace(0, 2 * math.pi, around, endpoint=False)
c, u = np.cos(t), np.sin(t)
a = np.radians(78 * np.sign(c) * np.abs(c) ** 0.5)
h = np.radians(4 + np.where(u > 0, 44, 38) * np.sign(u) * np.abs(u) ** 0.5)
line = np.stack([np.sin(a) * np.cos(h), -np.cos(a) * np.cos(h), np.sin(h)], 1)
# Equal steps, or the corners are coarse.
line = np.concatenate([line, line[:1]])
step = np.concatenate([[0], np.cumsum(np.linalg.norm(np.diff(line, axis=0), axis=1))])
line = np.stack([np.interp(np.linspace(0, step[-1], around, endpoint=False), step, line[:, k]) for k in range(3)], 1)
for _ in range(2):
    line = 0.5 * line + 0.25 * (np.roll(line, 1, 0) + np.roll(line, -1, 0))
line /= np.linalg.norm(line, axis=1, keepdims=True)
ahead = np.roll(line, -1, 0) - np.roll(line, 1, 0)
ahead /= np.linalg.norm(ahead, axis=1, keepdims=True)
across = np.cross(ahead, line)
middle = HEAD + line * (np.array([R, R * 1.06, R * 1.03]) + 0.002)
q = [middle[i] + across[i] * 0.0105 * math.cos(k) + line[i] * 0.0075 * math.sin(k)
     for i in range(around) for k in np.linspace(0, 2 * math.pi, section, endpoint=False)]
rim = make("rim", q, [(i * section + k, i * section + (k + 1) % section, (i + 1) % around * section + (k + 1) % section, (i + 1) % around * section + k)
                      for i in range(around) for k in range(section)])
outward(rim)
paint(rim, GREY * 0.55, 0.45)
unfold(rim)
rigid(rim, {"Head": 1.0})
base = np.array([0, -0.022, 1.545])
collar = ring_at("collar", base, (0, 0, 1), (0.128, 0.134), 0.017, METAL, 0.35, 0.9, {"Neck": 0.5, "Chest": 0.5}, 72)
# Cloth closes the way from the ring to the shoulders.
around = 72
turn = np.linspace(0, 2 * math.pi, around, endpoint=False)
foot = []
for t in turn:
    guess = Vector((0.212 * math.sin(t), -0.012 + 0.160 * math.cos(t), 1.455 + 0.065 * math.sin(t) ** 2))
    at, normal, _, _ = skin.find_nearest(guess)
    foot.append(np.array(at) + np.array(normal) * (0.007 if normal.z > -0.2 else -0.007))
foot = np.array(foot)
for _ in range(6):
    foot = 0.5 * foot + 0.25 * (np.roll(foot, 1, 0) + np.roll(foot, -1, 0))
# Back onto the cloth, and tucked under it, so that no gap stays at the shoulders.
met = [skin.find_nearest(Vector(q)) for q in foot]
at, normal = np.array([m[0] for m in met]), np.array([m[1] for m in met])
foot, tuck = at + normal * 0.004, at - normal * 0.016
top = np.stack([0.121 * np.sin(turn), -0.022 + 0.127 * np.cos(turn), np.full(around, 1.552)], 1)
# It arches over the edge of the cloth under it.
bend = np.stack([0.158 * np.sin(turn), -0.018 + 0.142 * np.cos(turn), 0.42 * 1.552 + 0.58 * foot[:, 2]], 1)
rows = [(1 - k) ** 2 * top + 2 * k * (1 - k) * bend + k * k * foot for k in np.linspace(0, 1, 7)] + [tuck]
bib = make("bib", np.concatenate(rows), [(i * around + k, i * around + (k + 1) % around, (i + 1) * around + (k + 1) % around, (i + 1) * around + k)
                                         for i in range(len(rows) - 1) for k in range(around)])
outward(bib)
follow(bib, suit, 4)
blend = np.repeat(np.linspace(0, 1, len(rows)), around)[:, None]
own = np.zeros(len(X.NAMES))
own[[J["Chest"], J["Neck"]]] = 0.5
X.set_weights(bib, X.weights(bib) * blend + own * (1 - blend))
X.apply(bib, ("SUBSURF", {"levels": 1, "render_levels": 1}))
paint(bib, WHITE * 0.93, 0.8)
unfold(bib)
part(bib, kind="body", budget=2200, size=0.9)
# Without the helmet his own eyes would look down into the empty suit.
wide = np.linspace(0.05, 1, 6)
q = [(0.121 * r * math.sin(t), -0.022 + 0.127 * r * math.cos(t), 1.549 + 0.010 * (1 - r * r)) for r in wide for t in turn]
lid = make("lid", q, [(i * around + (k + 1) % around, i * around + k, (i + 1) * around + k, (i + 1) * around + (k + 1) % around)
                      for i in range(len(wide) - 1) for k in range(around)] + [tuple(range(around))])
if normals_of(lid)[:, 2].mean() < 0:
    lid.data.flip_normals()
paint(lid, GREY * 0.35, 0.85)
unfold(lid)
rigid(lid, {"Neck": 0.5, "Chest": 0.5})
part(lid, kind="lid", budget=700, size=0.4)
lamps = []
for x in (1, -1):
    lamp = pillow(f"lamp{x}", HEAD + np.array([0.158 * x, -0.052, 0.070]), (0.018, 0.030, 0.016), 5, 6)
    front = X.positions(lamp)[:, 1] < HEAD[1] - 0.078
    paint(lamp, np.where(front[:, None], colour("#f4f1e4"), GREY), np.where(front, 0.15, 0.5))
    unfold(lamp)
    rigid(lamp, {"Head": 1.0})
    lamps.append(lamp)
helmet = X.join([globe, *lamps], "helmet")
part(helmet, kind="head", budget=4000, size=1.25)
part(rim, kind="head", budget=1000, size=1.0)

# The life support on the back and the box on the chest -----------------------------
back = max(on(skin, (x, 1, z), (0, -1, 0))[0][1] for x in (-0.1, 0, 0.1) for z in (1.12, 1.25, 1.4))
frame = [pillow("frame", (0, back + 0.095, 1.275), (0.198, 0.098, 0.285), 9, 22)]
paint(frame[0], WHITE * 0.97, 0.55)
lid = pillow("top", (0, back + 0.085, 1.578), (0.165, 0.075, 0.040), 7, 10)
paint(lid, GREY, 0.5)
door = pillow("door", (0, back + 0.193, 1.255), (0.150, 0.010, 0.215), 9, 14)
paint(door, WHITE * 0.90, 0.5)
frame += [lid, door]
for x, z, tone in ((0.085, 1.40, STRIPE), (-0.085, 1.40, GREY), (0.0, 1.10, DARK)):
    label = pillow(f"label{x}", (x, back + 0.203, z), (0.038, 0.004, 0.022), 8, 5)
    paint(label, tone, 0.6)
    frame.append(label)
for x in (1, -1):
    tank = turned(f"tank{x}", [(1.0 + 0.05 * (1 - math.cos(a)), 0.048 * math.sin(a) + 1e-4, 0.0) for a in np.linspace(0.05, math.pi / 2, 6)]
                  + [(1.05 + 0.40 * k, 0.048, 0.0) for k in np.linspace(0, 1, 4)]
                  + [(1.45 + 0.05 * math.sin(a), 0.048 * math.cos(a) + 1e-4, 0.0) for a in np.linspace(0.1, math.pi / 2, 6)], 20)
    move(tank, X.positions(tank) + np.array([0.212 * x, back + 0.085, 0.02]))
    paint(tank, METAL * 0.8, 0.38, 0.85)
    frame.append(tank)
front = min(on(skin, (x, -1, 1.29), (0, 1, 0))[0][1] for x in (-0.07, 0, 0.07))
box = pillow("box", (0, front - 0.026, 1.285), (0.118, 0.050, 0.078), 8, 14)
paint(box, WHITE * 0.93, 0.5)
face = pillow("face", (0, front - 0.077, 1.292), (0.098, 0.004, 0.056), 8, 8)
paint(face, GREY * 0.7, 0.5)
things = [box, face]
for k, (x, z, r, tone) in enumerate(((-0.070, 1.315, 0.014, DARK), (-0.032, 1.315, 0.014, DARK), (0.066, 1.268, 0.017, STRIPE), (0.030, 1.268, 0.010, DARK), (-0.070, 1.268, 0.010, GOLD))):
    knob = turned(f"knob{k}", [(0, r, 0), (0.012, r, 0), (0.014, r * 0.8, 0)], 14)
    q = X.positions(knob)
    move(knob, np.stack([q[:, 0] + x, front - 0.080 - q[:, 2], q[:, 1] + z], 1))
    outward(knob)
    paint(knob, tone, 0.45)
    things.append(knob)
screen = pillow("screen", (0.042, front - 0.081, 1.318), (0.046, 0.003, 0.018), 9, 5)
paint(screen, colour("#0e1a1c"), 0.1)
things.append(screen)
# Two hoses run from the box under the arms to the back.
hoses = []
for x in (1, -1):
    hose = [np.array([0.112 * x, front - 0.026, 1.25])]
    for angle in np.linspace(-62, 52, 9):
        r = math.radians(angle)
        out = np.array([x * math.cos(r), math.sin(r), 0])
        hit = np.array(skin.ray_cast(Vector((0, 0, 1.225 - 0.02 * math.cos(r))), Vector(out))[0])
        hose.append(hit + out * 0.016)
    hose.append(np.array([0.190 * x, back + 0.07, 1.20]))
    line = resample(hose, 60)
    a = np.gradient(line, axis=0)
    a /= np.linalg.norm(a, axis=1, keepdims=True)
    u = np.cross(a, [0, 0, 1.0])
    u /= np.linalg.norm(u, axis=1, keepdims=True)
    v = np.cross(a, u)
    around = 12
    q = [line[i] + (u[i] * math.cos(t) + v[i] * math.sin(t)) * (0.0135 + 0.0016 * (i % 2)) for i in range(60) for t in np.linspace(0, 2 * math.pi, around, endpoint=False)]
    faces = [(i * around + k, i * around + (k + 1) % around, (i + 1) * around + (k + 1) % around, (i + 1) * around + k) for i in range(59) for k in range(around)]
    pipe = make(f"hose{x}", q, faces)
    outward(pipe)
    paint(pipe, DARK if x > 0 else GREY, 0.6)
    hoses.append(pipe)
for o in frame + things + hoses:
    unfold(o)
support = X.join(frame, "support")
rigid(support, {"Chest": lambda z: 1 - 0.2 * np.clip((1.15 - z) / 0.15, 0, 1), "Spine": lambda z: 0.2 * np.clip((1.15 - z) / 0.15, 0, 1)})
part(support, kind="body", budget=5200, size=0.7)
chest = X.join(things, "chest")
rigid(chest, {"Chest": 1.0})
part(chest, kind="body", budget=2200, size=1.0)
hoses = X.join(hoses, "hoses")
rigid(hoses, {"Chest": 1.0})
part(hoses, kind="body", budget=1500, size=0.8)
rings_ = X.join([*hard, collar], "rings")
part(rings_, kind="body", budget=4400, size=0.9)

# Boots and gloves from the library --------------------------------------------------
boots = O["boots"]
p = X.positions(boots)
library(boots, p[:, 2] < 0.190, {"normal": "Shoes_Biker_Boots_NRM"})
p, n = X.positions(boots), normals_of(boots)
p = p + n * (0.006 * ease_in((p[:, 2] - 0.035) / 0.03))[:, None]
# The shaft goes up inside the leg of the suit.
for s, x in (("L", 1), ("R", -1)):
    own = np.flatnonzero(p[:, 0] * x > 0)
    at, reach = hem[s]
    d = (p[own, :2] - at[:2]) / (np.array(reach) - 0.009)
    far = np.linalg.norm(d, axis=1)
    pull = ease_in((p[own, 2] - (at[2] - 0.055)) / 0.035) * (1 - np.minimum(1, 1 / np.maximum(far, 1e-6)))
    p[own, :2] -= (p[own, :2] - at[:2]) * pull[:, None]
# As long as those of the other outfit nearly, so that no coarser level falls short.
p[:, 1] = BONE["FootL"][1] + (p[:, 1] - BONE["FootL"][1]) * 1.03
move(boots, p)
sole = p[:, 2] < 0.034
grime = np.clip(0.75 * np.clip((0.16 - p[:, 2]) / 0.16, 0, 1) + 0.25 * rough_noise(p, 16, 8), 0.05, 0.75)[:, None]
paint(boots, np.where(sole[:, None], DARK, WHITE * 0.92) * (1 - grime) + DUST * grime, 0.7)
part(boots, kind="body", budget=4600, size=1.0)

gloves = O["gloves"]
library(gloves, np.ones(len(gloves.data.vertices), bool), {})
X.apply(gloves, ("SUBSURF", {"levels": 1, "render_levels": 1}))
p, n = X.positions(gloves), normals_of(gloves)
side = np.sign(p[:, 0])
palm = n[:, 0] * side < -0.2
move(gloves, p + n * 0.0050)
tips = p[:, 2] < 0.800
paint(gloves, np.where(tips[:, None], GREY * 0.8, np.where(palm[:, None], GREY, WHITE)), np.where(palm | tips, 0.6, 0.8))
# A cuff goes from each glove into the sleeve.
q = X.positions(gloves)
cuffs = []
for s in "LR":
    a, b = BONE["Forearm" + s], BONE["Hand" + s]
    axis = (b - a) / np.linalg.norm(b - a)
    x = np.cross(axis, [0, 1, 0])
    x /= np.linalg.norm(x)
    y = np.cross(axis, x)
    own = q[q[:, 0] * a[0] > 0] - a
    d = own @ axis
    edge = d.min()
    own = own[d < edge + 0.012]
    u, v = own @ x, own @ y
    middle, reach = np.array([u.min() + u.max(), v.min() + v.max()]) / 2, np.array([np.ptp(u), np.ptp(v)]) / 2
    rows = []
    for h, more in ((-0.060, 0.000), (-0.040, 0.003), (-0.020, 0.0035), (0.0, 0.0035), (0.008, 0.0040), (0.013, 0.0035), (0.014, -0.001)):
        rows += [a + axis * (edge + h) + x * (middle[0] + (reach[0] + more) * math.cos(t)) + y * (middle[1] + (reach[1] + more) * math.sin(t))
                 for t in np.linspace(0, 2 * math.pi, 40, endpoint=False)]
    cuff = make("cuff" + s, rows, [(i * 40 + k, i * 40 + (k + 1) % 40, (i + 1) * 40 + (k + 1) % 40, (i + 1) * 40 + k) for i in range(6) for k in range(40)])
    outward(cuff)
    X.apply(cuff, ("SUBSURF", {"levels": 1, "render_levels": 1}))
    paint(cuff, GREY * 0.8, 0.7)
    unfold(cuff)
    follow(cuff, gloves, 2)
    cuffs.append(cuff)
part(X.join(cuffs, "cuffs"), kind="body", budget=900, size=0.9)
part(gloves, kind="body", budget=4200, size=1.1, bump=0.0004, bump_scale=700.0)

keep_parts(OUT)
