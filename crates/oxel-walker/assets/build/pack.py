"""The bag of a scanned rucksack without its stand and its straps.

    blender -b --factory-startup --python pack.py -- <backpack.glb> <pack.blend>

"pack-fine" is the scan, to bake from, and "pack" a closed shape of it. The scan is
open below, where it stood on something. The bottom is made here.
Metres, the wearer's side at y = 0 and the bottom at z = 0, the outside at +Y.
"""
import math
import sys

import bmesh
import bpy
import numpy as np
from mathutils import Matrix, Vector, noise
from mathutils.bvhtree import BVHTree

SCAN, OUT = sys.argv[sys.argv.index("--") + 1:][:2]
TRIANGLES, SIZE = 7500, 0.88
STAND, LOW = 1.150, 0.016  # the bag begins here in the file, above what carried it, and its bottom lies so much higher
# The straps lie on a slope in front of its back.
SLOPE = (0.085 - 0.195) / 0.44
# Squares of clean cloth and of a strap in the picture of the scan: lower left corner and side, and side in metres.
CLOTH, BAND = (202 / 1024, 898 / 1024, 36 / 1024, 0.054), (865 / 1024, 780 / 1024, 18 / 1024, 0.027)
bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=SCAN)
found = [o for o in bpy.context.scene.objects if o.type == "MESH"]
bpy.ops.object.select_all(action="DESELECT")
for o in found:
    o.select_set(True)
bpy.context.view_layer.objects.active = found[0]
bpy.ops.object.parent_clear(type="CLEAR_KEEP_TRANSFORM")
bpy.ops.object.join()
o = bpy.context.view_layer.objects.active
o.data.transform(o.matrix_world)
o.matrix_world = Matrix.Identity(4)
o.name = "pack-fine"
# The straps look to +X in the file, and the bag stands a little askew.
o.data.transform(Matrix.Rotation(math.radians(-90 - 24), 4, "Z"))


def points(o):
    co = np.empty(len(o.data.vertices) * 3)
    o.data.vertices.foreach_get("co", co)
    return co.reshape(-1, 3)


def cut(o, at, out):
    b = bmesh.new()
    b.from_mesh(o.data)
    bmesh.ops.bisect_plane(b, geom=b.verts[:] + b.edges[:] + b.faces[:], plane_co=at, plane_no=out, clear_outer=True)
    b.to_mesh(o.data)
    b.free()


def tidy(b, least):
    """Without the loose bits of the scan."""
    left, groups = set(b.verts), []
    while left:
        group, front = set(), [left.pop()]
        while front:
            v = front.pop()
            group.add(v)
            for e in v.link_edges:
                u = e.other_vert(v)
                if u in left:
                    left.discard(u)
                    front.append(u)
        groups.append(group)
    groups.sort(key=len)
    bmesh.ops.delete(b, geom=[v for g in groups[:-1] if len(g) < least for v in g], context="VERTS")


def around(line):
    """A closed line without its bumps."""
    wide = np.concatenate([line[-12:], line, line[:12]])
    middle = np.array([np.median(wide[i:i + 25]) for i in range(len(line))])
    wide = np.concatenate([middle[-12:], middle, middle[:12]])
    return np.convolve(wide, np.hanning(27)[1:-1] / np.hanning(27).sum(), "valid")


def back(z):
    return -0.193 - SLOPE * (z - 0.02)


