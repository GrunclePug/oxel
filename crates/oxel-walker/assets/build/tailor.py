"""Dresses the body in the clothes of Einar and puts a pack on its back.

    blender -b body.blend --python tailor.py -- <cut.blend> <pack.blend> <out.blend>

His joints lie within a few centimetres of ours. Each part of the cloth moves
with the joint it belongs to, turned and stretched along the bone, so that the
folds stay. The sleeve and the glove that his robot arm replaced are the mirror
image of the other side. Leaves the parts in the collection "Fine".
"""
import json
import math
import os
import sys

import bmesh
import numpy as np
from mathutils import Vector
from mathutils.kdtree import KDTree

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import export as X
import gear
import head
from parts import *
from pieces import whole

CLOTHES, PACK, OUT = sys.argv[sys.argv.index("--") + 1:][:3]
BONE = {b.name: np.array(b.head_local) for b in O["Bones"].data.bones}
with bpy.data.libraries.load(CLOTHES) as (there, here):
    here.objects, here.texts = there.objects, ["bones"]
    here.images = [n for n in there.images if n.startswith("cloth-")]
his = {k[4:]: (np.array(a), np.array(b)) for k, (a, b) in json.loads(bpy.data.texts["bones"].as_string()).items()}
WORN = {}
for o in here.objects:
    bpy.context.scene.collection.objects.link(o)
    WORN[o.name.split(".0")[0]] = o
for i in here.images:
    i.use_fake_user = True


# Which of our joints moves what follows one of his bones ---------------------------
def ours(bone):
    side = bone[-1] if bone.endswith((".L", ".R")) else ""
    name = bone[:-2] if side else bone
    if name.startswith("Finger_"):
        _, finger, *rest = name.split("_")
        finger = {"Pinky": "Little"}.get(finger.rstrip("123"), finger.rstrip("123"))
        return "Hand" + side if rest else f"{finger}{name[-1]}{side}"
    if name.startswith("Collar"):
        return "Chest"
    if name.startswith("Hat"):
        return "Head"
    return {"Spine": "Pelvis", "Thighs_Center": "Pelvis", "RibCage": "Spine", "Chest": "Chest", "Neck": "Neck", "Head": "Head",
            "Shoulder": "Clavicle", "UpperArm": "UpperArm", "Forearm": "Forearm", "Wrist": "Hand", "Thigh": "Thigh",
            "Knee": "Shin", "Foot": "Foot", "Toes": "Toes"}.get(name, "") + side


def his_weights(o):
    names = {g.index: g.name for g in o.vertex_groups}
    known = {n: J[ours(n[4:])] for n in names.values() if n.startswith("DEF-") and ours(n[4:]) in J}
    w = np.zeros((len(o.data.vertices), len(X.NAMES)))
    for v in o.data.vertices:
        for g in v.groups:
            j = known.get(names[g.group])
            if j is not None:
                w[v.index, j] += g.weight
    return w


# Small parts lie on a larger one, which leads them.
FRONT_BUTTONS = ("jacket_button1_18cm", "jacket_button1_14cm", "jacket_button2_18cm", "jacket_button1_16cm")
LEADER = {"boot_sole.L": "boot_main.L", "boot_sole.R": "boot_main.R", **{n: "jacket_belts" for n in FRONT_BUTTONS}}
OWN = ("jacket_main", "pants_main", "sweater", "glove", "fingers", "fingers-fine", "boot_main.L", "boot_main.R", "hat", "jacket_collar1")


def leader(name):
    return LEADER.get(name) or ("pants_main" if name.startswith("pants") else "jacket_main")


def borrowed(o, source, w):
    """Weights at the nearest point of the cloth under it. A thing of metal keeps its shape."""
    t = tree(source)
    p = X.positions(o)
    faces = [list(f.vertices) for f in source.data.polygons]
    at = X.positions(source)
    out = np.zeros((len(p), w.shape[1]))
    hard = any(k in o.name for k in ("button", "buckle", "satchel_metal")) and o.name not in FRONT_BUTTONS
    for i, q in enumerate(p[:1] * 0 + p.mean(0) if hard else p):
        near = faces[t.find_nearest(Vector(q))[2]]
        d = 1 / (1e-4 + np.linalg.norm(at[near] - q, axis=1))
        out[i] = (w[near] * d[:, None]).sum(0) / d.sum()
    if hard:
        out[:] = out[0]
    return out / np.maximum(out.sum(1, keepdims=True), 1e-9)


