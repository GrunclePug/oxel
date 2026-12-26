"""Cuts the leaves, blades and sticks of the ambientCG sets apart.

uv run --with numpy --with pillow --with scipy floor_cut.py DIR

Writes DIR/cut/<set>-<n>.png with its cover as alpha and <set>-<n>-normal.png, each piece upright
with its stalk down, and cut.json with their sizes in texels.
"""
import json
import pathlib
import sys

import numpy as np
from PIL import Image
from scipy import ndimage

# Which way the stalk points in the scan, in quarter turns to the left that bring it down.
TURNS = {"LeafSet012": 1, "Foliage005": 3, "Foliage008": 3, "LeafSet019": 1}
SETS = """Foliage001 Foliage002 Foliage003 Foliage004 Foliage005 Foliage006 Foliage007 LeafSet009
LeafSet012 LeafSet014 LeafSet016 LeafSet019 StickSet001""".split()


def turned(normal, quarters):
    """A normal in the axes of a picture that turns to the left."""
    n = np.rot90(normal, quarters).astype(np.float32) / 127.5 - 1
    x, y = n[..., 0].copy(), n[..., 1].copy()
    for _ in range(quarters):
        x, y = -y, x
    n[..., 0], n[..., 1] = x, y
    return np.uint8(np.clip(n * 127.5 + 127.5, 0, 255))


def main():
    root = pathlib.Path(sys.argv[1])
    out = root / "cut"
    out.mkdir(exist_ok=True)
    listing = {}
    for name in SETS:
        base = root / "acg" / name / f"{name}_1K-JPG_"
        read = lambda kind, mode: np.asarray(Image.open(f"{base}{kind}.jpg").convert(mode))
        colour, normal, cover = read("Color", "RGB"), read("NormalGL", "RGB"), read("Opacity", "L")
        marks, _ = ndimage.label(cover > 90)
        boxes = ndimage.find_objects(marks)
        sizes = ndimage.sum_labels(np.ones_like(marks), marks, range(1, len(boxes) + 1))
        kept = [i for i, s in enumerate(sizes) if s > 0.12 * np.max(sizes)]
        kept.sort(key=lambda i: (boxes[i][0].start // 200, boxes[i][1].start))
        for n, i in enumerate(kept):
            box = tuple(slice(max(s.start - 3, 0), s.stop + 3) for s in boxes[i])
            own = ndimage.binary_dilation(marks[box] == i + 1, iterations=2)
            alpha = np.where(own, cover[box], 0)
            # The colour of what is whole goes on past its edge.
            whole = alpha > 230
            near = ndimage.distance_transform_edt(~whole, return_distances=False, return_indices=True)
            rgb = colour[box][tuple(near)]
            k = TURNS.get(name, 0)
            rgba = np.rot90(np.dstack([rgb, alpha]), k)
            Image.fromarray(rgba).save(out / f"{name}-{n}.png")
            Image.fromarray(turned(normal[box][tuple(near)], k)).save(out / f"{name}-{n}-normal.png")
            listing.setdefault(name, []).append([rgba.shape[1], rgba.shape[0]])
    (out / "cut.json").write_text(json.dumps(listing))
    print({k: len(v) for k, v in listing.items()})


main()
