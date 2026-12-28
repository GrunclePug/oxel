"""Keep the outline of solid ground objects at every drawing distance."""
import ctypes
from itertools import product

import meshoptimizer
import numpy as np
from meshoptimizer._loader import lib

# The package does not say what this function takes, so Python would pass its sizes as 32 bits.
lib.meshopt_simplifyWithAttributes.restype = ctypes.c_size_t
lib.meshopt_simplifyWithAttributes.argtypes = [
    ctypes.c_void_p, ctypes.c_void_p, ctypes.c_size_t, ctypes.c_void_p, ctypes.c_size_t, ctypes.c_size_t, ctypes.c_void_p, ctypes.c_size_t,
    ctypes.c_void_p, ctypes.c_size_t, ctypes.c_void_p, ctypes.c_size_t, ctypes.c_float, ctypes.c_uint, ctypes.c_void_p]


def thin(place, normal, uv, index, triangles, tolerance=None):
    # Check the support in directions covering the sphere, not just the
    # three main axes. A twig at one end may hold very little area, yet
    # losing it can shorten a log by most of a metre.
    flat = np.ascontiguousarray(index.ravel().astype(np.uint32))
    new = np.zeros_like(flat)
    look = np.ascontiguousarray(np.concatenate([normal, uv], 1).astype(np.float32))
    weights = np.array([0.02] * 3 + [0.05] * 2, np.float32)
    positions = np.ascontiguousarray(place)
    fixed = np.zeros(len(place), np.uint8)
    if tolerance is not None:
        rays = np.array([p for p in product(range(-4, 5), repeat=3)
                         if max(map(abs, p)) == 4], np.float32)
        rays /= np.linalg.norm(rays, axis=1, keepdims=True)
        outer = place @ rays.T
        top, ends = outer.max(0), outer.argmax(0)

        # A long post can keep both ends and lose most of its sides.
        # Bound the loss of surface facing each direction as well.
        def facing(indices):
            a, b, c = (place[indices[:, i]] for i in range(3))
            return np.abs(np.cross(b - a, c - a) @ rays.T).sum(0)
        before = facing(index)
    while True:
        count = meshoptimizer.simplify_with_attributes(
            new, flat, positions, look, weights, vertex_lock=fixed,
            target_index_count=triangles * 3, target_error=1.0)
        kept = new[:count].reshape(-1, 3).astype(np.int64)
        a, b, c = (place[kept[:, i]].astype(np.float64) for i in range(3))
        kept = kept[np.linalg.norm(np.cross(b - a, c - a), axis=1) > 1e-10]
        if tolerance is None:
            return kept
        # Lock just those corners whose loss is large enough to be seen.
        # Others may disappear if a neighbour is close to the same plane.
        lost = top - outer[np.unique(kept)].max(0)
        more = ends[lost > tolerance]
        if len(more) and not fixed[more].all():
            fixed[more] = 1
            continue
        change = np.abs(facing(kept) - before) / np.maximum(1e-6, before)
        if not len(more) and change.max() < 0.10:
            return kept
        # A whole strip can collapse around a locked point. Back off
        # until the strip is there and still presents its original area.
        triangles = int(max(triangles, len(kept)) * 1.15) + 1
        if triangles >= len(index):
            return index