# From his places to ours -------------------------------------------------------------
def turn_to(a, b):
    """The smallest turn from one direction to another, as a matrix."""
    return np.array(Vector(a).rotation_difference(Vector(b)).to_matrix())


moves = {}
low, high = his["Thigh.L"][0][2], his["Neck"][0][2]
rise = (BONE["Neck"][2] - BONE["ThighL"][2]) / (high - low)
WIDE = BONE["UpperArmL"][0] / his["UpperArm.R"][0][0] * -1
trunk = np.diag([WIDE, 1.0, rise]), np.array([0, 0, low]), np.array([0, 0.004, BONE["ThighL"][2]])
for name in ("Pelvis", "Spine", "Chest", "ClavicleL", "ClavicleR"):
    moves[name] = trunk
stretched = {}
for s, x in (("L", 1), ("R", -1)):
    flip = np.array([1 if s == "R" else -1, 1, 1])
    chain = [("UpperArm", "UpperArm.R", "Forearm", "Forearm.R", 1.0), ("Forearm", "Forearm.R", "Hand", "Wrist.R", 1.0)]
    for name, a, end, b, girth in chain:
        p0, p1 = his[a][0] * flip, his[b][0] * flip
        q0, q1 = BONE[name + s], BONE[end + s]
        d, e = p1 - p0, q1 - q0
        n = d / np.linalg.norm(d)
        long = np.eye(3) + (np.linalg.norm(e) / np.linalg.norm(d) - 1) * np.outer(n, n)
        moves[name + s] = turn_to(d, e) @ long, p0, q0
    flip = np.array([1, 1, 1])
    for name, a, end, b in (("Thigh", "Thigh", "Shin", "Knee"), ("Shin", "Knee", "Foot", "Foot")):
        p0, p1, q0, q1 = his[f"{a}.{s}"][0], his[f"{b}.{s}"][0], BONE[name + s], BONE[end + s]
        d, e = p1 - p0, q1 - q0
        n = d / np.linalg.norm(d)
        long = np.eye(3) + (np.linalg.norm(e) / np.linalg.norm(d) - 1) * np.outer(n, n)
        moves[name + s] = turn_to(d, e) @ long, p0, q0
    # A sole 0.30 m long that ends on the ground. His are made of tyres and wide.
    foot = his[f"Foot.{s}"][0]
    down = BONE["Foot" + s][2] / (foot[2] + 0.025)
    moves["Foot" + s] = moves["Toes" + s] = np.diag([0.80, 0.955, down]), foot, BONE["Foot" + s]
moves["Neck"] = np.diag([1.0, 1.0, 1.0]), his["Neck"][0], BONE["Neck"]
moves["Head"] = np.diag([1.0, 1.0, 1.0]), his["Head"][0], BONE["Head"]
# The hand keeps its shape. Its fingers point where the forearm does.
HAND_SIZE = 0.97
for s, x in (("L", 1), ("R", -1)):
    flip = np.array([1 if s == "R" else -1, 1, 1])
    turn = moves["Forearm" + s]
    d = (his["Wrist.R"][0] - his["Forearm.R"][0]) * flip
    rigid_ = turn_to(d, BONE["Hand" + s] - BONE["Forearm" + s]) * HAND_SIZE
    for name in ["Hand"] + [f"{f}{k}" for f in ("Thumb", "Index", "Middle", "Ring", "Little") for k in (1, 2, 3)]:
        moves[name + s] = rigid_, his["Wrist.R"][0] * flip, BONE["Hand" + s]


def fit(o, w):
    p = X.positions(o)
    q = np.zeros_like(p)
    for j in np.flatnonzero(w.sum(0) > 0):
        m, a, b = moves[X.NAMES[j]]
        q += w[:, j, None] * ((p - a) @ m.T + b)
    move(o, q)


def mirrored(o, name):
    c = X.copy(o, name)
    b = bmesh.new()
    b.from_mesh(c.data)
    for v in b.verts:
        v.co.x = -v.co.x
    bmesh.ops.reverse_faces(b, faces=b.faces[:])
    b.to_mesh(c.data)
    b.free()
    return c


def swap(w):
    """The weights of the other side."""
    index = [J[n[:-1] + {"L": "R", "R": "L"}[n[-1]]] if n[-1] in "LR" and n != "L" else J[n] for n in X.NAMES]
    return w[:, index]


