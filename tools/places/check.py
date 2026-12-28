# /// script
# requires-python = "==3.13.*"
# dependencies = ["numpy==2.5.1", "pillow==12.3.0"]
# ///
"""Proves that the files of things keep the format that the game loads.

    uv run check.py FOLDER [NAME...]

It reads the files by itself and shares no code with what wrote them. Ends with 1 if one is wrong.
"""
import io
import json
import pathlib
import struct
import sys
from concurrent.futures import ProcessPoolExecutor

import numpy as np
from PIL import Image

ALL = 14e6
# These go into the ground, so parts of them and their shells lie below it.
POSTS = {"parking_sign", "accessible_sign", "slip_sign", "bollard", "mooring_post", "jetty", "fence"}
# These hang from their top, which lies at the ground.
SUNK = {"quay_block", "quay_ladder"}
# Every shell costs time as soon as something comes near. So these have few of them, and follow the
# thing less closely: how many at most, how far the thing may stick out of them, and how far they may
# close over air, in metres. The gaps are those between rungs, legs, piles and the parts of a frame.
ROUGH = {
    "quay_ladder": (6, 0.03, 0.15),
    "bench": (8, 0.03, 0.20),
    "picnic_table": (8, 0.13, 0.25),
    "jetty": (8, 0.03, 0.25),
    "fence": (8, 0.05, 0.08),
    "boat_trailer": (16, 0.20, 0.25),
}
# What stands in a row: along which axis, and how far apart, in metres.
ROWS = {"fence": (0, 2.4), "jetty": (2, 6.0), "quay_block": (2, 3.5), "quay_ladder": (2, 3.5)}
SIZES = {5123: "<u2", 5125: "<u4", 5126: "<f4"}
WIDTHS = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}


class Wrong(Exception):
    pass


def must(true, what):
    if not true:
        raise Wrong(what)


def parsed(path):
    data = path.read_bytes()
    magic, version, size = struct.unpack_from("<III", data)
    must(magic == 0x46546C67 and version == 2 and size == len(data), "no glTF 2 binary of its stated length")
    length, kind = struct.unpack_from("<II", data, 12)
    must(kind == 0x4E4F534A, "the first chunk is no JSON")
    head = json.loads(data[20:20 + length])
    size, kind = struct.unpack_from("<II", data, 20 + length)
    must(kind == 0x004E4942, "the second chunk is no data")
    must(len(head["buffers"]) == 1 and "uri" not in head["buffers"][0], "data outside of the file")
    return head, data[28 + length:28 + length + size]


def numbers(head, data, index):
    entry = head["accessors"][index]
    view = head["bufferViews"][entry["bufferView"]]
    kind, width = SIZES[entry["componentType"]], WIDTHS[entry["type"]]
    must("byteStride" not in view, "corners are interleaved")
    array = np.frombuffer(data, kind, entry["count"] * width, view["byteOffset"] + entry.get("byteOffset", 0))
    return array.reshape(-1, width) if width > 1 else array


def distance(points, a, b, c):
    """From each point to the nearest of the triangles. Ericson, Real-Time Collision Detection, 5.1.5."""
    least = np.full(len(points), np.inf)
    ab, ac, bc = b - a, c - a, c - b
    normal = np.cross(ab, ac)
    long = (normal ** 2).sum(1)
    # A triangle without area has sides but no inside. It must not count as near to everything.
    real = long > 1e-24
    long = np.where(real, long, 1)
    dot = lambda x, y: np.einsum("...i,...i", x, y)
    for start in range(0, len(points), 64):
        p = points[start:start + 64, None]
        ap = p - a
        v = dot(np.cross(ap, ac), normal) / long
        w = dot(np.cross(ab, ap), normal) / long
        over = real & (v >= 0) & (w >= 0) & (v + w <= 1)
        found = np.where(over, dot(ap, normal) ** 2 / long, np.inf)
        for corner, side in ((a, ab), (a, ac), (b, bc)):
            q = p - corner
            t = np.clip(dot(q, side) / np.maximum(dot(side, side), 1e-30), 0, 1)
            found = np.minimum(found, ((q - t[..., None] * side) ** 2).sum(-1))
        least[start:start + 64] = np.sqrt(found.min(1))
    return least


