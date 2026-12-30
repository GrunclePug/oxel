"""Packs the pictures and models of the forest floor.

uv run --with numpy --with pillow --with scipy --with rectpack --with meshoptimizer==0.2.30a0 floor_pack.py SCANS REPOSITORY

Reads what floor_pictures.py and floor_solids.py left in SCANS/pictures and writes, below
REPOSITORY/crates/oxel-plants, assets/floor-{1,2}-{colour,relief}.jpg, assets/floor.bin and the
end of src/shape/pictures.rs.

floor.bin, little endian: b"FLOR", then five u32, the count of models, cuts, vertices and
triangles, and 0. Then

  models    name [u8; 16], first cut u32, count of cuts u32, how it stands u32 (0 a plant, 1 it
            lies on the ground like a cloth, 2 a stiff thing), radius and height f32 in metres,
            what one of them hides of the ground seen from above f32 in m2, its mean colour
            [f32; 3], linear, and 0 u32
  cuts      from fine to coarse: first and count of indices, first vertex, 0, all u32, and up to
            how many metres a pixel may cover on it f32. The cuts of a plant are the beginnings of
            one list, since its pieces go by rank
  vertices  24 bytes: x y z and the rank of its piece as i16, in 1/8192 m and 1/32767. The foot of
            its piece x z as i16. Place on the page as u16 from the left and the top. Normal as
            i8, and the way that the face of an upright piece looks, over pi. Then u8 for how far
            it bends, how open to the sky it is, dice of the piece, and its page, with 128 on a
            cut-out
  indices   u16, three to a triangle, counted from the first vertex of the cut
"""
import json
import math
import pathlib
import random
import re
import struct
import sys

from blades import blades
import numpy as np
import rectpack
from PIL import Image
from scipy import ndimage

SCANS, REPO = map(pathlib.Path, sys.argv[1:3])
SIDE, PAD = 2048, 6
HERE = SCANS / "pictures"
R = random.Random(5)
UNIT = 8192


def light(v):
    v = np.asarray(v, np.float32) / 255
    return np.where(v <= 0.04045, v / 12.92, ((v + 0.055) / 1.055) ** 2.4)


# --- Pictures -----------------------------------------------------------------------------------

LOBED = ("moss-a", "moss-b", "sorrel", "celandine", "needles", "litter-birch", "litter-oak")


def lobes(name, size):
    """An outline with bays in it. From afar a round one shows as what it is."""
    dice = np.random.default_rng(list(name.encode()))
    y, x = (np.mgrid[:size[0], :size[1]].T / np.array(size) * 2 - 1).T
    bumps = sum(share * ndimage.zoom(dice.uniform(-1, 1, (n, n)), [(s + 1) / n for s in size], order=3)[:size[0], :size[1]]
                for n, share in ((5, 0.42), (9, 0.24)))
    return np.clip((0.70 + bumps - np.hypot(x, y)) * 14 + 0.5, 0, 1)


def cut_out(name):
    colour = np.asarray(Image.open(HERE / f"{name}-colour.png").convert("RGBA"))
    normal = np.asarray(Image.open(HERE / f"{name}-normal.png").convert("RGBA"))
    whole = colour[..., 3] > 200
    if not whole.any():
        whole = colour[..., 3] > 60
    if name in LOBED:
        colour = np.array(colour)
        colour[..., 3] = np.uint8(colour[..., 3] * lobes(name, colour.shape[:2]))
        whole = colour[..., 3] > 200
    near = ndimage.distance_transform_edt(~whole, return_distances=False, return_indices=True)
    return colour[..., :3][tuple(near)], normal[..., :3][tuple(near)], colour[..., 3], near


def of_scan(name, box, side, dye=(1, 1, 1), grey=0.0):
    folder = SCANS / "ph" / name / "textures"
    out = []
    for kind in ("diff", "nor_gl"):
        img = Image.open(folder / f"{name}_{kind}_2k.jpg").convert("RGB")
        w, h = img.size
        img = img.crop([round(b * s) for b, s in zip(box, (w, h, w, h))]).resize(side, Image.LANCZOS)
        out.append(np.asarray(img))
    pale = out[0] @ np.array([0.3, 0.6, 0.1])
    out[0] = out[0] * (1 - grey) + pale[..., None] * grey
    out[0] = np.uint8(np.clip(out[0] * np.array(dye) ** (1 / 2.2), 0, 255))
    return out[0], out[1], np.full(side[::-1], 255, np.uint8), None


