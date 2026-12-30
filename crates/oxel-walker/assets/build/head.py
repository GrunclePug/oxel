"""The head of the library's figure: skin, eyes, brows, a beard of a few days and short hair.

Blender's axes, metres. The chin is at z = 1.56, the mouth at 1.605, the eyes at 1.675.
"""
import math

import bpy
import numpy as np
from mathutils import Vector

import export as X
from parts import *

WORN_HAT = []
SEED = np.random.default_rng(7)
HAIR = colour("#2e2119")


def bell(d, wide):
    return np.exp(-(np.asarray(d) / wide) ** 2)


def beard(p):
    """How dense the beard grows at each point, 0 to 1."""
    x, y, z = np.abs(p[:, 0]), p[:, 1], p[:, 2]
    # From the corner of the mouth up to the ear.
    line = np.interp(y, [-0.135, -0.100, -0.080, -0.066, -0.030], [1.614, 1.618, 1.640, 1.672, 1.690])
    # It ends before the ear, and goes on under it along the jaw.
    back = np.where(z > 1.622, -0.064, -0.012)
    cheek = ease_in((line - z) / 0.014 + 0.25) * ease_in((back - y) / 0.012)
    # Under the jaw down to the throat.
    neck = np.interp(y, [-0.10, -0.06, -0.03], [1.522, 1.535, 1.556])
    cheek = cheek * ease_in((z - neck) / 0.022)
    lip = ease_in((0.034 - x) / 0.006) * ease_in((z - 1.6115) / 0.003) * ease_in((1.6275 - z) / 0.004) * (y < -0.14)
    lip = lip * (1 - 0.55 * bell(x, 0.004))
    # Bare lips, and thin beside the tuft below them.
    mouth = ((x / 0.030) ** 2 + ((z - 1.6045) / 0.0088) ** 2 < 1) & (y < -0.12)
    cheek = np.where(mouth, 0, cheek)
    below = bell(z - 1.592, 0.006) * bell(x - 0.013, 0.006) * (y < -0.12)
    return np.clip(np.maximum(cheek * (1 - 0.6 * below), lip), 0, 1)


def hair(p):
    """Close-cropped hair with a little recession at the temples."""
    x, y, z = np.abs(p[:, 0]), p[:, 1], p[:, 2]
    nape = ease_in((y + 0.034) / 0.012) * ease_in((z - 1.592 - 0.06 * np.clip(x - 0.03, 0, 1)) / 0.016)
    side = ease_in((y + 0.092) / 0.012) * ease_in((z - 1.672) / 0.014) * (x > 0.055)
    burns = ease_in((0.012 - np.abs(y + 0.076)) / 0.006) * ease_in((z - 1.645) / 0.016) * (x > 0.055)
    line = np.interp(x, [0., 0.020, 0.047, 0.068], [1.737, 1.735, 1.747, 1.715])
    crown = ease_in((z - line) / 0.008)
    return np.maximum.reduce([nape, side, burns, crown])


def ears(o, p):
    """Points of the ears, which stand off from the skull."""
    return (np.abs(p[:, 0]) > 0.0755) & (np.abs(p[:, 1] + 0.045) < 0.022) & (p[:, 2] > 1.625) & (p[:, 2] < 1.70)


def jaw(p):
    """Widen the angle under each ear and carry the ridge forward to a squarer chin."""
    x, ahead, z = np.abs(p[:, 0]), -p[:, 1], p[:, 2]
    # The ridge climbs towards the ear. Leave the throat, ears and lips in place.
    height = np.interp(ahead, [0.044, 0.070, 0.128], [1.594, 1.583, 1.571])
    angle = bell(z - height, 0.024) * ease_in((x - 0.025) / 0.020) * ease_in((ahead - 0.022) / 0.034)
    angle *= 1 - ease_in((ahead - 0.080) / 0.048)
    chin = bell(z - 1.571, 0.018) * ease_in((ahead - 0.083) / 0.039) * (1 - ease_in((z - 1.582) / 0.012))
    p[:, 0] += np.sign(p[:, 0]) * (0.0105 * angle + 0.006 * chin * ease_in(x / 0.024))
    p[:, 1] -= 0.0048 * chin
    p[:, 2] -= 0.004 * angle + 0.002 * chin


