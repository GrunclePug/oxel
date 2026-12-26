"""A galvanised trailer with one axle for a boat of 5 m, as Scandinavian makers build them.

    blender -b --factory-startup --python trailer.py -- FOLDER

6.2 m from the coupling (-Y, the front) to the lamps, tyres 165 R 13. It stands on its wheels and its
jockey wheel. All of it is built from parts.
"""
import math
import pathlib
import sys

import numpy as np
from mathutils import Matrix
from PIL import Image, ImageDraw

sys.path.insert(0, str(pathlib.Path(__file__).parent))
from build import Thing, at, bent, box, lathe, loft, plate, rectangle, ring, rod, sweep
from materials import galvanised, painted, printed, rubber, wood
from shared import arguments

FRONT, REAR = -3.05, 2.95
AXLE = 0.80
RAIL = 0.50      # height of the middle of the frame
HALF = 0.56      # from the middle to a side rail
TRACK = 0.86     # from the middle to a wheel
TYRE = 0.30
# The swing arm of the axle, and how far it hangs down, in degrees.
ARM = [(-0.045, -0.036), (0.0, -0.046), (0.16, -0.036), (0.186, 0.0), (0.16, 0.036), (0.0, 0.046), (-0.045, 0.036)]
LIFT = math.degrees(math.atan2(0.085, 0.14))


def rail_path(x):
    """An arm from the tube out to the side, and the rail that goes on from it."""
    return bent([(x * 0.052, -1.95, RAIL), (x * 0.075, -1.75, RAIL), (x * HALF, -0.75, RAIL), (x * HALF, 2.55, RAIL)], 0.22, 4)


def tread(name):
    """Rubber with the grooves of a road tyre around its tread. The object stands on X as its axis."""
    s = rubber(name, (0.021, 0.021, 0.022), 0.86)
    y = s.math("SUBTRACT", s.y, AXLE)
    z = s.math("SUBTRACT", s.z, TYRE)
    radius = s.math("SQRT", s.math("ADD", s.math("MULTIPLY", y, y), s.math("MULTIPLY", z, z)))
    turn = s.math("ARCTAN2", z, y)
    across = s.math("SUBTRACT", s.x, TRACK)
    top = s.step(radius, TYRE - 0.020, TYRE - 0.008)
    # Four grooves around, and cuts that run slanting to the shoulder.
    lane = s.math("ABSOLUTE", s.math("SUBTRACT", s.math("FRACT", s.math("ADD", s.math("DIVIDE", across, 0.030), 0.5)), 0.5))
    grooves = s.step(lane, 0.09, 0.14, 1, 0)
    slant = s.math("ADD", s.math("MULTIPLY", turn, 72 / math.tau), s.math("MULTIPLY", across, 14.0))
    cut = s.math("ABSOLUTE", s.math("SUBTRACT", s.math("FRACT", slant), 0.5))
    cuts = s.math("MULTIPLY", s.step(cut, 0.06, 0.11, 1, 0), s.step(s.math("ABSOLUTE", across), 0.018, 0.022))
    deep = s.math("MULTIPLY", s.math("MAXIMUM", grooves, cuts), top)
    # Rings and letters on the wall.
    wall = s.math("SINE", s.math("MULTIPLY", radius, 700.0))
    letters = s.math("GREATER_THAN", s.math("SINE", s.math("MULTIPLY", turn, 95.0)), 0.1)
    band = s.math("MULTIPLY", s.step(s.math("ABSOLUTE", s.math("SUBTRACT", radius, 0.238)), 0.010, 0.012, 1, 0), letters)
    band = s.math("MULTIPLY", band, s.math("GREATER_THAN", s.math("SINE", s.math("MULTIPLY", turn, 3.0)), 0.25))
    height = s.math("SUBTRACT", s.math("ADD", s.math("MULTIPLY", wall, 0.05), s.math("MULTIPLY", band, 0.18)), deep)
    dust = s.math("MULTIPLY", s.noise(0.08, 6, 0.6, seed=3), 0.55)
    colour = s.mix(dust, (0.020, 0.020, 0.021), (0.062, 0.057, 0.049))
    colour = s.mix(deep, colour, (0.008, 0.008, 0.008))
    s.finish(colour, 0.88, 0.0, s.bump(height, 1.0, 0.007, s.edge))
    return s


