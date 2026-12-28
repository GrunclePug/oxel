"""Check the reflection of a pickup and the shadow at the lip of a spill.

    uv run --with pillow tools/lab/water.py target/play/oxel-lab

Uses the actual vehicle, opaque material, dam and lighting at High quality.
The synthetic drawing tests measure individual rays on simpler shapes.
"""

import argparse
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from PIL import Image


def capture(lab, folder, world, site, moves, first, last, step):
    script = folder / f"{site}.json"
    script.write_text(json.dumps(moves))
    subprocess.run([
        lab, "--headless", "--no-store", "--no-hud", "--sparse",
        "--map", world, "--site", site, "--script", script, "--capture", folder,
        "--width", "1440", "--height", "810", "--quality", "2", "--ticks", "60",
        "--warmup", "0", "--from", str(first), "--every", str(step), "--frames", str(last + 1),
    ], check=True, stdout=subprocess.DEVNULL)


def patch(folder, tick, rect):
    with Image.open(folder / f"frame-{tick:06}.png") as picture:
        area = picture.crop(rect).convert("RGB").convert("L", (0.21, 0.72, 0.07, 0))
    low, high = area.getextrema()
    if high - low < 20:
        raise SystemExit(f"No distinct light and shade in the view at step {tick}.")
    return area


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("lab", type=Path)
    args = parser.parse_args()
    with TemporaryDirectory() as directory:
        folder = Path(directory)
        # Look through the gap between the wheels. A pinhole in the
        # reflection of the pressed sill shows a bright dash of sky.
        moves = [dict(tick=0, relocate=[64, 0, 32.6], target=[66, 0, 31.04],
                      yaw=-1.38, pitch=0.125, range=3, wind=0, rain=0, brake=True)]
        angles = [(40, -1.465), (48, -1.4325), (56, -1.4)]
        moves.extend(dict(tick=tick, yaw=yaw) for tick, yaw in angles)
        capture(args.lab, folder, "lake", "slip", moves, 40, 56, 8)
        most = 0
        for tick, _ in angles:
            strip = patch(folder, tick, (260, 385, 590, 436))
            p = strip.load()
            dashes = sum(p[x, y] > max(p[x - 4, y], p[x + 4, y]) + 34
                         for x in range(4, strip.width - 4) for y in range(strip.height))
            print(f"Pickup at step {tick} has {dashes} bright samples")
            most = max(most, dashes)
        # The crest shadows part of the jet. The shade can change
        # rapidly without making dark dots between four bright neighbours.
        moves = [dict(tick=0, target=[0, -1.55, 8.44], yaw=-1.27, pitch=0.07, range=5)]
        capture(args.lab, folder, "hall", "breached-dam", moves, 1646, 1646, 1)
        lip = patch(folder, 1646, (664, 67, 693, 99))
        p = lip.load()
        dots = sum(p[x, y] + 18 < min(p[x - 1, y], p[x + 1, y], p[x, y - 1], p[x, y + 1])
                   for x in range(1, lip.width - 1) for y in range(1, lip.height - 1))
        print(f"Spill at step 1646 has {dots} dark samples")
        if most > 60 or dots > 4:
            raise SystemExit("Check the reflection beneath the sill and the shade on the falling water.")


if __name__ == "__main__":
    main()
