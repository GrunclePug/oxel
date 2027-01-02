"""Unroll the fleet's tyres for contact, water and prints.

Run `python3 tools/vehicles/treads.py` with NumPy. Reads the finished meshes
in the repository, never the source downloads. Rows turn from -Y towards
-Z about the axle, columns run towards +X as in oxel-vehicle. One byte per
sample, 0 at the floor of a groove and 255 at the top of a block.
"""

from math import atan2, ceil, cos, floor, pi, sin, tau
from struct import iter_unpack

from convert import ROOT, Source

AROUND, ACROSS = 448, 32
RINGS = ROOT / "crates/oxel-vehicle/data/tyre"


def rubber(name, index, parts):
    """Only the named rubber primitives, in metres from the axle."""
    model = Source(ROOT / f"crates/oxel-scene-render/assets/vehicle/fleet/{name}.glb", 0)
    node = next(
        n
        for n in model.json["nodes"]
        if n.get("extras", {}).get("on") == f"wheel{index}" and "mesh" in n
    )
    for i in parts:
        part = model.json["meshes"][node["mesh"]]["primitives"][i]
        points = (model.read(part["attributes"]["POSITION"]) * node["scale"]).tolist()
        for face in model.read(part["indices"]).reshape(-1, 3):
            yield [points[k] for k in face]


