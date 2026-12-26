"""Shared by the stages: Blender meshes to the arrays that `glb.py` writes."""
import bpy
import numpy as np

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


def arrays(o, uv="UVMap", material=0, kind="body"):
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
    corners = np.empty(len(m.loop_triangles) * 3, int)
    m.loop_triangles.foreach_get("loops", corners)
    key = np.concatenate([vertex[:, None], np.round(normal * 200), np.round(tangent * 60), sign, np.round(st * 16384)], 1)
    _, first, which = np.unique(key.astype(int), axis=0, return_index=True, return_inverse=True)
    w = weights(o)[vertex[first]]
    top = np.argsort(-w, 1, kind="stable")[:, :4]
    value = np.take_along_axis(w, top, 1)
    top[value == 0] = 0
    tri = which.reshape(-1)[corners].reshape(-1, 3)
    order, tri = np.unique(tri, return_inverse=True)
    tri = tri.reshape(-1, 3)
    first = first[order]
    return {
        "kind": kind, "material": material,
        "position": (positions(o) @ AXES.T)[vertex[first]], "normal": normal[first],
        "tangent": np.concatenate([tangent[first], sign[first]], 1), "uv": st[first],
        "joints": top[order], "weights": value[order], "indices": tri,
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
    """Fewer triangles, never more than there are."""
    now = triangles(o)
    if now > count:
        apply(o, ("DECIMATE", {"ratio": count / now, "use_collapse_triangulate": True}))
    return o


__all__ = [n for n in dir() if not n.startswith("_")] + ["glb"]
