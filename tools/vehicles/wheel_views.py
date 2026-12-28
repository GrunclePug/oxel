"""Check wheel backs and inspect the contact patch on the headless dirt lane.

Run with a built oxel-lab and an empty directory for evidence. The probe
sits just inside each tyre looking out at the open lane. A two-sided
skin puts the dark lettering and rubber of the sidewall across the view.
The next three images show the rim, the inboard wall and the loaded tread.
Add --rain to let a film form before the same sequence.
"""

import argparse
import json
import math
import subprocess
from pathlib import Path

from PIL import Image, ImageStat


# Side of each hub from centre, shift from the middle of the axles to the
# body origin, then longitudinal offsets, radii and section widths in metres.
FLEET = {
    "pickup": (0.84, 0, [(1.32, 0.44, 0.34), (-1.32, 0.44, 0.34)]),
    "motorcycle": (0, -0.029, [(0.775, 0.345, 0.09), (-0.775, 0.335, 0.15)]),
    "sedan": (0.777, 0.3009, [(1.35, 0.326, 0.205), (-1.35, 0.326, 0.205)]),
    "rally": (0.8, 0.068, [(1.26, 0.325, 0.215), (-1.26, 0.325, 0.215)]),
    "buggy": (0.98, -0.35, [(1.46, 0.42, 0.27), (-1.46, 0.46, 0.37)]),
    "sixwheeler": (
        0.94,
        -0.337,
        [(1.33, 0.54, 0.37), (-0.71, 0.54, 0.37), (-1.95, 0.54, 0.37)],
    ),
}


def views(key):
    spacing, shift, axles = FLEET[key]
    scene = []

    def at(camera, aim):
        delta = [b - a for a, b in zip(camera, aim)]
        length = math.hypot(*delta)
        x, y, z = delta
        scene.append(
            dict(
                tick=len(scene),
                follow=False,
                brake=True,
                target=aim,
                pitch=-math.asin(y / length),
                yaw=math.atan2(x, z),
                range=length,
            )
        )

    # Guests start alongside the pickup on this lane.
    base = 37.5 if key == "pickup" else 43.5
    for ax, r, w in axles:
        for side in [-1, 1] if spacing else [1]:
            x = base + spacing * side
            y = r - 0.014
            z = 8 + ax - shift
            d = math.copysign(1, ax)
            at(
                [x - 0.16 * side * w, y, z + d * r * 0.86],
                [x + side, y, z + d * r * 0.86],
            )
            at(
                [x + side * (w / 2 + 0.75 * r), y + 0.18 * r, z + d * r * 0.48],
                [x, y + 0.13 * r, z + d * r * 0.26],
            )
            at(
                [x - side * (w / 2 + 0.28), 0.06, z + d * 0.88 * r],
                [x, y * 0.66, z + d * 0.27 * r],
            )
            at(
                [x + side * (w / 2 + 0.5), 0.12, z + d * 1.8 * r],
                [x, 0.15, z + d * 0.17 * r],
            )
    return scene


def check(exe, root, key, reuse, rain):
    shots = root / f"inside_{key}-{key}-dirt"
    scene = views(key)
    start = 180 if rain else 0
    for view in scene:
        view["tick"] += start
    if not reuse:
        shots.mkdir(parents=True, exist_ok=True)
        script = shots / "views.json"
        weather = [dict(tick=0, rain=90, brake=True)] if rain else []
        script.write_text(json.dumps(weather + scene))
        subprocess.run(
            [
                exe,
                "--headless",
                "--no-store",
                "--script",
                script,
                "--map",
                "grounds",
                "--site",
                "dirt",
                "--craft",
                key,
                "--frames",
                str(start + len(scene)),
                "--from",
                str(start),
                "--warmup",
                "0",
                "--capture",
                shots,
                "--width",
                "900",
                "--height",
                "506",
                "--sparse",
                "--no-hud",
            ],
            check=True,
        )
    blocked = []
    for i in range(0, len(scene), 4):
        image = shots / f"frame-{start + i:06}.png"
        with Image.open(image) as im:
            # Check a small cone away from the tread and the metal rim.
            light = ImageStat.Stat(im.convert("L").crop((260, 152, 640, 354))).mean[0]
            if light < 65:
                blocked.append(str(image))
            print(f"{key} wheel {i // 4}  {light:.1f}")
    return blocked


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("lab", type=Path)
    cli.add_argument("out", type=Path)
    cli.add_argument("--reuse", action="store_true")
    cli.add_argument("--rain", action="store_true")
    args = cli.parse_args()
    dark = [
        path
        for key in FLEET
        for path in check(args.lab, args.out, key, args.reuse, args.rain)
    ]
    if dark:
        raise SystemExit(f"{len(dark)} occluded wheels\n" + "\n".join(dark))
