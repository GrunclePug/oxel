"""Thins the scans of stones, wood and bark out, in Blender without a window.

blender -b -P floor_solids.py -- SCANS OUT

Writes OUT/solids.json: for each thing up to three levels with their corners (Y up, metres, the
ground at zero), normals, places on its own picture and triangles. That picture keeps the layout
of the scan. A cone is modelled here, and its picture drawn by floor_pack.py.
"""
import json
import math
import pathlib
import sys

import bmesh
import bpy
from mathutils import Matrix, Vector

SCANS, OUT = map(pathlib.Path, sys.argv[sys.argv.index("--") + 1:][:2])

# Name: scan, which mesh of it, length of its longest side or None for its own, share of its
# height below the ground, triangles of each level.
THINGS = {
    "stump": ("tree_stump_01", 0, None, 0.06, (1200, 320, 80)),
    "log": ("dead_tree_trunk_02", 0, None, 0.18, (1300, 320, 70)),
    "stone-a": ("rock_moss_set_02", 0, 0.3, 0.3, (360, 100, 24)),
    "stone-b": ("rock_moss_set_02", 3, 0.3, 0.3, (360, 100, 24)),
    "stone-c": ("rock_moss_set_02", 5, 0.3, 0.3, (360, 100, 24)),
    "branch-a": ("dry_branches_medium_01", 0, None, 0.15, (260, 80, 20)),
    "branch-b": ("dry_branches_medium_01", 1, None, 0.15, (260, 80, 20)),
    "branch-c": ("dry_branches_medium_01", 2, None, 0.10, (420, 120, 28)),
    # Driftwood: the sea took its twigs and wore it round.
    "drift-a": ("dead_tree_trunk", 0, 1.9, 0.16, (700, 200, 60)),
    "drift-b": ("dry_branches_medium_01", 1, 1.0, 0.15, (260, 80, 20)),
    "bark-a": ("bark_debris_01", 0, 0.16, 0.1, (90, 24)),
    "bark-b": ("bark_debris_01", 2, 0.2, 0.1, (90, 24)),
}


def settle(me):
    """Turns a thing as it comes to rest on flat ground: on the side of its hull that has the
    middle of its mass above it, and that the lowest. A scan may stand on its stubs."""
    whole = sum(f.area for f in me.polygons)
    middle = sum((f.center * f.area for f in me.polygons), Vector()) / whole
    hull = bmesh.new()
    hull.from_mesh(me)
    kept = {v for v in bmesh.ops.convex_hull(hull, input=hull.verts)["geom"] if isinstance(v, bmesh.types.BMFace)}
    best = None
    for f in kept:
        a, b, c = (v.co for v in f.verts)
        n = (b - a).cross(c - a)
        if n.length < 1e-9:
            continue
        n.normalize()
        up = (a - middle).dot(n)
        if up < 0:
            n, up = -n, -up
        foot = middle + up * n
        inside = {(q - p).cross(foot - p).dot((b - a).cross(c - a)) >= 0 for p, q in ((a, b), (b, c), (c, a))}
        if len(inside) == 1 and (best is None or up < best[0]):
            best = (up, n.copy())
    hull.free()
    me.transform(best[1].rotation_difference(Vector((0, 0, -1))).to_matrix().to_4x4())
    # And its long way along X.
    xs, ys = ([v.co[k] for v in me.vertices] for k in (0, 1))
    mx, my = sum(xs) / len(xs), sum(ys) / len(ys)
    xx, yy, xy = (sum((a - u) * (b - v) for a, b in zip(p, q)) for p, q, u, v in
                  ((xs, xs, mx, mx), (ys, ys, my, my), (xs, ys, mx, my)))
    me.transform(Matrix.Rotation(-0.5 * math.atan2(2 * xy, xx - yy), 4, "Z"))


def lay_down(me, name):
    """Wood lies as it falls, along X, and bark on its broad side."""
    if name.split("-")[0] in ("branch", "log", "drift"):
        return settle(me)
    size = [max(v.co[k] for v in me.vertices) - min(v.co[k] for v in me.vertices) for k in range(3)]
    if name.split("-")[0] == "bark":
        longest = size.index(max(size))
        if longest == 2:
            me.transform(Matrix.Rotation(math.pi / 2, 4, "Y"))
        elif longest == 1:
            me.transform(Matrix.Rotation(math.pi / 2, 4, "Z"))
        size = [max(v.co[k] for v in me.vertices) - min(v.co[k] for v in me.vertices) for k in range(3)]
        if size[2] > size[1]:
            me.transform(Matrix.Rotation(math.pi / 2, 4, "X"))


