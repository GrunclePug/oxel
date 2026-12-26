"""Shared by the stages: Blender meshes to the arrays that `glb.py` writes."""
import bpy
import numpy as np
from mathutils import Vector
from mathutils.bvhtree import BVHTree
from mathutils.interpolate import poly_3d_calc

import glb

NAMES = ["Pelvis", "Spine", "Chest", "Neck", "Head", "ClavicleL", "ClavicleR", "UpperArmL", "UpperArmR", "ForearmL",
         "ForearmR", "HandL", "HandR", "ThighL", "ThighR", "ShinL", "ShinR", "FootL", "FootR",
         "ToesL", "ToesR"]
NAMES += [f"{finger}{k}{side}" for finger in ("Thumb", "Index", "Middle", "Ring", "Little") for k in (1, 2, 3)
          for side in "LR"]
# The columns of all fingers of a hand.
FINGERS = {side: [i for i, n in enumerate(NAMES) if n[-2:] in ("1" + side, "2" + side, "3" + side)] for side in "LR"}
# From Blender's axes to the engine's: left, up, forward.
AXES = np.array([[1, 0, 0], [0, 0, 1], [0, -1, 0]], float)


def positions(o):
    co = np.empty(len(o.data.vertices) * 3)
    o.data.vertices.foreach_get("co", co)
    return co.reshape(-1, 3)


def weights(o):
    """One row for each vertex, one column for each joint."""
    column = {o.vertex_groups[n].index: i for i, n in enumerate(NAMES) if n in o.vertex_groups}
    w = np.zeros((len(o.data.vertices), len(NAMES)))
    for v in o.data.vertices:
        for g in v.groups:
            if g.group in column:
                w[v.index, column[g.group]] = g.weight
    return w / np.maximum(w.sum(1, keepdims=True), 1e-9)


def set_weights(o, w):
    for n in NAMES:
        if n in o.vertex_groups:
            o.vertex_groups.remove(o.vertex_groups[n])
    for j, n in enumerate(NAMES):
        g = o.vertex_groups.new(name=n)
        for i in np.flatnonzero(w[:, j] > 1e-4):
            g.add([int(i)], float(w[i, j]), "REPLACE")


def four(w):
    """The four strongest joints of each point and their shares."""
    top = np.argsort(-w, 1, kind="stable")[:, :4]
    value = np.take_along_axis(w, top, 1)
    top[value == 0] = 0
    return top, value / np.maximum(value.sum(1, keepdims=True), 1e-9)


def along(o, name, tile):
    """Texture coordinates of the weave: one for each `tile` metres of cloth. Each island starts in the first tile."""
    m = o.data
    loops = np.empty(len(m.loops), int)
    m.loops.foreach_get("vertex_index", loops)
    st = np.empty(len(m.loops) * 2)
    m.uv_layers[name].data.foreach_get("uv", st)
    st, p = st.reshape(-1, 2), positions(o)[loops]
    here, there = np.concatenate([[f.loop_indices[0], f.loop_indices[1]] for f in m.polygons]).reshape(-1, 2).T
    far, wide = np.linalg.norm(p[here] - p[there], axis=1), np.linalg.norm(st[here] - st[there], axis=1)
    wound, st = st, st * np.median(far[wide > 1e-7] / wide[wide > 1e-7]) / tile
    piece = np.repeat(islands(m, wound), [f.loop_total for f in m.polygons])
    low = np.full((piece.max() + 1, 2), np.inf)
    np.minimum.at(low, piece, st)
    return st - np.floor(low[piece])


def arrays(o, uv="Final", material=0, kind="body", weave=0, lines="Final", tile=1.0):
    """Corners with equal position, normal, tangent and uv become one point."""
    m = o.data
    m.uv_layers.active = m.uv_layers[uv]
    m.calc_tangents(uvmap=uv)
    m.calc_loop_triangles()
    n = len(m.loops)
    get = lambda source, name, width, kind=float: _get(source, name, n * width, kind).reshape(-1, width)
    vertex = get(m.loops, "vertex_index", 1, int)[:, 0]
    normal = get(m.loops, "normal", 3) @ AXES.T
    tangent = get(m.loops, "tangent", 3) @ AXES.T
    sign = get(m.loops, "bitangent_sign", 1)
    st = get(m.uv_layers[uv].data, "uv", 2)
    st = np.stack([st[:, 0], 1 - st[:, 1]], 1)
    detail = along(o, lines, tile) if weave else np.zeros((n, 2))
    corners = np.empty(len(m.loop_triangles) * 3, int)
    m.loop_triangles.foreach_get("loops", corners)
    key = np.concatenate([vertex[:, None], np.round(normal * 200), np.round(tangent * 60), sign, np.round(st * 16384), np.round(detail * 256)], 1)
    _, first, which = np.unique(key.astype(int), axis=0, return_index=True, return_inverse=True)
    top, value = four(weights(o)[vertex[first]])
    tri = which.reshape(-1)[corners].reshape(-1, 3)
    order, tri = np.unique(tri, return_inverse=True)
    tri = tri.reshape(-1, 3)
    first = first[order]
    return {
        "kind": kind, "material": material,
        "position": (positions(o) @ AXES.T)[vertex[first]], "normal": normal[first],
        "tangent": np.concatenate([tangent[first], sign[first]], 1), "uv": st[first],
        "joints": top[order], "weights": value[order], "indices": tri,
        "shade": np.ones(len(order)), "detail": detail[first], "weave": np.full(len(order), weave),
    }


