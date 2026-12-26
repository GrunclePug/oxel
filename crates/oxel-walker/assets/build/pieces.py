"""What `cut.py` and `tailor.py` share about pieces of cloth."""
import bmesh
import numpy as np


def half(o):
    """Only the wearer's right side, cut clean along the middle."""
    b = bmesh.new()
    b.from_mesh(o.data)
    everything = b.verts[:] + b.edges[:] + b.faces[:]
    bmesh.ops.bisect_plane(b, geom=everything, dist=1e-3, plane_co=(0, 0, 0), plane_no=(1, 0, 0), clear_outer=True)
    for v in b.verts:
        if abs(v.co.x) < 0.0012:
            v.co.x = 0
    b.to_mesh(o.data)
    b.free()


def whole(o):
    """A half with its mirror image, which uses the same texture."""
    b = bmesh.new()
    b.from_mesh(o.data)
    copy = bmesh.ops.duplicate(b, geom=b.verts[:] + b.edges[:] + b.faces[:])["geom"]
    for v in (g for g in copy if isinstance(g, bmesh.types.BMVert)):
        v.co.x = -v.co.x
    bmesh.ops.reverse_faces(b, faces=[g for g in copy if isinstance(g, bmesh.types.BMFace)])
    bmesh.ops.remove_doubles(b, verts=[v for v in b.verts if abs(v.co.x) < 1e-6], dist=2e-4)
    b.to_mesh(o.data)
    b.free()


def pieces(o, uv="UVMap"):
    """For each face the number of the piece of cloth it was cut from."""
    m, first, seen = o.data, list(range(len(o.data.polygons))), {}
    at = np.empty(len(m.loops) * 2)
    m.uv_layers[uv].data.foreach_get("uv", at)
    at = np.round(at.reshape(-1, 2), 4)

    def root(a):
        while first[a] != a:
            first[a] = first[first[a]]
            a = first[a]
        return a
    for f in m.polygons:
        loops, v = list(f.loop_indices), list(f.vertices)
        for i in range(len(v)):
            k = (i + 1) % len(v)
            key = tuple(sorted([(v[i], *at[loops[i]]), (v[k], *at[loops[k]])]))
            if key in seen:
                first[root(f.index)] = root(seen[key])
            else:
                seen[key] = f.index
    return np.array([root(i) for i in range(len(first))])