def bottom(o, low):
    """Closes the bag at height `low`: a wall behind its torn edge, a panel that bulges, and a band over the seam."""
    b = bmesh.new()
    b.from_mesh(o.data)
    bag = BVHTree.FromBMesh(b)
    co = points(o)
    near = co[co[:, 2] < low + 0.12]
    middle = (np.percentile(near, 2, axis=0) + np.percentile(near, 98, axis=0)) / 2
    turn = np.linspace(0, 2 * np.pi, 160, endpoint=False)
    out = np.stack([np.cos(turn), np.sin(turn), 0 * turn], 1)
    # How far the bag reaches at each height. Its side at the back of the wearer is flat and open.
    heights = np.linspace(0.004, 0.14, 18)
    flat = np.array([np.where(out[:, 1] < -0.05, (back(low + h) - middle[1]) / np.minimum(out[:, 1], -0.05), np.inf) for h in heights])
    reach = np.full((len(heights), len(turn)), np.nan)
    for i, h in enumerate(heights):
        for k, way in enumerate(out):
            hit = bag.ray_cast(Vector((middle[0], middle[1], low + h)) + Vector(way) * 0.6, Vector(-way), 0.6)
            far = 0.6 - hit[3] if hit[0] else 0
            reach[i, k] = far if far > 0.10 else np.nan
        there = np.isfinite(reach[i])
        reach[i] = np.interp(turn, turn[there], reach[i][there], period=2 * np.pi) if there.sum() > 40 else reach[i - 1]
    reach = np.minimum(np.array([around(r) for r in reach]), flat)
    edge = around(np.median(reach[:8], 0))
    rows = [(low + h, edge + (np.minimum(r, edge * 1.1) - 0.006 - edge) * min(h / 0.03, 1)) for h, r in zip(heights, reach)][::-1]
    rows += [(low - 0.016 * (1 - s ** 3), edge * s) for s in np.linspace(1, 0.002, 34)]
    grid = [np.stack([middle[0] + out[:, 0] * r, middle[1] + out[:, 1] * r, np.full(len(turn), z)], 1) for z, r in rows]
    # The cloth is not quite flat.
    for g in grid[len(heights):]:
        for q in g:
            q[2] += 0.0035 * noise.noise(Vector(q) * 17) * min(1, (low - q[2]) / 0.006)
    uv = b.loops.layers.uv.active
    new = []

    def sheet(grid, patch):
        """Faces between closed lines of points. The patch of the scan's picture is laid out again and again, mirrored each time."""
        made = [[b.verts.new(q) for q in g] for g in grid]
        # Whole pairs of mirrored patches, so that they meet where the line closes.
        pairs = max(1, round(edge.mean() * np.pi / patch[3]))
        across = np.cumsum([0] + [np.linalg.norm(p - q, axis=1).mean() for p, q in zip(grid, grid[1:])])
        for i in range(len(grid) - 1):
            for k in range(len(grid[0])):
                f = b.faces.new((made[i][k], made[i][k - 1], made[i + 1][k - 1], made[i + 1][k]))
                new.append(f)
                for loop, (r, c) in zip(f.loops, ((i, k), (i, k - 1), (i + 1, k - 1), (i + 1, k))):
                    q = grid[r][c]
                    panel = i >= len(heights) and patch is CLOTH
                    # Askew, or the mirrors would show.
                    st = np.array([0.88 * q[0] + 0.47 * q[1] + 0.03, 0.88 * q[1] - 0.47 * q[0] + 0.02]) / patch[3] if panel else (2 * pairs * c / len(turn), across[r] / patch[3])
                    loop[uv].uv = [a + patch[2] * (1 - abs(w % 2 - 1)) for a, w in zip(patch, st)]

    sheet(grid, CLOTH)
    # The band is a flat tube, half of it over the wall and half over the panel.
    rim = np.stack([middle[0] + out[:, 0] * edge, middle[1] + out[:, 1] * edge, np.full(len(turn), low)], 1)
    ring = []
    for a in np.linspace(0, 2 * np.pi, 11):
        ring.append(rim + out * (0.0045 * math.cos(a) + 0.0005) + np.array([0, 0, 0.0085 * math.sin(a) - 0.001]))
    sheet(ring, BAND)
    bmesh.ops.recalc_face_normals(b, faces=new)
    b.to_mesh(o.data)
    b.free()


co = points(o)
mid = np.median(co[(co[:, 2] > 1.25) & (co[:, 2] < 1.45)], 0)
o.data.transform(Matrix.Translation((-mid[0], -mid[1], -STAND)))
o.data.transform(Matrix.Translation((-0.035, 0, 0)))
cut(o, (0, 0, LOW), (0, 0, -1))
cut(o, (0, back(0), 0), (0, -1, -SLOPE))
b = bmesh.new()
b.from_mesh(o.data)
bmesh.ops.remove_doubles(b, verts=b.verts[:], dist=1e-5)
tidy(b, 3000)
b.to_mesh(o.data)
bottom(o, LOW)
o.data.transform(Matrix.Rotation(-math.atan(SLOPE) * 0.85, 4, "X"))
o.data.transform(Matrix.Scale(SIZE, 4))
co = points(o)
o.data.transform(Matrix.Translation((0, -np.percentile(co[:, 1], 1), -co[:, 2].min())))
# A closed skin over it.
low = o.copy()
low.data = o.data.copy()
low.name = "pack"
bpy.context.scene.collection.objects.link(low)
b.clear()
b.from_mesh(low.data)
bmesh.ops.holes_fill(b, edges=[e for e in b.edges if e.is_boundary], sides=0)
bmesh.ops.triangulate(b, faces=[f for f in b.faces if len(f.verts) > 4])
b.to_mesh(low.data)
bpy.context.view_layer.objects.active = low
for kind, settings in (("REMESH", {"mode": "VOXEL", "voxel_size": 0.0035}), ("SMOOTH", {"factor": 0.5, "iterations": 6}),
                       ("DECIMATE", {"ratio": 1.0})):
    m = low.modifiers.new(kind, kind)
    for k, v in settings.items():
        setattr(m, k, v)
    if kind == "DECIMATE":
        m.ratio = TRIANGLES / sum(len(f.vertices) - 2 for f in low.data.polygons)
    bpy.ops.object.modifier_apply(modifier=m.name)
    if kind == "REMESH":
        b.clear()
        b.from_mesh(low.data)
        tidy(b, 1e9)
        b.to_mesh(low.data)
b.free()
low.data.shade_smooth()
co = points(low)
print("pack", len(low.data.polygons), co.min(0).round(3), co.max(0).round(3))
bpy.ops.file.pack_all()
bpy.ops.wm.save_as_mainfile(filepath=OUT, compress=True)