def loops_of(o):
    """The closed lines along the open edges, as lists of points."""
    uses = {}
    for f in o.data.polygons:
        for k in f.edge_keys:
            uses[k] = uses.get(k, 0) + 1
    next_ = {}
    for (a, b), c in uses.items():
        if c == 1:
            next_.setdefault(a, []).append(b)
            next_.setdefault(b, []).append(a)
    out, left = [], set(next_)
    while left:
        line = [left.pop()]
        while True:
            more = [k for k in next_[line[-1]] if k in left]
            if not more:
                break
            line.append(more[0])
            left.discard(more[0])
        out.append(line)
    return out


# The other half --------------------------------------------------------
WEIGHT = {}
for name, o in WORN.items():
    if name in ("jacket_main", "pants_main"):
        whole(o)
        w, x = his_weights(o), X.positions(o)[:, 0]
        w[x > 1e-6] = swap(w)[x > 1e-6]
        middle = np.abs(x) < 1e-6
        w[middle] = (w[middle] + swap(w)[middle]) / 2
        WEIGHT[name] = w
    elif name in OWN:
        WEIGHT[name] = his_weights(o)
def weight_of(name):
    if name not in WEIGHT:
        lead = leader(name)
        WEIGHT[name] = borrowed(WORN[name], WORN[lead], weight_of(lead))
    return WEIGHT[name]


for name in WORN:
    if not name.endswith("-fine"):
        weight_of(name)
for name, w in WEIGHT.items():
    bare = w.sum(1) < 0.5
    if bare.any():
        print(name, "bare points", bare.sum())
        w[bare] = borrowed(WORN[name], WORN["jacket_main"], WEIGHT["jacket_main"])[bare]
    w /= w.sum(1, keepdims=True)
    fit(WORN[name], w)
    X.set_weights(WORN[name], w)
# Seat the two flatter front buttons proudly in front of their leather tabs.
for name in ("jacket_button1_14cm", "jacket_button1_16cm"):
    p = X.positions(WORN[name])
    p[:, 1] -= 0.0018
    move(WORN[name], p)
# Lock each front button and the leather buttonhole directly behind it to one
# shared weight so deep crouches or seated poses cannot fold the tab through it.
belts = WORN["jacket_belts"]
pb, wb = X.positions(belts), X.weights(belts)
for name in FRONT_BUTTONS:
    btn = WORN[name]
    c = X.positions(btn).mean(0)
    cw = WEIGHT[name].mean(0)
    cw /= max(cw.sum(), 1e-9)
    X.set_weights(btn, np.tile(cw, (len(btn.data.vertices), 1)))
    dist = np.hypot(pb[:, 0] - c[0], pb[:, 2] - c[2])
    lock = 1.0 - ease_in((dist - 0.014) / 0.012)
    wb = wb * (1.0 - lock[:, None]) + cw[None, :] * lock[:, None]
wb /= np.maximum(wb.sum(1, keepdims=True), 1e-9)
X.set_weights(belts, wb)
# A finger bends where its joints are, beyond the end of the glove, and the glove does not.
for name in ("glove", "fingers", "fingers-fine"):
    o = WORN[name]
    w, p = WEIGHT[name], X.positions(o)
    for finger in ("Thumb", "Index", "Middle", "Ring", "Little"):
        a, b, c = (J[f"{finger}{k}R"] for k in (1, 2, 3))
        if name == "glove":
            to, off = (b, [c]) if finger == "Thumb" else (a, [b, c])
            w[:, to] += w[:, off].sum(1)
            w[:, off] = 0
            continue
        one, two, three = (BONE[f"{finger}{k}R"] for k in (1, 2, 3))
        own = w[:, [a, b, c]].sum(1) > 0.5
        way = [(two - one) + (three - two), three - two]
        past = [np.clip(0.5 + (p - at) @ (d / np.linalg.norm(d)) / 0.012, 0, 1) for at, d in zip((two, three), way)]
        past = [t * t * (3 - 2 * t) for t in past]
        w[own] = 0
        w[own, a] = 1 - past[0][own]
        w[own, b] = past[0][own] * (1 - past[1][own])
        w[own, c] = past[0][own] * past[1][own]
    X.set_weights(o, w / w.sum(1, keepdims=True))
