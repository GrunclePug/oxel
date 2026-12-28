# /// script
# requires-python = "==3.13.*"
# dependencies = ["numpy==2.5.1", "scipy==1.17.1", "pillow==12.3.0", "meshoptimizer==0.2.30a0"]
# ///
"""Turns what Blender baked into the files of the game: lighter details, convex shells, one GLB each.

    uv run pack.py BAKED_FOLDER OUTPUT_FOLDER [NAME...]
"""
import ctypes
import io
import json
import pathlib
import struct
import sys
from concurrent.futures import ProcessPoolExecutor

import meshoptimizer
import numpy as np
from PIL import Image
from meshoptimizer._loader import lib
from scipy.spatial import ConvexHull, QhullError, cKDTree

CORNERS = 32
# The package does not say what this function takes, so Python would pass its sizes as 32 bits.
lib.meshopt_simplifyWithAttributes.restype = ctypes.c_size_t
lib.meshopt_simplifyWithAttributes.argtypes = [
    ctypes.c_void_p, ctypes.c_void_p, ctypes.c_size_t, ctypes.c_void_p, ctypes.c_size_t, ctypes.c_size_t, ctypes.c_void_p, ctypes.c_size_t,
    ctypes.c_void_p, ctypes.c_size_t, ctypes.c_void_p, ctypes.c_size_t, ctypes.c_float, ctypes.c_uint, ctypes.c_void_p]


def indexed(place, normal, uv):
    """Corners that agree in everything become one vertex."""
    key = np.concatenate([np.round(place * 2e4), np.round(normal * 200), np.round(uv * 16384)], 1).astype(np.int32)
    _, first, index = np.unique(key, axis=0, return_index=True, return_inverse=True)
    triangles = index.reshape(-1, 3)
    place = place[first].astype("<f4")
    a, b, c = (place[triangles[:, i]].astype(np.float64) for i in range(3))
    real = np.linalg.norm(np.cross(b - a, c - a), axis=1) > 1e-10
    return place, normal[first].astype("<f4"), uv[first].astype("<f4"), triangles[real]


def lighter(mesh, triangles, smooth):
    """The same thing with about `triangles` triangles. Seams of the texture move together."""
    place, normal, uv, index = mesh
    flat = np.ascontiguousarray(index.ravel().astype(np.uint32))
    new = np.zeros_like(flat)
    look = np.ascontiguousarray(np.concatenate([normal, uv], 1).astype(np.float32))
    weights = np.array([0.02] * 3 + [0.05] * 2, np.float32)
    count = meshoptimizer.simplify_with_attributes(
        new, flat, np.ascontiguousarray(place), look, weights, target_index_count=triangles * 3, target_error=1.0)
    index = new[:count].reshape(-1, 3).astype(np.int64)
    a, b, c = (place[index[:, i]].astype(np.float64) for i in range(3))
    index = index[np.linalg.norm(np.cross(b - a, c - a), axis=1) > 1e-10]
    if smooth:
        # The light has to follow the coarse surface, not single corners of the fine one.
        same = np.unique(np.round(place * 2e4).astype(np.int64), axis=0, return_inverse=True)[1].ravel()
        a, b, c = (place[index[:, i]] for i in range(3))
        face = np.cross(b - a, c - a)
        total = np.zeros((same.max() + 1, 3))
        for i in range(3):
            np.add.at(total, same[index[:, i]], face)
        total = total[same]
        long = np.linalg.norm(total, axis=1, keepdims=True)
        # Where faces fold onto each other their sum has no direction. The fine normal stays there.
        normal = np.where(long > 1e-9, total / np.maximum(long, 1e-9), normal).astype("<f4")
    used, index = np.unique(index, return_inverse=True)
    return place[used], normal[used], uv[used], index.reshape(-1, 3)


def ordered(mesh):
    """Triangles in an order that the graphics card likes, and corners in the order of their use."""
    place, normal, uv, index = mesh
    flat = np.ascontiguousarray(index.ravel().astype(np.uint32))
    best = np.zeros_like(flat)
    meshoptimizer.optimize_vertex_cache(best, flat, len(flat), len(place))
    used, first = np.unique(best, return_index=True)
    order = used[np.argsort(first)]
    new = np.zeros(len(place), np.uint32)
    new[order] = np.arange(len(order))
    return place[order], normal[order], uv[order], new[best]