def profile(faces, width, height):
    """Cut the wheel into parallel sections, then raycast in each section.

    The outer intersection wins even when separate blocks cross the casing.
    Remove the crown column by column. The floor and crest ignore a few
    outlying samples at bevels and seams. A ridge with no exposed floor
    cannot be taller than the measured lug height.
    """
    radii = [0.0] * (AROUND * ACROSS)
    rays = [
        (-cos((j + 0.5) * tau / AROUND), -sin((j + 0.5) * tau / AROUND))
        for j in range(AROUND)
    ]
    for triangle in faces:
        edges = list(zip(triangle, triangle[1:] + triangle[:1]))
        for i in range(ACROSS):
            x = ((i + 0.5) / ACROSS - 0.5) * width
            cut = []
            for (u, y, z), (v, t, s) in edges:
                if (u <= x) != (v <= x):
                    k = (x - u) / (v - u)
                    cut.append((y + k * (t - y), z + k * (s - z)))
            if not cut:
                continue
            (y, z), (yy, zz) = cut
            a = atan2(-z, -y)
            b = a + (atan2(-zz, -yy) - a + pi) % tau - pi
            lo, hi = sorted((a * AROUND / tau - 0.5, b * AROUND / tau - 0.5))
            for j in range(ceil(lo), floor(hi) + 1):
                ny, nz = rays[j % AROUND]
                d = ny * (zz - z) - nz * (yy - y)
                if abs(d) > 1e-12:
                    k = (j % AROUND) * ACROSS + i
                    radii[k] = max(radii[k], (y * zz - z * yy) / d)
    floors = []
    for i in range(ACROSS):
        col = sorted(radii[i::ACROSS])
        floors.append(max(col[AROUND // 20], col[-AROUND // 45] - height))
    return [clamp((r - floors[i % ACROSS]) / height) for i, r in enumerate(radii)]


def clamp(x):
    return min(1.0, max(0.0, x))


def distance(turn):
    """Distance to the nearest whole pitch."""
    return abs(turn - round(turn))


def highway(x, t):
    """Four drains, diagonal shoulder cuts and finer cuts in the middle ribs."""
    u = abs(x)
    if min(abs(u - 0.105), abs(u - 0.312)) < 0.021:
        return 0.0
    cut = distance(64 * t + 0.96 * x + (0.5 if x < 0 else 0.0))
    if u > 0.312:
        return float(cut > 0.105)
    return 0.45 if cut < 0.06 else 1.0


def off_road(x, t, pitches=28):
    """Offset shoulders and stepped centre blocks with an open path across."""
    u = abs(x)
    phase = pitches * t + (0.5 if x < 0 else 0.0)
    if u > 0.27:
        return float(distance(phase + 0.55 * u) < 0.261)
    if u < 0.022 or u > 0.228:
        return 0.0
    return float(distance(phase - 0.36 - 0.12 * (u > 0.135) + 0.56 * u) < 0.236)


def mud(x, t):
    """Directional paddles. The point lands first, then the shoulder."""
    u = abs(x)
    if u < 0.023 or 0.289 < u < 0.326:
        return 0.0
    return float(
        distance(18 * t + 1.18 * u + 0.11 * (u > 0.30)) < (0.152 if u < 0.30 else 0.205)
    )


def chains(x, t):
    """Linked diamonds standing above the shoulders and ribs of a road tyre."""
    link = min(distance(14 * t + 1.28 * x), distance(14 * t - 1.28 * x))
    if link < 0.044:
        return 1.0
    return highway(x, t) * 0.29


def sedan(x, t):
    """The two recessed channels and the 54 pairs of sipes in sedan/wheels.py."""
    u = abs(0.205 * x)
    groove = clamp(min((u - 0.036) / 0.004, (0.048 - u) / 0.003))
    a = clamp((u - 0.047) / 0.032) * 0.023 + clamp((u - 0.079) / 0.014) * 0.007
    cuts = 0.8 if 0.047 < u < 0.093 and distance((t + a / tau) * 54) < 0.053 else 0.0
    return 1.0 - max(groove, cuts)


def trailer(x, t):
    """Road tyre from tools/places/trailer.py, 30 mm drains and 72 slant cuts."""
    u = 0.165 * x
    groove = clamp((0.14 - distance(u / 0.030)) / 0.05)
    cut = clamp((0.11 - distance(72 * t + 14 * u - 0.5)) / 0.05) * clamp(
        (abs(u) - 0.018) / 0.004
    )
    return 1.0 - max(groove, cut)


def sample(pattern):
    """Integrate narrow grooves and diagonal edges over each bin."""
    steps = [(i + 0.5) / 4 for i in range(4)]
    return [
        sum(
            pattern((i + x) / ACROSS - 0.5, (j + y) / AROUND)
            for x in steps
            for y in steps
        )
        / 16
        for j in range(AROUND)
        for i in range(ACROSS)
    ]


def save(name, cells, void=None):
    """Adjust the flanks to the design void without lifting the groove floor."""
    if void is not None:
        lo, hi = 0.0, 32.0

        def shoulder(v, k):
            return v / (v + (1 - v) * k)

        for _ in range(32):
            cut = (lo + hi) / 2
            if sum(shoulder(v, cut) for v in cells) > (1 - void) * len(cells):
                lo = cut
            else:
                hi = cut
        cells = [shoulder(v, hi) for v in cells]
        assert abs(1.0 - sum(cells) / len(cells) - void) < 1e-7
    # Carry the rounding remainder so the integrated volume is preserved.
    packed = bytearray()
    error = 0.0
    for v in cells:
        level = v * 255 + error
        packed.append(min(255, max(0, round(level))))
        error = level - packed[-1]
    assert len(packed) == AROUND * ACROSS
    (RINGS / f"{name}.bin").write_bytes(packed)
    print(f"{name:15} void {1 - sum(packed) / (255 * len(packed)):.5f}")


if __name__ == "__main__":
    measured = [v for (v,) in iter_unpack("<H", (RINGS / "relief_um.bin").read_bytes())]
    crest = max(measured)
    save("all-terrain", [v / crest for v in measured], 0.44)
    save("highway", sample(highway), 0.28)
    # About a decimetre per pair of offset blocks on each wheel size.
    for pitches in (20, 22, 26, 28, 30, 34):
        save(
            f"off-road-{pitches}",
            sample(lambda x, t, p=pitches: off_road(x, t, p)),
            0.60,
        )
    save("mud", sample(mud), 0.70)
    save("chains", sample(chains), 0.65)
    save("sedan", sample(sedan))
    save("trailer", sample(trailer))
    # Left wheel of each pair. The right wheel reflects only X in these meshes.
    for file, model, index, parts, width, height in [
        ("moto-front", "motorcycle", 0, [7, 8], 0.090, 0.009),
        ("moto-rear", "motorcycle", 1, [7, 8], 0.150, 0.009),
        ("buggy-front", "buggy", 1, [0], 0.270, 0.024),
        ("buggy-rear", "buggy", 3, [0], 0.370, 0.026),
        ("cargo", "sixwheeler", 1, [0], 0.370, 0.030),
        ("rally", "rally", 1, [0, 9], 0.215, 0.012),
    ]:
        save(file, profile(rubber(model, index, parts), width, height))
