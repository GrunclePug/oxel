"""Draw the README crate map from Cargo metadata, short captions and pixel grids."""

import argparse
from collections import Counter
from itertools import groupby
import json
from pathlib import Path
import subprocess
import sys
import tomllib
from xml.sax.saxutils import escape

HERE = Path(__file__).parent
OUTPUT = HERE.parents[1] / "docs/crate-map.png"
WIDTH = 1160
COLUMN = 510
STEP = 79
INK = "#f4f6ee"
GOLD = "#f5d190"
SANS = "Adwaita Sans"
MONO = "JetBrainsMono Nerd Font"
# Each pair shares a baseline. Keep the legend below the last section.
SECTIONS = [
    ("Foundation", "cube", "#77dfc6"),
    ("World", "mountain", "#adda7b"),
    ("Characters", "head", "#91c5ff"),
    ("Gameplay", "sword", "#ffbd7a"),
    ("Presentation", "screen", "#c6a9ff"),
    ("Tools & demo", "wrench", "#ff958e"),
]


def workspace(metadata, groups):
    root = Path(metadata["workspace_root"])
    with (root / "Cargo.toml").open("rb") as manifest:
        version = tomllib.load(manifest)["workspace"]["package"]["version"]
    # The crates of `terrain` stand beside the engine, docs/crates.md lists them.
    packages = {p["name"]: p for p in metadata["packages"] if not p["name"].startswith("terrain")}
    names = Counter(name for group in groups.values() for name in group)
    if set(groups) != {title for title, _, _ in SECTIONS}:
        sys.exit("crates.toml sections must match SECTIONS in render.py")
    missing = packages.keys() - names.keys()
    extra = [name for name, n in names.items() if name not in packages or n > 1]
    if missing or extra:
        sys.exit(f"Check crates.toml: missing {sorted(missing)}, stale or duplicate {extra}")

    # Count a game or CLI just once, even when the package also has a library.
    games = tools = 0
    standalone = set()
    for name, package in packages.items():
        path = Path(package["manifest_path"]).relative_to(root)
        if path.parts[0] == "games":
            games += 1
        elif any("bin" in t["kind"] for t in package["targets"]):
            tools += 1
        # A standalone crate can run without other Oxel crates when defaults are off.
        if not any(
            d["kind"] is None and not d["optional"] and d["name"] in packages
            for d in package["dependencies"]
        ):
            standalone.add(name)
    libs = len(packages) - games - tools
    counts = (
        f"{libs} engine {'library' if libs == 1 else 'libraries'} / "
        f"{tools} CLI{'s' if tools != 1 else ''} / "
        f"{games} demo game{'s' if games != 1 else ''}"
    )
    return version, counts, standalone


def render(svg, zoom):
    return subprocess.check_output(["rsvg-convert", "-z", str(zoom)], input=svg.encode())


