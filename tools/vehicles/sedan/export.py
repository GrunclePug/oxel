"""Bake corner normals, ambient occlusion and joints into the fleet GLB format."""

import sys
from copy import copy
from math import cos, sin, sqrt
from pathlib import Path

import bpy
import numpy as np
from mathutils import Vector
from mathutils.bvhtree import BVHTree
from shop import finishes, glass, parts

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from convert import ROOT, Part, Piece, write


def geometry(obj, graph):
    evaluated = obj.evaluated_get(graph)
    mesh = evaluated.to_mesh()
    mesh.calc_loop_triangles()

    # Blender's +Z is up. In the lab this becomes +Y, and -Y becomes +Z.
    def read(data, attr, n, dtype):
        values = np.empty((len(data), n), dtype=dtype)
        data.foreach_get(attr, values.ravel())
        return values

    p = read(mesh.vertices, "co", 3, "f")
    corners = read(mesh.loops, "vertex_index", 1, "i").ravel()
    normals = read(mesh.corner_normals, "vector", 3, "f")
    triangles = read(mesh.loop_triangles, "loops", 3, "i")
    evaluated.to_mesh_clear()
    # Keep a hard edge where adjacent faces carry different split normals.
    data = np.column_stack([p[corners], normals])
    unique, index = np.unique(data, axis=0, return_inverse=True)
    face = index.ravel()[triangles]
    unique[:, 1::3] *= -1
    pos, norm = unique[:, [0, 2, 1]], unique[:, [3, 5, 4]]
    colors, metal, rough, coat = finishes[obj.data.materials[0].name]
    piece = Piece(
        obj.data.materials[0].name,
        {},
        pos,
        norm,
        np.tile([*colors, 1.0], (len(pos), 1)),
        face,
    )
    piece.metal, piece.rough, piece.coat = metal, rough, coat
    if piece.name == glass.name:
        piece.clear = [0.79, 0.865, 0.895]
        piece.colour[:, :3] = piece.clear
    return piece


def shade(group):
    # Short cosine-weighted rays. Wheels spin, so each has its own occluders.
    places, faces = [], []
    for p in group:
        faces.extend((p.faces + len(places)).tolist())
        places.extend(p.places.tolist())
    tree = BVHTree.FromPolygons(places, faces, all_triangles=True)
    rays = []
    for i in range(16):
        t = (i + 0.5) / 16
        rays.append(
            (sqrt(t) * cos(i * 2.39996), sqrt(t) * sin(i * 2.39996), sqrt(1 - t))
        )
    for p in group:
        for i, (at, normal) in enumerate(zip(p.places, p.normals)):
            n = Vector(normal)
            a = n.orthogonal().normalized()
            b = n.cross(a)
            start = Vector(at) + n * 0.0018
            dim = 0.0
            for x, y, z in rays:
                hit = tree.ray_cast(start, x * a + y * b + z * n, 0.32)[3]
                if hit is not None:
                    dim += 1 - sqrt(hit / 0.32)
            p.colour[i, 3] = 1 - 0.78 * dim / len(rays)


def export():
    graph = bpy.context.evaluated_depsgraph_get()
    model, fixed = {}, []
    copies = {"rim2": "rim0", "rim3": "rim1"}
    for name, (collection, at, extras) in parts.items():
        part = model[name] = Part(at, **extras)
        # Both axles take the same wheels. Translating the evaluated mesh keeps
        # bevel tessellation and corner order identical for the shared GLB mesh.
        if name in copies:
            front = model[copies[name]]
            for piece in front.pieces:
                rear = copy(piece)
                rear.places = piece.places + (part.joint - front.joint)
                part.pieces.append(rear)
            continue
        part.pieces = [geometry(obj, graph) for obj in collection.objects]
        if extras["on"].startswith("wheel"):
            shade(part.pieces)
        else:
            fixed.extend(p for p in part.pieces if p.clear is None)
    shade(fixed)
    write(
        ROOT / "crates/oxel-scene-render/assets/vehicle/fleet/sedan.glb",
        None,
        model,
        generator="tools/vehicles/sedan/build.py",
    )
