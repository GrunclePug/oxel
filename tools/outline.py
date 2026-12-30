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


def directions():
    rays = np.array([p for p in product(range(-4, 5), repeat=3)
                     if max(map(abs, p)) == 4], np.float32)
    return rays / np.linalg.norm(rays, axis=1, keepdims=True)


def match_area(place, points, rays):
    """Balance outline and visible area on a shell of only a few facets."""
    from scipy.spatial import ConvexHull

    # Work in units of the longest side. A 10% loss of projected area
    # matters as much on the narrow end as on the broad face.
    wide = np.ptp(place, axis=0).max()
    rays = rays.astype(np.float64)
    top = (place @ rays.T).max(0) / wide
    original = points / wide
    current = original
    n = len(points)

    def projected(x, faces):
        # Signed projections. A closed convex hull covers each point
        # once on either side, hence half of each triangle's area.
        a, b, c = x[faces].transpose(1, 0, 2)
        return (np.cross(b - a, c - a) @ rays.T) / 4

    target = abs(projected(place.astype(np.float64) / wide, ConvexHull(place).simplices)).sum(0)
    best = np.inf
    scale = 1.4
    for step in range(12):
        faces = ConvexHull(current).simplices
        areas = projected(current, faces)
        share = 1. - abs(areas).sum(0) / target
        dots = current @ rays.T
        loss = top - dots.max(0)
        span = loss + loss[::-1]
        delta = np.hstack((loss * scale, span * scale, share))
        error = abs(delta).max()
        if error < best:
            best, points = error, current

        # Linearize each measure for one step. The derivative of a
        # projected triangle's area at one point uses its opposite edge.
        reach = np.zeros((len(rays), n, 3))
        reach[np.arange(len(rays)), dots.argmax(0)] = rays
        area = np.zeros_like(reach)
        sign = np.sign(areas) / target / 4.
        for k in range(3):
            edge = current[faces[:, (k + 1) % 3]] - current[faces[:, (k + 2) % 3]]
            slope = sign[:, :, None] * np.cross(edge[:, None, :], rays)
            np.add.at(area.transpose(1, 0, 2), faces[:, k], slope)
        jac = np.vstack((reach * scale, (reach + reach[::-1]) * scale, area)).reshape(-1, n * 3)
        # Put more weight on the worst ray as the fit settles. Keep
        # each corner close to the scan that gives it its UV and normal.
        weight = 1. + (abs(delta) * 9.) ** (2 if step < 3 else 4)
        h = jac.T * weight
        shift = np.linalg.solve(h @ jac + 0.55 * np.eye(3 * n),
                                h @ delta + 0.55 * (original - current).ravel())
        current = current + 0.65 * shift.reshape(n, 3)
    return points * wide


def shell(place, triangles):
    """Fit a closed shell to the outline of a small rounded solid."""
    from scipy.spatial import ConvexHull

    rays = directions()
    projection = place @ rays.T
    top, ends = projection.max(0), projection.argmax(0)
    # Add the point whose absence shortens its profile most. A convex
    # polyhedron with n vertices has 2n-4 triangles.
    chosen = list(dict.fromkeys(np.concatenate([place.argmax(0), place.argmin(0)])))
    while 2 * len(chosen) - 4 < triangles:
        loss = top - projection[chosen].max(0)
        worst = loss.argmax()
        if loss[worst] < 1e-5:
            break
        chosen.append(ends[worst])

    # Simply joining the chosen points makes the object shrink.
    # Match its supporting planes by least squares, keeping each vertex
    # near the surface sample that supplies its normal and colour.
    chosen = np.unique(chosen)
    original = place[chosen].astype(np.float64)
    points = original
    planes = rays[:, :, None] * rays[:, None, :]
    for _ in range(8):
        dots = points @ rays.T
        winner = dots.argmax(0)
        weight = 1 + 50 * abs(top - dots.max(0))
        lhs = np.tile(0.26 * np.eye(3), (len(points), 1, 1))
        rhs = 0.26 * original
        np.add.at(lhs, winner, planes * weight[:, None, None])
        np.add.at(rhs, winner, rays * (weight * top)[:, None])
        points = np.linalg.solve(lhs, rhs[:, :, None])[:, :, 0]

    if triangles <= 12:
        points = match_area(place, points, rays)
    points = np.rint(points * 8192).astype('<i2')
    xyz = points.astype(np.float32) / 8192
    hull = ConvexHull(xyz)
    faces = hull.simplices.copy()
    a, b, c = np.moveaxis(xyz[faces], 1, 0)
    flip = (np.cross(b - a, c - a) * hull.equations[:, :3]).sum(1) < 0
    faces[flip] = faces[flip, ::-1]
    # Opposite directions are in reverse order. Check both a single
    # edge and the whole width before choosing the switch distance.
    loss = top - (xyz @ rays.T).max(0)
    pixel = max(abs(loss).max(), abs(loss + loss[::-1]).max())
    return chosen, points, faces, pixel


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
        rays = directions()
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