def draw(groups, art, version, counts, standalone):
    elements = []

    def rect(x, y, w, h, color):
        elements.append(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{color}"/>')

    def text(x, y, label, size, color=INK, weight=400, font=SANS, spacing=0, limit=None):
        element = (
            f'<text x="{x}" y="{y}" font-family="{font}" font-size="{size}" '
            f'fill="{color}" font-weight="{weight}" letter-spacing="{spacing}" '
            f'text-anchor="start">{escape(label)}</text>'
        )
        if limit is not None:
            # Without a viewBox librsvg sizes the PNG to the ink bounds. Read
            # its IHDR width so wide captions fail before spilling across columns.
            if not label.strip() or label.splitlines() != [label]:
                sys.exit(f"Expected a single line of text, got {label!r}")
            sample = render(f'<svg xmlns="http://www.w3.org/2000/svg">{element}</svg>', 1)
            if int.from_bytes(sample[16:20], "big") > limit:
                sys.exit(f"Shorten this line to fit the crate map: {label}")
        elements.append(element)

    def pixels(x, y, size, rows, palette):
        # Paint contiguous runs together to avoid seams at fractional zoom.
        for i, row in enumerate(rows):
            left = x
            for key, run in groupby(row):
                width = len(list(run)) * size
                if palette[key]:
                    rect(left, y + i * size, width, size, palette[key])
                left += width

    def icon(x, y, name, color):
        pixels(x, y, 3, art["shapes"][name].splitlines(), {"#": color, ".": None})

    # Only the landscape uses hard edges. The lettering and icons have smooth edges.
    elements.append('<g shape-rendering="crispEdges">')
    scene = art["landscape"]
    rows = scene["pixels"].splitlines()
    pixels(WIDTH - 5 * len(rows[0]), 0, 5, rows, scene["palette"])
    rect(0, len(rows) * 5, WIDTH, 15, "#0e1923")
    elements.append(
        '</g><defs><linearGradient id="fade" x1="0%" y1="0%" x2="100%" y2="0%">'
        '<stop offset="0%" stop-color="#0e1923"/><stop offset="65%" stop-color="#0e1923"/>'
        '<stop offset="100%" stop-color="#0e1923" stop-opacity="0"/></linearGradient></defs>'
    )
    rect(0, 0, 766, 231, "url(#fade)")
    logo = art["shapes"]["oxel"].splitlines()
    pixels(50, 42, 10, logo, {"#": INK, ".": None})
    pixels(110, 42, 10, [row[6:11] for row in logo], {"#": "#77dfc6", ".": None})
    text(304, 109, f"v{version}", 21, "#85dcc9", 600, MONO, limit=210)
    text(49, 159, "A modular Rust engine for 3D pixel art", 27, INK, 600)
    text(50, 197, counts, 21, "#b7cbd2", 500, limit=COLUMN)

    top = 265
    for start in range(0, len(SECTIONS), 2):
        slots = 4
        for x, (title, shape, color) in zip((50, 600), SECTIONS[start:start + 2]):
            icon(x, top + (4 if shape == "mountain" else 0), shape, color)
            text(x + 52, top + 30, title, 32, color, 720)
            rect(x, top + 55, COLUMN, 2, "#324450")
            for i, (name, caption) in enumerate(groups[title].items()):
                y = top + 98 + i * STEP
                # JetBrains Mono advances 15 units at 25px, minus 0.3 spacing.
                if 14.7 * len(name) + (29 if name in standalone else 0) > COLUMN:
                    sys.exit(f"Crate name too wide for the map: {name}")
                text(x, y, name, 25, INK, 700, MONO, -0.3)
                if name in standalone:
                    icon(x + 14.7 * len(name) + 14, y - 16, "diamond", GOLD)
                text(x, y + 30, caption, 22, "#c2d0d9", limit=COLUMN)

            used = len(groups[title])
            if title == SECTIONS[-1][0]:
                y = top + 74 + used * STEP
                rect(x, y, COLUMN, 131, "#172a36")
                rect(x, y, 4, 131, GOLD)
                icon(x + 23, y + 23, "diamond", GOLD)
                text(x + 51, y + 38, "No other Oxel crates required", 23, GOLD, 650)
                text(x + 24, y + 77, "Use quests alone, or pair them with inventory", 21, INK, 410)
                text(x + 24, y + 105, "without adding crafting, gathering or fishing.", 21, INK, 410)
                used += 2
            slots = max(slots, used)
        top += 90 + slots * STEP

    height = top + 17
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{height}" '
        f'viewBox="0 0 {WIDTH} {height}"><title>Oxel {version} · Rust crate directory</title>'
        f'<rect width="{WIDTH}" height="{height}" fill="#0e1923"/>'
        + "".join(elements) + "</svg>"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    groups = tomllib.loads((HERE / "crates.toml").read_text(encoding="utf-8"))
    art = tomllib.loads((HERE / "art.toml").read_text(encoding="utf-8"))
    try:
        metadata = json.load(sys.stdin)
    except json.JSONDecodeError:
        sys.exit("Cannot draw the crate map without valid Cargo metadata.")
    data = workspace(metadata, groups)
    for font in (SANS, MONO):
        family = subprocess.check_output(["fc-match", "-f", "%{family[0]}", font], text=True)
        if family != font:
            sys.exit(f"Missing {font}. Fontconfig selected {family} instead.")
    png = render(draw(groups, art, *data), 0.91)
    if args.check:
        if not OUTPUT.exists() or OUTPUT.read_bytes() != png:
            sys.exit("docs/crate-map.png differs. Check fonts and captions, then run make crate-map.")
        print("docs/crate-map.png matches.")
    else:
        OUTPUT.write_bytes(png)


if __name__ == "__main__":
    try:
        main()
    except (FileNotFoundError, tomllib.TOMLDecodeError) as error:
        sys.exit(str(error))