def shell(points):
    """The convex hull: its corners and its triangles, seen from outside."""
    hull = ConvexHull(points, qhull_options="QJ Pp")
    used, faces = np.unique(hull.simplices, return_inverse=True)
    corners, faces = points[used], faces.reshape(-1, 3)
    # The largest face tells which way is out, and each face passes that on to its neighbours. A
    # sliver without area could not tell by itself.
    a, b, c = (corners[faces[:, i]] for i in range(3))
    normal = np.cross(b - a, c - a)
    first = int(np.linalg.norm(normal, axis=1).argmax())
    if normal[first] @ hull.equations[first, :3] < 0:
        faces[first] = faces[first][::-1]
    known, front = {first}, [first]
    while front:
        face = front.pop()
        mine = {(faces[face][i - 1], faces[face][i]) for i in range(3)}
        for other in hull.neighbors[face]:
            if other in known:
                continue
            if any((faces[other][i - 1], faces[other][i]) in mine for i in range(3)):
                faces[other] = faces[other][::-1]
            known.add(other)
            front.append(other)
    return corners, faces


def planes(corners, faces):
    a, b, c = (corners[faces[:, i]] for i in range(3))
    normal = np.cross(b - a, c - a)
    normal /= np.maximum(np.linalg.norm(normal, axis=1, keepdims=True), 1e-12)
    return normal, (normal * a).sum(1)


def outside(points, corners, faces):
    """How far each point lies outside of the shell, below zero inside."""
    normal, off = planes(corners, faces)
    return (points @ normal.T - off).max(1)


def few_corners(points, floor):
    """A shell with few corners that lies as much inside as outside of the full one."""
    corners, faces = shell(points)
    if len(corners) <= CORNERS:
        return corners, faces
    # The outermost point in the direction where most is missing, one after the other.
    chosen = list(dict.fromkeys([*corners.argmin(0), *corners.argmax(0)]))
    while len(chosen) < CORNERS:
        some = shell(corners[chosen]) if len(chosen) > 3 else None
        missing = outside(corners, *some) if some else np.linalg.norm(corners - corners[chosen].mean(0), axis=1)
        missing[chosen] = -1
        chosen.append(int(missing.argmax()))
    # Then the corners settle: each goes along with what its faces miss on the average.
    seen = np.concatenate([corners, corners[faces].mean(1)])
    small, best = corners[chosen], None
    for _ in range(30):
        some = shell(small)
        small = some[0].copy()
        small[:, 1] = np.maximum(small[:, 1], floor)
        normal, off = planes(small, some[1])
        above = seen @ normal.T - off
        face = above.argmax(1)
        miss = above[np.arange(len(seen)), face]
        worst = max(np.abs(miss).max(), outside(small, corners, faces).max())
        if best is None or worst < best[0]:
            best = worst, small.copy()
        push, count = np.zeros_like(small), np.full(len(small), 1e-9)
        for corner in some[1][face].T:
            np.add.at(push, corner, normal[face] * miss[:, None])
            np.add.at(count, corner, 1)
        small = small + push / count[:, None]
    return shell(best[1])


def welded(place, index):
    """Corners at one place become one, so that the skin has no seams."""
    _, same = np.unique(np.round(place * 2e4), axis=0, return_inverse=True)
    same = same.ravel()
    corners = np.zeros((same.max() + 1, 3))
    corners[same] = place
    index = same[index]
    edges = np.unique(np.sort(np.concatenate([index[:, [0, 1]], index[:, [1, 2]], index[:, [2, 0]]]), 1), axis=0)
    return corners, corners[index].mean(1), corners[edges]


# Ten places on a triangle.
GRID = np.array([(i, j, 3 - i - j) for i in range(4) for j in range(4 - i)]) * 0.94 / 3 + 0.02


def sprinkled(place, index, count=60000):
    """Points all over a skin, and which way it looks there."""
    random = np.random.default_rng(3)
    a, b, c = (place[index[:, i]] for i in range(3))
    normal = np.cross(b - a, c - a)
    area = np.linalg.norm(normal, axis=1)
    pick = random.choice(len(area), count, p=area / area.sum())
    u, v = random.random((2, count, 1))
    u, v = np.where(u + v > 1, 1 - u, u), np.where(u + v > 1, 1 - v, v)
    return a[pick] + u * (b - a)[pick] + v * (c - a)[pick], normal[pick] / area[pick, None]


def cut(solid, cuts):
    """The corners and the middles of the faces of what lies in front of all planes."""
    points, middles, ends = solid
    for normal, off in cuts:
        side = ends @ normal - off
        crossing = side[:, 0] * side[:, 1] < 0
        t = side[:, :1] / np.where(crossing, side[:, 0] - side[:, 1], 1)[:, None]
        met = ends[:, 0] + (ends[:, 1] - ends[:, 0]) * t
        ends = ends.copy()
        for end in (0, 1):
            gone = crossing & (side[:, end] < 0)
            ends[gone, end] = met[gone]
        ends = ends[side.max(1) > 0]
        points = np.concatenate([points[points @ normal > off], met[crossing]])
        middles = middles[middles @ normal > off]
    return points, middles