def channel(high, wide, thick):
    """The outline of a C, open to the side it is swept with +X."""
    h, w = high / 2, wide / 2
    return [(-w, -h), (w, -h), (w, -h + thick), (-w + thick, -h + thick), (-w + thick, h - thick), (w, h - thick), (w, h), (-w, h)]


def guard():
    """A mudguard: an arch over the wheel with rolled lips."""
    outline = [(-0.105, -0.022), (-0.105, 0.004), (-0.095, 0.012), (0.095, 0.012), (0.105, 0.004), (0.105, -0.022),
               (0.101, -0.022), (0.101, 0.002), (0.093, 0.008), (-0.093, 0.008), (-0.101, 0.002), (-0.101, -0.022)]
    path = [(0, -0.372, -0.10), (0, -0.366, 0.0)]
    for a in np.linspace(168, 12, 13):
        path.append((0, 0.366 * math.cos(math.radians(a)), 0.366 * math.sin(math.radians(a))))
    path += [(0, 0.366, 0.0), (0, 0.372, -0.10)]
    # The outline is flat across the path: its second axis has to look away from the wheel.
    path = np.array(path)
    ahead = np.gradient(path, axis=0)
    ahead /= np.linalg.norm(ahead, axis=1, keepdims=True)
    away = np.stack([np.zeros(len(path)), -ahead[:, 2], ahead[:, 1]], 1)
    away *= np.sign((away * (path + (0, 0, 0.15))).sum(1))[:, None]
    return loft([[p + np.array([x, 0, 0]) + n * z for x, z in outline] for p, n in zip(path, away)])


def rim_parts(t, wheel, zinc):
    """A pressed steel wheel with vents, five nuts and the cap of the hub. Its outside looks to +X."""
    dish = [(0, 0.030), (0.052, 0.030), (0.060, 0.024), (0.085, 0.022), (0.105, 0.030), (0.128, 0.030), (0.142, 0.012), (0.150, 0.004),
            (0.158, 0.058), (0.166, 0.066), (0.176, 0.068), (0.176, 0.062), (0.162, 0.054), (0.155, -0.060), (0.176, -0.066), (0.176, -0.070), (0.150, -0.062), (0.146, -0.002), (0.128, 0.022), (0, 0.018)]
    steel = painted("wheel", (0.46, 0.47, 0.47), 0.36, 0.12, metal=0.75, dirt=0.9)
    out = lambda *more: [w @ at(ry=90) @ m for w in wheel for m in (more or (Matrix(),))]
    t.add(lathe(dish, 28), steel, *out(), weight=1.3)
    vents = [at(rz=k * 36) @ at(0.119, 0, 0.0304) for k in range(10)]
    t.add(sweep([(0, 0, 0), (0, 0, 0.0006)], [(0.013 * x, 0.0085 * y) for x, y in ring(1, 10)], up=(0, 1, 0)), painted("vent", (0.006, 0.006, 0.006), 0.95), *out(*vents), details="nm")
    nuts = [at(rz=k * 72 + 18) @ at(0.055, 0, 0.026) for k in range(5)]
    t.add(lathe([(0, 0), (0.0125, 0), (0.0105, 0.017), (0.006, 0.021), (0, 0.021)], 6), zinc, *out(*nuts), details="n")
    t.add(lathe([(0, 0.02), (0.031, 0.02), (0.031, 0.052), (0.026, 0.062), (0.012, 0.066), (0, 0.066)], 16), zinc, *out(), details="nm")


def draw_lamp(folder):
    """The lens of a rear lamp: amber, red and the brake light, with their ribs."""
    picture = Image.new("RGB", (512, 512), (60, 4, 4))
    pen = ImageDraw.Draw(picture)
    for x0, x1, colour in ((0, 170, (196, 88, 8)), (176, 340, (150, 8, 8)), (346, 512, (120, 6, 10))):
        pen.rectangle((x0, 0, x1, 512), fill=colour)
        for x in range(x0, x1, 14):
            pen.line((x, 0, x, 512), fill=tuple(int(c * 0.72) for c in colour), width=4)
    path = folder / "lamp.png"
    picture.save(path)
    return path