def level(source, triangles):
    o = source.copy()
    o.data = source.data.copy()
    bpy.context.scene.collection.objects.link(o)
    bpy.context.view_layer.objects.active = o
    # Scans come in loose pieces along the seams of their pictures. Thinned out like that they
    # would gape.
    weld = o.modifiers.new("weld", "WELD")
    weld.merge_threshold = 1e-5
    thin = o.modifiers.new("thin", "DECIMATE")
    thin.ratio = 1.0
    now = sum(len(p.vertices) - 2 for p in o.data.polygons)
    thin.ratio = min(1.0, triangles / now)
    thin.use_collapse_triangulate = True
    got = bpy.data.meshes.new_from_object(o.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    bpy.data.objects.remove(o)
    got.shade_smooth()
    uv = got.uv_layers.active.data
    places, corners, faces = {}, [], []
    normals = [v.normal.copy() for v in got.vertices]
    for face in got.polygons:
        own = []
        for i in face.loop_indices:
            v = got.loops[i].vertex_index
            key = (v, round(uv[i].uv[0], 5), round(uv[i].uv[1], 5))
            if key not in places:
                places[key] = len(corners)
                p, n = got.vertices[v].co, normals[v]
                corners.append([p.x, p.z, -p.y, n.x, n.z, -n.y, uv[i].uv[0], 1 - uv[i].uv[1]])
            own.append(places[key])
        faces.append(own)
    return dict(corners=[[round(x, 5) for x in c] for c in corners], faces=faces)


def cone():
    """A spruce cone of 11 cm as a rough spindle whose scales stand in rows."""
    levels = []
    for rings, sides in ((13, 9), (6, 6), (3, 4)):
        corners, faces = [], []
        for j in range(rings + 1):
            v = j / rings
            wide = 0.017 * math.sin(math.pi * min(1, 0.12 + 0.86 * v)) ** 0.6 * (1.12 if j % 2 else 0.9)
            for i in range(sides + 1):
                a = 2 * math.pi * (i + 0.5 * (j % 2)) / sides
                x, y, z = (v - 0.5) * 0.11, wide * math.sin(a) + 0.012, wide * math.cos(a)
                corners.append([round(k, 5) for k in (x, y, z, 0.15 if j % 2 else -0.15, math.sin(a), math.cos(a), i / sides, v)])
        row = sides + 1
        for j in range(rings):
            for i in range(sides):
                a = j * row + i
                faces += [[a, a + 1, a + row + 1], [a, a + row + 1, a + row]]
        levels.append(dict(corners=corners, faces=faces))
    return levels


def main():
    out = {"cone": dict(levels=cone(), scan=None)}
    for name, (scan, which, long, sunk, counts) in THINGS.items():
        bpy.ops.wm.read_factory_settings(use_empty=True)
        bpy.ops.import_scene.gltf(filepath=str(SCANS / "ph" / scan / f"{scan}.gltf"))
        meshes = sorted((o for o in bpy.data.objects if o.type == "MESH"), key=lambda o: o.name)
        source = meshes[which]
        me = source.data
        me.transform(source.matrix_world)
        source.matrix_world = Matrix()
        lay_down(me, name)
        low = Vector(min(v.co[k] for v in me.vertices) for k in range(3))
        top = Vector(max(v.co[k] for v in me.vertices) for k in range(3))
        size = long / max(top - low) if long else 1.0
        middle = Vector(((low.x + top.x) / 2, (low.y + top.y) / 2, low.z + sunk * (top.z - low.z)))
        me.transform(Matrix.Scale(size, 4) @ Matrix.Translation(-middle))
        out[name] = dict(scan=scan, levels=[level(source, n) for n in counts])
        print("THINNED", name, [round(x * size, 2) for x in top - low],
              [(len(l["corners"]), len(l["faces"])) for l in out[name]["levels"]], flush=True)
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / "solids.json").write_text(json.dumps(out))


main()
