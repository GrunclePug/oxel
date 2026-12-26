"""Small tiles of canvas, knit, twill, leather and skin for `src/draw/figure.wgsl`.

    uv run --with pillow --with numpy python weaves.py <textures of Einar> <folder of assets>/detail

Red and green are the slope, blue the height.
"""
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageFile

ImageFile.MAXBLOCK = 1 << 24

FROM, TO = Path(sys.argv[1]), Path(sys.argv[2])
SIDE = 512


def read(name):
    a = np.asarray(Image.open(FROM / "tileable" / f"{name}.tif"))
    a = a[..., :3] if a.ndim == 3 else a
    a = a.astype("f4") / (65535 if a.dtype == np.uint16 else 255)
    n = a.shape[0] // SIDE
    return a.reshape(SIDE, n, SIDE, n, -1).mean((1, 3))


def write(name, slope, height):
    low, high = np.percentile(height, [1, 99])
    h = np.clip((height - low) / (high - low), 0, 1)
    a = np.concatenate([slope, h[..., None]], -1)
    TO.mkdir(exist_ok=True)
    Image.fromarray(np.round(np.clip(a, 0, 1) * 255).astype("u1")).save(TO / f"{name}.jpg", quality=88, subsampling=0, optimize=True)


def slope_of(h, steep):
    x = (np.roll(h, 1, 1) - np.roll(h, -1, 1)) * steep
    y = (np.roll(h, -1, 0) - np.roll(h, 1, 0)) * steep
    size = np.sqrt(1 + x * x + y * y)
    return np.stack([x / size, y / size], -1) * 0.5 + 0.5


def cells(count, seed):
    """Distance to the nearest and to the second of `count` points on a tile that repeats."""
    at = np.random.default_rng(seed).random((count, 2))
    grid = (np.mgrid[0:SIDE, 0:SIDE].transpose(1, 2, 0) + 0.5) / SIDE
    first, second = np.full((SIDE, SIDE), 9.0), np.full((SIDE, SIDE), 9.0)
    for q in at:
        d = np.abs(grid - q)
        d = np.sqrt((np.minimum(d, 1 - d) ** 2).sum(-1)) * np.sqrt(count)
        second = np.where(d < first, first, np.minimum(second, d))
        first = np.minimum(first, d)
    return first, second


for name, source in (("canvas", "canvas_01"), ("knit", "knit_01"), ("textile", "textile_02")):
    write(name, read(source + ".normal")[..., :2], read(source + ".disp")[..., 0])
# Leather is a net of creases around small cushions, skin a finer one with pores.
a, b = cells(900, 1)
leather = np.minimum((b - a) * 2.2, 1.0) ** 0.6
write("leather", slope_of(leather, 1.4), leather)
a, b = cells(1500, 2)
c, _ = cells(700, 3)
skin = 0.7 * np.minimum((b - a) * 2.0, 1.0) ** 0.7 + 0.6 * np.minimum(c / 0.45, 1.0)
write("skin", slope_of(skin, 1.1), skin)
