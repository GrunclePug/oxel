"""How people hold themselves over a stride, out of motion capture.

    python3 stride.py <folder> [curves.svg] > ../../src/stride/table.rs

The folder has `100style/Neutral_{FW,BW,SW}.npz`, the walk of the 100STYLE dataset
of Ian Mason (CC BY 4.0) on the skeleton of SOMA
(huggingface.co/datasets/seu-zuxing/100STYLE-SOMA), and `cmu/<clip>.bvh`, clips of the
library of Carnegie Mellon University (mocap.cs.cmu.edu, created with funding from
NSF EIA-0196217) as converted by B. Hahne.

Both sides of the body count as one: the right one half a stride later, mirrored. A
stride begins when the left foot lands. Angles come from the places of the joints,
so that both sources are measured alike.
"""
import os
import sys

import numpy as np

FOLDER = sys.argv[1]
LEG = 0.868  # Hip to ankle of `src/skeleton.rs`, which all people are scaled to.
SAMPLES = 13
HARMONICS = 3
GAITS = [
    ("AHEAD", ["FW"], 1), ("STRIDES", ["35_01", "16_15"], 1),
    ("RUN", ["02_03", "16_35", "35_17", "35_22", "09_01", "09_05"], 1),
    ("BACK", ["BW"], -1), ("ASIDE", ["SW"], 0),
]
NAMES = {"hip": "UpLeg", "knee": "Leg", "ankle": "Foot", "ball": "ToeBase", "shoulder": "Arm", "elbow": "ForeArm",
         "wrist": "Hand"}
SOMA = dict(NAMES, hip="Leg", knee="Shin")


def turns(v):
    """Rotation vectors to matrices."""
    a = np.linalg.norm(v, axis=-1, keepdims=True)
    x, y, z = np.moveaxis(v / np.maximum(a, 1e-9), -1, 0)
    o = np.zeros_like(x)
    k = np.moveaxis(np.array([[o, -z, y], [z, o, -x], [-y, x, o]]), (0, 1), (-2, -1))
    a = a[..., None]
    return np.eye(3) + np.sin(a) * k + (1 - np.cos(a)) * (k @ k)


def soma(name):
    d = np.load(f"{FOLDER}/100style/Neutral_{name}.npz")
    rest, parents, local = d["rest_joints"].astype(float), d["joint_parents"], turns(d["poses"].astype(float))
    turn, place = np.zeros_like(local), np.zeros(local.shape[:2] + (3,))
    for j, p in enumerate(parents):
        turn[:, j] = local[:, j] if p < 0 else turn[:, p] @ local[:, j]
        place[:, j] = d["transl"] if p < 0 else place[:, p] + turn[:, p] @ (rest[j] - rest[p])
    return [str(n) for n in d["joint_names"]], place, 30.0


def bvh(name):
    words = open(f"{FOLDER}/cmu/{name}.bvh").read().split()
    names, parents, offsets, channels, stack, i = [], [], [], [], [], 0
    while words[i] != "MOTION":
        w = words[i]
        if w in ("ROOT", "JOINT", "End"):
            names.append(words[i + 1])
            parents.append(stack[-1] if stack else -1)
            channels.append([])
        elif w == "{":
            stack.append(len(names) - 1)
        elif w == "}":
            stack.pop()
        elif w == "OFFSET":
            offsets.append([float(x) for x in words[i + 1:i + 4]])
        elif w == "CHANNELS":
            channels[-1] = words[i + 2:i + 2 + int(words[i + 1])]
        i += 1
    frames, span = int(words[i + 2]), float(words[i + 5])
    data = np.array(words[i + 6:], float).reshape(frames, -1)
    turn, place, c = np.zeros((frames, len(names), 3, 3)), np.zeros((frames, len(names), 3)), 0
    for j, p in enumerate(parents):
        here, at = np.tile(np.eye(3), (frames, 1, 1)), np.tile(np.array(offsets[j]), (frames, 1))
        for channel in channels[j]:
            k = "XYZ".index(channel[0])
            if channel.endswith("position"):
                at[:, k] += data[:, c]
            else:
                here = here @ turns(np.outer(np.radians(data[:, c]), np.eye(3)[k]))
            c += 1
        turn[:, j] = here if p < 0 else turn[:, p] @ here
        place[:, j] = at if p < 0 else place[:, p] + np.einsum("tij,tj->ti", turn[:, p], at)
    return names, place, 1 / span


def smooth(x, width):
    k = np.exp(-0.5 * (np.arange(-3 * width, 3 * width + 1) / width) ** 2)
    pad = np.pad(x, ((3 * width, 3 * width), (0, 0)), mode="edge")
    return np.stack([np.convolve(c, k / k.sum(), "valid") for c in pad.T], 1)


