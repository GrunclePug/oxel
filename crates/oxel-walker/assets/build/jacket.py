"""A shell jacket cut from the body and draped by a cloth simulation.

    blender -b body.blend --python jacket.py -- <out.blend>

Makes the object "jacket" (fine, draped) with an integer face attribute
"panel" that says which piece of cloth a face belongs to.
"""
import os
import sys
import time

import bmesh
import bpy
import numpy as np
from mathutils import Vector
from mathutils.bvhtree import BVHTree

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import export as X

OUT = sys.argv[sys.argv.index("--") + 1]
HEM, CUFF = 0.855, 1.09
FRONT_L, FRONT_R, BACK, SLEEVE_L, SLEEVE_R, NECK = range(6)
FRAMES = 50


def trim(o, keep):
    b = bmesh.new()
    b.from_mesh(o.data)
    b.verts.ensure_lookup_table()
    bmesh.ops.delete(b, geom=[v for v in b.verts if not keep[v.index]], context="VERTS")
    b.to_mesh(o.data)
    b.free()


def smooth(values, edges, count, times, fixed=None):
    """Average over neighbours along the edges."""
    degree = np.bincount(edges.reshape(-1), minlength=count)
    for _ in range(times):
        total = np.zeros_like(values)
        np.add.at(total, edges[:, 0], values[edges[:, 1]])
        np.add.at(total, edges[:, 1], values[edges[:, 0]])
        new = 0.5 * values + 0.5 * total / np.maximum(degree, 1).reshape(-1, *[1] * (values.ndim - 1))
        values = new if fixed is None else np.where(fixed.reshape(-1, *[1] * (values.ndim - 1)), values, new)
    return values


def edges_of(o):
    e = np.empty(len(o.data.edges) * 2, int)
    o.data.edges.foreach_get("vertices", e)
    return e.reshape(-1, 2)


def normals_of(o):
    n = np.empty(len(o.data.vertices) * 3)
    o.data.vertices.foreach_get("normal", n)
    return n.reshape(-1, 3)


def set_positions(o, p):
    o.data.vertices.foreach_set("co", p.reshape(-1))
    o.data.update()


body = bpy.data.objects["body"]
skin = body.vertex_groups["body"].index
trim(body, np.array([any(g.group == skin for g in v.groups) for v in body.data.vertices]))

cloth = X.copy(body, "jacket")
cloth.data.materials.clear()
p, w = X.positions(cloth), X.weights(cloth)
J = {n: i for i, n in enumerate(X.NAMES)}
bone = {b.name: np.array(b.head_local) for b in bpy.data.objects["Bones"].data.bones}


def share(w, s):
    return w[:, J["UpperArm" + s]] + w[:, J["Forearm" + s]] + w[:, J["Hand" + s]] + w[:, X.FINGERS[s]].sum(1)


def along_forearm(p, s):
    a, b = bone["Forearm" + s], bone["Hand" + s]
    return (p - a) @ (b - a) / ((b - a) @ (b - a))


def cut(plane_at, plane_out, only):
    """Cut the faces whose points `only` names, and drop what lies outside."""
    b = bmesh.new()
    b.from_mesh(cloth.data)
    b.verts.ensure_lookup_table()
    faces = [f for f in b.faces if all(only[v.index] for v in f.verts)]
    parts = set(faces) | {e for f in faces for e in f.edges} | {v for f in faces for v in f.verts}
    bmesh.ops.bisect_plane(b, geom=list(parts), dist=1e-5, plane_co=Vector(plane_at), plane_no=Vector(plane_out), clear_outer=True)
    b.to_mesh(cloth.data)
    b.free()


# Cut off the hands, the head and the legs.
trim(cloth, (w[:, X.FINGERS["L"] + X.FINGERS["R"]].sum(1) < 0.3) & (w[:, J["Head"]] < 0.7))
for s in "LR":
    p, w = X.positions(cloth), X.weights(cloth)
    a, b = bone["Forearm" + s], bone["Hand" + s]
    cut(a + (b - a) * 0.95, b - a, share(w, s) > 0.5)