def cone_picture():
    """Scales of a spruce cone in rows, each lighter at its rim."""
    h, w = 160, 224
    v, u = np.mgrid[0:h, 0:w].astype(np.float32)
    rows, count = 14, 9
    r = u / w * rows  # The cone lies along the picture.
    c = v / h * count + 0.5 * (np.floor(r) % 2)
    x, y = c % 1 - 0.5, r % 1
    rim = y - (1 - 1.5 * x * x)
    shade = np.clip(0.45 + 0.75 * y - 1.6 * np.maximum(rim, 0) * 3, 0.2, 1.1)
    noise = np.random.default_rng(3).normal(0, 0.06, (h, w))
    lin = np.array([0.20, 0.10, 0.048])[None, None] * (shade + ndimage.gaussian_filter(noise, 0.7))[..., None]
    rgb = np.uint8(255 * np.clip(lin, 0, 1) ** (1 / 2.2))
    n = np.dstack([-0.35 * np.ones_like(x), -0.9 * x, np.ones_like(x)])
    n /= np.linalg.norm(n, axis=2, keepdims=True)
    return rgb, np.uint8(127.5 + 127.5 * n), np.full((h, w), 255, np.uint8), None


THIRD = 1 / 3
MOSSY = lambda i, j: (i * THIRD, j * THIRD, (i + 1) * THIRD, (j + 1) * THIRD)
SOLIDS = {
    "stump": ("tree_stump_01", (0, 0, 1, 1), (512, 512)),
    "log": ("dead_tree_trunk_02", (0, 0, 1, 1), (512, 512)),
    "branch": ("dry_branches_medium_01", (0, 0, 1, 1), (384, 384)),
    "bark": ("bark_debris_01", (0, 0, 1, 1), (320, 320)),
    # Salt and sun take the bark and the brown of wood that the sea has carried.
    "drift-a": ("dead_tree_trunk", (0, 0, 1, 1), (384, 384), (5.4, 5.2, 4.9), 0.8),
    "drift-b": ("dry_branches_medium_01", (0, 0, 1, 1), (256, 256), (2.6, 2.5, 2.4), 0.8),
}


def pack():
    """All pictures on two pages, and where each lies: page, left, top, right, bottom."""
    pieces = {p.stem: cut_out(p.stem) for p in sorted(HERE.glob("*.json")) if p.stem != "solids"}
    sizes = {n: json.loads((HERE / f"{n}.json").read_text())["size"] for n in pieces}
    solids = json.loads((HERE / "solids.json").read_text())
    for name, (scan, *how) in SOLIDS.items():
        pieces[name] = of_scan(scan, *how)
    # The scan of stones has each on a cell of its own.
    for name in ("stone-a", "stone-b", "stone-c"):
        uv = np.array([c[6:8] for c in solids[name]["levels"][0]["corners"]])
        cell = np.floor(np.median(uv, axis=0) * 3).astype(int)
        box = MOSSY(*cell)
        pieces[name] = of_scan("rock_moss_set_02", box, (256, 256))
        for level in solids[name]["levels"]:
            for c in level["corners"]:
                c[6], c[7] = (min(max((c[6 + k] - box[k]) * 3, 0.0), 1.0) for k in (0, 1))
    pieces["cone"] = cone_picture()
    p = rectpack.newPacker(rotation=False, sort_algo=rectpack.SORT_LSIDE)
    for name, piece in pieces.items():
        h, w = piece[2].shape
        p.add_rect(w + 2 * PAD, h + 2 * PAD, name)
    p.add_bin(SIDE, SIDE, 2)
    p.pack()
    placed = {r[5]: r for r in p.rect_list()}
    missing = set(pieces) - set(placed)
    assert not missing, f"no room for {missing}"
    pages = [[np.zeros((SIDE, SIDE, 3), np.uint8) for _ in range(2)] for _ in range(2)]
    for page in pages:
        page[0][:] = (90, 80, 60)
        page[1][:] = (128, 128, 0)
    where = {}
    for name, (page, x, y, w, h, _) in placed.items():
        colour, normal, cover, _ = pieces[name]
        grow = lambda a, mode: np.pad(a, ((PAD, PAD), (PAD, PAD)) + ((0, 0),) * (a.ndim - 2), mode)
        solid = cover.min() == 255
        relief = np.dstack([normal[..., 0], normal[..., 1], cover])
        relief = grow(relief, "edge")
        if not solid:
            relief[:PAD, :, 2] = relief[-PAD:, :, 2] = 0
            relief[:, :PAD, 2] = relief[:, -PAD:, 2] = 0
        spot = np.s_[y:y + h, x:x + w]
        pages[page][0][spot], pages[page][1][spot] = grow(colour, "edge"), relief
        where[name] = (page, *((np.array([x + PAD, y + PAD, x + w - PAD, y + h - PAD])) / SIDE))
    used = sum(r[3] * r[4] for r in placed.values()) / (2 * SIDE * SIDE)
    print(f"{len(pieces)} pictures fill {used:.0%} of the pages")
    return pages, where, sizes, solids