def _get(source, name, size, kind):
    out = np.empty(size, kind)
    source.foreach_get(name, out)
    return out


def bones(armature):
    joints = []
    for name in NAMES:
        b = armature.data.bones[name]
        parent = NAMES.index(b.parent.name) if b.parent else None
        joints.append((name, parent, AXES @ np.array(b.head_local)))
    return joints


def copy(o, name=None):
    c = o.copy()
    c.data = o.data.copy()
    c.name = name or o.name + ".copy"
    bpy.context.scene.collection.objects.link(c)
    return c


def join(objects, name):
    bpy.ops.object.select_all(action="DESELECT")
    for o in objects:
        o.hide_set(False)
        o.select_set(True)
    bpy.context.view_layer.objects.active = objects[0]
    if len(objects) > 1:
        bpy.ops.object.join()
    o = bpy.context.view_layer.objects.active
    o.name = name
    return o


def apply(o, *modifiers):
    """Bake modifiers into the mesh. Each is (type, settings)."""
    bpy.ops.object.select_all(action="DESELECT")
    o.select_set(True)
    bpy.context.view_layer.objects.active = o
    for kind, settings in modifiers:
        m = o.modifiers.new(kind, kind)
        for k, v in settings.items():
            setattr(m, k, v)
        bpy.ops.object.modifier_apply(modifier=m.name)
    return o


def triangles(o):
    return sum(len(p.vertices) - 2 for p in o.data.polygons)


def reduce(o, count):
    """Triangles, and not more of them than `count`."""
    now = triangles(o)
    if now > count:
        apply(o, ("DECIMATE", {"ratio": count / now, "use_collapse_triangulate": True}))
    # Parts that are small enough already may have faces with many corners.
    if any(len(f.vertices) > 3 for f in o.data.polygons):
        apply(o, ("TRIANGULATE", {}))
    return o


def islands(m, uv):
    """A number for each face: the piece of the texture it lies in."""
    sides, parent = {}, list(range(len(m.polygons)))

    def top(i):
        while parent[i] != i:
            parent[i] = parent[parent[i]]
            i = parent[i]
        return i

    for f in m.polygons:
        loops = list(f.loop_indices)
        for i, l in enumerate(loops):
            n = loops[(i + 1) % len(loops)]
            a, b = m.loops[l].vertex_index, m.loops[n].vertex_index
            here = (uv[l], uv[n]) if a < b else (uv[n], uv[l])
            for other, there in sides.setdefault((min(a, b), max(a, b)), []):
                if abs(here[0] - there[0]).max() < 1e-5 and abs(here[1] - there[1]).max() < 1e-5:
                    parent[top(f.index)] = top(other)
            sides[min(a, b), max(a, b)].append((f.index, here))
    return np.array([top(i) for i in range(len(parent))])


def textured_like(low, fine, layers):
    """Fewer triangles pull the texture over its seams. Look each corner up again on the
    finer mesh, within one piece of the texture."""
    m = fine.data
    p, q = positions(fine), positions(low)
    corners = [f.vertices[:] for f in m.polygons]
    whole = BVHTree.FromPolygons([Vector(x) for x in p], corners)
    normals = np.array([f.normal[:] for f in m.polygons])
    for name in layers:
        uv = np.empty(len(m.loops) * 2)
        m.uv_layers[name].data.foreach_get("uv", uv)
        uv = uv.reshape(-1, 2)
        piece = islands(m, uv)
        trees = {}
        for k in np.unique(piece):
            own = np.flatnonzero(piece == k)
            trees[k] = own, BVHTree.FromPolygons([Vector(x) for x in p], [corners[i] for i in own])
        out = low.data.uv_layers[name].data
        for f in low.data.polygons:
            _, _, _, far = whole.find_nearest(f.center)
            near = whole.find_nearest_range(f.center, far + 0.003)
            face = min(near, key=lambda h: h[3] + 0.01 * (1 - normals[h[2]] @ f.normal))[2]
            own, tree = trees[piece[face]]
            for l in f.loop_indices:
                at, _, i, _ = tree.find_nearest(Vector(q[low.data.loops[l].vertex_index]))
                hit = m.polygons[own[i]]
                share = np.array(poly_3d_calc([Vector(p[v]) for v in hit.vertices], at))
                out[l].uv = share @ uv[list(hit.loop_indices)]


__all__ = [n for n in dir() if not n.startswith("_")] + ["glb"]