p, w = X.positions(cloth), X.weights(cloth)
cut((0, 0, HEM + 0.09), (0, 0, -1), share(w, "L") + share(w, "R") < 0.5)
p, w = X.positions(cloth), X.weights(cloth)
cut((0, 0.0, 1.534), (0, -0.42, 1), (np.abs(p[:, 0]) < 0.14) & (p[:, 2] > 1.42))
uses = np.zeros(len(cloth.data.vertices), int)
for f in cloth.data.polygons:
    uses[list(f.vertices)] += 1
trim(cloth, uses > 0)
print("cut", len(cloth.data.vertices))


def border_of(o):
    uses = {}
    for f in o.data.polygons:
        for k in f.edge_keys:
            uses[k] = uses.get(k, 0) + 1
    out = np.zeros(len(o.data.vertices), bool)
    for (a, b), n in uses.items():
        if n == 1:
            out[[a, b]] = True
    return out


# Forget muscles and chest, keep the build. A jacket falls straight from the
# chest and the shoulder blades.
p, w = X.positions(cloth), X.weights(cloth)
e, border, count = edges_of(cloth), border_of(cloth), len(p)
arms = (share(w, "L") + share(w, "R")).clip(0, 1)
throat = np.clip((p[:, 2] - 1.45) / 0.05, 0, 1) * (np.abs(p[:, 0]) < 0.13)
# The body has dense rings of points where a jacket has nothing. One flat face
# takes the place of each, and the points around spread evenly.
def crowded(p, w, e):
    size = np.zeros(len(p))
    np.add.at(size, e.reshape(-1), np.repeat(np.linalg.norm(p[e[:, 0]] - p[e[:, 1]], axis=1), 2))
    size /= np.maximum(np.bincount(e.reshape(-1), minlength=len(p)), 1)
    front = (w < 0.3) & (p[:, 2] < 1.42) & (p[:, 2] > 1.15)
    return (size < 0.62 * np.median(size[w < 0.3])) & front


dense = crowded(p, arms, e) & ~border
b = bmesh.new()
b.from_mesh(cloth.data)
b.verts.ensure_lookup_table()
bmesh.ops.dissolve_verts(b, verts=[b.verts[int(i)] for i in np.flatnonzero(dense)])
bmesh.ops.triangulate(b, faces=[f for f in b.faces if len(f.verts) > 4])
bmesh.ops.join_triangles(b, faces=[f for f in b.faces if len(f.verts) == 3], angle_face_threshold=3, angle_shape_threshold=3)
b.to_mesh(cloth.data)
b.free()
print("dissolved", int(dense.sum()), "of", count)
p, w = X.positions(cloth), X.weights(cloth)
e, border, count = edges_of(cloth), border_of(cloth), len(p)
arms = (share(w, "L") + share(w, "R")).clip(0, 1)
throat = np.clip((p[:, 2] - 1.45) / 0.05, 0, 1) * (np.abs(p[:, 0]) < 0.13)
dense = crowded(p, arms, e) & ~border
dense = smooth(dense.astype(float), e, count, 4) > 0.002
p = smooth(p, e, count, 1500, border | ~dense)
p = smooth(p, e, count, 14, border)
set_positions(cloth, p)
n = normals_of(cloth)
ease = 0.036 * (1 - arms) + 0.029 * arms
ease = ease * (1 - throat) + 0.013 * throat
for s in "LR":
    t = along_forearm(p, s)
    ease = np.where(share(w, s) > 0.5, ease - 0.012 * np.clip((t - 0.7) / 0.3, 0, 1), ease)
