"""Makes the scans of the ground in crates/oxel-ground-render/assets/ground from those of Poly Haven.

    uv run --with numpy --with pillow tools/ground/scans.py <folder with the 2k PNG files>

Each scan becomes two JPEG files. `<name>.jpg` is its colour over the mean colour, without the
broad blotches by which the eye finds a tile again. `<name>-shape.jpg` has three grey pictures
above each other: the slope of the surface along x and along y, and its height from the lowest to
the highest point. The renderer brings the mean colour, so one law of colour holds near and far.
"""
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np
from PIL import Image

OUT = Path(__file__).resolve().parents[2] / "crates/oxel-ground-render/assets/ground"
SIDE = 2048
SHAPE = 1024
# Name here, name at Poly Haven, share of the blotches that stays.
SCANS = [
    ("asphalt", "asphalt_pit_lane", 0.3),
    ("gravel", "floor_pebbles_01", 0.2),
    ("sand", "sandy_gravel_02", 0.2),
    ("dirt", "red_dirt_mud_01", 0.25),
    ("mud", "brown_mud_03", 0.4),
    ("rock", "rock_face_03", 0.5),
]


def read(path):
    picture = np.asarray(Image.open(path))
    return picture.astype(np.float32) / np.iinfo(picture.dtype).max


def blurred(a, sigma):
    """A Gaussian blur that wraps around, sigma in shares of the side."""
    fy = np.fft.fftfreq(a.shape[0])[:, None] * a.shape[0]
    fx = np.fft.rfftfreq(a.shape[1])[None] * a.shape[1]
    keep = np.exp(-2 * (np.pi * sigma) ** 2 * (fx * fx + fy * fy))
    return np.fft.irfft2(np.fft.rfft2(a, axes=(0, 1)) * keep.reshape(keep.shape + (1,) * (a.ndim - 2)), a.shape[:2], axes=(0, 1))


def halved(a, side):
    while a.shape[0] > side:
        a = 0.25 * (a[::2, ::2] + a[1::2, ::2] + a[::2, 1::2] + a[1::2, 1::2])
    return a


def scan(job):
    folder, (name, source, broad) = job
    srgb = read(folder / f"{source}_Diffuse.png")[..., :3]
    colour = np.where(srgb <= 0.04045, srgb / 12.92, ((srgb + 0.055) / 1.055) ** 2.4)
    colour = halved(colour, SIDE)
    low = blurred(colour, 1 / 10)
    colour *= (low / colour.mean((0, 1))) ** (broad - 1)
    ratio = colour / colour.mean((0, 1))
    # What is brighter than four times the mean is cut off. The rest makes up for it.
    for _ in range(8):
        ratio = ratio / np.minimum(ratio, 4).mean((0, 1))
    # Half of white is the mean, and roots spread the dark tones as the eye does.
    root = np.sqrt(np.clip(ratio / 4, 0, 1))
    Image.fromarray((255 * root + 0.5).astype(np.uint8)).save(OUT / f"{name}.jpg", quality=82, subsampling=2, optimize=True)

    normal = 2 * read(folder / f"{source}_nor_gl.png")[..., :3] - 1
    # Rows go down while the green of OpenGL points up.
    slope = np.stack([-normal[..., 0], normal[..., 1]], -1) / np.maximum(normal[..., 2:], 0.25)
    slope = halved(slope, SHAPE)
    slope -= slope.mean((0, 1))
    height = read(folder / f"{source}_Displacement.png")
    height = halved(height[..., 0] if height.ndim == 3 else height, SHAPE)
    height = height - (1 - broad) * (blurred(height, 1 / 10) - height.mean())
    lo, hi = np.percentile(height, [0.1, 99.9])
    height = np.clip((height - lo) / (hi - lo), 0, 1)
    planes = np.concatenate([0.5 + 0.25 * np.clip(slope[..., 0], -2, 2), 0.5 + 0.25 * np.clip(slope[..., 1], -2, 2), height])
    Image.fromarray((255 * planes + 0.5).astype(np.uint8)).save(OUT / f"{name}-shape.jpg", quality=88, optimize=True)
    sizes = [(OUT / f"{name}{end}.jpg").stat().st_size // 1000 for end in ("", "-shape")]
    return f"{name:8} {sizes[0]:5} + {sizes[1]:4} kB, slope {slope.std():.2f}, height mean {height.mean():.2f} deviation {height.std():.2f}, colour deviation {ratio.std():.2f}"


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    with ProcessPoolExecutor(3) as pool:
        for line in pool.map(scan, [(Path(sys.argv[1]), s) for s in SCANS]):
            print(line, flush=True)