def unit(v):
    return v / np.maximum(np.linalg.norm(v, axis=-1, keepdims=True), 1e-9)


def dot(a, b):
    return (a * b).sum(-1)


def frame(left, up):
    left = unit(left)
    ahead = unit(np.cross(left, up))
    return np.stack([left, np.cross(ahead, left), ahead], 2)


def read(name):
    """Places of the joints in the frame of the heading, one dict for each side. The
    right one is mirrored."""
    names, place, rate = (bvh if name[0].isdigit() else soma)(name)
    of = lambda side, key: place[:, names.index(side + (NAMES if name[0].isdigit() else SOMA)[key])]
    p = {s: {k: of(s, k) for k in NAMES} for s in ("Left", "Right")}
    neck = place[:, names.index("Neck" if name[0].isdigit() else "Neck1")]
    leg = np.median(sum(np.linalg.norm(p["Left"][a] - p["Left"][b], axis=1) for a, b in (("hip", "knee"), ("knee", "ankle"))))
    size, wide = LEG / leg, max(2, int(0.35 * rate))
    across = smooth(sum(unit(p["Left"][k] - p["Right"][k]) for k in ("hip", "shoulder")), wide)
    yaw = np.arctan2(-across[:, 2], across[:, 0])
    c, s, o, e = np.cos(yaw), np.sin(yaw), np.zeros_like(yaw), np.ones_like(yaw)
    heading = np.moveaxis(np.array([[c, o, s], [o, e, o], [-s, o, c]]), 2, 0)
    into = lambda v: np.einsum("tji,tj->ti", heading, v) * size
    middle = (p["Left"]["hip"] + p["Right"]["hip"]) / 2
    speed = into(np.gradient(smooth(middle, wide), axis=0) * rate)
    # Metres along the way, for the feet, which stand still in the world.
    gone = np.cumsum(speed / rate, axis=0)
    sides = []
    for side, other in (("Left", "Right"), ("Right", "Left")):
        flip = np.array([1 if side == "Left" else -1, 1, 1])
        q = {k: into(v - middle) * flip for k, v in p[side].items()}
        q.update({"other " + k: into(v - middle) * flip for k, v in p[other].items()})
        q["neck"], q["speed"] = into(neck - middle) * flip, speed * flip
        for k in ("ankle", "ball"):
            q["world " + k] = q[k] + gone * flip
            q["world " + k][:, 1] = place[:, names.index(side + (NAMES if name[0].isdigit() else SOMA)[k]), 1] * size
        sides.append((q, rate))
    return sides


def angles(q):
    """Of one side, radians. Forward, outward and to the left are positive."""
    left = q["hip"] - q["other hip"]
    pelvis = frame(left, np.tile([0.0, 1, 0], (len(left), 1)))
    chest = frame(q["shoulder"] - q["other shoulder"], q["neck"])
    inside = lambda v: np.einsum("tji,tj->ti", chest, v)
    upper, fore = unit(inside(q["elbow"] - q["shoulder"])), unit(inside(q["wrist"] - q["elbow"]))
    ahead = unit(np.array([0, 0, 1.0]) - upper * upper[:, 2:])
    bent = fore - upper * dot(fore, upper)[:, None]
    turn = lambda m: (np.arctan2(-m[:, 2, 0], m[:, 0, 0]), np.arcsin(m[:, 1, 0]))
    (hips, tip), (breast, lean) = turn(pelvis), turn(chest)
    return {
        "hips": hips, "tip": tip, "breast": breast, "lean": lean,
        "bow": np.arctan2(q["neck"][:, 2], q["neck"][:, 1]),
        "pitch": np.arctan2(upper[:, 2], -upper[:, 1]), "out": np.arcsin(upper[:, 0].clip(-1, 1)),
        "elbow": np.arccos(dot(upper, fore).clip(-1, 1)),
        "inward": np.arctan2(dot(bent, np.cross(upper, ahead)), dot(bent, ahead)) * np.sin(np.arccos(dot(upper, fore).clip(-1, 1))),
    }