# Less on top of the shoulders, where it hangs.
ease = ease * (1 - 0.5 * np.clip(n[:, 2], 0, 1))
p = p + n * smooth(ease, e, count, 8)[:, None]
trunk = arms < 0.4
middle = np.array([0, 0.015])
angle = np.arctan2(p[:, 0], p[:, 1] - middle[1])
r = np.hypot(p[:, 0], p[:, 1] - middle[1])
bins = np.linspace(-np.pi, np.pi, 49)
which = np.clip(np.digitize(angle, bins) - 1, 0, 47)
widest = np.zeros(48)
band = trunk & (p[:, 2] > 1.18) & (p[:, 2] < 1.30)
for k in range(48):
    widest[k] = r[band & (which == k)].max() if (band & (which == k)).any() else 0
widest = np.array([max(widest[k], 0.5 * (widest[k - 1] + widest[(k + 1) % 48])) for k in range(48)])
fall = np.interp(angle, 0.5 * (bins[1:] + bins[:-1]), widest, period=2 * np.pi)
want = np.maximum(r, fall * 0.955)
share_ = trunk * np.clip((1.30 - p[:, 2]) / 0.12, 0, 1)
r2 = r + (want - r) * share_
p[:, 0] *= r2 / r
p[:, 1] = middle[1] + (p[:, 1] - middle[1]) * r2 / r
p = smooth(p, e, count, 6, border)
p[border & trunk & (p[:, 2] < 1.1), 2] = HEM + 0.09
set_positions(cloth, p)

# Longer below, a collar that stands above, both drawn on from the cut edges.
b = bmesh.new()
b.from_mesh(cloth.data)
mark = b.faces.layers.int.new("drawn")


def draw(select, moves, value):
    ring = [q for q in b.edges if q.is_boundary and all(select(v.co) for v in q.verts)]
    for step in moves:
        made = bmesh.ops.extrude_edge_only(b, edges=ring)["geom"]
        for v in made:
            if isinstance(v, bmesh.types.BMVert):
                v.co += Vector(step(v.co))
        for f in made:
            if isinstance(f, bmesh.types.BMFace):
                f[mark] = value
        ring = [q for q in made if isinstance(q, bmesh.types.BMEdge) and q.is_boundary]
draw(lambda c: c.z < HEM + 0.10 and abs(c.x) < 0.24, [lambda c: (0, 0, -0.018)] * 5, 0)
flare = lambda c: (c.x * 0.03, (c.y - 0.0) * 0.03 - 0.002, 0.0135)
draw(lambda c: c.z > 1.49 and abs(c.x) < 0.11, [flare] * 4, 1)
for s, x in (("L", 1), ("R", -1)):
    d = bone["Hand" + s] - bone["Forearm" + s]
    draw(lambda c: c.z < 1.05 and c.x * x > 0.22, [lambda c: d * (CUFF - 0.95) / 4] * 4, 0)
bmesh.ops.recalc_face_normals(b, faces=b.faces[:])
b.to_mesh(cloth.data)
b.free()
drawn = np.empty(len(cloth.data.polygons), "i4")
cloth.data.attributes["drawn"].data.foreach_get("value", drawn)
cloth.data.attributes.remove(cloth.data.attributes["drawn"])
p, w = X.positions(cloth), X.weights(cloth)
arms = (share(w, "L") + share(w, "R")).clip(0, 1)

# Which piece of cloth is a face?
centre = np.array([f.center[:] for f in cloth.data.polygons])
face_arm = np.array([np.mean(arms[list(f.vertices)]) for f in cloth.data.polygons])
panel = np.where(centre[:, 1] < 0.004 + 0.12 * (centre[:, 2] - 1.42).clip(-0.1, 0.1), np.where(centre[:, 0] > 0, FRONT_L, FRONT_R), BACK)
panel = np.where(face_arm > 0.5, np.where(centre[:, 0] > 0, SLEEVE_L, SLEEVE_R), panel)
panel = np.where(drawn == 1, NECK, panel)
layer = cloth.data.attributes.new("panel", "INT", "FACE")
layer.data.foreach_set("value", panel.astype("i4"))