# --- Models -------------------------------------------------------------------------------------

class Shape:
    """Pieces that go one by one, the highest rank first."""
    def __init__(self, stands):
        self.stands, self.pieces = stands, []

    def add(self, corners, faces, rank=0.0, tone=None):
        """Corners are x y z, foot x z, u v, normal, bends, open, page with 128 if cut out.
        Those of an upright piece end in the way that its face looks."""
        self.pieces.append((rank, tone if tone is not None else R.random(), corners, faces))


def spot(where, name, u, v):
    page, left, top, right, bottom = where[name]
    return left + u * (right - left), top + v * (bottom - top), page


def up(n):
    long = math.sqrt(sum(k * k for k in n)) or 1
    return [k / long for k in n]


def card(shape, where, sizes, name, foot, yaw, lean, bend, size=1.0, steps=3, rank=0.0, across=1,
         fold=0.0, sunk=0.01, stiff=1.0, wide=1.0):
    """An upright picture on its foot. It leans out along `yaw` and bends over as far again as
    `bend` on its way up, both in radians. With two `across` it is folded along its middle."""
    w, h = (s * size for s in sizes[name])
    w *= wide
    c, s = math.cos(yaw), math.sin(yaw)
    out, side = (c, s), (-s, c)
    y, r = -sunk, 0.0
    corners, faces = [], []
    for j in range(steps + 1):
        t = j / steps
        a = lean + bend * t
        if j:
            y += h / steps * math.cos(a - bend / steps / 2)
            r += h / steps * math.sin(a - bend / steps / 2)
        for i in range(across + 1):
            k = i / across - 0.5
            drop = fold * abs(k) * w * 2
            x = foot[0] + out[0] * (r + drop * math.cos(a)) + side[0] * k * w
            z = foot[1] + out[1] * (r + drop * math.cos(a)) + side[1] * k * w
            u, v, page = spot(where, name, i / across, 1 - t)
            # Light comes from above on a meadow, whichever way its blades look.
            face = [-math.cos(a) * out[0], math.sin(a), -math.cos(a) * out[1]]
            around = [0.55 * (out[0] * (0.3 + t) + side[0] * k), 1.0, 0.55 * (out[1] * (0.3 + t) + side[1] * k)]
            n = up([0.35 * f * (1 if face[1] >= 0 else -1) + g for f, g in zip(face, around)])
            corners.append((x, y - drop * math.sin(a), z, *foot, u, v, *n, stiff * t ** 1.5, 0.25 + 0.75 * t, page + 128, yaw))
    row = across + 1
    for j in range(steps):
        for i in range(across):
            a = j * row + i
            faces += [(a, a + 1, a + row + 1), (a, a + row + 1, a + row)]
    shape.add(corners, faces, rank)