def contacts(q, rate):
    """When the foot stands: heel or ball near the floor and slow."""
    fine = max(1, int(0.012 * rate))
    pace = np.median(np.hypot(q["speed"][:, 0], q["speed"][:, 2]))
    down = np.zeros(len(q["speed"]), bool)
    for k in ("world ankle", "world ball"):
        q[k] = smooth(q[k], fine)
        q[k][:, 1] -= np.percentile(q[k][:, 1], 4)
        fast = np.linalg.norm(np.gradient(q[k], axis=0), axis=1) * rate
        down |= (fast < 0.35 + 0.25 * pace) & (q[k][:, 1] < 0.035)
    gap = int(0.06 * rate)
    held = down.copy()
    for i in range(gap, len(down) - gap):
        held[i] |= down[i - gap:i].any() and down[i + 1:i + gap + 1].any()
    edges = np.flatnonzero(np.diff(held.astype(int)))
    return held, edges, rate


def sampled(x, a, b, n, whole=True):
    i = a + (b - a) * (np.linspace(0, 1, n) if whole else np.arange(n) / n)
    return np.stack([np.interp(i, np.arange(len(x)), c) for c in np.atleast_2d(x.T)]).squeeze()


def measure(clips, way):
    strides, free, planted, facts = [], [], [], []
    for clip in clips:
        for q, rate in read(clip):
            if way == 0 and np.median(np.abs(q["speed"][:, 0])) < 0.2:
                continue
            held, edges, rate = contacts(q, rate)
            foot = q["world ball"] - q["world ankle"]
            pitch = np.unwrap(np.arctan2(-foot[:, 1], foot[:, 2]))
            flat = np.median(pitch[held & (q["world ankle"][:, 1] < 0.02)])
            all_, land = angles(q), [e + 1 for e in edges if held[e + 1]]
            for a, b in zip(land, land[1:]):
                pace = q["speed"][a:b].mean(0)
                if not 0.55 < (b - a) / rate < 1.8 or np.hypot(pace[0], pace[2]) < 0.4 or way * pace[2] < 0:
                    continue
                if way == 0 and abs(pace[0]) < 2 * abs(pace[2]):
                    continue
                off = [e for e in edges if a < e < b and not held[e + 1]]
                if len(off) != 1:
                    continue
                facts.append((np.hypot(pace[0], pace[2]), (b - a) / rate, (off[0] - a) / (b - a)))
                strides.append({k: sampled(v, a, b, 48, False) for k, v in all_.items()})
            for a, b in zip(edges, edges[1:]):
                span = (b - a) / rate
                if held[a + 1]:
                    if 0.1 < span < 1.2:
                        planted.append(sampled(pitch - flat, a, b, SAMPLES))
                    continue
                far = q["world ankle"][b] - q["world ankle"][a]
                if not 0.15 < span < 0.8 or np.hypot(far[0], far[2]) < 0.25:
                    continue
                path = sampled(q["world ankle"], a, b, SAMPLES).T
                along = np.array([far[0], 0, far[2]]) / np.hypot(far[0], far[2]) ** 2
                line = np.linspace(path[0, 1], path[-1, 1], SAMPLES)
                free.append((dot(path - path[0], along), path[:, 1] - line, sampled(pitch - flat, a, b, SAMPLES)))
    # What is the same on both sides of the body, half a stride apart.
    out = {}
    for k in strides[0]:
        out[k] = np.median([s[k] for s in strides], 0)
        if k in ("hips", "tip", "breast", "lean"):
            out[k] = (out[k] - np.roll(out[k], 24)) / 2
        elif k == "bow":
            out[k] = (out[k] + np.roll(out[k], 24)) / 2
    print(f"{clips}: {len(strides)} strides, {len(free)} free feet", file=sys.stderr)
    return np.median(facts, 0), out, np.median(free, 0), np.median(planted, 0)


def harmonics(curve):
    """Mean, then cosine and sine of each harmonic."""
    f = np.fft.rfft(curve) / len(curve)
    return [f[0].real] + [x for h in range(1, HARMONICS + 1) for x in (2 * f[h].real, -2 * f[h].imag)]


def numbers(values):
    return ", ".join(f"{v:.3f}" if abs(v) >= 0.0005 else "0." for v in values)


print("""//! Made by `assets/build/stride.py` from motion capture. Do not edit.
use super::{Gait, Wave};
""")
for name, clips, way in GAITS:
    (speed, time, share), curves, free, planted = measure(clips, way)
    print(f"/// {', '.join(clips)}: {speed:.2f} m/s, a stride in {time:.2f} s, each foot down for {100 * share:.0f} % of it.")
    print(f"pub const {name}: Gait = Gait {{\n    speed: {speed:.2f},\n    long: {speed * time:.2f},")
    for k, v in curves.items():
        print(f"    {k}: Wave([{numbers(harmonics(v))}]),")
    for k, v in zip(("along", "rise", "tips"), free):
        print(f"    {k}: [{numbers(v)}],")
    print(f"    stands: [{numbers(planted)}],\n}};")