# Cut along the pieces, down the front and along the inside of the sleeves.
round_arm = np.zeros(len(centre))
for s, x in (("L", 1), ("R", -1)):
    a, b, c = bone["UpperArm" + s], bone["Forearm" + s], bone["Hand" + s]
    sleeve = panel == (SLEEVE_L if s == "L" else SLEEVE_R)
    z = centre[:, 2]
    upper, lower = a + (b - a) * ((a[2] - z) / (a[2] - b[2]))[:, None], b + (c - b) * ((b[2] - z) / (b[2] - c[2]))[:, None]
    middle = np.where((z > b[2])[:, None], upper, lower)
    d = centre - middle
    round_arm = np.where(sleeve, np.arctan2(d[:, 1], d[:, 0] * x), round_arm)
b = bmesh.new()
b.from_mesh(cloth.data)
b.faces.ensure_lookup_table()
for edge in b.edges:
    if len(edge.link_faces) != 2:
        continue
    f, g = (q.index for q in edge.link_faces)
    cut = panel[f] != panel[g]
    if panel[f] == panel[g] and panel[f] in (SLEEVE_L, SLEEVE_R):
        cut = abs(round_arm[f] - round_arm[g]) > 3
    u, v = (q.co for q in edge.verts)
    if abs(u.x) < 1e-4 and abs(v.x) < 1e-4 and u.y < 0:
        cut = True
    edge.seam = bool(cut)
b.to_mesh(cloth.data)
b.free()
X.apply(cloth, ("SUBSURF", {"levels": 1, "render_levels": 1}))
cloth.data.shade_smooth()

# Drape it over the body and the trousers. The hem and the cuffs are pushed up
# meanwhile, which lays the cloth in folds.
p, w = X.positions(cloth), X.weights(cloth)
count = len(p)
arms = (share(w, "L") + share(w, "R")).clip(0, 1)
rng = np.random.default_rng(9)
p = p + normals_of(cloth) * smooth(rng.normal(0, 0.03, count), edges_of(cloth), count, 12)[:, None] * 0.5
set_positions(cloth, p)
hold = np.clip((p[:, 2] - 1.525) / 0.015, 0, 1) * (arms < 0.3)
hold = np.maximum(hold, 0.9 * np.clip((HEM + 0.016 - p[:, 2]) / 0.01, 0, 1) * (arms < 0.3))
end = p.copy()
low = (p[:, 2] < HEM + 0.03) & (arms < 0.3)
end[low, 2] += 0.030
end[low, :2] = [0, 0.015] + (end[low, :2] - [0, 0.015]) * 0.955
for s, x in (("L", 1), ("R", -1)):
    a, b = bone["Forearm" + s], bone["Hand" + s]
    t = along_forearm(p, s)
    own = (share(w, s) > 0.5) & (p[:, 0] * x > 0)
    grip = own * np.clip((t - CUFF + 0.09) / 0.03, 0, 1)
    hold = np.maximum(hold, grip)
    axis = a + (b - a) * t[:, None]
    end = np.where(own[:, None], axis + (end - axis) * (1 - 0.10 * grip[:, None]) + (a - b) * 0.11 * grip[:, None], end)
cloth.shape_key_add(name="Basis")
key = cloth.shape_key_add(name="pushed")
key.data.foreach_set("co", end.reshape(-1))
key.value = 0
key.keyframe_insert("value", frame=1)
key.value = 1
key.keyframe_insert("value", frame=int(FRAMES * 0.6))
group = cloth.vertex_groups.new(name="hold")
for i in np.flatnonzero(hold > 0.01):
    group.add([int(i)], float(hold[i]), "REPLACE")

for o in (body, bpy.data.objects["trousers"]):
    c = X.copy(o, "stop-" + o.name)
    if o is body:
        trim(c, (X.positions(c)[:, 2] > 0.6) & (X.weights(c)[:, J["Head"]] < 0.9))
        q = smooth(X.positions(c), edges_of(c), len(c.data.vertices), 14)
        set_positions(c, q)
        set_positions(c, q + normals_of(c) * 0.009)
    c.modifiers.new("Collision", "COLLISION")
    c.collision.thickness_outer = 0.004
    c.collision.cloth_friction = 12