def cloth(shape, where, sizes, name, cells, high, turn=0.0, size=1.0, rank=0.0, low=0.0, rough=0.0, bends=0.0):
    """A picture from above that lies on the ground, `high` metres above it within."""
    w, h = (s * size for s in sizes[name])
    c, s = math.cos(turn), math.sin(turn)
    corners, faces = [], []
    for j in range(cells + 1):
        for i in range(cells + 1):
            u, v = i / cells, j / cells
            # Corners of the square have nothing on them.
            x, z = (u - 0.5) * w, (v - 0.5) * h
            r = min(1.0, 2 * math.hypot(u - 0.5, v - 0.5))
            y = low + high * (1 - r ** 2.5) + (R.uniform(-rough, rough) if r < 0.8 else 0)
            x, z = c * x - s * z, s * x + c * z
            pu, pv, page = spot(where, name, u, v)
            slope = 2.2 * high * r / (0.5 * w)
            n = up([slope * x / (0.5 * w), 1, slope * z / (0.5 * w)])
            corners.append((x, y, z, x, z, pu, pv, *n, bends, 0.75 + 0.25 * (1 - r), page + 128))
    row = cells + 1
    for j in range(cells):
        for i in range(cells):
            us = [(i + a) / cells - 0.5 for a in (0, 1)]
            vs = [(j + a) / cells - 0.5 for a in (0, 1)]
            if min(math.hypot(a, b) for a in us for b in vs) > 0.5:
                continue
            a = j * row + i
            faces += [(a, a + row + 1, a + 1), (a, a + row, a + row + 1)]
    shape.add(corners, faces, rank)


def ring(count, inner, outer):
    """Places on a disc that keep apart, from the middle outwards, each with the way out."""
    for i in range(count):
        a = i * 2.39996 + R.uniform(-0.3, 0.3)
        yield (r := inner + (outer - inner) * math.sqrt((i + 0.5) / count)) * math.cos(a), r * math.sin(a), a, r / outer


