"""Rebuild the hand-authored foliage and its eight orthographic cutout views.

Standard library only. Original artwork made by this committed recipe is
covered by the repository's LICENSE.
Run from any directory; committed RON output is validated by the asset build.
"""
import math
import argparse
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1] / "assets"
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--density", type=int, choices=[4, 8, 16], default=4,
                    help="leaf density trial; default preserves the shipped artwork")
args = parser.parse_args()


def write(kind, name, text):
    (ROOT / kind / (name + ".ron")).write_text(text + "\n", encoding="utf-8")


def part(name, shape, material, pos=(0, 0, 0), yaw=0):
    return (f'(name: "{name}", shape: {shape}, material: {{"*": "{material}"}}, '
            f'at: (pos: {pos}, rot: ({yaw}, 0, 0)))')


def model(name, parts):
    write("model", name, 'Model(parts: [\n' + ',\n'.join(parts) + '\n])')


def card(name, width, height, material, pos=(0, 0, 0), yaw=0):
    return part(name, f'Card(size: ({width}, {height}))', material, pos, yaw)


write("palette", "foliage", 'Palette(colors: [("leaf", "#527c36"), ("shade", "#304d25"), ("bark", "#66513b")])')


def texture(name, rows):
    write("texture", name, 'Texture(palette: "foliage", keys: [(\'L\', "leaf"), (\'S\', "shade"), (\'B\', "bark")], transparent: Some(\'.\'), rows: r#"\n' + '\n'.join(rows) + '\n"#)')


texture("foliage_leaf", ["..LSSL..", ".LLSSSL.", "LLSLSLSL", "SSLLSLLS", "LSLLSSLL", ".SLLSLS.", "..LSLS..", "...SS..."])
texture("foliage_bark", ["BSBBBSBB", "BSBBSBBB", "BSBBSBBB", "BBBBSBBB", "BSBBSBSB", "BSBBBSBB", "BSBBSBBB", "BSBBSBBB"])
for name, tex, density, thin in [("foliage_leaf", "foliage_leaf", args.density, True), ("foliage_bark", "foliage_bark", max(8, args.density), False)]:
    write("material", name, f'Material(texture: "{tex}", texel_density: {density}, roughness: 0.95, alpha: ' + ('Dither(level: 14), double_sided: true, foliage: true)' if thin else 'Opaque)'))

crowns = [(-1.3, 5.1, 0, 1.7), (1.2, 5.5, 0.3, 1.8), (-0.3, 6.3, -0.5, 1.7)]
trunk = part("trunk", "Cylinder(radius: 0.22, height: 5.5, sides: 8)", "foliage_bark")
for level, angles in [("near", [0, 60, 120]), ("mid", [0, 90])]:
    parts = [trunk]
    for i, (x, y, z, r) in enumerate(crowns):
        for a in angles:
            parts.append(card(f"c{i}_{a}", r*2, r*2, "foliage_leaf", (x, y-r, z), a))
    if level == "near":
        for i, (x, y, z, _) in enumerate(crowns):
            parts.append(part(f"branch{i}", "Cylinder(radius: 0.08, height: 2.0, sides: 5)", "foliage_bark", (x*0.4, 3.7, z)))
    model("foliage_tree_" + level, parts)
for kind, w, h in [("shrub", 1.5, 1.2), ("grass", 0.7, 0.65)]:
    for level, angles in [("near", [0, 60, 120]), ("mid", [0, 90])]:
        model(f"foliage_{kind}_{level}", [card(f"blade{a}", w, h, "foliage_leaf", yaw=a) for a in angles])

# Orthographic ray/sphere coverage of the same crown recipe. Eight views
# retain asymmetric lobes. The texture's coordinates match the model's
# world-projected UVs, including repeat around negative x and y.
for view in range(8):
    angle = view * math.pi / 4
    rows = []
    for row in range(32):
        y = 8 - (row + 0.5) / 4
        line = ""
        for col in range(32):
            x = ((col if col < 16 else col - 32) + 0.5) / 4
            hits = []
            for px, py, pz, r in crowns:
                u = px*math.cos(angle)-pz*math.sin(angle)
                depth = px*math.sin(angle)+pz*math.cos(angle)
                disc = r*r-(x-u)**2-(y-py)**2
                if disc >= 0:
                    hits.append(depth+math.sqrt(disc))
            line += ("L" if (row+col)%3 else "S") if hits else ("B" if abs(x)<0.22 and y<5.5 else ".")
        rows.append(line)
    name = f"foliage_tree_view{view}"
    texture(name, rows)
    write("material", name, f'Material(texture: "{name}", texel_density: 4, roughness: 0.95, alpha: Cutout, double_sided: true, foliage: true)')
    model(name, [card("impostor", 8, 8, name)])