scene = bpy.context.scene


def drape(bending, growth, frames):
    m = cloth.modifiers.new("Cloth", "CLOTH")
    s = m.settings
    s.quality = 6
    s.mass = 0.25
    s.air_damping = 2
    s.tension_stiffness = s.compression_stiffness = 18
    s.shear_stiffness = 9
    s.bending_stiffness = bending
    s.tension_damping = s.compression_damping = 8
    s.bending_damping = 0.8
    s.vertex_group_mass = "hold"
    s.pin_stiffness = 1
    s.shrink_min = -growth
    m.collision_settings.distance_min = 0.004
    m.collision_settings.collision_quality = 2
    m.collision_settings.use_self_collision = False
    m.point_cache.frame_start, m.point_cache.frame_end = 1, frames
    scene.frame_start, scene.frame_end = 1, frames
    started = time.time()
    for f in range(1, frames + 1):
        scene.frame_set(f)
    p = X.positions(cloth)
    q = np.empty(len(p) * 3)
    cloth.evaluated_get(bpy.context.evaluated_depsgraph_get()).data.vertices.foreach_get("co", q)
    q = q.reshape(-1, 3)
    print("draped", len(p), "points in", round(time.time() - started), "s, moved at most", round(float(np.abs(q - p).max()), 3))
    cloth.modifiers.clear()
    if cloth.data.shape_keys:
        cloth.shape_key_clear()
    set_positions(cloth, q)
    scene.frame_set(1)


# The large folds on a coarse cloth, then the small ones on a fine cloth.
drape(0.35, 0.05, FRAMES)
X.apply(cloth, ("SUBSURF", {"levels": 1, "render_levels": 1}))
drape(0.06, 0.035, 16)
p, e, border = X.positions(cloth), edges_of(cloth), border_of(cloth)
count = len(p)
p = smooth(p, e, count, 1)
set_positions(cloth, p)


def sew(out, only, back, length, narrow):
    """Cut `back` metres off behind an open edge that lies across `out`, where
    the cloth is not crumpled, and sew a smooth band of `length` on."""
    out = np.array(out)
    rim = border_of(cloth) & only
    level = float(np.median(X.positions(cloth)[rim] @ out)) - back
    b = bmesh.new()
    b.from_mesh(cloth.data)
    b.verts.ensure_lookup_table()
    piece = b.faces.layers.int.get("panel")
    faces = [f for f in b.faces if all(only[v.index] for v in f.verts)]
    around = set(faces) | {e for f in faces for e in f.edges} | {v for f in faces for v in f.verts}
    bmesh.ops.bisect_plane(b, geom=list(around), dist=1e-3, plane_co=Vector(out * level), plane_no=Vector(out), clear_outer=True)
    on_plane = lambda v: abs(np.array(v.co) @ out - level) < 2e-3
    ring = [e for e in b.edges if e.is_boundary and all(on_plane(v) for v in e.verts)]
    # Scraps of folds that the cut has left hang on nothing.
    loops, left = [], set(ring)
    while left:
        loop, stack = set(), [left.pop()]
        while stack:
            e = stack.pop()
            loop.add(e)
            for v in e.verts:
                for k in v.link_edges:
                    if k in left:
                        left.discard(k)
                        stack.append(k)
        loops.append(loop)
    ring = list(max(loops, key=len))
    points = {v for e in ring for v in e.verts}
    for _ in range(12):
        new = {}
        for v in points:
            others = [e.other_vert(v).co for e in ring if v in e.verts]
            new[v] = v.co * 0.5 + sum(others, Vector()) * (0.5 / len(others))
        for v, co in new.items():
            v.co = co
    centre = sum((v.co for v in points), Vector()) / len(points)
    rows = max(3, round(length / 0.006))
    for row in range(rows):
        seams = {v for v in points if any(e.seam for e in v.link_edges)}
        pieces = {frozenset(e.verts): e.link_faces[0][piece] for e in ring}
        step = Vector(out * (length / rows))
        made = {}
        for v in points:
            q = b.verts.new(v.co, v)
            q.co = centre + (v.co - centre) * (1 - narrow / rows) + step
            made[v] = q
        centre = centre + step
        next_ring = []
        for e in ring:
            u, v = e.verts
            loop = e.link_loops[0]
            if loop.vert is not u:
                u, v = v, u
            f = b.faces.new((v, u, made[u], made[v]))
            f[piece] = pieces[frozenset((u, v))]
            f.smooth = True
            next_ring.append(b.edges.get((made[u], made[v])))
        for v in seams:
            b.edges.get((v, made[v])).seam = True
        ring, points = next_ring, set(made.values())
    loose = [v for v in b.verts if not v.link_faces]
    bmesh.ops.delete(b, geom=loose, context="VERTS")
    # The largest whole piece is the jacket.
    b.verts.ensure_lookup_table()
    seen, best = set(), []
    for v in b.verts:
        if v in seen:
            continue
        group, stack = [], [v]
        seen.add(v)
        while stack:
            q = stack.pop()
            group.append(q)
            for e in q.link_edges:
                k = e.other_vert(q)
                if k not in seen:
                    seen.add(k)
                    stack.append(k)
        best = max(best, group, key=len)
    keep = set(best)
    bmesh.ops.delete(b, geom=[v for v in b.verts if v not in keep], context="VERTS")
    b.normal_update()
    b.to_mesh(cloth.data)
    b.free()
    print("sewn at", round(level, 3), "on", len(points), "points")


