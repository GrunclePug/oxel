"""Finishes the pages: `python pack.py BARK TWIGS ASSETS PICTURES.RS`.

BARK is what `bark.py` wrote, TWIGS what `twigs.py` wrote. Pages that are not made
yet keep the files that lie in ASSETS. Writes the table that the crate compiles in.
"""

import json
import os
import sys

import cv2
import numpy as np

ORDER = "birch-foot birch-stem spruce pine-foot pine-stem oak hazel palm root torn dead soil sawn".split()
# All pages together stay below 9 MB. At 90 they take twice that.
QUALITY = {"colour": 68, "relief": 56}
TREES = "birch spruce pine oak hazel palm".split()


def filled(colour, alpha):
    """Colour goes on past the edges of leaves: each empty pixel takes the mean of
    what lies nearest, from smaller and smaller versions of the picture."""
    levels = [(colour * alpha[..., None], alpha)]
    while levels[-1][0].shape[0] > 1:
        c, a = levels[-1]
        half = (c.shape[1] // 2, c.shape[0] // 2)
        levels.append((cv2.resize(c, half, interpolation=cv2.INTER_AREA).reshape(half[1], half[0], 3), cv2.resize(a, half, interpolation=cv2.INTER_AREA).reshape(half[1], half[0])))
    c, a = levels[-1]
    out = c / np.maximum(a, 1e-6)[..., None]
    for c, a in reversed(levels[:-1]):
        up = cv2.resize(out, c.shape[1::-1], interpolation=cv2.INTER_LINEAR)
        k = np.clip(a, 0, 1)[..., None]
        out = c + up * (1 - k)
    return out


def jpeg(path, rgb, what):
    flags = [cv2.IMWRITE_JPEG_QUALITY, QUALITY[what], cv2.IMWRITE_JPEG_OPTIMIZE, 1, cv2.IMWRITE_JPEG_PROGRESSIVE, 0, cv2.IMWRITE_JPEG_SAMPLING_FACTOR]
    flags.append(cv2.IMWRITE_JPEG_SAMPLING_FACTOR_444 if what == "relief" else cv2.IMWRITE_JPEG_SAMPLING_FACTOR_420)
    cv2.imwrite(path, (np.clip(rgb, 0, 1) * 255 + 0.5).astype(np.uint8)[..., ::-1], flags)


def twigs(folder, name, assets):
    c = cv2.imread(f"{folder}/{name}-colour.png", cv2.IMREAD_UNCHANGED).astype(np.float32)[..., [2, 1, 0, 3]] / 255
    n = cv2.imread(f"{folder}/{name}-normal.png", cv2.IMREAD_UNCHANGED).astype(np.float32)[..., [2, 1, 0, 3]] / 255
    a = c[..., 3]
    n = n[..., :3] * 2 - 1
    # What is seen from behind faces the eye all the same.
    n = np.where(n[..., 2:] < 0, -n, n)
    # Fine grain of a leaf costs much and nobody sees it. The edge stays sharp.
    n = cv2.GaussianBlur(filled(n * 0.5 + 0.5, a), (0, 0), 0.9) * 2 - 1
    n /= np.maximum(np.linalg.norm(n, axis=2, keepdims=True), 1e-3)
    # Far from anything the normal is flat, which costs nothing to store.
    near = np.clip(cv2.GaussianBlur(a, (0, 0), 6) * 12, 0, 1)
    n[..., :2] *= near[..., None]
    jpeg(f"{assets}/{name}-twigs-colour.jpg", filled(c[..., :3], a), "colour")
    jpeg(f"{assets}/{name}-twigs-relief.jpg", np.dstack([n[..., :2] * 0.5 + 0.5, a]), "relief")


def number(x):
    return f"{x:.4f}".rstrip("0") or "0."


def page(name, file, metres, deep, tab):
    t = " " * tab
    return (
        f'{t}Page {{\n{t}    name: "{name}",\n'
        f'{t}    colour: include_bytes!("../../assets/{file}-colour.jpg"),\n'
        f'{t}    relief: include_bytes!("../../assets/{file}-relief.jpg"),\n'
        f"{t}    metres: {number(metres)},\n{t}    deep: {number(deep)},\n{t}}}"
    )


HEAD = """//! The pages of bark and twigs. `tools/plants/pack.py` writes this file.

/// A page of pictures: colour, and relief with its height or what it covers.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub name: &'static str,
    pub colour: &'static [u8],
    pub relief: &'static [u8],
    /// What the page is wide and high.
    pub metres: f32,
    /// From the highest place of bark to its lowest, m. 0 for cut-outs.
    pub deep: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Leafy,
    Bare,
    Dead,
}
/// One cut-out on a page, by its corners in shares of the page: left, top, right, bottom.
#[derive(Clone, Copy, Debug)]
pub struct Card {
    pub name: &'static str,
    pub at: [f32; 4],
    /// Width and height, m.
    pub size: [f32; 2],
    /// Where it hangs, in shares of the card from its left and its top.
    pub foot: [f32; 2],
    pub kind: Kind,
}
"""


def main():
    bark, trees, assets, table = sys.argv[1:5]
    out = [HEAD, f"pub static BARK: [Page; {len(ORDER)}] = [\n"]
    done = []
    for name in ORDER:
        about = {"metres": 1.0, "deep": 0.012}
        if os.path.exists(f"{bark}/{name}-relief.png"):
            about = json.load(open(f"{bark}/{name}.json"))
            for what in "colour", "relief":
                a = cv2.imread(f"{bark}/{name}-{what}.png")[..., ::-1] / np.float32(255)
                jpeg(f"{assets}/{name}-{what}.jpg", a, what)
            done.append(name)
        out.append(page(name, name, about["metres"], about["deep"], 4) + ",\n")
    out.append("];\n/// Birch, spruce, pine, oak, hazel and palm.\n")
    out.append(f"pub static LEAVES: [(Page, &[Card]); {len(TREES)}] = [\n")
    have = [n for n in TREES if os.path.exists(f"{trees}/{n}.json")]
    for name in TREES:
        # A tree without a page borrows one until it has its own.
        file = name if name in have else have[0]
        if name in have:
            twigs(trees, name, assets)
            done.append(f"twigs of {name}")
        about = json.load(open(f"{trees}/{file}.json"))
        out.append(f"    (\n{page(name, file + '-twigs', about['metres'], 0, 8)},\n        &[\n")
        for c in about["cards"]:
            row = lambda v: "[" + ", ".join(number(x) for x in v) + "]"
            out.append(
                f'            Card {{\n                name: "{c["name"]}",\n                at: {row(c["at"])},\n'
                f"                size: {row(c['size'])},\n                foot: {row(c['foot'])},\n"
                f"                kind: Kind::{c['kind'].capitalize()},\n            }},\n"
            )
        out.append("        ],\n    ),\n")
    out.append("];\n/// What grows and lies on the ground.\npub static FLOOR: [(Page, &[Card]); 0] = [];\n")
    open(table, "w").write("".join(out))
    size = sum(os.path.getsize(f"{assets}/{f}") for f in os.listdir(assets) if f.endswith(".jpg"))
    print("done:", ", ".join(done), "| all pictures", round(size / 1e6, 2), "MB")


main()