def within(points, a, b, c):
    """Which points lie inside the solid, by the part of the view that its skin fills: van Oosterom
    and Strackee 1983. Parts that overlap count more than once, which does no harm."""
    filled = np.empty(len(points))
    for start in range(0, len(points), 64):
        p = points[start:start + 64, None]
        u, v, w = a - p, b - p, c - p
        lu, lv, lw = (np.linalg.norm(x, axis=-1) for x in (u, v, w))
        dot = lambda x, y: np.einsum("...i,...i", x, y)
        above = dot(u, np.cross(v, w))
        below = lu * lv * lw + dot(u, v) * lw + dot(v, w) * lu + dot(w, u) * lv
        filled[start:start + 64] = np.arctan2(above, below).sum(1) / (2 * np.pi)
    return filled > 0.5


def sampled(a, b, c, count, random):
    area = np.linalg.norm(np.cross(b - a, c - a), axis=1)
    pick = random.choice(len(a), count, p=area / area.sum())
    u, v = random.random((2, count, 1))
    turn = u + v > 1
    u, v = np.where(turn, 1 - u, u), np.where(turn, 1 - v, v)
    normal = np.cross(b - a, c - a)[pick] / np.maximum(area[pick, None], 1e-12)
    return a[pick] + u * (b - a)[pick] + v * (c - a)[pick], normal