def boat_trailer(folder):
    t = Thing("boat_trailer", 91)
    zinc = galvanised("zinc", dull=0.30)
    bolt = galvanised("bolt", dull=0.6)
    black = rubber("black")
    # Rollers and cushions are of blue-grey polyurethane and leave their colour on no hull.
    roll = rubber("roll", (0.020, 0.052, 0.120), 0.55)
    plastic = painted("plastic", (0.014, 0.014, 0.015), 0.55)
    both = (-1, 1)

    def nuts(*places):
        t.add(lathe([(0, 0), (0.013, 0), (0.013, 0.008), (0.007, 0.008), (0.007, 0.018), (0, 0.018)], 6), bolt, *places, details="n", weight=0.8)

    # The frame: a square tube in the middle, two rails and the arms that bring them to the tube.
    tube = rectangle(0.080, 0.080, 0.008)
    t.add(sweep([(0, FRONT + 0.22, RAIL), (0, 1.05, RAIL)], tube), zinc, weight=0.9)
    for x in both:
        path = rail_path(x)
        outline = [(-u * x, v) for u, v in channel(0.100, 0.048, 0.006)]
        t.add(sweep(path, outline, up=(0, 0, 1)), zinc, weight=0.9)
    # Cross members. Those that carry keel rollers dip in the middle to let the keel pass.
    for y in (-0.70, 0.30, 1.35, 2.45):
        dip = 0.0 if y < 0.5 else 0.075
        path = bent([(-HALF, y, RAIL - 0.03), (-0.30, y, RAIL - 0.03), (-0.10, y, RAIL - 0.03 - dip), (0.10, y, RAIL - 0.03 - dip), (0.30, y, RAIL - 0.03), (HALF, y, RAIL - 0.03)], 0.10, 3) if dip else \
            [(-HALF, y, RAIL - 0.03), (HALF, y, RAIL - 0.03)]
        t.add(sweep(path, rectangle(0.050, 0.040, 0.005), up=(0, 1, 0)), zinc, weight=0.8)
        t.add(box(0.090, 0.110, 0.008), zinc, *[at(x * (HALF - 0.005), y, RAIL - 0.056) for x in both], details="nm", weight=0.7)
        nuts(*[at(x * (HALF - 0.005), y + dy, RAIL - 0.060, rx=180) for x in both for dy in (-0.04, 0.04)])
    # Plates and U bolts where the arms meet the tube.
    t.add(box(0.200, 0.120, 0.008), zinc, at(0, -1.86, RAIL + 0.054), at(0, -1.86, RAIL - 0.054), details="nm", weight=0.7)
    nuts(*[at(x, -1.86 + y, RAIL + 0.058) for x in (-0.08, 0.08) for y in (-0.035, 0.035)])
    t.add(box(0.160, 0.100, 0.008), zinc, at(0, -0.70, RAIL - 0.056), at(0, 0.30, RAIL - 0.056), details="n", weight=0.6)

    # The axle: a square tube with rubber springs inside, an arm and a brake drum on each end.
    t.add(sweep([(-0.66, AXLE - 0.14, 0.385), (0.66, AXLE - 0.14, 0.385)], rectangle(0.080, 0.080, 0.012), up=(0, 0, 1)), zinc)
    for x in both:
        t.add(box(0.008, 0.200, 0.110), zinc, at(x * (HALF - 0.030), AXLE - 0.14, 0.440), details="nm", weight=0.7)
    t.add(plate(ARM, 0.026), zinc, *[at(x * 0.690, AXLE - 0.14, 0.385) @ at(rz=90) @ at(ry=LIFT) @ at(0, -0.013, 0) for x in both], weight=0.8)
    drum = lathe([(0, 0), (0.108, 0), (0.114, 0.006), (0.114, 0.052), (0.100, 0.060), (0, 0.060)], 20)
    t.add(drum, painted("drum", (0.030, 0.029, 0.028), 0.6), at(TRACK - 0.105, AXLE, TYRE, ry=90), at(-TRACK + 0.105, AXLE, TYRE, ry=-90), details="nm", weight=0.6)

    # Wheels.
    w = 0.081
    profile = [(0.176, -w * 0.72), (0.186, -w * 0.86), (0.215, -w * 0.99), (0.245, -w), (0.270, -w * 0.94), (0.288, -w * 0.80), (0.297, -w * 0.55), (0.300, -w * 0.2),
               (0.300, w * 0.2), (0.297, w * 0.55), (0.288, w * 0.80), (0.270, w * 0.94), (0.245, w), (0.215, w * 0.99), (0.186, w * 0.86), (0.176, w * 0.72)]
    wheel = [at(TRACK, AXLE, TYRE), at(-TRACK, AXLE, TYRE, rz=180)]
    t.add(lathe(profile, 32), tread("tyre"), *[m @ at(ry=90) for m in wheel], weight=1.2)
    rim_parts(t, wheel, zinc)
    t.add(guard(), zinc, *wheel, weight=1.0)
    for x in both:
        for y, z in ((-0.30, 0.235), (0.30, 0.235)):
            t.add(sweep([(x * (HALF + 0.02), AXLE + y * 0.8, RAIL + 0.03), (x * (TRACK - 0.095), AXLE + y, TYRE + z - 0.01)], rectangle(0.036, 0.006), up=(0, 0, 1)), zinc, details="nm", weight=0.7)

    # The coupling: a cast head over the ball, its handle, and the rubber of the overrun brake.
    head = [[(x * a, y, RAIL + 0.012 + z * b) for x, z in ring(1, 12)] for y, a, b in (
        (FRONT, 0.022, 0.018), (FRONT + 0.012, 0.038, 0.034), (FRONT + 0.045, 0.045, 0.045), (FRONT + 0.080, 0.043, 0.044), (FRONT + 0.115, 0.032, 0.035), (FRONT + 0.155, 0.033, 0.036), (FRONT + 0.170, 0.030, 0.030))]
    t.add(loft(head), painted("cast", (0.055, 0.057, 0.060), 0.42, metal=0.5))
    t.add(sweep(bent([(0, FRONT + 0.09, RAIL + 0.045), (0, FRONT + 0.12, RAIL + 0.095), (0, FRONT + 0.27, RAIL + 0.105)], 0.03), rectangle(0.032, 0.012, 0.003), up=(0, 0, 1)), painted("handle", (0.30, 0.012, 0.010), 0.45), details="nm")
    folds = [(0, 0)] + [(0.034 if i % 2 else 0.044, 0.004 + i * 0.0095) for i in range(12)] + [(0, 0.113)]
    t.add(lathe(folds, 14), black, at(0, FRONT + 0.165, RAIL + 0.010, rx=-90), details="nm")
    t.add(box(0.095, 0.150, 0.100), painted("cast2", (0.055, 0.057, 0.060), 0.5, metal=0.4), at(0, FRONT + 0.345, RAIL + 0.002), weight=0.8)
    # The hand brake stands up beside it.
    t.add(sweep(bent([(0.062, FRONT + 0.36, RAIL + 0.01), (0.062, FRONT + 0.42, RAIL + 0.17), (0.062, FRONT + 0.60, RAIL + 0.215)], 0.05), rectangle(0.010, 0.026), up=(1, 0, 0)), zinc, details="nm")
    t.add(rod([(0.062, FRONT + 0.55, RAIL + 0.203), (0.062, FRONT + 0.665, RAIL + 0.231)], 0.014, 8), black, details="nm")

    # The jockey wheel in its clamp, on the left of the tube.
    jx, jy = -0.108, FRONT + 0.72
    t.add(box(0.060, 0.080, 0.070), painted("clamp", (0.055, 0.057, 0.060), 0.5, metal=0.4), at(-0.062, jy, RAIL), details="nm", weight=0.8)
    t.add(rod([(jx, jy, 0.285), (jx, jy, 0.845)], 0.0240, 12), zinc)
    t.add(rod([(jx, jy, 0.170), (jx, jy, 0.300)], 0.0195, 10), bolt, details="nm")
    t.add(lathe([(0, 0), (0.028, 0), (0.028, 0.030), (0.018, 0.040), (0, 0.040)], 12), plastic, at(jx, jy, 0.840), details="nm")
    t.add(rod(bent([(jx, jy, 0.875), (jx, jy, 0.905), (jx - 0.12, jy, 0.912), (jx - 0.12, jy, 0.990)], 0.02), 0.0065, 6), zinc, details="nm")
    t.add(rod([(jx - 0.12, jy, 0.918), (jx - 0.12, jy, 1.010)], 0.0125, 8), plastic, details="nm")
    fork = bent([(-0.046, 0.030, 0.0), (-0.046, 0.004, 0.110), (0.046, 0.004, 0.110), (0.046, 0.030, 0.0)], 0.02, 2)
    t.add(sweep(fork, rectangle(0.034, 0.005), up=(0, -1, 0)), bolt, at(jx, jy, 0.0985), details="nm")
    small = lathe([(0, -0.028), (0.050, -0.028), (0.052, -0.020), (0.078, -0.022), (0.094, -0.022), (0.100, -0.012), (0.100, 0.012), (0.094, 0.022), (0.078, 0.022), (0.052, 0.020), (0.050, 0.028), (0, 0.028)], 20)
    t.add(small, black, at(jx, jy + 0.030, 0.100, ry=90))
    t.add(sweep([(0, 0, 0), (0, 0, 0.003)], ring(0.050, 12), up=(0, 1, 0)), painted("hub", (0.36, 0.37, 0.37), 0.4, metal=0.5), at(jx + 0.0278, jy + 0.030, 0.100, ry=90), at(jx - 0.0278, jy + 0.030, 0.100, ry=-90), details="nm")

    # The winch post with its strut, the winch with strap and crank, and the stop for the bow.
    wy = -1.98
    lean = 0.10
    t.add(sweep([(0, wy, RAIL + 0.04), (0, wy + lean, 1.16)], rectangle(0.060, 0.060, 0.007), up=(0, 1, 0)), zinc)
    t.add(sweep([(0, wy - 0.42, RAIL + 0.045), (0, wy + 0.045, 0.86)], rectangle(0.030, 0.050, 0.004), up=(1, 0, 0)), zinc, details="nm")
    t.add(box(0.150, 0.130, 0.008), zinc, at(0, wy, RAIL + 0.045), at(0, wy, RAIL - 0.045), details="nm", weight=0.7)
    for x in (-0.062, 0.062):
        for y in (-0.050, 0.050):
            t.add(rod([(x, wy + y, RAIL - 0.055), (x, wy + y, RAIL + 0.060)], 0.006, 6), bolt, details="n", weight=0.6)
    nuts(*[at(x, wy + y, RAIL + 0.049) for x in (-0.062, 0.062) for y in (-0.050, 0.050)])
    wz = 1.00
    cheek = [(-0.085, -0.075), (0.075, -0.075), (0.085, 0.030), (0.045, 0.080), (-0.045, 0.080), (-0.085, 0.030)]
    blue = painted("winch", (0.40, 0.41, 0.42), 0.42, metal=0.7)
    webbing = painted("strap", (0.42, 0.10, 0.010), 0.75)
    # It sits in front of the post, seen from the boat, on two cheeks of sheet.
    for x in (-0.052, 0.052):
        t.add(plate(cheek, 0.004), blue, at(x + 0.002, wy - 0.030, wz, rz=90), details="nm")
    t.add(rod([(-0.050, wy - 0.030, wz), (0.050, wy - 0.030, wz)], 0.050, 14), webbing, weight=1.0)
    t.add(lathe([(0, 0), (0.064, 0), (0.064, 0.009), (0.030, 0.009), (0.026, 0.018), (0, 0.018)], 18), blue, at(0.058, wy - 0.030, wz, ry=90), details="nm")
    crank = bent([(0.066, wy - 0.030, wz + 0.055), (0.115, wy - 0.030, wz + 0.055), (0.120, wy - 0.200, wz + 0.120)], 0.03)
    t.add(rod(crank, 0.0085, 8), zinc, details="nm")
    t.add(rod([(0.118, wy - 0.198, wz + 0.120), (0.225, wy - 0.198, wz + 0.120)], 0.0145, 10), plastic, details="nm")
    strap = [(0, wy + 0.020, wz + 0.048), (0, wy + 0.135, wz + 0.010), (0, wy + 0.112, wz - 0.150), (0, wy + 0.072, wz - 0.330), (0, wy + 0.046, RAIL + 0.105)]
    t.add(sweep(bent(strap, 0.05), rectangle(0.050, 0.003), up=(0, 0.3, 1)), webbing, details="nm", weight=1.0)
    t.add(rod(bent([(0, wy + 0.058, RAIL + 0.110), (0, wy + 0.075, RAIL + 0.070), (0, wy + 0.045, RAIL + 0.050), (0, wy + 0.030, RAIL + 0.080)], 0.02), 0.006, 6), bolt, details="n")
    t.add(box(0.050, 0.180, 0.050), zinc, at(0, wy + 0.17, 1.125), details="nm", weight=0.8)
    # A V of rubber that takes the bow.
    vee = [(-0.095, 0.085), (-0.055, 0.085), (0, 0.022), (0.055, 0.085), (0.095, 0.085), (0.030, -0.045), (-0.030, -0.045)]
    t.add(sweep([(0, 0, -0.045), (0, 0, 0.045)], vee, up=(0, 1, 0)), roll, at(0, wy + 0.285, 1.125), weight=1.1)

    # Keel rollers: turned like an hour glass, on a pin between two ears.
    glass = lathe([(0, -0.105), (0.050, -0.105), (0.054, -0.098), (0.046, -0.060), (0.034, -0.022), (0.031, 0), (0.034, 0.022), (0.046, 0.060), (0.054, 0.098), (0.050, 0.105), (0, 0.105)], 16)
    keel = [(-0.70, RAIL + 0.115), (0.30, RAIL + 0.095), (1.35, RAIL + 0.055), (2.45, RAIL + 0.055)]
    t.add(glass, roll, *[at(0, y, z, ry=90) for y, z in keel], weight=1.1)
    t.add(rod([(-0.135, 0, 0), (0.135, 0, 0)], 0.0085, 8), bolt, *[at(0, y, z) for y, z in keel], details="nm", weight=0.7)
    ear = [(-0.030, -0.140), (0.030, -0.140), (0.024, 0.012), (0.010, 0.026), (-0.010, 0.026), (-0.024, 0.012)]
    t.add(plate(ear, 0.006), zinc, *[at(x * 0.118 + 0.003, y, z, rz=90) for y, z in keel for x in both], details="nm", weight=0.8)

    # Aft the hull rests on two swinging frames with four rollers each.
    disc = lathe([(0, -0.036), (0.052, -0.036), (0.060, -0.028), (0.060, 0.028), (0.052, 0.036), (0, 0.036)], 16)
    sy, sx, sz = 1.95, 0.52, 0.80
    rollers, pins, bars, stems = [], [], [], []
    for x in both:
        cradle = at(x * sx, sy, sz, ry=-x * 14)
        bars.append(cradle)
        for y in (-0.27, 0.27):
            for u in (-0.085, 0.085):
                rollers.append(cradle @ at(u, y, 0.062, ry=90))
            pins.append(cradle @ at(0, y, 0.062))
        stems.append(at(x * sx, sy, 0))
    t.add(disc, roll, *rollers, weight=1.1)
    t.add(rod([(-0.135, 0, 0), (0.135, 0, 0)], 0.0095, 8), bolt, *pins, details="nm", weight=0.7)
    t.add(sweep([(0, -0.29, 0.030), (0, -0.12, 0), (0, 0.12, 0), (0, 0.29, 0.030)], rectangle(0.036, 0.036, 0.004), up=(0, 0, 1)), zinc, *bars, details="nmf", weight=0.8)
    t.add(sweep([(0, 0, RAIL - 0.10), (0, 0, sz - 0.018)], rectangle(0.040, 0.040, 0.004), up=(0, 1, 0)), zinc, *stems, weight=0.8)
    t.add(box(0.012, 0.120, 0.110), zinc, *[at(x * (sx + 0.022), sy, RAIL) for x in both], details="nm", weight=0.6)
    nuts(*[at(x * (sx - 0.022), sy, RAIL, ry=-90 * x) for x in both])
    # Forward two padded planks steady it.
    pad = wood("pad", tint=(0.50, 0.44, 0.36), grey=0.2, round_=0.008)
    for x in both:
        for y in (-0.70, 0.30):
            t.add(sweep([(x * 0.46, y, RAIL - 0.04), (x * 0.46, y, 0.715)], rectangle(0.034, 0.034, 0.004), up=(0, 1, 0)), zinc, details="nmf", weight=0.7)
    t.add(box(0.110, 0.900, 0.030), pad, *[at(x * 0.46, -0.20, 0.735, ry=-x * 20) for x in both], weight=0.7)
    felt = painted("felt", (0.030, 0.032, 0.036), 0.95)
    t.add(box(0.116, 0.910, 0.010), felt, *[at(x * 0.46, -0.20, 0.735, ry=-x * 20) @ at(0, 0, 0.019) for x in both], weight=0.9)

    # The beam with the lamps, the number plate and the triangles, on two arms.
    ly, lz = REAR - 0.05, 0.56
    for x in both:
        t.add(sweep([(x * (HALF - 0.06), 2.20, RAIL + 0.005), (x * (HALF - 0.06), ly, RAIL + 0.005)], rectangle(0.040, 0.040, 0.004)), zinc, weight=0.7)
    t.add(sweep([(-0.93, ly, lz), (0.93, ly, lz)], rectangle(0.100, 0.024, 0.003), up=(0, 1, 0)), zinc, weight=0.8)
    lamp = draw_lamp(folder)
    lens = plate([(-0.115, -0.058), (0.115, -0.058), (0.115, 0.058), (-0.115, 0.058)], 0.030)
    shine = printed("lens", lamp, 0.23)
    for x in both:
        t.add(box(0.250, 0.034, 0.130), plastic, at(x * 0.800, ly + 0.028, lz), details="nm", weight=0.6)
    t.add(lens, shine, at(0.800, ly + 0.075, lz, rz=180), at(-0.800, ly + 0.075, lz, rz=180), weight=1.3, weights={1: 0.05}, still=True)
    red = painted("red", (0.33, 0.010, 0.010), 0.25)
    t.add(plate([(-0.080, -0.046), (0.080, -0.046), (0, 0.093)], 0.008), red, *[at(x * 0.560, ly + 0.024, lz - 0.008, rz=180) for x in both], details="nmf", weight=1.0)
    t.add(plate(rounded_plate(0.52, 0.11), 0.004), painted("number", (0.75, 0.76, 0.74), 0.35), at(0, ly + 0.018, lz, rz=180), weight=1.0, weights={1: 0.05})
    amber = painted("amber", (0.60, 0.17, 0.010), 0.25)
    t.add(box(0.008, 0.090, 0.040), amber, *[at(x * (HALF + 0.028), y, RAIL) for x in both for y in (-0.55, 1.75)], details="nm")

    # The cable lies along the tube and hangs in a loop before its plug, beside the breakaway wire.
    cable = [(0.050, -0.9, RAIL + 0.046), (0.050, -1.6, RAIL + 0.046), (0.092, -1.86, RAIL + 0.066), (0.052, -2.15, RAIL + 0.048), (0.055, FRONT + 0.50, RAIL + 0.047),
             (0.085, FRONT + 0.30, RAIL - 0.085), (0.095, FRONT + 0.12, RAIL - 0.16), (0.080, FRONT + 0.15, RAIL + 0.03), (0.058, FRONT + 0.27, RAIL + 0.072)]
    t.add(rod(bent(cable, 0.09, 3), 0.0055, 6), black, details="n", weight=0.7)
    t.add(lathe([(0, 0), (0.021, 0), (0.024, 0.010), (0.024, 0.045), (0.015, 0.070), (0, 0.072)], 12), plastic, at(0.056, FRONT + 0.330, RAIL + 0.074, rx=90), details="nm")
    wire = [(0, FRONT + 0.36, RAIL - 0.050), (-0.030, FRONT + 0.24, RAIL - 0.120), (-0.050, FRONT + 0.10, RAIL - 0.085), (-0.030, FRONT + 0.05, RAIL - 0.040)]
    t.add(rod(bent(wire, 0.08, 3), 0.003, 5), red, details="n", weight=0.5)

    shells(t, keel, (sx, sy, sz), (wy, wz, lean), (jx, jy), (ly, lz))
    t.finish(folder, 1024, shade=0.35, mid=4000, far=3000, cut=9500)


