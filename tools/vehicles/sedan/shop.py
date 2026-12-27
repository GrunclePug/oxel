"""Metres from the axle midpoint. Sketches read left, forward, height."""

from math import cos, pi, sin, tau

import bpy
import numpy as np
from mathutils import Matrix, Vector

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
parts = {}
finishes = {}


def finish(name, color, metallic=0.0, rough=0.43, coat=0.0):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    p = m.node_tree.nodes.get("Principled BSDF").inputs
    p["Base Color"].default_value = (*color, 1)
    p["Metallic"].default_value = metallic
    p["Roughness"].default_value = rough
    p["Coat Weight"].default_value = coat
    p["Coat Roughness"].default_value = 0.14
    finishes[m.name] = (color, metallic, rough, coat)
    return m


paint = finish("Deep tide", (0.036, 0.187, 0.265), 0.62, 0.26, 0.95)
black = finish("Seal", (0.008, 0.011, 0.015), 0.06, 0.42)
trim = finish("Piano", (0.012, 0.017, 0.023), 0.27, 0.23, 0.6)
dark = finish("Anthracite", (0.029, 0.034, 0.042), 0.05, 0.59)
alloy = finish("Machined", (0.54, 0.57, 0.6), 0.84, 0.27)
steel = finish("Cast", (0.145, 0.166, 0.178), 0.78, 0.4)
bright = finish("Brightwork", (0.71, 0.76, 0.8), 0.94, 0.17)
glass = finish("Glass", (0.32, 0.43, 0.48), 0.0, 0.08)
glass.node_tree.nodes.get("Principled BSDF").inputs[
    "Transmission Weight"
].default_value = 1.0
glass.node_tree.nodes.get("Principled BSDF").inputs["IOR"].default_value = 1.12
red = finish("Ruby", (0.33, 0.006, 0.007), 0.31, 0.22, 0.9)
stop = finish("Lamp_Red", (0.64, 0.012, 0.008), 0.22, 0.24, 0.8)
lamp = finish("Lamp_LED", (0.74, 0.83, 0.89), 0.36, 0.17, 0.85)
amber = finish("Amber", (0.82, 0.22, 0.013), 0.28, 0.27, 0.7)
rubber = finish("Tyre", (0.018, 0.021, 0.024), 0.02, 0.72)
cloth = finish("Weave", (0.094, 0.115, 0.132), 0.0, 0.84)
hide = finish("Bolster", (0.047, 0.053, 0.066), 0.0, 0.5)
linen = finish("Headliner", (0.34, 0.325, 0.29), 0.0, 0.84)


def point(p):
    x, s, h = p
    return Vector((x, -s, h))


def joint(name, at=(0.0, 0.0, 0.0), on="body", **extra):
    global current
    current = bpy.data.collections.new(name)
    scene.collection.children.link(current)
    parts[name] = (current, (at[0], at[2], at[1]), dict(on=on, **extra))


joint("body")


