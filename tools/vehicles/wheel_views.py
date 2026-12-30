"""Check wheel backs and inspect the contact patch on the headless dirt lane.

Run with a built oxel-lab and an empty directory for evidence. The probe
sits just inside each tyre looking out at the open lane. A two-sided
skin puts the dark lettering and rubber of the sidewall across the view.
The next three images show the rim, the inboard wall and the loaded tread.
Add --rain to let a film form before the same sequence. With --trailer,
compare both ends of each trailer tyre with the view just outside it.
Use --spare for the six-wheeler's roof or --bed-spare for the pickup bed.
"""

import argparse
import json
import math
import subprocess
from pathlib import Path

from PIL import Image, ImageChops, ImageStat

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


def camera_path(scene):
    def at(camera, aim):
        delta = [b - a for a, b in zip(camera, aim)]
        length = math.hypot(*delta)
        x, y, z = delta
        scene.append(
            {
                "tick": len(scene),
                "follow": False,
                "brake": True,
                "target": aim,
                "pitch": -math.asin(y / length),
                "yaw": math.atan2(x, z),
                "range": length,
            }
        )

    return at


def spare_views():
    scene = []
    point = camera_path(scene)
    # The spare lies flat. Look towards the open sky and through its
    # circumference, then from outside on either side and from above.
    for offset in (-0.415, 0.415):
        x, z = 43.5 + offset, 6.80
        side = math.copysign(1.0, offset)
        point([x, 2.584, z], [x, 3.75, z + 0.11])
        point([x, 2.584, z], [x + 0.98 * side, 2.584, z])
        point([x + 0.7 * side, 2.74, z], [x, 2.584, z])
    point([43.52, 3.97, 6.03], [43.50, 2.59, 6.80])
    point([45.63, 3.63, 5.13], [43.50, 2.59, 6.80])
    return scene


def bed_views():
    # The pickup's spare lies just behind the cab, separate from the
    # metal bed. Look up through its rear arc and inspect both shoulders.
    scene = []
    point = camera_path(scene)
    for offset in (0, -0.18, 0.18):
        x = 37.5 + offset
        z = 6.95 + 0.25 * abs(offset)
        point([x, 0.93, z], [x, 2.25, z - 0.55])
        point([x, 0.93, z], [x, 1.93, z - 0.10])
    for x in (37.15, 37.85):
        point([x, 1.14, 6.29], [37.5, 0.95, 7.18])
    point([37.54, 2.47, 6.22], [37.5, 0.91, 7.21])
    point([37.5, 1.21, 6.24], [37.5, 0.91, 7.21])
    return scene


def trailer_views():
    # Last long bay at the lake. The prop's forward direction is +Z.
    scene = []
    outside = []
    point = camera_path(scene)
    c, s = math.cos(0.05), math.sin(0.05)

    def world(x, y, z):
        return [-9.5 + c * x + s * z, 1.25 + y, -15.4 + c * z - s * x]

    for x, y, z, half, side in [
        (-0.86, 0.30, -0.80, 0.0825, -1),
        (0.86, 0.30, -0.80, 0.0825, 1),
        (-0.108, 0.10, 2.30, 0.028, -1),
    ]:
        # The first and second views look along the axle through opposite
        # ends of the rubber. Then inspect both sides from outside.
        for end in (1, -1):
            r = z + end * 0.87 * y
            aim = world(x + side, y, r)
            point(world(x - 0.15 * side * half, y, r), aim)
            outside.append((world(x + side * (half + 0.015), y, r), aim))
        for out in (side, -side):
            point(
                world(x + out * (half + 1.4 * y), 0.85 * y, z + 0.55 * y),
                world(x, y, z),
            )
    point(world(6.0, 3.0, -4.0), world(0.0, 0.35, 0.0))
    point(world(-10.0, 4.0, 7.0), world(0.0, 0.35, 0.0))
    for eye, aim in outside:
        point(eye, aim)
    return scene


def views(key):
    spacing, shift, axles = FLEET[key]
    scene = []

    at = camera_path(scene)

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


def cone(path):
    # Away from the tread and the metal rim.
    with Image.open(path) as im:
        return im.crop((260, 152, 640, 354)).convert("L")


def check(exe, root, key, reuse, rain):
    if key == "trailer":
        craft, map_name, site = "pickup", "lake", "slip"
        scene = trailer_views()
        probes = [i for i in range(12) if i % 4 < 2]
    elif key == "spare":
        craft, map_name, site = "sixwheeler", "grounds", "dirt"
        scene = spare_views()
        probes = [0, 3]
    elif key == "bed":
        craft, map_name, site = "pickup", "grounds", "dirt"
        scene = bed_views()
        probes = [0, 2, 4]
    else:
        craft, map_name, site = key, "grounds", "dirt"
        scene = views(key)
        probes = range(0, len(scene), 4)
    shots = root / f"inside_{key}-{craft}-{site}"
    start = 180 if rain else 0
    for view in scene:
        view["tick"] += start
    if not reuse:
        shots.mkdir(parents=True, exist_ok=True)
        script = shots / "views.json"
        weather = [{"tick": 0, "rain": 90, "brake": True}] if rain else []
        script.write_text(json.dumps(weather + scene))
        subprocess.run(
            [
                exe,
                "--headless",
                "--no-store",
                "--script",
                script,
                "--map",
                map_name,
                "--site",
                site,
                "--craft",
                craft,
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
    for n, i in enumerate(probes):
        image = shots / f"frame-{start + i:06}.png"
        inside = cone(image)
        if key == "trailer":
            # The six-wheeler in the neighbouring bay can be almost as
            # dark as the trailer tyre. Moving the eye just past its wall
            # should change only parallax and individual drops of rain.
            # Compare patches so those small shifts do not count as a wall.
            ref = start + len(scene) - len(probes) + n
            outside = cone(shots / f"frame-{ref:06}.png").resize((8, 4), Image.BOX)
            inside = inside.resize((8, 4), Image.BOX)
            delta = ImageStat.Stat(ImageChops.difference(inside, outside)).mean[0]
            light = ImageStat.Stat(outside).mean[0]
            hidden = light < 1 or delta > 0.25 * light
            label = f"trailer wheel {i // 4} end {i % 4}"
            print(f"{label}  change {delta:.1f} of {light:.1f}")
        else:
            light = ImageStat.Stat(inside).mean[0]
            hidden = light < 65
            label = f"0 view {i}" if key in ("spare", "bed") else str(i // 4)
            print(f"{key} wheel {label}  {light:.1f}")
        if hidden:
            blocked.append(str(image))
    return blocked


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("lab", type=Path)
    cli.add_argument("out", type=Path)
    cli.add_argument("--reuse", action="store_true")
    cli.add_argument("--rain", action="store_true")
    special = cli.add_mutually_exclusive_group()
    special.add_argument("--trailer", action="store_const", const="trailer", dest="one")
    special.add_argument("--spare", action="store_const", const="spare", dest="one")
    special.add_argument("--bed-spare", action="store_const", const="bed", dest="one")
    args = cli.parse_args()
    dark = [
        path
        for key in ([args.one] if args.one else FLEET)
        for path in check(args.lab, args.out, key, args.reuse, args.rain)
    ]
    if dark:
        raise SystemExit(f"{len(dark)} occluded views\n" + "\n".join(dark))