# His hat stands higher over the skull than ours needs.
p = X.positions(WORN["hat"])
p[:, 2] -= 0.18 * np.maximum(p[:, 2] - 1.70, 0)
move(WORN["hat"], p)
# His boots stand wide, and far in front of the ankle. The sole goes under the leg, the
# shaft follows by half, and the end of the trouser leg with it.
def between(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


SOLE, SHAFT = 0.0171, 0.0095
for name in ("boot_main.R", "boot_sole.R", "pants_main"):
    p = X.positions(WORN[name])
    side, high = np.sign(p[:, 0]), between(0.045, 0.105, p[:, 2])
    if name == "pants_main":
        p[:, 1] += SHAFT * (1 - between(0.13, 0.42, p[:, 2]))
    else:
        middle = side * (0.108 + 0.0085 * between(0.03, -0.06, p[:, 1]))
        p[:, 0] = middle + (p[:, 0] - middle) * (0.88 + 0.07 * high)
        p[:, 1] += SOLE + (SHAFT - SOLE) * high - 0.013 * (1 - high) * (p[:, 1] + 0.066)
    move(WORN[name], p)
# The joints of the hands are where his fingers bend.
for finger in ("Thumb", "Index", "Middle", "Ring", "Little"):
    m, a, b_ = moves["HandL"]
    for k in range(1, 4):
        q = m @ (his[f"Finger_{finger.replace('Little', 'Pinky')}{k}.R"][0] * np.array([-1, 1, 1]) - a) + b_
        d = np.linalg.norm(q - BONE[f"{finger}{k}L"])
        if d > 0.002:
            print(f'    "{finger}{k}": ({q[0]:.3f}, {q[1]:.3f}, {q[2]:.3f}),  # HAND in body.py is {d:.3f} m away')
for n in ("boots", "gloves"):
    bpy.data.objects.remove(O[n])

jacket = WORN["jacket_main"]

# What each part is, for `bake.py`. "size" is the share of the texture, "detail" the weave
# that the shader adds near the eye, with the width of one tile.
BUDGET = {"jacket_main": 11000, "pants_main": 8000, "sweater": 2200, "hat": 3800, "jacket_collar1": 1800, "jacket_collar2": 3600,
          "glove": 2400, "fingers": 4400, "boot_main": 2000, "boot_sole": 1800, "jacket_zipper": 1500, "jacket_belts": 1000,
          "jacket_pocket": 420, "pants_pockets": 1300, "pants_belt_straps": 300, "pants_belt": 420, "button": 60}
DETAIL = {"jacket_collar": "canvas", "jacket_zipper_connection": "textile", "jacket": "canvas", "pants_belt": "leather",
          "pants": "textile", "sweater": "knit", "hat": "knit", "glove": "knit", "boot_main": "leather"}


def lookup(table, name, other):
    return next((v for k, v in table.items() if k in name), other)


for name, o in WORN.items():
    if name.endswith("-fine"):
        continue
    skin_ = name.startswith("fingers")
    hard = any(k in name for k in ("button", "buckle", "jacket_zipper")) and "connection" not in name
    part(o, kind="head" if name == "hat" else "body", layer=1 if skin_ else 0, budget=lookup(BUDGET, name, 400),
         detail="skin" if skin_ else "" if hard or "sole" in name else lookup(DETAIL, name, ""), theirs=True,
         metal=0.0 if name in FRONT_BUTTONS else float(hard))
    if hard:
        o["lip"] = False
    if skin_:
        o["size"], o["fine"], o["tone"] = 1.5, "fingers-fine", "#b8866b"
    # Openings that one can look into get a floor in their depth.
    o["floor"] = name in ("jacket_main", "pants_main", "glove", "boot_main.R", "boot_main.L")
    if name == "jacket_main":
        o["hem"], o["lining"] = 1.045, 0.14
    if name.startswith("jacket"):
        o["piece"] = 2 if name.startswith("jacket_belts") else 1
    if name in FRONT_BUTTONS:
        o["piece"] = 3
    if name == "glove":
        # Behind the knuckle it would come through when the hand closes.
        o["deep"] = 0.008
    # The other hand and boot are its mirror image.
    if name in ("glove", "fingers", "boot_main.R", "boot_sole.R"):
        o["mirror"] = True

cover = X.join([X.copy(WORN[n], "cover") for n in WORN if n.startswith("jacket") and not n.endswith("-fine")], "cover")
gear.rucksack(PACK, jacket, cover)
bpy.data.objects.remove(cover)
gear.shovel()
head.face(WORN["hat"], WORN["sweater"])
head.eyes()
head.strands()
keep_parts(OUT)