def mesh(name, mat, vertices, faces, outside=None, smooth=True):
    data = bpy.data.meshes.new(name)
    data.from_pydata([point(v) for v in vertices], [], faces)
    data.materials.append(mat)
    data.update()
    if (
        outside is not None
        and data.polygons[len(faces) // 2].normal.dot(point(outside)) < 0
    ):
        data.flip_normals()
    if smooth:
        data.polygons.foreach_set("use_smooth", np.ones(len(faces), dtype=bool))
    obj = bpy.data.objects.new(name, data)
    current.objects.link(obj)
    return obj


def sheet(name, mat, rows, outside):
    n = len(rows[0])
    faces = [
        (i, i + 1, i + n + 1, i + n)
        for j in range(len(rows) - 1)
        for i in range(j * n, j * n + n - 1)
    ]
    return mesh(name, mat, [p for row in rows for p in row], faces, outside)


def span(a, b, n):
    return [a + (b - a) * i / n for i in range(n + 1)]


def path(name, mat, points, radius, close=False, sides=6):
    pts = [Vector(p) for p in points]
    if close and (pts[-1] - pts[0]).length < 1e-6:
        pts.pop()
    up = (pts[1] - pts[0]).orthogonal().normalized()
    rings = []
    for i, p in enumerate(pts):
        a = pts[i - 1] if i or close else p
        b = pts[(i + 1) % len(pts)] if i + 1 < len(pts) or close else p
        way = (b - a).normalized()
        across = way.cross(up).normalized()
        up = across.cross(way).normalized()
        rings.append(
            [
                p + radius * (up * cos(t) + across * sin(t))
                for t in span(0, tau, sides)[:-1]
            ]
        )
    if close:
        rings.append(rings[0])
    faces = [
        (
            i * sides + j,
            (i + 1) * sides + j,
            (i + 1) * sides + (j + 1) % sides,
            i * sides + (j + 1) % sides,
        )
        for i in range(len(rings) - 1)
        for j in range(sides)
    ]
    if not close:
        faces += [
            tuple(range(sides)),
            tuple(range(len(pts) * sides - 1, (len(pts) - 1) * sides - 1, -1)),
        ]
    return mesh(name, mat, [p for row in rings for p in row], faces)


def box(name, mat, p, size, bevel=0.0, angle=0.0, axis="X"):
    rot = Matrix.Rotation(angle, 3, axis)
    vs = [
        Vector(p)
        + rot
        @ Vector([d * (0.5 if i & (1 << j) else -0.5) for j, d in enumerate(size)])
        for i in range(8)
    ]
    faces = [
        (0, 1, 3, 2),
        (4, 6, 7, 5),
        (0, 4, 5, 1),
        (2, 3, 7, 6),
        (0, 2, 6, 4),
        (1, 5, 7, 3),
    ]
    obj = mesh(name, mat, vs, faces, smooth=False)
    if bevel:
        edge = obj.modifiers.new("Fillet", "BEVEL")
        edge.width = bevel
        edge.segments = 3 if bevel > 0.02 else 2
        edge.harden_normals = True
        obj.modifiers.new("Face normals", "WEIGHTED_NORMAL")
    return obj


def lathe(name, mat, center, axis, profile, n=48):
    axis = Vector(axis).normalized()
    u = axis.orthogonal().normalized()
    v = axis.cross(u)
    rows = [
        [
            Vector(center) + axis * x + r * (u * cos(t) + v * sin(t))
            for t in span(0, tau, n)[:-1]
        ]
        for x, r in profile
    ]
    faces = [
        (i * n + j, (i + 1) * n + j, (i + 1) * n + (j + 1) % n, i * n + (j + 1) % n)
        for i in range(len(rows) - 1)
        for j in range(n)
    ]
    return mesh(name, mat, [p for row in rows for p in row], faces)


def disc(name, mat, center, axis, r, w, n=32):
    return lathe(
        name,
        mat,
        center,
        axis,
        [
            (-w / 2, 0),
            (-w / 2, r * 0.94),
            (-w * 0.42, r),
            (w * 0.42, r),
            (w / 2, r * 0.94),
            (w / 2, 0),
        ],
        n,
    )


def oval(name, mat, center, radii, n=20):
    rows = [
        [
            (
                center[0] + radii[0] * cos(a) * cos(t),
                center[1] + radii[1] * cos(a) * sin(t),
                center[2] + radii[2] * sin(a),
            )
            for t in span(0, tau, n)
        ]
        for a in span(-pi / 2, pi / 2, 12)
    ]
    return sheet(name, mat, rows, (1, 0, 0))


def curve(knots, x):
    # Cubic Hermite interpolation with a horizontal tangent at an extremum.
    i = next((i for i in range(len(knots) - 1) if x <= knots[i + 1][0]), len(knots) - 2)

    def slope(j):
        a, b = knots[j : j + 2]
        return (b[1] - a[1]) / (b[0] - a[0])

    def tangent(j):
        if j == 0 or j == len(knots) - 1:
            return slope(i)
        a, b = slope(j - 1), slope(j)
        return 2 * a * b / (a + b) if a * b > 0 else 0

    (x0, y0), (x1, y1) = knots[i : i + 2]
    t = min(1, max(0, (x - x0) / (x1 - x0)))
    return (
        y0
        + (y1 - y0) * t * t * (3 - 2 * t)
        + (x1 - x0) * t * (1 - t) * ((1 - t) * tangent(i) - t * tangent(i + 1))
    )
