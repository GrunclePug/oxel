"""Check how often actor coverage paints over traced cloth.

Run from the repository root with a ray-capable oxel-lab, Pillow and NumPy.
Use native resolution so the marker cannot spread to a neighbouring pixel.
"""

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

import numpy as np
from PIL import Image


TICKS = {29: "stands", 58: "walks", 87: "runs"}
SHADERS = Path("crates/oxel-ground-render/shaders")


def replace(path, old, new):
    source = path.read_text()
    if source.count(old) != 1:
        raise ValueError(f"check the probe in {path.name} for {old}")
    path.write_text(source.replace(old, new))


def probe(directory, which):
    shutil.copytree(SHADERS, directory)
    rays = directory / "by_rays.wgsl"
    if which == "mask":
        # In the albedo view, identify the material at the pixel centre.
        for m in ("resolved", "m"):
            replace(directory / "lit.wgsl", f"vec4f({m}.albedo, packed_finish({m}))",
                    "vec4f(select(0., 1., m.kind == SURFACE_PLAIN && m.owner == 9u && eye < 5.), 0., 0., 1.)")
    if which == "marked":
        # Only the separate multisampled draw uses shade_solid for opaque actors.
        start = "fn shade_solid(m: Material, p: vec3f, brush: f32) -> vec4f {"
        replace(rays, start, start + """
    if frame.lens.w < 0. && m.kind == SURFACE_PLAIN && m.owner == 9u {
        return vec4f(0., 2., 0., brush);
    }""")
    if which == "reference":
        # Leave the packed owner and material intact. A positive tag excludes
        # the raster resolve even if the version being checked misclassifies folds.
        replace(rays, "let signed_tag=select(tag,-tag,plain);", "let signed_tag=tag;")


def draw(lab, folder, which):
    folder.mkdir(parents=True, exist_ok=True)
    settings = {"picture/upscale": "off"}
    if which == "reference":
        settings["picture/bounce samples"] = 64
    script = folder / "script.json"
    script.write_text(json.dumps([
        dict(tick=0, lay=[dict(craft="person", at=[-47, -45])], wind=.05,
             view=5 if which == "mask" else 0, set=settings),
        dict(tick=2, range=3.25, yaw=.1, pitch=.45),
        dict(tick=30, throttle=1),
        dict(tick=60, keys=["ShiftLeft"]),
    ]))
    with TemporaryDirectory(dir=folder) as tmp, (folder / "log").open("w") as log:
        env = os.environ.copy()
        env.pop("OXEL_SHADERS", None)
        if which != "actual":
            env["OXEL_SHADERS"] = str(Path(tmp) / "shaders")
            probe(Path(env["OXEL_SHADERS"]), which)
        cmd = [lab, "--headless", "--map", "lake", "--site", "trees", "--craft", "person",
               "--quality", "2", "--no-hud", "--look", "natural", "--width", "1280", "--height", "720",
               "--store", Path(tmp) / "store", "--script", script, "--capture", folder,
               "--trace", folder / "trace", "--timings", folder / "times",
               "--from", "29", "--every", "29", "--frames", "88"]
        if which != "mask":
            cmd.append("--rays")
        subprocess.run(cmd, check=True, env=env, stdout=log, stderr=subprocess.STDOUT)


def pixels(folder, tick):
    with Image.open(folder / f"frame-{tick:06}.png") as image:
        return np.asarray(image.convert("RGB")) / 255.


def luma(rgb):
    linear = np.where(rgb > .04045, ((rgb + .055) / 1.055)**2.4, rgb / 12.92)
    return linear @ [.2126, .7152, .0722]


def silhouette(cloth, actual, reference):
    # Project the measured step onto the reference. Noise unrelated to the
    # edge cannot improve this score by making the picture grainier.
    step = power = 0.
    for axis in (0, 1):
        edge = np.diff(cloth, axis=axis)
        a = np.diff(np.sqrt(actual), axis=axis)[edge]
        b = np.diff(np.sqrt(reference), axis=axis)[edge]
        step += a @ b
        power += b @ b
    return step / power if power else 0.


def check(root):
    poses = {}
    for which in ("actual", "marked", "mask", "reference"):
        folder = root / which
        with (folder / "trace").open() as trace, (folder / "times").open() as times:
            for t, (state, timing) in enumerate(zip(trace, times, strict=True)):
                if t not in TICKS:
                    continue
                person = next(c for c in json.loads(state)["crafts"] if c["key"] == "person")
                if person["does"] != TICKS[t] or person != poses.setdefault(t, person):
                    raise ValueError(f"pose mismatch at {folder} frame {t}")
                gpu = json.loads(timing)["gpu_ms"]
                if which == "mask":
                    ok = "Debug target" in gpu
                else:
                    ok = "Diffuse bounce" in gpu and ("Diffuse direct" in gpu) == (which != "reference")
                if not ok:
                    raise ValueError(f"wrong render path at {folder} frame {t}")
    failed = []
    for t, gait in TICKS.items():
        cloth = pixels(root / "mask", t)[:, :, 0] > .99
        red, green, blue = pixels(root / "marked", t).transpose(2, 0, 1)
        covered = green > np.maximum(red, blue) + .35
        actual = luma(pixels(root / "actual", t))
        reference = luma(pixels(root / "reference", t))
        brighter = covered & (actual > reference * 1.25)
        ratio = brighter[cloth].mean()
        gain = silhouette(cloth, actual, reference)
        print(f"{gait}: {cloth.sum()} cloth pixels, {covered[cloth].mean():.2%} covered, "
              f"{ratio:.2%} covered and over 25% brighter than 64 samples, edge gain {gain:.3f}")
        if cloth.sum() < 1000 or (cloth & covered).sum() < 10 or ratio > .08 or gain < .75:
            failed.append(gait)
    if failed:
        raise SystemExit(f"cloth resolve failed for {', '.join(failed)}")


def main(lab, folder):
    root = Path(folder)
    for which in ("actual", "marked", "mask", "reference"):
        draw(lab, root / which, which)
    check(root)


if __name__ == "__main__":
    main(*sys.argv[1:])