def volume(points):
    try:
        return ConvexHull(points, qhull_options="QJ Pp").volume
    except (QhullError, ValueError):
        return np.inf


# The planes to cut with stand across these.
WAYS = [np.array(way) / np.linalg.norm(way) for way in (
    (1, 0, 0), (0, 1, 0), (0, 0, 1), (1, 1, 0), (1, -1, 0), (1, 0, 1), (1, 0, -1), (0, 1, 1), (0, 1, -1), (1, 1, 1), (1, 1, -1), (1, -1, 1), (-1, 1, 1))]


def shells(fine, coarse, within, most=8):
    """Convex shells that follow a closed skin. The piece that fits worst is cut in two, until all
    fit or there are `most` of them.

    Of all planes, those that save the most volume run through the clefts. They are found on the
    light mesh `coarse`. Of the best of them the one wins whose two shells fit the heavy mesh best,
    because few corners do not follow a large round face either. A truck that drives up to a boulder
    of 30 shells takes 27 ms, so there are few, and a boulder is followed less closely.
    """
    skin_at, skin_out = sprinkled(*fine)
    skin_tree = cKDTree(skin_at)
    fine, coarse = welded(*fine), welded(*coarse)
    floor = float(fine[0][:, 1].min())

    def fit(cuts):
        points, middles = cut(fine, cuts)
        found = few_corners(points, floor)
        # How far the skin lies from the shell, and how far the shell stands out over its piece.
        over = outside(found[0], *shell(points)).max()
        # The faces along the cuts are no skin: a point beside one may still lie deep below a shell
        # that bridges a hollow.
        normal, off = planes(*found)
        middle = found[0][found[1]].mean(1)
        skin = np.ones(len(normal), bool)
        for way, where in cuts:
            skin &= (normal @ way > -0.9) | (middle @ way - where > 0.04)
        depth = np.abs((middles @ normal[skin].T - off[skin]).max(1, initial=-9)).max(initial=0)
        # Where the shell bridges a hollow its own points lie far from the stone, on the outside.
        corner = found[0][found[1][skin]]
        points = (GRID[None, :, :, None] * corner[:, None]).sum(2).reshape(-1, 3)
        far, nearest = skin_tree.query(points)
        far = far[((points - skin_at[nearest]) * skin_out[nearest]).sum(1) > 0]
        bridge = np.quantile(far, 0.97) if len(far) else 0
        return cuts, found, float(max(depth, over, bridge))
    pieces = [fit([])]
    while len(pieces) < most:
        pieces.sort(key=lambda p: -p[2])
        cuts, _, gap = pieces[0]
        if gap <= within:
            break
        points, _ = cut(coarse, cuts)
        candidates = []
        for way in WAYS:
            along = points @ way
            low, high = along.min(), along.max()
            for part in np.linspace(0.12, 0.88, 11):
                off = low + (high - low) * part
                halves = cuts + [(way, off)], cuts + [(-way, -off)]
                candidates.append((sum(volume(cut(coarse, half)[0]) for half in halves), halves))
        candidates.sort(key=lambda p: p[0])
        found = []
        for _, halves in candidates[:14]:
            try:
                found.append([fit(half) for half in halves])
            except (QhullError, ValueError):
                continue
        if not found:
            break
        pieces = pieces[1:] + min(found, key=lambda two: two[0][2] ** 2 + two[1][2] ** 2)
    return [found for _, found, _ in pieces], max(gap for _, _, gap in pieces)