def region(s):
    p, w = X.positions(cloth), X.weights(cloth)
    if s is None:
        return (p[:, 2] < 1.1) & (share(w, "L") + share(w, "R") < 0.4)
    return (p[:, 2] < 1.1) & (share(w, s) > 0.6) & (p[:, 0] * (1 if s == "L" else -1) > 0)


sew((0, 0, -1), region(None), 0.045, 0.052, 0.012)
for s in "LR":
    d = bone["Hand" + s] - bone["Forearm" + s]
    sew(d / np.linalg.norm(d), region(s), 0.045, 0.050, 0.10)
p, w, e = X.positions(cloth), X.weights(cloth), edges_of(cloth)
count = len(p)
# Outside the trousers everywhere.
legs = BVHTree.FromObject(bpy.data.objects["trousers"], bpy.context.evaluated_depsgraph_get())
push = np.zeros((count, 3))
for i in np.flatnonzero((p[:, 2] < 1.02) & (share(w, "L") + share(w, "R") < 0.3)):
    at, m, _, _ = legs.find_nearest(Vector(p[i]))
    m = Vector((m.x, m.y, 0)).normalized()
    deep = 0.009 - (Vector(p[i]) - at).dot(m)
    if deep > 0:
        push[i] = np.array(m) * deep
p = p + smooth(push, e, count, 3)
set_positions(cloth, p)
cloth.vertex_groups.remove(cloth.vertex_groups["hold"])
for o in list(bpy.data.objects):
    if o.name.startswith("stop-"):
        bpy.data.objects.remove(o)
while cloth.data.uv_layers:
    cloth.data.uv_layers.remove(cloth.data.uv_layers[0])
cloth.data.uv_layers.new(name="UVMap")
bpy.ops.object.select_all(action="DESELECT")
cloth.select_set(True)
bpy.context.view_layer.objects.active = cloth
bpy.ops.object.mode_set(mode="EDIT")
bpy.ops.mesh.select_all(action="SELECT")
bpy.ops.uv.unwrap(method="ANGLE_BASED", margin=0.01)
bpy.ops.object.mode_set(mode="OBJECT")
bpy.ops.wm.save_as_mainfile(filepath=OUT, compress=True)