def models(where, sizes, solids):
    all_of = {}

    def plant(name, stands=0):
        R.seed(name)
        all_of[name] = Shape(stands)
        return all_of[name], lambda *a, **k: card(all_of[name], where, sizes, *a, **k), lambda *a, **k: cloth(
            all_of[name], where, sizes, *a, **k)

    def ranks(count, whole):
        """The first so many stay, the others go one after another."""
        order = list(range(count))
        R.shuffle(order)
        return [max(0.0, (o - whole + 1) / (count - whole + 1)) for o in order]

    def tuft(name, kinds, count, whole, reach, size, steps, lean, bend, **more):
        _, put, _ = plant(name)
        for (x, z, a, t), rank in zip(ring(count, 0.01, reach), ranks(count, whole)):
            put(R.choice(kinds), (x, z), a + R.uniform(-0.5, 0.5), lean[0] + (lean[1] - lean[0]) * t + R.uniform(-0.08, 0.08),
                R.uniform(*bend), size * R.uniform(0.8, 1.1), steps, rank, **more)

    tuft("grass-tall", ["grass-tall-a", "grass-tall-b", "grass-tall-a"], 10, 3, 0.15, 0.95, 3, (0.05, 0.50), (0.2, 0.7), wide=0.8)
    tuft("grass-dry", ["grass-dry", "grass-dry", "grass-tall-b"], 10, 3, 0.14, 0.95, 3, (0.05, 0.6), (0.3, 0.9), wide=0.8)
    tuft("grass-short", ["grass-short-a", "grass-short-b"], 8, 2, 0.13, 1.0, 2, (0.05, 0.75), (0.1, 0.5))
    for name, kinds, count, size in (("fern", ["fern-a", "fern-b"], 10, 1.0), ("fern-small", ["fern-b", "fern-a"], 6, 0.6)):
        shape, put, _ = plant(name)
        rank = ranks(count, 4)
        for i in range(count):
            a = 2 * math.pi * i / count + R.uniform(-0.2, 0.2)
            put(R.choice(kinds), (0.03 * math.cos(a), 0.03 * math.sin(a)), a, R.uniform(0.25, 0.55), R.uniform(0.7, 1.15),
                size * R.uniform(0.75, 1.08), 6, rank[i], across=2, fold=0.18, stiff=0.8)
        for i in range(2 if name == "fern" else 1):
            a = R.uniform(0, 6.28)
            put("fern-dry", (0.03 * math.cos(a), 0.03 * math.sin(a)), a, 1.1, 0.42, size * 0.8, 4, 0.97, across=2, fold=0.1, stiff=0.3)
    _, put, _ = plant("bilberry")
    # Its leaves are 1 to 3 cm long, so a bush takes many small twigs, each at a height of its own.
    for (x, z, a, t), rank in zip(ring(16, 0.02, 0.22), ranks(16, 5)):
        put(R.choice(("bilberry-a", "bilberry-b")), (x, z), a + R.uniform(-0.6, 0.6), 0.1 + 0.5 * t, R.uniform(0, 0.4),
            R.uniform(0.42, 0.6), 1, rank, sunk=0.02 - R.uniform(0, 0.12) * (1 - t), stiff=0.45)
    tuft("heather", ["heather-a", "heather-b", "heather-b"], 8, 3, 0.15, 1.0, 2, (0.05, 0.6), (0.0, 0.25), stiff=0.4)
    for name, picture, count, reach, size, steps in (("nettle", "nettle", 6, 0.14, 1.0, 3), ("fir", "fir", 3, 0.0, 1.0, 1),
                                                     ("birchling", "birchling", 3, 0.02, 1.0, 2), ("oakling", "oakling", 3, 0.02, 1.0, 2)):
        _, put, _ = plant(name)
        # Pictures of a plant from two sides, which cross in its stem.
        for i in range(count):
            a = math.pi * i / 3 + R.uniform(-0.1, 0.1)
            b = R.uniform(0, 6.28)
            r = reach * (0.3 + 0.7 * R.random()) if i > 1 else 0
            put(picture, (r * math.cos(b), r * math.sin(b)), a, 0.0, 0.05, size * (1 if i < 2 else R.uniform(0.7, 1)), steps,
                0.0 if i < 2 else 0.5, stiff=0.5)
    for name, kind in (("moss-a", "moss-a"), ("moss-b", "moss-b")):
        shape, put, lay = plant(name, 1)
        lay(kind, 6, 0.035, rough=0.008)
        for x, z, a, t in ring(11, 0.1, 0.37):
            put("moss-side", (x, z), a + R.uniform(-0.6, 0.6), 0.25, 0.3, R.uniform(0.8, 1.1), 1, 0.2 + 0.8 * R.random(), sunk=-0.02 * (1 - t), stiff=0.0)
    for name, high in (("needles", 0.012), ("litter-birch", 0.018), ("litter-oak", 0.028)):
        _, _, lay = plant(name, 1)
        lay(name, 5, high, rough=0.3 * high, low=0.002)
    for name, kind in (("sorrel", "sorrel"), ("celandine", "celandine")):
        _, _, lay = plant(name, 1)
        # Two storeys of leaves, so that one sees between them.
        lay(kind, 4, 0.045, turn=0.4, size=1.0, low=0.02, rough=0.008, bends=0.3)
        lay(kind, 3, 0.02, turn=2.3, size=0.95, low=0.005, rank=0.5, bends=0.15)
    # A low bank of weed, with strands that stick out of it.
    _, _, lay = plant("wrack", 1)
    lay("wrack", 7, 0.055, rough=0.018, low=0.004)
    lay("wrack", 4, 0.025, turn=math.pi + 0.2, size=0.85, low=0.002, rank=0.5, rough=0.008)
    tuft("marram", ["marram"], 9, 3, 0.13, 1.0, 3, (0.03, 0.40), (0.1, 0.55), stiff=0.7)
    _, put, lay = plant("dandelion", 1)
    lay("dandelion", 4, 0.03, low=0.012, rough=0.006, bends=0.2)
    for name, kind, count, size in (("leaves-birch", "leaf-birch", 7, 1.0), ("leaves-oak", "leaf-oak", 5, 1.0)):
        shape, _, _ = plant(name)
        for (x, z, a, t), rank in zip(ring(count, 0.03, 0.30), ranks(count, 1)):
            w = sizes[kind][0] * size * R.uniform(0.8, 1.15)
            tilt, cup, c, s = R.uniform(-0.3, 0.3), R.uniform(0.1, 0.35), math.cos(a), math.sin(a)
            corners = []
            for i, (u, k) in enumerate((u, k) for u in (0, 0.5, 1) for k in (0, 1)):
                px, pz = (u - 0.5) * w, (k - 0.5) * w
                y = 0.012 + abs(u - 0.5) * cup * w * 2 + tilt * pz
                pu, pv, page = spot(where, kind, u, k)
                n = up([(-1 if u > 0.5 else 1 if u < 0.5 else 0) * cup * 2 * c + tilt * s, 1, -tilt * c])
                corners.append((x + c * px - s * pz, y, z + s * px + c * pz, x, z, pu, pv, *n, 0.0, 1.0, page + 128))
            shape.add(corners, [(0, 1, 3), (0, 3, 2), (2, 3, 5), (2, 5, 4)], rank)
    for name, thing in solids.items():
        picture = name if name in where else name.split("-")[0]
        levels = []
        for level in thing["levels"]:
            corners = []
            for x, y, z, nx, ny, nz, u, v in level["corners"]:
                pu, pv, page = spot(where, picture, min(max(u, 0.0), 1.0), min(max(v, 0.0), 1.0))
                corners.append((x, y, z, 0, 0, pu, pv, *up((nx, ny, nz)), 0.0, 1.0, page))
            levels.append((corners, level["faces"]))
        all_of[name] = levels
    return all_of