def apart(surface, shells, count=1500, part=lambda p: np.full(len(p), True)):
    """How far points of the thing lie from the shells, and points of the shells from the thing.
    `part` says which points count."""
    random = np.random.default_rng(7)
    depth = lambda p, s: (p @ s[3].T - s[4]).max(1)
    points, normal = sampled(*surface, count, random)
    # Skin that lies inside another part, such as a post in its footing, is out of reach.
    points, normal = points[part(points)], normal[part(points)]
    points = points[~within(points + normal * 1e-3, *surface)]
    deep = np.stack([depth(points, s) for s in shells])
    out = deep.min(0) > 0
    skin = -deep.min(0)
    skin[out] = np.min([distance(points[out], *s[:3]) for s in shells], 0)
    skins, ends = [], []
    for i, s in enumerate(shells):
        p, _ = sampled(*s[:3], max(count // len(shells), 24), random)
        free = [depth(p, o) > 1e-3 for j, o in enumerate(shells) if j != i]
        p = p[np.all(free, 0)] if free else p
        # Where two shells meet inside the thing nothing can touch them. A shell that is too small
        # shows from the other side, in `skin`.
        p = p[part(p)]
        p = p[~within(p, *surface)]
        skins.append(distance(p, *surface))
        ends.append(p)
    return skin, deep.min(0), points, np.concatenate(skins), np.concatenate(ends)


def check(path):
    name = path.stem
    head, data = parsed(path)
    must(not head.get("extensionsRequired"), "needs an extension")
    must(len(head["scenes"]) == 1 and sorted(head["scenes"][0]["nodes"]) == list(range(len(head["nodes"]))), "nodes are nested")
    meshes = {}
    for node in head["nodes"]:
        must(set(node) <= {"name", "mesh"}, f"{node['name']} has a transform or children")
        must(node["name"] not in meshes, f"two nodes are called {node['name']}")
        meshes[node["name"]] = head["meshes"][node["mesh"]]
    details = [n for n in ("near", "mid", "far") if n in meshes]
    hulls = [n for n in meshes if n.startswith("hull")]
    must("near" in details and ("mid" not in details or "far" in details), f"details are {details}")
    must(hulls and hulls == [f"hull{i}" for i in range(len(hulls))], f"shells are {hulls}")
    must(len(details) + len(hulls) == len(meshes), "nodes with other names")

    # Textures
    must(len(head["materials"]) == 1, "not one material")
    material = head["materials"][0]
    must(material.get("alphaMode", "OPAQUE") == "OPAQUE", "is not opaque")
    sides = set()
    finish = material["pbrMetallicRoughness"]
    for key, slot in (("base", finish["baseColorTexture"]), ("rough", finish["metallicRoughnessTexture"]), ("normal", material["normalTexture"])):
        image = head["images"][head["textures"][slot["index"]]["source"]]
        view = head["bufferViews"][image["bufferView"]]
        picture = Image.open(io.BytesIO(data[view["byteOffset"]:view["byteOffset"] + view["byteLength"]]))
        must(image["mimeType"] == "image/jpeg" and picture.format == "JPEG" and picture.mode == "RGB", f"{key} is no JPEG in colour")
        must(picture.size in ((512, 512), (1024, 1024)), f"{key} is {picture.size}")
        sides.add(picture.size[0])
        mean = np.asarray(picture).reshape(-1, 3).mean(0)
        if key == "normal":
            must(abs(mean[0] - 128) < 14 and abs(mean[1] - 128) < 14 and mean[2] > 200, f"normals lean, mean {mean.round()}")
    must(len(sides) == 1, "textures of different sizes")

    # Details
    counts, surface = {}, None
    for detail in details:
        (part,) = meshes[detail]["primitives"]
        must(part.get("mode", 4) == 4 and part["material"] == 0, f"{detail}: no triangles with material 0")
        attributes = part["attributes"]
        must({"POSITION", "NORMAL", "TEXCOORD_0"} <= set(attributes) <= {"POSITION", "NORMAL", "TEXCOORD_0", "COLOR_0"}, f"{detail} has {set(attributes)}")
        place, normal, uv = (numbers(head, data, attributes[k]) for k in ("POSITION", "NORMAL", "TEXCOORD_0"))
        index = numbers(head, data, part["indices"])
        must(place.dtype == normal.dtype == uv.dtype == np.dtype("<f4"), f"{detail}: corners are not f32")
        must(place.shape[1] == normal.shape[1] == 3 and uv.shape[1] == 2 and len(place) == len(normal) == len(uv), f"{detail}: shapes")
        must(index.dtype.kind == "u" and len(index) % 3 == 0 and index.max() < len(place), f"{detail}: indices")
        must(all(np.isfinite(x).all() for x in (place, normal, uv)), f"{detail}: numbers that are none")
        must(np.abs(np.linalg.norm(normal, axis=1) - 1).max() < 2e-3, f"{detail}: normals are not of length 1")
        must(uv.min() > -1e-4 and uv.max() < 1 + 1e-4, f"{detail}: texture places leave the picture")
        entry = head["accessors"][attributes["POSITION"]]
        must(np.allclose(entry["min"], place.min(0)) and np.allclose(entry["max"], place.max(0)), f"{detail}: stated bounds")
        a, b, c = (place[index.reshape(-1, 3)[:, i]].astype(np.float64) for i in range(3))
        face = np.cross(b - a, c - a)
        empty = int((np.linalg.norm(face, axis=1) < 1e-11).sum())
        must(not empty, f"{detail}: {empty} triangles without area")
        lit = (face * normal[index.reshape(-1, 3)[:, 0]]).sum(1)
        must((lit * np.linalg.norm(face, axis=1)).sum() > 0 and (lit < 0).mean() < 0.1, f"{detail}: {(lit < 0).mean():.0%} of the faces look away from their normals")
        counts[detail] = len(a)
        if detail == "near":
            surface = a, b, c
            low, high, whole = place.min(0), place.max(0), place
        else:
            # What a player sees from 12 and from 40 m: about 1.5 pixels, or 2.5 % of a large thing.
            # What the ground hides may be missing.
            seen, _ = sampled(*surface, 1500, np.random.default_rng(5))
            seen = seen[(seen[:, 1] > -0.05) | (name in SUNK) | (name == "jetty")][:500]
            lost = np.quantile(distance(seen, a, b, c), 0.95)
            allowed = max(0.025 if detail == "mid" else 0.05, (0.012 if detail == "mid" else 0.025) * float(max(high - low)))
            must(lost <= allowed, f"{detail} has lost parts of near, {lost * 100:.1f} cm where {allowed * 100:.1f} would not show")
            # Of posts only what stands above the ground, a far one may end there.
            tops = [p[p[:, 1] > 0.03] if name in POSTS else p for p in (place, whole)]
            ends = [np.stack([p.min(0), p.max(0)]) for p in tops]
            if name in POSTS:
                ends[0][0, 1] = ends[1][0, 1]
            must(np.abs(ends[0] - ends[1]).max() < 0.08, f"{detail} has another size than near")
    must(sorted(counts.values(), reverse=True) == list(counts.values()), f"a far detail is heavier: {counts}")
    size = high - low
    if name in SUNK:
        must(abs(high[1]) < 0.005 and low[1] < -1, f"its top is at {high[1]:.3f} m")
    elif name in POSTS:
        must(low[1] < -0.1 and high[1] > 0.1, "is a post and does not reach into the ground")
    else:
        must(abs(low[1]) < 0.005, f"its foot is at {low[1]:.3f} m")
    middle = (low + high)[[0, 2]] / 2
    must((np.abs(middle) < np.maximum(size[[0, 2]] * 0.15, 0.06)).all(), f"its middle is at {middle.round(2)}")

    # Shells
    shells = []
    for hull in hulls:
        (part,) = meshes[hull]["primitives"]
        must(set(part["attributes"]) == {"POSITION"} and "material" not in part, f"{hull}: more than places")
        place = numbers(head, data, part["attributes"]["POSITION"]).astype(np.float64)
        index = numbers(head, data, part["indices"]).reshape(-1, 3).astype(np.int64)
        must(4 <= len(place) <= 32, f"{hull} has {len(place)} corners")
        must(set(index.ravel()) == set(range(len(place))), f"{hull} has corners without a face")
        sides = [(f[i], f[(i + 1) % 3]) for f in index for i in range(3)]
        must(len(set(sides)) == len(sides) and {(j, i) for i, j in sides} == set(sides), f"{hull} is not closed")
        a, b, c = (place[index[:, i]] for i in range(3))
        normal = np.cross(b - a, c - a)
        big = np.linalg.norm(normal, axis=1)
        real = big > 1e-9
        normal, a0 = normal[real] / big[real, None], a[real]
        over = ((place[:, None] - a0) * normal).sum(-1).max()
        must(over < 1e-3, f"{hull} is not convex by {over * 1000:.1f} mm, or inside out")
        must(name in POSTS | SUNK or place[:, 1].min() > -1e-3, f"{hull} reaches below the ground")
        shells.append((a, b, c, normal, (normal * a0).sum(1)))
    if name in ROWS:
        axis, pitch = ROWS[name]
        reach = [f(p[:, axis]) for s in shells for p in s[:3] for f in (np.min, np.max)]
        # Shells that stand in the shells of the next one would push both apart.
        must(max(reach) - min(reach) <= pitch + 1e-4, f"shells are {max(reach) - min(reach):.2f} m long and stand {pitch} m apart")
    if name in ROWS and size[axis] > pitch + 0.01:
        # It reaches into the next ones, so it is judged between two of its kind.
        steps = [np.eye(3)[axis] * pitch * k for k in (-1, 0, 1)]
        surface = [np.concatenate([p + step for step in steps]) for p in surface]
        row = [(a + step, b + step, c + step, n, far + n @ step) for a, b, c, n, far in shells for step in steps]
        skin, deep, _, skins, _ = apart(surface, row, 4500, lambda p: np.abs(p[:, axis]) < pitch / 2)
    else:
        skin, deep, _, skins, _ = apart(surface, shells)
    over, under = deep > 0, np.maximum(-deep, 0)
    out = float(np.quantile(np.where(over, skin, 0), 0.99))
    air = float(max(np.quantile(under, 0.99), np.quantile(skins, 0.99) if len(skins) else 0))
    stone = name.startswith(("rock", "boulder", "cobble"))
    limit = 0.10 if name.startswith("boulder") else 0.05 if stone else 0.03
    most, most_out, most_air = ROUGH.get(name, (8, limit, limit))
    must(len(shells) <= most, f"{len(shells)} shells, {most} are allowed")
    must(out <= most_out, f"sticks {out * 100:.1f} cm out of its shells")
    must(air <= most_air, f"shells close over {air * 100:.1f} cm of air")
    weight = path.stat().st_size
    must(weight <= 1.2e6, f"{weight / 1e6:.2f} MB")
    return (f"{name:16} {weight / 1e6:5.2f} MB  {'/'.join(str(counts.get(d, '-')) for d in ('near', 'mid', 'far')):>16}  "
            f"{size[0]:5.2f} x {size[1]:5.2f} x {size[2]:5.2f} m  y from {low[1]:5.2f}  {max(sides_of(head, data)):4} px  "
            f"{len(hulls):2} shells, {out * 100:.1f} cm out, {air * 100:.1f} over air"), weight


def sides_of(head, data):
    for image in head["images"]:
        view = head["bufferViews"][image["bufferView"]]
        yield Image.open(io.BytesIO(data[view["byteOffset"]:view["byteOffset"] + view["byteLength"]])).size[0]


def judged(path):
    try:
        return check(path)
    except Wrong as wrong:
        return f"{path.stem:16} WRONG: {wrong}", None


def main():
    folder, *names = sys.argv[1:]
    paths = [p for p in sorted(pathlib.Path(folder).glob("*.glb")) if not names or p.stem in names]
    must(paths, "there are no files")
    with ProcessPoolExecutor(4) as workers:
        results = list(workers.map(judged, paths))
    print("\n".join(line for line, _ in results))
    total = sum(p.stat().st_size for p in pathlib.Path(folder).glob("*.glb"))
    print(f"{len(paths)} files checked, {sum(w is None for _, w in results)} wrong, {total / 1e6:.2f} MB in the folder")
    sys.exit(total > ALL or any(w is None for _, w in results))


if __name__ == "__main__":
    main()
