"""The outline of the left sole of a finished model, for `BOOT` in `oxel-systems/src/person/boot.rs`.

    uv run --no-project --with numpy --with pillow python sole.py [model.glb] [picture.png]

Looks at the boot from below with a ray for each square millimetre. Prints for 17
places metres in front of the middle of the sole, half the width, how far its middle
lies outwards of the ankle and how high it is over the ground, and then its length,
its width and where the grooves across it lie. The picture shows it from below.
"""
import json
import pathlib
import struct
import sys

import numpy as np

CELL = 0.001
# Shares of half the length: close where the outline turns quickly, and at the ends of the arch.
ROWS = [-1, -0.967, -0.92, -0.855, -0.66, -0.51, -0.46, -0.2, -0.09, 0.035, 0.265, 0.43, 0.59, 0.72, 0.855, 0.955, 1]
SIZE = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}
KIND = {5120: "i1", 5121: "u1", 5122: "<i2", 5123: "<u2", 5125: "<u4", 5126: "<f4"}


def read(path):
    """Triangles of the near mesh, and the ankle of the left foot. +X is left and +Z ahead."""
    file = pathlib.Path(path).read_bytes()
    size = struct.unpack("<I", file[12:16])[0]
    text, data = json.loads(file[20:20 + size]), file[28 + size:]

    def field(i):
        a = text["accessors"][i]
        v = text["bufferViews"][a["bufferView"]]
        part = data[v["byteOffset"]:v["byteOffset"] + v["byteLength"]]
        return np.frombuffer(part, KIND[a["componentType"]]).reshape(a["count"], SIZE[a["type"]])

    mesh = next(m for m in text["meshes"] if m["name"] == "near")
    faces = [field(p["attributes"]["POSITION"])[field(p["indices"]).reshape(-1, 3).astype(int)] for p in mesh["primitives"] if "indices" in p]
    skin = text["skins"][0]
    names = [text["nodes"][j]["name"] for j in skin["joints"]]
    ankle = -field(skin["inverseBindMatrices"])[names.index("FootL"), 12:15]
    return np.concatenate(faces).astype(float), ankle.astype(float)


def below(faces, low, count):
    """Height of the lowest surface over each cell."""
    out = np.full(count, np.inf)
    for t in faces:
        q = (t[:, [0, 2]] - low) / CELL - 0.5
        a, b = np.ceil(q.min(0)).astype(int).clip(0), np.floor(q.max(0)).astype(int).clip(max=np.array(count) - 1)
        if (a > b).any():
            continue
        x, z = np.meshgrid(np.arange(a[0], b[0] + 1), np.arange(a[1], b[1] + 1), indexing="ij")
        (ux, uz), (vx, vz) = q[1] - q[0], q[2] - q[0]
        area = ux * vz - uz * vx
        if abs(area) < 1e-9:
            continue
        dx, dz = x - q[0, 0], z - q[0, 1]
        s, r = (dx * vz - dz * vx) / area, (dz * ux - dx * uz) / area
        y = np.where((s >= -1e-6) & (r >= -1e-6) & (s + r <= 1 + 1e-6), t[0, 1] + s * (t[1, 1] - t[0, 1]) + r * (t[2, 1] - t[0, 1]), np.inf)
        own = out[a[0]:b[0] + 1, a[1]:b[1] + 1]
        np.minimum(own, y, out=own)
    return out


here = pathlib.Path(__file__).parent
faces, ankle = read(sys.argv[1] if len(sys.argv) > 1 else here / "../person.glb")
faces = faces[(faces[..., 1].min(1) < 0.05) & (faces[..., 0].min(1) > 0)]
# The sole is what lies low. The leather over it stands back.
sole = faces[faces[..., 1].max(1) < 0.045]
low = np.array([sole[..., 0].min(), sole[..., 2].min()]) - 0.003
count = tuple(np.ceil((np.array([sole[..., 0].max(), sole[..., 2].max()]) + 0.003 - low) / CELL).astype(int))
height = below(sole, low, count)
# The leather around it stands out over the rubber, but presses no print.
there = height < np.clip(height.min(0) + 0.010, 0.022, 0.040)
x, z = (low[k] + (np.arange(count[k]) + 0.5) * CELL for k in (0, 1))
along = z[there.any(0)]
middle, half = (along[0] + along[-1]) / 2, (along[-1] - along[0] + CELL) / 2
print(f"middle of the sole at z = {middle:.4f}, {middle - ankle[2]:.4f} ahead of the ankle; length {2 * half:.4f}")
rows = []
for share in ROWS:
    at = np.clip(middle + share * (half - 0.001), along[0], along[-1])
    near = np.abs(z - at) < 0.0021
    sides = [x[there[:, k]] for k in np.flatnonzero(near) if there[:, k].any()]
    a, b = np.mean([s[0] for s in sides]), np.mean([s[-1] for s in sides])
    # The lugs bear, not the ground between them.
    step = np.abs(z - at) < 0.0031
    rise = np.percentile(height[:, step][there[:, step]], 12)
    rows.append((at - middle, (b - a + CELL) / 2, (a + b) / 2 - ankle[0], rise))
print(f"const BOOT: [[i16; 4]; {len(rows)}] = [")
for r in rows:
    print("    [" + ", ".join(str(round(v / CELL)) for v in r) + "],")
print("];")
wide = [(x[there[:, k]][-1] - x[there[:, k]][0] + CELL, z[k] - middle) for k in range(len(z)) if there[:, k].any()]
ball, heel = max(wide), max(w for w in wide if w[1] < -0.3 * half)
print(f"widest {ball[0]:.4f} at {ball[1]:+.3f}, heel {heel[0]:.4f} at {heel[1]:+.3f}")
# Along a line between two rows of blocks, a groove lies higher than what is around it.
deep = []
for k in range(8, len(z) - 8):
    own = x[there[:, k]]
    if len(own) > 20:
        i = int(np.argmin(np.abs(x - own.mean() - 0.25 * (own[-1] - own[0]) / 2)))
        near = height[i, k - 8:k + 9]
        if np.isfinite(near).all():
            deep.append((height[i, k] - max(near[:6].min(), near[-6:].min()), z[k] - middle))
grooves = [d for i, d in enumerate(deep) if d[0] > 0.0015 and d[0] >= max(deep[max(i - 8, 0):i + 9])[0]]
grooves = [d for i, d in enumerate(grooves) if i == 0 or d[1] - grooves[i - 1][1] > 0.008]
print("grooves at", " ".join(f"{d[1]:+.3f}" for d in grooves), f"and {np.median([d[0] for d in grooves]):.4f} deep")
if len(sys.argv) > 2:
    from PIL import Image
    Image.fromarray(np.where(there, 255 - np.clip(height, 0, 0.03) / 0.03 * 215, 0).astype("u1")[:, ::-1]).resize((count[1] * 4, count[0] * 4), 0).save(sys.argv[2])