def seen_from_above(corners, faces, pages):
    """What it hides of the ground, m2, and its mean colour, linear."""
    step = 0.004
    p = np.array([c[:3] for c in corners], np.float32)
    uv = np.array([c[5:7] for c in corners], np.float32) * SIDE
    page = [c[12] & 127 for c in corners]
    low = p.min(0)
    size = np.ceil((p.max(0) - low)[[0, 2]] / step).astype(int) + 1
    top = np.full(size, -1e9, np.float32)
    shown = np.zeros((*size, 3), np.float32)
    for f in faces:
        a, b, c = (p[i][[0, 2]] for i in f)
        first = np.floor((np.minimum(np.minimum(a, b), c) - low[[0, 2]]) / step).astype(int)
        last = np.ceil((np.maximum(np.maximum(a, b), c) - low[[0, 2]]) / step).astype(int)
        x, z = np.mgrid[first[0]:last[0] + 1, first[1]:last[1] + 1]
        q = np.stack([x, z], -1) * step + low[[0, 2]]
        area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])
        if abs(area) < 1e-9:
            continue
        wb = ((q[..., 0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (q[..., 1] - a[1])) / area
        wc = ((b[0] - a[0]) * (q[..., 1] - a[1]) - (q[..., 0] - a[0]) * (b[1] - a[1])) / area
        wa = 1 - wb - wc
        inside = (wa >= 0) & (wb >= 0) & (wc >= 0) & (x < size[0]) & (z < size[1])
        if not inside.any():
            continue
        mix = lambda v: sum(w[inside][:, None] * v[i] for w, i in zip((wa, wb, wc), f))
        t = np.clip(mix(uv).astype(int), 0, SIDE - 1)
        colour, relief = pages[page[f[0]]]
        there = (relief[t[:, 1], t[:, 0], 2] > 127)
        y = sum(w[inside] * p[i][1] for w, i in zip((wa, wb, wc), f))
        xs, zs = x[inside], z[inside]
        over = there & (y > top[xs, zs]) & (y > 0)
        top[xs[over], zs[over]] = y[over]
        shown[xs[over], zs[over]] = light(colour[t[over, 1], t[over, 0]])
    hit = top > -1e8
    return float(hit.sum() * step * step), shown[hit].mean(0) if hit.any() else np.zeros(3)


def binary(all_of, pages):
    vertices, indices, cuts, table = [], [], [], []

    def write(corners, rank, tone):
        out = bytearray()
        for x, y, z, fx, fz, u, v, nx, ny, nz, bends, openness, page, *yaw in corners:
            faces = math.remainder(yaw[0], 2 * math.pi) / math.pi if yaw else 0
            whole = [max(-32767, min(32767, round(k * UNIT))) for k in (x, y, z)]
            out += struct.pack("<4h2h2H4b4B", *whole, round(rank * 32767), round(fx * UNIT), round(fz * UNIT),
                               round(min(u, 1) * 65535), round(min(v, 1) * 65535), *(round(127 * n) for n in (nx, ny, nz, faces)),
                               round(255 * bends), round(255 * min(1, openness)), round(255 * tone), page)
        return bytes(out)
    for name, shape in all_of.items():
        first = len(cuts)
        if isinstance(shape, list):
            # The coarser ones where nobody sees the difference any more, some 1.5 pixels.
            untils = {3: (0.0035, 0.012, 1e9), 2: (0.004, 1e9)}[len(shape)]
            stands, whole = 2, shape[0]
            for (corners, faces), until in zip(shape, untils):
                cuts.append((len(indices), 3 * len(faces), sum(len(v) for v in vertices) // 24, until))
                vertices.append(write(corners, 0.0, 0.5))
                indices += [i for f in faces for i in f]
        else:
            stands = shape.stands
            shape.pieces.sort(key=lambda p: p[0])
            base = sum(len(v) for v in vertices) // 24
            start, corners, faces, ends = len(indices), [], [], []
            for rank, tone, own, own_faces in shape.pieces:
                faces += [[i + len(corners) for i in f] for f in own_faces]
                corners += own
                vertices.append(write(own, rank, tone))
                ends.append((rank, 3 * len(faces)))
            indices += [i for f in faces for i in f]
            whole = (corners, faces)
            # Everything, then what is left of it at two thirds, one third and none of the ranks.
            for keep in (1.01, 0.67, 0.34, 0.01):
                cuts.append((start, max(e for r, e in ends if r <= keep), base, keep))
        corners, faces = whole
        hides, colour = seen_from_above(corners, faces, pages)
        radius = max(math.hypot(c[0], c[2]) for c in corners)
        high = max(c[1] for c in corners)
        table.append((name, first, len(cuts) - first, stands, radius, high, hides, *colour))
        print(f"{name:14} {len(faces):5} triangles, {radius:.2f} m, {high:.2f} m high, hides {hides:.3f} m2,", np.round(colour, 3))
    vertices = b"".join(vertices)
    out = b"FLOR" + struct.pack("<5I", len(table), len(cuts), len(vertices) // 24, len(indices) // 3, 0)
    for name, first, count, stands, radius, high, hides, r, g, b in table:
        out += struct.pack("<16s3I6fI", name.encode(), first, count, stands, radius, high, hides, r, g, b, 0)
    for first, count, base, until in cuts:
        out += struct.pack("<4If", first, count, base, 0, until)
    return out + vertices + np.array(indices, "<u2").tobytes()


# --- What the game reads ------------------------------------------------------------------------

def main():
    pages, where, sizes, solids = pack()
    crate = REPO / "crates" / "oxel-plants"
    for i, (colour, relief) in enumerate(pages, 1):
        Image.fromarray(colour).save(crate / "assets" / f"floor-{i}-colour.jpg", quality=87, optimize=True)
        Image.fromarray(relief).save(crate / "assets" / f"floor-{i}-relief.jpg", quality=80, subsampling=0, optimize=True)
        Image.fromarray(colour).resize((1024, 1024)).save(HERE / f"page-{i}.png")
    (crate / "assets" / "floor.bin").write_bytes(blades(binary(models(where, sizes, solids), pages), solids=True))
    rust = crate / "src" / "shape" / "pictures.rs"
    text = re.sub(r"\n/// What grows and lies on the ground.*", "", rust.read_text(), flags=re.S).rstrip() + "\n"
    text += "\n/// What grows and lies on the ground. `tools/plants/floor_pack.py` writes this and all below.\n"
    text += "pub static FLOOR: [(Page, &[Card]); 2] = [\n"
    for i in (0, 1):
        text += f"""    (
        Page {{
            name: "floor-{i + 1}",
            colour: include_bytes!("../../assets/floor-{i + 1}-colour.jpg"),
            relief: include_bytes!("../../assets/floor-{i + 1}-relief.jpg"),
            metres: 0.,
            deep: 0.,
        }},
        &[
"""
        for name, (page, *box) in sorted(where.items()):
            if page != i or name not in sizes:
                continue
            w, h = sizes[name]
            text += f"""            Card {{
                name: "{name}",
                at: [{', '.join(f'{v:.4f}' for v in box)}],
                size: [{w:.3f}, {h:.3f}],
                foot: [0.5, 1.],
                kind: Kind::Leafy,
            }},
"""
        text += "        ],\n    ),\n"
    rust.write_text(text + "];\n")


main()