def press(p, cloth, centre, gap, own):
    """Move points that would come through a cloth to `gap` under it, seen from inside."""
    for i in np.flatnonzero(own):
        c = np.array(centre(p[i]))
        d = p[i] - c
        far = np.linalg.norm(d)
        hit = cloth.ray_cast(Vector(c), Vector(d / far))[0]
        if hit is not None and far > (np.array(hit) - c) @ d / far - gap:
            p[i] = np.array(hit) - d / far * gap


def face(hat=None, sweater=None):
    WORN_HAT[:] = [hat] if hat else []
    o = O["body"]
    skin = o.vertex_groups["body"].index
    own = np.array([any(g.group == skin for g in v.groups) for v in o.data.vertices])
    p = X.positions(o)
    if hat:
        low = 1.462 + 0.35 * np.clip(p[:, 1] + 0.02, 0, 0.06)
        own &= (p[:, 2] > low) & (np.abs(p[:, 0]) < 0.185)
        own &= p[:, 2] < 1.747 - 0.37 * (p[:, 1] + 0.08)
    library(o, own, {"photo": "Jartur_mid_old_Slavic_Male_with_Genitals_and_Beard_lsdif_lighter"})
    o.name = "head"
    # Keep the entire skin. A shaded face under an ear can be exposed when the neck turns.
    p = X.positions(o)
    jaw(p)
    if hat:
        free = p.copy()
        press(p, tree(hat), lambda q: (0, -0.02, 1.69), 0.004, p[:, 2] > 1.625)
        press(p, tree(sweater), lambda q: (0, 0.35 * (1.56 - q[2]) - 0.035, q[2]), 0.0035, p[:, 2] < 1.585)
        p = free + smooth(p - free, edges_of(o), len(p), 3)
    move(o, p)
    X.apply(o, ("SUBSURF", {"levels": 1, "render_levels": 1}))
    p = X.positions(o)
    x, y, z = np.abs(p[:, 0]), p[:, 1], p[:, 2]
    front = y < -0.10
    nose = bell(x, 0.015) * bell(z - 1.637, 0.016) * (y < -0.14)
    cheeks = bell(x - 0.046, 0.020) * bell(z - 1.638, 0.020) * front
    ear = ears(o, p).astype(float)
    tired = bell(x - 0.030, 0.016) * bell(z - 1.6605, 0.0055) * front
    lids = bell(x - 0.030, 0.018) * bell(z - 1.684, 0.006) * front
    lips = bell(x, 0.021) * bell(z - 1.6045, 0.0065) * (y < -0.13)
    e, count = edges_of(o), len(p)
    ear = smooth(ear, e, count, 4)
    grows, short = smooth(beard(p) * (1 - ear), e, count, 1), smooth(hair(p) * (1 - ear), e, count, 1)
    red = np.clip(0.50 * nose + 0.42 * cheeks + 0.40 * ear + 0.12 * lids + 0.25 * lips, 0, 0.7)[:, None]
    tint = np.array([0.93, 0.80, 0.72]) * (1 + 0.05 * rough_noise(p, 28, 3))[:, None]
    tint = tint * (1 - red) + tint * np.array([1.04, 0.70, 0.64]) * red
    tint = tint * (1 - 0.32 * np.clip(tired, 0, 1)[:, None] * np.array([0.7, 1.0, 0.85]))
    # The skin between the hairs is in their shade.
    shade = np.clip(0.50 * grows + 0.62 * short, 0, 0.7)[:, None]
    tint = tint * (1 - shade * np.array([0.86, 0.96, 1.0]))
    oily = 0.10 * nose + 0.06 * bell(z - 1.715, 0.02) * front + 0.16 * lips
    paint(o, tint, 0.56 - oily + 0.10 * grows)
    # Where the photo has a seam or hair of its own, plain skin goes over it.
    plain = np.maximum(ease_in((1.560 + 0.20 * np.clip(y + 0.09, 0, 0.2) - z) / 0.02), 0.92 * ease_in((y + 0.03) / 0.03) * (1 - ear))
    if not hat:
        plain *= ease_in((z - 1.466) / 0.056)
    plain = np.maximum(plain, 0.75 * ease_in((z - 1.70) / 0.02))
    a = o.data.attributes.new("plain", "FLOAT", "POINT")
    a.data.foreach_set("value", np.clip(smooth(plain, e, count, 3), 0, 1).astype("f4"))
    for name, v in (("grows", grows), ("short", short)):
        o.data.attributes.new(name, "FLOAT", "POINT").data.foreach_set("value", v.astype("f4"))
    # Over this slope the head begins, which its owner does not see.
    part(o, kind="head", split=True, layer=1, budget=11300 if hat else 51500,
         size=1.0, detail="skin", pores=0.00020, relief=0.0005)
    return o