def rounded_plate(wide, high, cut=0.008):
    return [(wide / 2, high / 2 - cut), (wide / 2 - cut, high / 2), (cut - wide / 2, high / 2), (-wide / 2, high / 2 - cut),
            (-wide / 2, cut - high / 2), (cut - wide / 2, -high / 2), (wide / 2 - cut, -high / 2), (wide / 2, cut - high / 2)]


def shells(t, keel, rest, winch, jockey, lamps):
    """What boats, wheels and people run into, in few pieces: each costs time in the game."""
    sx, sy, sz = rest
    wy, wz, lean = winch
    jx, jy = jockey
    ly, lz = lamps
    # The tube from the coupling on, and the line of rollers that a keel lies on.
    line = [(0.045, FRONT, RAIL - 0.045, RAIL + 0.055)] + [(0.110, y, RAIL - 0.080, z + 0.034) for y, z in (keel[0], keel[-1])]
    t.shell([(i * x, y, z) for i in (-1, 1) for x, y, low, high in line for z in (low, high)])
    for x in (-1, 1):
        rows = sweep(rail_path(x), rectangle(0.050, 0.102), up=(0, 0, 1)).places.reshape(-1, 4, 3)
        path = rail_path(x)
        turn = next(k for k, p in enumerate(rows) if p[:, 1].mean() > path[8][1])
        t.shell(rows[:turn + 1].reshape(-1, 3))
        t.shell(rows[turn:].reshape(-1, 3))
        # The wheel with its guard.
        round_ = [(TYRE * math.cos(a), TYRE * math.sin(a)) for a in np.linspace(math.pi, math.tau, 9)]
        guard_ = [(0.378 * math.cos(a), 0.378 * math.sin(a)) for a in np.linspace(math.radians(-14), math.radians(194), 7)]
        t.shell([(x * (TRACK + u), AXLE + y, TYRE + z) for u in (-0.095, 0.095) for y, z in round_ + guard_])
        t.shell_box(0.245, 0.66, 0.170, at(x * sx, sy, sz, ry=-x * 14) @ at(0, 0, 0.040))
        t.shell_box(0.116, 0.91, 0.044, at(x * 0.46, -0.20, 0.735, ry=-x * 20) @ at(0, 0, 0.004))
    t.shell_box(1.44, 0.110, 0.110, at(0, AXLE - 0.14, 0.385))
    t.shell([(i * x, y, z) for i in (-1, 1) for x, y, z in (
        (0.035, wy - 0.035, RAIL), (0.035, wy + 0.035, RAIL), (0.065, wy - 0.115, wz - 0.07), (0.065, wy + 0.10, wz - 0.07), (0.065, wy - 0.10, wz + 0.09), (0.035, wy + lean + 0.035, 1.16))])
    t.shell([(i * x, y, z) for i in (-1, 1) for z in (1.08, 1.17) for x, y in ((0.030, wy + 0.10), (0.030, wy + 0.25), (0.095, wy + 0.37))])
    t.shell([(jx + u, jy + 0.030 + v, z) for u in (-0.048, 0.048) for v, z in ((-0.06, 0.0), (0.06, 0.0), (-0.10, 0.06), (0.10, 0.06), (0.09, 0.16))]
            + [(jx + u, jy + v, 0.90) for u in (-0.026, 0.026) for v in (-0.026, 0.026)])
    t.shell_box(1.86, 0.090, 0.130, at(0, ly + 0.030, lz))


if __name__ == "__main__":
    folder, _ = arguments()
    boat_trailer(folder)
