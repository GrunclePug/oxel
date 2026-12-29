"""Check low daylight and the gaps between showers in a saved bay replay.

Run with a lab binary and a scratch directory, or with the 20 km PNG from
that flight. Requires Pillow. The view and the weather are the same in both.
"""

import json
import math
import subprocess
import sys
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory

from PIL import Image


def flight(binary, folder):
    folder.mkdir(parents=True, exist_ok=True)
    script = folder / "coast.json"
    # Afternoon, sun 10 degrees above the bay. Set the height of the eye,
    # allowing for the orbit camera's distance above its target.
    events = []
    for tick, km in [(0, 15), (13, 17), (19, 20)]:
        target = [0, km * 1000 - 100 * math.sin(1.1), 0]
        events.append(dict(tick=tick, yaw=0.4, pitch=1.1, range=100, target=target))
    events[0]["sky"] = dict(day=150, hour=18.28889612041385, pace=1)
    script.write_text(json.dumps(events, indent=2))
    with TemporaryDirectory(dir=folder) as store:
        subprocess.run([
            binary, "--headless", "--no-hud", "--map", "planet", "--site", "bay",
            "--seed", "42", "--quality", "2", "--rays", "--store", store,
            "--width", "1280", "--height", "720", "--script", script,
            "--capture", folder, "--from", "12", "--every", "6", "--frames", "25",
        ], check=True)
    return folder / "frame-000024.png"


def check(path):
    with Image.open(path) as raw:
        image = raw.convert("RGB")
    if image.size != (1280, 720):
        raise ValueError(f"expected 1280x720 image, got {image.size}")
    pixel = image.load()

    # Red against its own surroundings separates lit rain from dark blue
    # water. Both circles are clear of the coast and the main cloud bank.
    def spot(x, y):
        centre, ring = [], []
        for i in range(-42, 43):
            for j in range(-42, 43):
                r2 = i * i + j * j
                if r2 < 12**2:
                    centre.append(pixel[x + i, y + j][0])
                elif 32**2 <= r2 <= 42**2:
                    ring.append(pixel[x + i, y + j][0])
        return median(centre) - median(ring)

    excess = [spot(207, 666), spot(422, 363)]
    sea = median(image.crop((24, 90, 255, 245)).getchannel("B").tobytes())
    land = median(image.crop((477, 375, 701, 485)).getchannel("G").tobytes())
    # Compare the bright and shaded parts of the same cloud bank.
    patch = (pixel[x, y] for y in range(378, 697) for x in range(935, 1260))
    bank = sorted(patch, key=lambda p: p[1])
    n = len(bank)
    sun = median(r - b for r, _, b in bank[85 * n // 100 :])
    shade = median(r - b for r, _, b in bank[n // 4 : 45 * n // 100])
    print(f"red excess {excess}, sea blue {sea}, land green {land}, sun/shade R-B {sun}/{shade}")
    if max(excess) >= 7:
        raise RuntimeError("round patches of rain over a clear sea")
    if sea <= 65 or land <= 40:
        raise RuntimeError("the coast went black at low sun")
    if sun <= 2 or shade >= -2:
        raise RuntimeError("cloud faces lost the colours of sun and sky")


if __name__ == "__main__":
    if len(sys.argv) == 2:
        check(Path(sys.argv[1]))
    elif len(sys.argv) == 3:
        check(flight(Path(sys.argv[1]).resolve(), Path(sys.argv[2])))
    else:
        sys.exit("clouds.py LAB OUTPUT | clouds.py IMAGE")