def eyes():
    """Round balls with a bulge over the iris, and a picture with fibres and veins."""
    side = 512
    y, x = np.mgrid[0:side, 0:side] / (side - 1) * 2 - 1
    r, a = np.hypot(x, y) * 90, np.arctan2(y, x)  # degrees from the middle of the pupil
    grain = SEED.normal(size=(24, 720))
    for _ in range(3):
        grain = (np.roll(grain, 1, 1) + 2 * grain + np.roll(grain, -1, 1)) / 3
    grain /= np.abs(grain).max()
    i = np.clip(r / 24 * 23, 0, 22.99)
    k = ((a / (2 * math.pi) + 0.5) * 719).astype(int)
    fibre = grain[i.astype(int), k] * (1 - i % 1) + grain[np.minimum(i.astype(int) + 1, 23), k] * (i % 1)
    inner, outer = colour("#7d5c33"), colour("#4d4a38")
    t = np.clip((r - 9) / 13, 0, 1)[..., None]
    iris = (inner * (1 - t) + outer * t) * (1 + 0.8 * fibre)[..., None]
    iris *= (1 - 0.75 * ease_in((r - 19.5) / 4.0))[..., None]
    pupil = ease_in((r - 7.6) / 1.4)[..., None]
    white = colour("#cfc5bc") * (1 - 0.35 * ease_in((r - 34) / 40))[..., None] * np.array([1, 0.93, 0.90]) ** (np.clip(r - 28, 0, 40) / 18)[..., None]
    vein = np.zeros((side, side))
    for _ in range(46):
        at, bend = SEED.uniform(-math.pi, math.pi), 0.0
        for far in np.arange(78, SEED.uniform(33, 60), -0.18):
            bend += SEED.normal() * 0.006
            at += bend * 0.06
            u, v = (0.5 + 0.5 * far / 90 * math.cos(at)) * (side - 1), (0.5 + 0.5 * far / 90 * math.sin(at)) * (side - 1)
            vein[int(v), int(u)] = max(vein[int(v), int(u)], 0.5 * (far - 30) / 48)
    vein = (vein + 0.5 * (np.roll(vein, 1, 0) + np.roll(vein, 1, 1)))[..., None].clip(0, 0.6)
    white = white * (1 - vein * np.array([0.10, 0.75, 0.75]))
    edge = ease_in((r - 22.8) / 2.2)[..., None]
    c = (iris * pupil + 0.004 * (1 - pupil)) * (1 - edge) + white * edge
    c = np.where(c <= 0.0031308, c * 12.92, 1.055 * np.maximum(c, 0) ** (1 / 2.4) - 0.055)
    image = bpy.data.images.new("eye", side, side)
    image.pixels.foreach_set(np.concatenate([np.clip(c, 0, 1), np.ones((side, side, 1))], 2).astype("f4").reshape(-1))
    image.pack()
    old = X.positions(O["eyes"])
    balls = []
    rings, around = 22, 36
    for s in (1, -1):
        q = old[old[:, 0] * s > 0]
        low, high = q.min(0), q.max(0)
        ball = 0.5 * (high[2] - low[2])
        middle = np.array([(low[0] + high[0]) / 2, low[1] + ball, (low[2] + high[2]) / 2])
        p, uv = [], []
        for i in range(rings):
            theta = math.radians(112) * (i / (rings - 1)) ** 1.15
            deg = math.degrees(theta)
            r = ball - 0.0004 + 0.0007 * math.cos(math.radians(min(deg / 25, 1) * 90))
            for k in range(around):
                f = 2 * math.pi * k / around
                p.append(middle + r * np.array([math.sin(theta) * math.cos(f), -math.cos(theta), math.sin(theta) * math.sin(f)]))
                uv.append((0.5 + 0.5 * min(deg, 89) / 90 * math.cos(f), 0.5 + 0.5 * min(deg, 89) / 90 * math.sin(f)))
        faces = [(i * around + k, i * around + (k + 1) % around, (i + 1) * around + (k + 1) % around, (i + 1) * around + k)
                 for i in range(1, rings - 1) for k in range(around)]
        faces += [tuple(range(around, 2 * around))[::-1]]
        o = make(f"ball{s}", p, [f[::-1] for f in faces], uv)
        b = bmesh.new()
        b.from_mesh(o.data)
        bmesh.ops.delete(b, geom=[v for v in b.verts if not v.link_faces], context="VERTS")
        bmesh.ops.triangulate(b, faces=[f for f in b.faces if len(f.verts) > 4])
        b.to_mesh(o.data)
        b.free()
        balls.append(o)
    bpy.data.objects.remove(O["eyes"])
    for o in balls:
        paint(o, np.ones(3), 0.045)
    o = X.join(balls, "eyes")
    o["photo"] = "eye"
    rigid(o, {"Head": 1.0})
    part(o, kind="head", layer=1, budget=2400, size=1.5, reuse=True)