class Glb:
    def __init__(self, name):
        self.data = bytearray()
        self.json = {"asset": {"version": "2.0", "generator": "oxel tools/places/pack.py"}, "scene": 0,
                     "scenes": [{"name": name, "nodes": []}], "nodes": [], "meshes": [], "accessors": [],
                     "bufferViews": [], "materials": [], "textures": [], "images": [],
                     "samplers": [{"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497}]}

    def view(self, data, target=None):
        self.data += b"\0" * (-len(self.data) % 4)
        view = {"buffer": 0, "byteOffset": len(self.data), "byteLength": len(data)}
        if target:
            view["target"] = target
        self.data += data
        self.json["bufferViews"].append(view)
        return len(self.json["bufferViews"]) - 1

    def numbers(self, array, bounds=False):
        """Floats for corners, or indices."""
        if array.ndim == 1:
            array = array.astype("<u2" if array.max() < 65535 else "<u4")
            entry = {"componentType": 5123 if array.itemsize == 2 else 5125, "type": "SCALAR"}
        else:
            array = array.astype("<f4")
            entry = {"componentType": 5126, "type": f"VEC{array.shape[1]}"}
        entry |= {"bufferView": self.view(array.tobytes(), 34963 if array.ndim == 1 else 34962), "count": len(array)}
        if bounds:
            entry |= {"min": array.min(0).tolist(), "max": array.max(0).tolist()}
        self.json["accessors"].append(entry)
        return len(self.json["accessors"]) - 1

    def picture(self, pixels, quality, whole=False):
        file = io.BytesIO()
        Image.fromarray(pixels).save(file, "JPEG", quality=quality, optimize=True, subsampling=0 if whole else 2)
        self.json["images"].append({"mimeType": "image/jpeg", "bufferView": self.view(file.getvalue())})
        self.json["textures"].append({"sampler": 0, "source": len(self.json["images"]) - 1})
        return {"index": len(self.json["textures"]) - 1}

    def add(self, name, primitive):
        self.json["meshes"].append({"name": name, "primitives": [primitive]})
        self.json["nodes"].append({"name": name, "mesh": len(self.json["meshes"]) - 1})
        self.json["scenes"][0]["nodes"].append(len(self.json["nodes"]) - 1)

    def write(self, path):
        self.data += b"\0" * (-len(self.data) % 4)
        self.json["buffers"] = [{"byteLength": len(self.data)}]
        text = json.dumps(self.json, separators=(",", ":")).encode()
        text += b" " * (-len(text) % 4)
        size = 12 + 8 + len(text) + 8 + len(self.data)
        path.write_bytes(struct.pack("<III", 0x46546C67, 2, size) + struct.pack("<II", len(text), 0x4E4F534A) + text
                         + struct.pack("<II", len(self.data), 0x004E4942) + self.data)


def pack(source, target):
    baked = np.load(source)
    facts = json.loads(str(baked["facts"]))
    name = source.stem
    read = lambda d: indexed(baked[f"{d}_place"], baked[f"{d}_normal"], baked[f"{d}_uv"])
    details = {"near": read("near")}
    if facts.get("cut"):
        details["near"] = lighter(details["near"], facts["cut"], False)
    for detail in ("mid", "far"):
        # Some are made by hand, some by taking triangles away, small things have none.
        by_hand = f"{detail}_place" in baked
        mesh = read(detail) if by_hand else details["near"]
        if facts.get(detail) and len(mesh[3]) > facts[detail]:
            mesh = lighter(mesh, facts[detail], facts.get("smooth", False))
        elif not by_hand:
            continue
        details[detail] = mesh
    clouds = [baked[k] for k in sorted(baked.files) if k.startswith("hull_")]
    gap = 0.0
    if clouds:
        hulls = [few_corners(c.astype(np.float64), -np.inf) for c in clouds]
    else:
        solid = [(details[d][0].astype(np.float64), details[d][3]) for d in ("near", "mid")]
        hulls, gap = shells(*solid, facts["within"])

    glb = Glb(name)
    quality = facts.get("quality", 76)
    maps = {}
    for key in ("colour", "finish", "normal"):
        maps[key] = baked[f"map_{key}"]
        if facts.get("side", len(maps[key])) != len(maps[key]):
            maps[key] = np.asarray(Image.fromarray(maps[key]).resize((facts["side"],) * 2, Image.BOX))
    base = glb.picture(maps["colour"], quality)
    finish = glb.picture(maps["finish"], quality - 6)
    # Two of its colours are directions, which must not be blurred as colours may be.
    normal = glb.picture(maps["normal"], quality, whole=True)
    glb.json["materials"].append({
        "name": name, "normalTexture": normal, "occlusionTexture": finish,
        "pbrMetallicRoughness": {"baseColorTexture": base, "metallicRoughnessTexture": finish}})
    for detail, mesh in details.items():
        place, normal, uv, index = ordered(mesh)
        glb.add(detail, {"attributes": {"POSITION": glb.numbers(place, True), "NORMAL": glb.numbers(normal),
                                        "TEXCOORD_0": glb.numbers(uv)}, "indices": glb.numbers(index), "material": 0})
    for i, (corners, faces) in enumerate(hulls):
        glb.add(f"hull{i}", {"attributes": {"POSITION": glb.numbers(corners, True)}, "indices": glb.numbers(faces.ravel())})
    path = target / f"{name}.glb"
    glb.write(path)
    counts = " ".join(f"{d} {len(m[3])}" for d, m in details.items())
    return (f"{name}: {path.stat().st_size / 1e6:.2f} MB, {counts}, {len(hulls)} shells, {gap * 100:.1f} cm off")


def main():
    source, target = map(pathlib.Path, sys.argv[1:3])
    target.mkdir(parents=True, exist_ok=True)
    paths = [p for p in sorted(source.glob("*.npz")) if len(sys.argv) < 4 or p.stem in sys.argv[3:]]
    with ProcessPoolExecutor(3) as workers:
        for line in workers.map(pack, paths, [target] * len(paths)):
            print(line, flush=True)


if __name__ == "__main__":
    main()
