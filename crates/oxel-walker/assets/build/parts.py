"""Modelling helpers that the outfits share. Blender's axes, metres."""
import math

import bmesh
import bpy
import numpy as np
from mathutils import Vector, noise
from mathutils.bvhtree import BVHTree

import export as X

O = bpy.data.objects
J = {n: i for i, n in enumerate(X.NAMES)}


def colour(code):
    c = np.array([int(code[i:i + 2], 16) for i in (1, 3, 5)]) / 255
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def rough_noise(p, scale, seed=0.0):
    """Fractal noise at each point, about -1 to 1."""
    shift = Vector((seed, 2.3 * seed, -seed))
    return np.array([noise.fractal(Vector(q) * scale + shift, 1.0, 2.0, 4) for q in p])


def edges_of(o):
    e = np.empty(len(o.data.edges) * 2, int)
    o.data.edges.foreach_get("vertices", e)
    return e.reshape(-1, 2)


def normals_of(o):
    n = np.empty(len(o.data.vertices) * 3)
    o.data.vertices.foreach_get("normal", n)
    return n.reshape(-1, 3)


def move(o, p):
    o.data.vertices.foreach_set("co", np.asarray(p, float).reshape(-1))
    o.data.update()


def smooth(values, edges, count, times):
    degree = np.maximum(np.bincount(edges.reshape(-1), minlength=count), 1)
    if values.ndim > 1:
        degree = degree[:, None]
    for _ in range(times):
        total = np.zeros_like(values)
        np.add.at(total, edges[:, 0], values[edges[:, 1]])
        np.add.at(total, edges[:, 1], values[edges[:, 0]])
        values = 0.5 * values + 0.5 * total / degree
    return values


def trim(o, keep):
    b = bmesh.new()
    b.from_mesh(o.data)
    b.verts.ensure_lookup_table()
    bmesh.ops.delete(b, geom=[v for v in b.verts if not keep[v.index]], context="VERTS")
    b.to_mesh(o.data)
    b.free()


def corners(o, per_vertex):
    index = np.empty(len(o.data.loops), int)
    o.data.loops.foreach_get("vertex_index", index)
    return per_vertex[index]


def faces_to_corners(o, per_face):
    totals = np.empty(len(o.data.polygons), int)
    o.data.polygons.foreach_get("loop_total", totals)
    return np.repeat(per_face, totals, axis=0)


def paint(o, tint, rough, metal=0.0):
    """tint: one colour, or one for each point or corner. rough, metal: numbers or one for each point."""
    count, loops = len(o.data.vertices), len(o.data.loops)
    tint = np.asarray(tint, float)
    if tint.ndim == 1:
        tint = np.tile(tint, (loops, 1))
    elif len(tint) == count and count != loops:
        tint = corners(o, tint)
    for n in ("tint", "finish"):
        if n in o.data.attributes:
            o.data.attributes.remove(o.data.attributes[n])
    a = o.data.attributes.new("tint", "FLOAT_COLOR", "CORNER")
    a.data.foreach_set("color", np.concatenate([tint, np.ones((loops, 1))], 1).astype("f4").reshape(-1))
    f = np.zeros((count, 4), "f4")
    f[:, 1], f[:, 2], f[:, 3] = rough, metal, 1
    o.data.attributes.new("finish", "FLOAT_COLOR", "POINT").data.foreach_set("color", f.reshape(-1))


def make(name, p, faces, uv=None):
    m = bpy.data.meshes.new(name)
    m.from_pydata([tuple(q) for q in p], [], [tuple(int(i) for i in f) for f in faces])
    m.update()
    o = bpy.data.objects.new(name, m)
    bpy.context.scene.collection.objects.link(o)
    m.shade_smooth()
    layer = m.uv_layers.new(name="src")
    if uv is not None:
        layer.data.foreach_set("uv", corners(o, np.asarray(uv, float)).reshape(-1))
    return o


def tree(o):
    return BVHTree.FromObject(o, bpy.context.evaluated_depsgraph_get())


def follow(o, source, times=0):
    """Weights of the nearest point of another object."""
    w, t = X.weights(source), tree(source)
    p = X.positions(o)
    tri = [list(f.vertices) for f in source.data.polygons]
    out = np.zeros((len(p), len(X.NAMES)))
    for i, q in enumerate(p):
        at, _, face, _ = t.find_nearest(Vector(q))
        near = tri[face]
        d = np.array([1 / (1e-4 + (source.data.vertices[k].co - at).length) for k in near])
        out[i] = (w[near] * d[:, None]).sum(0) / d.sum()
    if times:
        out = smooth(out, edges_of(o), len(p), times)
    X.set_weights(o, out)


def ribbon(name, points, normals, width, thick, cols=9, sink=0.002):
    """A band along points. `width` may vary. It bulges over its middle."""
    points, normals = np.asarray(points, float), np.asarray(normals, float)
    n = len(points)
    if len(normals) != n:
        t = np.linspace(0, 1, n)
        normals = np.stack([np.interp(t, np.linspace(0, 1, len(normals)), normals[:, k]) for k in range(3)], 1)
    width = np.broadcast_to(np.asarray(width, float), n)
    along = np.gradient(points, axis=0)
    along /= np.linalg.norm(along, axis=1, keepdims=True)
    normals = normals - along * (normals * along).sum(1, keepdims=True)
    normals /= np.linalg.norm(normals, axis=1, keepdims=True)
    side = np.cross(along, normals)
    section = []
    for k in range(cols):
        x = 2 * k / (cols - 1) - 1
        section.append((x, 1 - abs(x) ** 8 * 0.35))
    section = [(-1.0, 0.0)] + section + [(1.0, 0.0)]
    m = len(section)
    p = np.stack([points + side * (0.5 * width * x)[:, None] + normals * (h * (thick + sink) - sink) for x, h in section], 1)
    faces = [(i * m + k, i * m + k + 1, (i + 1) * m + k + 1, (i + 1) * m + k) for i in range(n - 1) for k in range(m - 1)]
    faces += [tuple(range(m))[::-1], tuple((n - 1) * m + k for k in range(m))]
    return make(name, p.reshape(-1, 3), faces)