def strands():
    """Every hair is a thin blade of three triangles. The colour is a point of the strip
    that `bake.py` leaves free, dark to light along u."""
    o = O["head"]
    p, n = X.positions(o), normals_of(o)
    w = X.weights(o)
    # Under the hat no hair is needed.
    bare = np.ones(len(p))
    if WORN_HAT:
        cloth = tree(WORN_HAT[0])
        bare = np.array([cloth.ray_cast(Vector(q + m * 0.001), Vector(m), 0.016)[0] is None for q, m in zip(p, n)], float)
    read = lambda name: np.array([d.value for d in o.data.attributes[name].data])
    o.data.calc_loop_triangles()
    tri = np.array([t.vertices[:] for t in o.data.loop_triangles])
    a, b, c = p[tri[:, 0]], p[tri[:, 1]], p[tri[:, 2]]
    area = 0.5 * np.linalg.norm(np.cross(b - a, c - a), axis=1)
    out = {k: [] for k in ("position", "normal", "uv", "weights")}

    def sow(count, share):
        chance = area * share[tri].mean(1)
        which = SEED.choice(len(tri), count, p=chance / chance.sum())
        u, v = SEED.random((2, count))
        flip = u + v > 1
        u[flip], v[flip] = 1 - u[flip], 1 - v[flip]
        k = np.stack([1 - u - v, u, v], 1)[..., None]
        root, up = (p[tri[which]] * k).sum(1), (n[tri[which]] * k).sum(1)
        return root, up / np.linalg.norm(up, axis=1, keepdims=True), (w[tri[which]] * k).sum(1), (share[tri[which]] * k[..., 0]).sum(1)

    def grow(root, up, weight, way, long, lean, wide, tone, wild=0.28):
        """From `root` at the angle `lean` over the skin towards `way`, then bent down to it."""
        count = len(root)
        way = way + SEED.normal(size=(count, 3)) * wild
        way = way - up * (way * up).sum(1, keepdims=True)
        way /= np.linalg.norm(way, axis=1, keepdims=True)
        lean = np.radians(lean + SEED.normal(size=count) * 7)[:, None]
        first = way * np.cos(lean) + up * np.sin(lean)
        later = way * np.cos(lean * 0.35) + up * np.sin(lean * 0.35)
        long = (long * SEED.uniform(0.7, 1.12, count))[:, None]
        mid, tip = root + first * long * 0.5, root + first * long * 0.5 + later * long * 0.5
        side = np.cross(first, up)
        side /= np.linalg.norm(side, axis=1, keepdims=True)
        # Blades turned every way, so that some of them face any eye.
        turn = SEED.uniform(-0.9, 0.9, count)[:, None]
        side = side * np.cos(turn) + np.cross(first, side) * np.sin(turn)
        half = wide / 2 * side
        root = root - up * 0.0006
        points = np.stack([root - half, root + half, mid - half * 0.8, mid + half * 0.8, tip], 1)
        # Lit as a round thread that lies on the skin.
        round_ = np.cross(side, first)
        round_ *= np.sign((round_ * up).sum(1, keepdims=True))
        lit = [up * 0.55 + round_ * 0.45 + side * s for s in (-0.55, 0.55, -0.55, 0.55, 0.0)]
        lit = np.stack([v / np.linalg.norm(v, axis=1, keepdims=True) for v in lit], 1)
        shade = np.clip(tone + SEED.normal(size=count) * 0.16, 0.02, 0.98)
        out["position"].append(points.reshape(-1, 3))
        out["normal"].append(lit.reshape(-1, 3))
        out["uv"].append(np.repeat(np.stack([shade, np.full(count, 0.5)], 1), 5, 0))
        out["weights"].append(np.repeat(weight, 5, 0))

    # The beard points down, forward under the chin and to the side on the lip.
    root, up, weight, share = sow(7600, read("grows"))
    x, y, z = root.T
    way = np.stack([0.25 * np.sign(x) * (np.abs(x) > 0.02), -0.25 - 0.5 * (z < 1.575), np.full(len(x), -1.0)], 1)
    lip = (z > 1.611) & (y < -0.14) & (np.abs(x) < 0.036)
    way[lip] = np.stack([0.75 * np.sign(x[lip]), 0 * x[lip], np.full(lip.sum(), -1.0)], 1)
    grow(root, up, weight, way, np.where(lip, 0.0075, 0.0100) * (0.55 + 0.45 * share), 34, 0.00027, 0.45)
    root, up, weight, share = sow(2200 if WORN_HAT else 4800, read("short") * bare)
    way = np.stack([0 * root[:, 0], np.where(root[:, 1] > -0.01, 0.35, 0.5), np.full(len(root), -1.0)], 1)
    grow(root, up, weight, way, 0.013 * (0.5 + 0.5 * share), 24, 0.00030, 0.30)
    # Brows along the line of the library's.
    line = X.positions(O["brows"])
    x, z = np.abs(line[:, 0]), line[:, 2]
    at = np.linspace(x.min() + 0.002, x.max() - 0.003, 14)
    middle = np.array([z[np.abs(x - v) < 0.004].mean() for v in at])
    bpy.data.objects.remove(O["brows"])
    x, y, z = np.abs(p[:, 0]), p[:, 1], p[:, 2]
    along = np.clip((x - at[0]) / (at[-1] - at[0]), 0, 1)
    thick = 0.0046 * (1 - 0.62 * along ** 1.6)
    share = np.clip(1.3 - np.abs(z - np.interp(x, at, middle)) / thick, 0, 1) * ease_in((x - at[0] + 0.004) / 0.005) * ease_in((at[-1] + 0.002 - x) / 0.006)
    root, up, weight, share = sow(1300, share * (y < -0.09) * (z > 1.6825))
    x = np.abs(root[:, 0])
    rise = np.interp(x, [at[0], at[4], at[-1]], [1.1, 0.30, -0.30])
    grow(root, up, weight, np.stack([np.sign(root[:, 0]), 0.35 + 0 * x, rise], 1), np.interp(x, [at[0], at[5], at[-1]], [0.0085, 0.0095, 0.006]), 14, 0.00024, 0.22, 0.14)

    # Find the rim of each upper lid from inside the eye opening, before the
    # eyeball goes in. Separate tapered hairs grow forward, then curl up.
    skin = tree(o)
    ahead = Vector((0, 1, 0))
    for side in (-1, 1):
        count = 96
        t = (np.arange(count) + SEED.uniform(0.08, 0.92, count)) / count
        root = []
        for x in side * (0.0215 + 0.0215 * t):
            low, high = 1.6725, 1.685
            for _ in range(8):
                z = 0.5 * (low + high)
                if skin.ray_cast(Vector((x, -0.19, z)), ahead, 0.057)[0] is None:
                    low = z
                else:
                    high = z
            at = (x, -0.19, high + SEED.uniform(0.00008, 0.00055))
            root.append(skin.ray_cast(Vector(at), ahead, 0.070)[0][:])
        weight = np.zeros((count, len(J)))
        weight[:, J["Head"]] = 1
        up = np.stack([side * (0.52 * t - 0.17), -np.ones(count), np.zeros(count)], 1)
        up /= np.linalg.norm(up, axis=1, keepdims=True)
        way = np.stack([side * (0.8 * t - 0.21), np.zeros(count), np.ones(count)], 1)
        length = 0.0027 + 0.0026 * np.sin(math.pi * t ** 1.25)
        grow(np.array(root), up, weight, way, length, 98, 0.000105, 0.28, 0.15)

    q = {k: np.concatenate(v) for k, v in out.items()}
    five = np.arange(len(q["position"])).reshape(-1, 5)
    faces = np.concatenate([five[:, [0, 1, 3]], five[:, [0, 3, 2]], five[:, [2, 3, 4]]])
    o = make("strands", q["position"], faces, q["uv"])
    a = o.data.attributes.new("lit", "FLOAT_VECTOR", "POINT")
    a.data.foreach_set("vector", q["normal"].astype("f4").reshape(-1))
    X.set_weights(o, q["weights"] / q["weights"].sum(1, keepdims=True))
    paint(o, HAIR, 0.5)
    part(o, kind="strand", layer=1, budget=len(faces))