def on(t, start, direction, lift=0.0):
    hit, normal, _, _ = t.ray_cast(Vector(start), Vector(direction).normalized())
    if hit is None:
        raise SystemExit(f"nothing at {start} towards {direction}")
    if normal.dot(Vector(direction)) > 0:
        normal = -normal
    return np.array(hit) + np.array(normal) * lift, np.array(normal)


def resample(points, count):
    """Points at equal distances on a smooth curve."""
    points = np.asarray(points, float)
    s = np.concatenate([[0], np.cumsum(np.linalg.norm(np.diff(points, axis=0), axis=1))])
    t = np.linspace(0, s[-1], count)
    out = np.stack([np.interp(t, s, points[:, k]) for k in range(points.shape[1])], 1)
    for _ in range(max(2, count // 10)):
        out[1:-1] = 0.5 * out[1:-1] + 0.25 * (out[:-2] + out[2:])
    return out


def pillow(name, centre, half, power=5.0, cuts=20):
    """A box with round edges."""
    b = bmesh.new()
    bmesh.ops.create_cube(b, size=2)
    bmesh.ops.subdivide_edges(b, edges=b.edges[:], cuts=cuts, use_grid_fill=True)
    p = np.array([v.co[:] for v in b.verts])
    b.verts.ensure_lookup_table()
    b.verts.index_update()
    faces = [[v.index for v in f.verts] for f in b.faces]
    b.free()
    # Even spacing on the round shape.
    p = np.tan(p * math.pi / 4.6) / math.tan(math.pi / 4.6)
    p /= ((np.abs(p) ** power).sum(1) ** (1 / power))[:, None]
    return make(name, p * np.array(half) + np.array(centre), faces)


def rigid(o, shares):
    w = np.zeros((len(o.data.vertices), len(X.NAMES)))
    z = X.positions(o)[:, 2]
    for n, s in shares.items():
        w[:, J[n]] = s(z) if callable(s) else s
    X.set_weights(o, w)


def unfold(o):
    """Texture coordinates for a part that has none."""
    bpy.ops.object.select_all(action="DESELECT")
    o.select_set(True)
    bpy.context.view_layer.objects.active = o
    o.data.uv_layers.active = o.data.uv_layers["src"]
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.smart_project(angle_limit=math.radians(60), island_margin=0.01)
    bpy.ops.object.mode_set(mode="OBJECT")


def turned(name, profile, around=20):
    """profile: (height, radius, shift along Y)."""
    q = [(r * math.cos(2 * math.pi * k / around), y + r * math.sin(2 * math.pi * k / around), z)
         for z, r, y in profile for k in range(around)]
    rows = len(profile)
    faces = [(i * around + k, i * around + (k + 1) % around, (i + 1) * around + (k + 1) % around, (i + 1) * around + k)
             for i in range(rows - 1) for k in range(around)]
    faces += [tuple(range(around))[::-1], tuple((rows - 1) * around + k for k in range(around))]
    return make(name, q, faces)


def library(o, keep, images):
    trim(o, keep)
    o.data.uv_layers[0].name = "src"
    while len(o.data.uv_layers) > 1:
        o.data.uv_layers.remove(o.data.uv_layers[1])
    for key, end in images.items():
        found = [i for i in bpy.data.images if i.name.split(".")[0].lower() == end.lower()]
        if not found:
            raise SystemExit(f"no image {end} in {[i.name for i in bpy.data.images]}")
        o[key] = found[0].name
    return o


def ease_in(t):
    t = np.clip(t, 0, 1)
    return t * t * (3 - 2 * t)


parts = []


def part(o, **notes):
    for k, v in notes.items():
        o[k] = v
    parts.append(o)
    return o


def keep_parts(path):
    """Only the parts stay, in the collection "Fine"."""
    fine = bpy.data.collections.new("Fine")
    bpy.context.scene.collection.children.link(fine)
    helpers = {o["fine"] for o in parts if "fine" in o}
    for o in list(bpy.data.objects):
        if o in parts or o.name in helpers:
            for c in list(o.users_collection):
                c.objects.unlink(o)
            fine.objects.link(o)
            if o.name in helpers:
                continue
            bare = int((X.weights(o).sum(1) < 0.5).sum())
            if o["kind"] != "shovel" and bare:
                raise SystemExit(f"{bare} points of {o.name} follow no bone")
        elif o.type == "MESH":
            bpy.data.objects.remove(o)
    for i in bpy.data.images:
        i.use_fake_user = True
    for o in parts:
        print(f"{o.name:14} {X.triangles(o):7} triangles")
    bpy.ops.wm.save_as_mainfile(filepath=path, compress=True)


__all__ = [n for n in dir() if not n.startswith("_")]
