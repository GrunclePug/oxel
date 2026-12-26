"""Signs, bollards, the quay, benches, the jetty and the fence, at real sizes.

    blender -b --factory-startup --python furniture.py -- FOLDER [NAME...]

Built from parts, see `build.py`. +Z of the files is the front, here it is -Y.
"""
import math
import pathlib
import re
import sys
import traceback

import bpy
import numpy as np
from mathutils import Matrix
from PIL import Image, ImageDraw

sys.path.insert(0, str(pathlib.Path(__file__).parent))
from build import Thing, at, bent, box, lathe, loft, plate, rectangle, ring, rod, sweep
from materials import concrete, galvanised, granite, painted, printed, rubber, rusty, wood
from shared import MODELS, arguments, bake, corners, fresh, only, packed, save

BLUE = (0, 78, 152)
WHITE = (238, 240, 238)
DRAWN = 2048

# The symbol of accessibility, ISO 7001 PI PF 006, as Clemenspool drew it for Wikimedia Commons (CC0).
# It fills a square of 52.917 mm whose corner is at (90.781647, 69.064018).
ACCESS = """m 112.35042,77.465995 c -1.78012,0 -3.22875,1.427306 -3.22875,3.202906 0,1.75631 1.44863,3.202905
3.22875,3.202905 1.7948,0 3.23339,-1.446595 3.23339,-3.202905 0,-1.7756 -1.43859,-3.202906 -3.23339,-3.202906 z m
0.44338,7.143234 c -0.13589,-0.0021 -0.27413,0.0044 -0.41393,0.02015 -1.49118,0.168343 -2.57669,1.321572
-2.43396,2.585889 l 1.2237,10.840174 c 0.62161,1.73585 1.66596,2.105028 3.22875,2.085138 h 8.09563 l 3.84834,8.84442 c
0.44063,1.01263 1.53427,1.50656 2.45153,1.10743 l 0.1664,-0.0724 c 0.91726,-0.39913 1.30104,-1.53605 0.86041,-2.54868 l
-4.21525,-9.686228 c -0.54291,-1.054236 -0.99167,-1.314216 -2.12752,-1.361166 h -7.04039 l -0.36277,-3.21634 h 6.01514 c
0.69746,0 1.25883,-0.56138 1.25883,-1.25884 0,-0.69747 -0.56137,-1.25883 -1.25883,-1.25883 h -6.29936 l -0.46096,-4.082443
c -0.12935,-1.145787 -1.22218,-1.977684 -2.53576,-1.998327 z m -3.20859,7.73441 c -3.07953,2.09299 -5.10821,5.623973
-5.10821,9.615951 0,6.40186 5.21708,11.61945 11.61893,11.61945 3.74936,0 7.09196,-1.79042 9.21855,-4.55941 l
-1.22628,-2.8174 c -1.515,2.85994 -4.51844,4.80022 -7.99227,4.80022 -5.00914,0 -9.04286,-4.03372 -9.04286,-9.04286
0,-2.588508 1.07733,-4.916311 2.80964,-6.561871 z"""


def outlines(drawing):
    """The closed lines of an SVG path that uses the relative commands m, c, l, h and z."""
    words = re.findall(r"[mclhz]|-?[\d.]+", drawing)
    lines, here, start, what, i = [], np.zeros(2), np.zeros(2), "", 0
    while i < len(words):
        if words[i].isalpha():
            what = words[i]
            i += 1
        if what == "z":
            here = start
            continue
        count = {"m": 2, "l": 2, "h": 1, "c": 6}[what]
        n = [float(w) for w in words[i:i + count]]
        i += count
        if what == "m":
            here = start = here + n
            lines.append([here])
            what = "l"
        elif what == "l":
            here = here + n
            lines[-1].append(here)
        elif what == "h":
            here = here + (n[0], 0)
            lines[-1].append(here)
        else:
            a, b, c = (here + n[k:k + 2] for k in (0, 2, 4))
            for t in np.linspace(0, 1, 25)[1:]:
                lines[-1].append((1 - t) ** 3 * here + 3 * t * (1 - t) ** 2 * a + 3 * t * t * (1 - t) * b + t ** 3 * c)
            here = c
    return lines


class Drawing:
    """A square picture, y down, from 0 to 1."""

    def __init__(self, ground=BLUE):
        self.image = Image.new("RGB", (DRAWN * 2,) * 2, ground)
        self.pen = ImageDraw.Draw(self.image)

    def points(self, points):
        return [(float(x) * DRAWN * 2, float(y) * DRAWN * 2) for x, y in points]

    def area(self, points, colour=WHITE):
        self.pen.polygon(self.points(points), fill=colour)

    def disc(self, x, y, r, colour=WHITE):
        self.pen.ellipse(self.points([(x - r, y - r), (x + r, y + r)]), fill=colour)

    def slab(self, x0, y0, x1, y1, r, colour=WHITE):
        self.pen.rounded_rectangle(self.points([(x0, y0), (x1, y1)]), r * DRAWN * 2, fill=colour)

    def rim(self, r):
        """The white edge of Swedish signs."""
        self.pen.rectangle((0, 0, DRAWN * 2, DRAWN * 2), fill=WHITE)
        self.slab(0.028, 0.028, 0.972, 0.972, r - 0.02, BLUE)

    def save(self, folder, name):
        path = folder / f"{name}.png"
        self.image.resize((DRAWN, DRAWN), Image.LANCZOS).save(path)
        return path


def draw_parking(folder):
    d = Drawing()
    d.rim(0.075)
    # The P of the sign E19: a stem and a bowl of one stroke width.
    left, top, foot, stroke, wide = 0.325, 0.165, 0.835, 0.118, 0.40
    bowl = 0.36
    d.pen.rectangle(d.points([(left, top), (left + stroke, foot)]), fill=WHITE)
    d.slab(left, top, left + wide, top + bowl, bowl / 2)
    d.pen.rectangle(d.points([(left, top), (left + 0.2, top + bowl)]), fill=WHITE)
    inner = stroke * 0.92
    d.slab(left + stroke, top + inner, left + wide - stroke, top + bowl - inner, bowl / 2 - inner, BLUE)
    d.pen.rectangle(d.points([(left + stroke, top + inner), (left + 0.2, top + bowl - inner)]), fill=BLUE)
    return d.save(folder, "parking")


def draw_access(folder):
    d = Drawing()
    d.rim(0.075)
    for line in outlines(ACCESS):
        d.area([(x, y) for x, y in (np.array(line) - (90.781647, 69.064018)) / 52.917])
    return d.save(folder, "access")


def draw_slip(folder):
    """A boat on its trailer that rolls down a ramp into waves."""
    d = Drawing()
    d.rim(0.09)
    turn = math.radians(13)

    def tilted(points, x=0.45, y=0.525):
        c, s = math.cos(turn), math.sin(turn)
        return [(x + px * c - py * s, y + px * s + py * c) for px, py in points]
    d.area([(0.028, 0.60), (0.80, 0.778), (0.80, 0.835), (0.028, 0.657)])
    d.area(tilted([(-0.31, -0.10), (0.29, -0.10), (0.255, 0.035), (-0.17, 0.035), (-0.25, -0.01)]))
    d.area(tilted([(-0.06, -0.12), (-0.02, -0.215), (0.12, -0.215), (0.12, -0.12)]))
    d.area(tilted([(-0.40, 0.058), (0.25, 0.058), (0.25, 0.084), (-0.40, 0.084)]))
    (wx, wy), = tilted([(0.055, 0.115)])
    d.disc(wx, wy, 0.066, BLUE)
    d.disc(wx, wy, 0.052)
    d.disc(wx, wy, 0.020, BLUE)
    for row, (y, first) in enumerate(((0.80, 0.835), (0.885, 0.46))):
        x = np.linspace(first, 0.935, 90)
        up = 0.016 * np.sin((x - first) / 0.135 * math.tau)
        d.area([*zip(x, y + up), *zip(x[::-1], (y + up + 0.030)[::-1])])
    return d.save(folder, "slip")


def rounded(wide, high, radius, steps=5):
    points = []
    for cx, cz, start in ((1, 1, 0), (-1, 1, 90), (-1, -1, 180), (1, -1, 270)):
        for a in np.linspace(start, start + 90, steps + 1):
            a = math.radians(a)
            points.append((cx * (wide / 2 - radius) + radius * math.cos(a), cz * (high / 2 - radius) + radius * math.sin(a)))
    return points


def sign(folder, name, picture, size, low):
    """A plate on a post of 60 mm tube, in a footing of concrete that ends at the ground."""
    t = Thing(name, seed=len(name))
    zinc = galvanised("zinc")
    top = low + size + 0.04
    middle = low + size / 2
    # The post has a round cap against rain.
    post = [(0, -0.5), (0.030, -0.5), (0.030, top), (0.026, top + 0.008), (0, top + 0.011)]
    t.add(lathe(post, 16), zinc, details="nm", weight=0.8)
    t.add(rod([(0, 0, -0.1), (0, 0, top)], 0.030, 6), zinc, details="f", weight=0.15)
    t.add(lathe([(0, -0.45), (0.11, -0.45), (0.115, 0.004), (0.10, 0.012), (0.03, 0.016), (0, 0.016)], 16), concrete("footing"), details="nm", weight=0.3)
    face = -0.052
    t.add(plate(rounded(size, size, size * 0.075), 0.018), printed("print", picture, size), at(0, face, middle),
          weight=1.5, weights={1: 0.02, 2: 0.25}, still=True)
    # The back is bare metal and gets a skin of its own.
    t.add(plate(rounded(size - 0.004, size - 0.004, size * 0.075), 0.001), painted("back", (0.33, 0.34, 0.345), 0.5, metal=0.6), at(0, face + 0.0181, middle), weight=0.4)
    for z in (low + size * 0.2, low + size * 0.8):
        t.add(box(size * 0.82, 0.014, 0.032), zinc, at(0, face + 0.025, z), details="nm", weight=0.6)
        t.add(lathe([(0.0305, -0.014), (0.0345, -0.014), (0.0345, 0.014), (0.0305, 0.014)], 14), zinc, at(0, 0, z), details="nm", weight=0.6)
        for x in (-0.043, 0.043):
            t.add(box(0.018, 0.030, 0.026), zinc, at(x, -0.018, z), details="n", weight=0.6)
            t.add(lathe([(0, 0), (0.0085, 0), (0.0085, 0.007), (0, 0.007)], 6), zinc, at(x, 0.0035, z, rx=-90), details="n", weight=0.6)
    t.shell_rod((0, 0, -0.5), (0, 0, top + 0.008), 0.030)
    t.shell_rod((0, 0, -0.45), (0, 0, 0.014), 0.112, 10)
    t.shell_box(size, 0.022, size, at(0, face + 0.011, middle))
    t.finish(folder, 1024 if size > 0.5 else 512, mid=420, far=240, quality=88)


def parking_sign(folder):
    sign(folder, "parking_sign", draw_parking(folder), 0.6, 2.2)


def accessible_sign(folder):
    sign(folder, "accessible_sign", draw_access(folder), 0.6, 2.2)


def slip_sign(folder):
    sign(folder, "slip_sign", draw_slip(folder), 0.4, 1.7)


def wheel_stop(folder):
    t = Thing("wheel_stop", 3)
    outline = [(0.075, 0), (0.075, 0.045), (0.050, 0.090), (0.040, 0.100), (-0.040, 0.100), (-0.050, 0.090), (-0.075, 0.045), (-0.075, 0)]
    rows = []
    for x, s in ((-0.9, 0.80), (-0.885, 0.96), (-0.87, 1), (-0.3, 1), (0.3, 1), (0.87, 1), (0.885, 0.96), (0.9, 0.80)):
        rows.append([(x, y * s, z * (0.5 + s / 2)) for y, z in outline])
    t.add(loft(rows), concrete("cast", streaks=0.25), details="n")
    t.add(loft([rows[1], rows[-2]]), concrete("cast"), details="f", weight=0.4)
    for x in (-0.6, 0.6):
        # The steel pins that hold it stand a little proud in their holes.
        t.add(lathe([(0, 0.05), (0.021, 0.05), (0.021, 0.1006), (0, 0.1006)], 12), painted("hole", (0.02, 0.018, 0.016), 0.9), at(x), details="n", weight=0.7)
        t.add(lathe([(0, 0.05), (0.012, 0.05), (0.012, 0.103), (0.008, 0.106), (0, 0.107)], 10), rusty("pin", 0.9), at(x), details="n")
    t.shell([p for row in (rows[0], rows[2], rows[-3], rows[-1]) for p in row])
    t.finish(folder, 512, far=40)


def hewn(rows, corners_, random, rough):
    """Rings of a square stone with uneven faces."""
    found = []
    for z, half in rows:
        line = []
        for i in range(corners_ * 4):
            side, t = divmod(i, corners_)
            t = t / corners_ * 2 - 1
            x, y = ((1, t), (-t, 1), (-1, -t), (t, -1))[side]
            # The arrises are blunt.
            pull = 1 - 0.07 * max(abs(x) + abs(y) - 1.72, 0) / 0.28
            wave = random.normal(0, rough) if z > -0.35 else 0
            line.append((x * half * pull + wave * (abs(x) == 1), y * half * pull + wave * (abs(y) == 1), z + (random.normal(0, rough) if z > 0.8 else 0)))
        found.append(line)
    return found


def bollard(folder):
    """A hewn post of granite as they stand along old harbours."""
    t = Thing("bollard", 11)
    random = np.random.default_rng(5)
    rows = [(-0.4, 0.150), (-0.2, 0.150), (0.0, 0.148), (0.12, 0.146), (0.25, 0.143), (0.38, 0.141), (0.51, 0.138), (0.63, 0.135),
            (0.75, 0.132), (0.825, 0.128), (0.862, 0.114), (0.884, 0.085), (0.896, 0.045)]
    t.add(loft(hewn(rows, 7, random, 0.0028)), granite("stone"))
    t.shell([(x * s, y * s, z) for z, s in ((-0.4, 0.147), (0.83, 0.126), (0.895, 0.05)) for x in (-1, 1) for y in (-1, 1)])
    t.finish(folder, 512, mid=260, far=48)


def quay(folder, name, ladder):
    """A cast section of a quay: 2.0 m wide, 3.5 m long, 3.3 m high, its top at the origin."""
    water = -1.25
    t = Thing(name, 21 + ladder)
    cast = concrete("cast", water=water, tint=(0.92, 0.94, 0.95), streaks=0.85, forms=0.8, rust=-0.10)
    zinc = galvanised("zinc", dull=0.7)
    cut = 0.035
    # The steel edge lies in the corner, so the concrete steps back below it.
    def outline(less):
        a = 1.0 - less
        return [(a, -3.3), (a, -1.7), (a, -0.125), (a - 0.006, -0.12), (0.995 - less, -0.004 - less), (0.89, -0.004 - less), (0.885, 0 - less),
                (-a + cut, 0 - less), (-a, -cut - less), (-a, -3.3)]
    ends = [(-1.75, 0.045), (-1.743, 0.020), (-1.722, 0.0), (1.722, 0.0), (1.743, 0.020), (1.75, 0.045)]
    rows = [[(x, y, z) for x, z in outline(less)] for y, less in ends]
    part = loft(rows)
    # Each side is a piece of its own, so that what the player sees gets most of the texture.
    sides = {0: 14, 1: 10, 2: 10, 3: 10, 4: 10, 5: 11, 6: 11, 7: 11, 8: 12, 9: 13}
    count = len(rows[0])
    face = 0
    for i in range(len(part.faces)):
        if part.group[i] % 100 == 0:
            part.group[i] = sides[face % count]
            face += 1
    t.add(part, cast, weights={10: 1.0, 11: 1.0, 14: 0.6, 12: 0.42, 13: 0.03, 1: 0.32, 2: 0.32})
    steel = [(1.004, -0.120), (1.004, -0.022), (0.984, -0.0005), (0.886, -0.0005), (0.886, -0.010), (0.980, -0.012), (0.992, -0.026), (0.992, -0.120)]
    edge = loft([[(x, y, z) for x, z in steel] for y in (-1.728, -0.6, 0.6, 1.728)])
    t.add(edge, rusty("edge", 0.42, (0.17, 0.175, 0.175)), weight=1.0)
    # The steel below a bolt is baked black, so the mid version has the bolts too.
    for y in (-1.5, -0.75, 0.0, 0.75, 1.5):
        t.add(lathe([(0, 0), (0.017, 0), (0.014, 0.006), (0, 0.007)], 10), rusty("bolt", 0.8), at(1.004, y, -0.075, ry=90), details="nm")
    timber = wood("fender", green=water, tint=(0.62, 0.58, 0.52), grey=0.4, deep=0.006, round_=0.014)
    random = np.random.default_rng(4 + ladder)
    for y in (-1.0, 1.0):
        rows = []
        for z in (-2.25, -2.21, -1.7, -1.25, -0.95, -0.65, -0.40, -0.23, -0.19):
            worn = 0.022 * math.exp(-((z + 0.75) / 0.40) ** 2) + random.uniform(0, 0.004)
            end = 0.014 if z in (-2.25, -0.19) else 0
            half, deep = 0.10 - end, 0.15 - worn - end
            rows.append([(1.002, y - half, z), (1.0 + deep - 0.018, y - half, z), (1.0 + deep, y - half + 0.024, z),
                         (1.0 + deep, y + half - 0.024, z), (1.0 + deep - 0.018, y + half, z), (1.002, y + half, z)])
        t.add(loft(rows), timber, weight=1.0)
        for z in (-0.42, -1.05, -1.95):
            t.add(lathe([(0, 0), (0.032, 0), (0.032, 0.003), (0, 0.003)], 12), painted("hole", (0.012, 0.011, 0.010), 0.9), at(1.1285, y, z, ry=90), details="n", weight=0.6)
            t.add(lathe([(0, 0), (0.017, 0), (0.017, 0.0055), (0, 0.0055)], 6), rusty("nut", 0.9), at(1.1285, y, z, ry=90), details="n")
        t.shell_box(0.15, 0.20, 2.06, at(1.070, y, -1.22))
    if ladder:
        steps = galvanised("steps", dull=0.8)
        for y in (-0.225, 0.225):
            path = bent([(0.990, y, -0.055), (1.125, y, -0.055), (1.125, y, -2.3)], 0.07)
            t.add(sweep(path, rectangle(0.050, 0.012, 0.002), up=(0, 1, 0)), steps)
            for z in (-0.85, -1.95):
                t.add(box(0.135, 0.010, 0.05), zinc, at(1.062, y, z), details="nm")
                t.add(box(0.010, 0.05, 0.12), zinc, at(1.006, y, z), details="nm")
        rungs = [at(1.125, 0, z) for z in np.arange(-0.25, -2.25, -0.28)]
        t.add(rod([(0, -0.222, 0), (0, 0.222, 0)], 0.0125, 8), steps, *rungs)
        # One flat shell for all rungs. A boat meets the fenders first.
        t.shell_box(0.050, 0.464, 2.26, at(1.125, 0, -1.17))
    t.shell([(x, y, z) for x, z in ((1.0, -3.3), (1.004, -0.02), (0.985, 0), (-0.965, 0), (-1, -0.035), (-1, -3.3)) for y in (-1.745, 1.745)])
    t.finish(folder, 1024, shade=0.4, mid=1200, far=400, quality=90)


def quay_block(folder):
    quay(folder, "quay_block", False)


def quay_ladder(folder):
    quay(folder, "quay_ladder", True)


def loose(mesh):
    """The pieces of a mesh that hang together, as clouds of points. Corners at one place are one."""
    parent = list(range(len(mesh.vertices)))
    known = {}
    for i, v in enumerate(mesh.vertices):
        parent[i] = known.setdefault(tuple(round(c, 4) for c in v.co), i)

    def root(i):
        while parent[i] != i:
            parent[i] = parent[parent[i]]
            i = parent[i]
        return i
    for edge in mesh.edges:
        a, b = map(root, edge.vertices)
        parent[a] = b
    pieces = {}
    for i, v in enumerate(mesh.vertices):
        pieces.setdefault(root(i), []).append(v.co[:])
    return [np.array(p) for p in pieces.values()]


def picnic_table(folder):
    """The table of Poly Haven, brought to the size that parks buy: 2.1 m by 1.6 m."""
    fresh()
    bpy.ops.import_scene.gltf(filepath=str(MODELS / "wooden_picnic_table/wooden_picnic_table.gltf"))
    found = [o for o in bpy.data.objects if o.type == "MESH"]
    for obj in found:
        obj.data.transform(obj.matrix_world)
        obj.parent = None
        obj.matrix_world.identity()
    only(found[0])
    for obj in found:
        obj.select_set(True)
    if len(found) > 1:
        bpy.ops.object.join()
    obj = bpy.context.object
    # Long side to the front.
    obj.data.transform(Matrix.Rotation(math.pi / 2, 4, "Z"))
    points = np.array([v.co for v in obj.data.vertices])
    low, high = points.min(0), points.max(0)
    size = high - low
    obj.data.transform(Matrix.Diagonal((2.1 / size[0], 1.6 / size[1], 0.74 / size[2], 1)) @ Matrix.Translation((-(low[0] + high[0]) / 2, -(low[1] + high[1]) / 2, -low[2])))
    mesh = obj.data
    source = mesh.uv_layers[0]
    source.name = "UVMap"
    slot = np.empty(len(mesh.polygons), np.int32)
    mesh.polygons.foreach_get("material_index", slot)
    uv = np.empty(len(mesh.loops) * 2, np.float32)
    source.uv.foreach_get("vector", uv)
    uv = uv.reshape(-1, 2)
    for polygon, which in zip(mesh.polygons, slot):
        uv[polygon.loop_start:polygon.loop_start + polygon.loop_total, 0] += which * 1.5
    atlas = mesh.uv_layers.new(name="atlas")
    atlas.uv.foreach_set("vector", uv.ravel())
    for material in mesh.materials:
        tree = material.node_tree
        place = tree.nodes.new("ShaderNodeUVMap")
        place.uv_map = "UVMap"
        for node in list(tree.nodes):
            if node.type == "TEX_IMAGE":
                tree.links.new(place.outputs[0], node.inputs[0])
            if node.type == "NORMAL_MAP":
                node.uv_map = "UVMap"
        # Impregnated pine that has stood outside: greyer and a little lighter than the scan.
        shader = next(n for n in tree.nodes if n.type == "BSDF_PRINCIPLED")
        colour = shader.inputs["Base Color"].links[0].from_socket
        change = tree.nodes.new("ShaderNodeHueSaturation")
        change.inputs["Saturation"].default_value = 0.62
        change.inputs["Value"].default_value = 1.25
        tree.links.new(colour, change.inputs["Color"])
        tree.links.new(change.outputs[0], shader.inputs["Base Color"])
    mesh.uv_layers.active = atlas
    only(obj)
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.select_all(action="SELECT")
    bpy.ops.uv.average_islands_scale()
    bpy.ops.object.mode_set(mode="OBJECT")
    packed(obj, 0.003)
    mesh.uv_layers["atlas"].active_render = True
    maps = bake(obj, 1024, shade=0.3)
    boards, hulls = [], []
    for piece in loose(mesh):
        size = np.ptp(piece, 0)
        if size.max() < 0.2:
            continue
        flat = size[2] < 0.08 and size[0] > 1.5
        (boards if flat else hulls).append(piece)
    print("TABLE pieces", [(p.mean(0).round(2).tolist(), np.ptp(p, 0).round(2).tolist()) for p in boards + hulls], flush=True)
    # The boards that lie side by side carry as one.
    groups = []
    for board in sorted(boards, key=lambda b: (round(b[:, 2].mean(), 1), b[:, 1].mean())):
        last = groups[-1] if groups else None
        if last is not None and abs(last[:, 2].mean() - board[:, 2].mean()) < 0.05 and board[:, 1].min() - last[:, 1].max() < 0.05:
            groups[-1] = np.concatenate([last, board])
        else:
            groups.append(board)
    # The legs and the cross bar of each end are one shell, and each of the two long braces is one.
    # What is thinner lies between them and stays without.
    size = [np.ptp(h, 0) for h in hulls]
    ends = [h for h, (x, y, z) in zip(hulls, size) if x < 0.1 and (z > 0.6 or y > 1.5)]
    braces = [h for h, (x, y, z) in zip(hulls, size) if x > 0.5 and z > 0.2]
    hulls = [np.concatenate([h for h in ends if h[:, 0].mean() * side > 0]) for side in (-1, 1)] + braces
    save(folder, "picnic_table", maps, {"near": corners(obj)}, groups + hulls, mid=1500, far=500, cut=4600)


def bench(folder):
    """Slats of stained pine on three frames of flat steel, 1.8 m."""
    t = Thing("bench", 31)
    slat = wood("slat", tint=(0.80, 0.56, 0.36), grey=0.05, deep=0.0015, varied=0.14, rough=0.62)
    steel = painted("frame", (0.022, 0.026, 0.024), 0.42)
    seat = [(-0.225 + i * 0.105, 0.435 - 0.012 * math.sin(i / 4 * math.pi) - 0.008 * i, -4 * (i - 2) * 0.35 - 2) for i in range(5)]
    lean = math.radians(18)
    back = [(0.268 + math.sin(lean) * s, 0.50 + math.cos(lean) * s) for s in (0.03, 0.14, 0.25, 0.36)]
    board = sweep([(-0.9, 0, 0), (0.9, 0, 0)], rectangle(0.092, 0.034, 0.005), up=(0, 0, 1))
    places = [at(0, y, z, rx=-turn) for y, z, turn in seat] + [at(0, y - 0.024, z, rx=90 - 18) for y, z in back]
    for some in (places[0::3], places[1::3], places[2::3]):
        t.add(board, slat, *some)
    bolts = [at(x, y, z + 0.017) for x in (-0.72, 0, 0.72) for y, z, _ in seat]
    t.add(lathe([(0, 0), (0.009, 0), (0.006, 0.003), (0, 0.004)], 8), galvanised("bolt"), *bolts, details="n", weight=0.7)
    # Leg in front, seat, back rest in one bent bar, and a second leg behind.
    bar = rectangle(0.010, 0.050)
    path = bent([(0, -0.215, 0.006), (0, -0.235, 0.402), (0, 0.250, 0.382), (0, 0.268 + math.sin(lean) * 0.42, 0.50 + math.cos(lean) * 0.42)], 0.07)
    frames = [at(x) for x in (-0.72, 0, 0.72)]
    t.add(sweep(path, bar, up=(1, 0, 0)), steel, *frames)
    t.add(sweep(bent([(0, 0.150, 0.375), (0, 0.300, 0.006)], 0.05), bar, up=(1, 0, 0)), steel, *frames)
    t.add(box(0.06, 0.62, 0.010), steel, *[at(x, 0.045, 0.005) for x in (-0.72, 0, 0.72)])
    t.shell_box(1.8, 0.53, 0.045, at(0, -0.015, 0.419, rx=-1.5))
    t.shell_box(1.8, 0.045, 0.44, at(0, 0.310, 0.690, rx=-18))
    for x in (-0.72, 0, 0.72):
        t.shell([(x + i * 0.025, y, z) for i in (-1, 1) for y, z in ((-0.255, 0), (0.345, 0), (-0.235, 0.40), (0.245, 0.40))])
    t.finish(folder, 1024, mid=1100, far=500)


def draw_tidy(folder):
    """A hand's worth of litter falls into a basket."""
    d = Drawing((18, 34, 26))
    d.slab(0.06, 0.06, 0.94, 0.94, 0.05)
    d.slab(0.09, 0.09, 0.91, 0.91, 0.035, (18, 34, 26))
    d.area([(0.30, 0.52), (0.70, 0.52), (0.655, 0.84), (0.345, 0.84)])
    for x, y, r in ((0.42, 0.40, 0.045), (0.55, 0.32, 0.055), (0.47, 0.20, 0.035)):
        d.area([(x + r * math.cos(a), y + r * math.sin(a)) for a in (0.3, 1.7, 2.9, 4.4, 5.4)])
    return d.save(folder, "tidy")


def litter_bin(folder):
    """A round bin of coated steel with a hood, as Swedish towns set them."""
    t = Thing("litter_bin", 41)
    coat = painted("coat", (0.012, 0.030, 0.021), 0.34, 0.22)
    body = [(0.150, 0.015), (0.205, 0.040), (0.205, 0.760), (0.211, 0.765), (0.211, 0.785), (0.196, 0.785), (0.196, 0.764), (0, 0.764), (0, 0.015)]
    t.add(lathe(body, 28), coat)
    t.add(lathe([(0, 0), (0.19, 0), (0.19, 0.018), (0, 0.018)], 20), concrete("foot"), weight=0.5)
    # The bag hangs over the rim.
    rim = [(0.203, 0.735), (0.215, 0.79), (0.195, 0.800), (0.180, 0.775), (0.110, 0.768), (0.05, 0.776), (0, 0.772), (0, 0.762), (0.05, 0.766), (0.110, 0.758), (0.187, 0.766), (0.20, 0.79)]
    t.add(lathe(rim, 28), rubber("bag", (0.012, 0.012, 0.013), 0.35), details="nm", weight=0.8)
    bar = sweep([(0, 0, 0.72), (0, 0, 0.965)], rectangle(0.075, 0.006), up=(0, 1, 0))
    t.add(bar, coat, *[at(0.2 * math.sin(math.radians(a)), -0.2 * math.cos(math.radians(a)), 0, rz=a) for a in (45, 135, 225, 315)])
    hood = [(0.222, 0.935), (0.229, 0.94), (0.229, 0.962), (0.205, 1.000), (0.150, 1.030), (0.080, 1.046), (0, 1.050), (0, 0.948), (0.221, 0.948)]
    t.add(lathe(hood, 28), coat, weight=1.1)
    # A curved label, a hair in front of the skin.
    label = sweep([(0.2062 * math.sin(a), -0.2062 * math.cos(a), 0.60) for a in np.linspace(-0.27, 0.27, 7)], rectangle(0.0008, 0.11), up=(0, 0, 1))
    label.grain = [[(label.places[k][0], label.places[k][2] - 0.60) for k in face] for face in label.faces]
    t.add(label, printed("label", draw_tidy(folder), 0.11), details="nm", weight=1.6, still=True)
    t.shell_rod((0, 0, 0.0), (0, 0, 0.79), 0.205, 14)
    t.shell([(r * x, r * y, z) for r, z in ((1.0, 0.935), (0.62, 1.04)) for x, y in ring(0.232, 14)])
    for a in (45, 135, 225, 315):
        a = math.radians(a)
        t.shell_box(0.075, 0.02, 0.2, at(0.2 * math.sin(a), -0.2 * math.cos(a), 0.86, rz=math.degrees(a)))
    t.finish(folder, 1024, shade=0.25, mid=900, far=220)


def pole(length, radius, end, random, sides=10, rows=9, bow=0.012, knots=0.05):
    """A trunk or a rail along Z from 0: thinner at its end, never quite straight or round."""
    a, b = random.uniform(0, 6.28, 2)
    path = []
    for i in range(rows):
        s = i / (rows - 1)
        curve = math.sin(s * math.pi) * bow
        path.append((curve * math.cos(a) + random.normal(0, bow * 0.12), curve * math.sin(a) + random.normal(0, bow * 0.12), s * length))
    sizes = [(radius + (end - radius) * i / (rows - 1)) / radius * random.uniform(1 - knots, 1 + knots) for i in range(rows)]
    outline = [(x * (1 + 0.05 * math.cos(2 * k * math.tau / sides + b)), y) for k, (x, y) in enumerate(ring(radius, sides))]
    return sweep(path, outline, sizes=sizes)


def mooring_post(folder):
    """A pile of pine, dark at the foot, worn by ropes below its top."""
    t = Thing("mooring_post", 51)
    random = np.random.default_rng(8)
    rows = []
    for z, r in ((-1.5, 0.135), (-0.7, 0.138), (0.0, 0.138), (0.2, 0.137), (0.40, 0.136), (0.50, 0.131), (0.56, 0.126), (0.62, 0.127), (0.68, 0.134), (0.80, 0.135), (0.875, 0.133), (0.893, 0.126), (0.900, 0.115)):
        rows.append([(x * (1 + 0.02 * math.sin(3 * i)) * random.uniform(0.985, 1.015), y * random.uniform(0.985, 1.015), z) for i, (x, y) in enumerate(ring(r, 20))])
    t.add(loft(rows), wood("pile", tint=(0.70, 0.62, 0.52), green=-0.15, deep=0.007, round_=0.008), weights={2: 1.5})
    t.add(lathe([(0.137, 0.795), (0.1415, 0.795), (0.1415, 0.835), (0.137, 0.835)], 20), rusty("band", 0.55), details="nm")
    for a in (20, 200):
        t.add(lathe([(0, 0), (0.011, 0), (0.008, 0.005), (0, 0.006)], 8), rusty("nail", 0.8), at(0.141 * math.cos(math.radians(a)), 0.141 * math.sin(math.radians(a)), 0.815, rz=a, ry=0) @ at(ry=90), details="n")
    t.shell_rod((0, 0, -1.5), (0, 0, 0.895), 0.136, 14)
    t.finish(folder, 1024, shade=0.3, mid=260, far=60)


def cleat(folder):
    """A cast horn cleat of 0.32 m, hot-dipped."""
    t = Thing("cleat", 61)
    zinc = galvanised("zinc", 0.004, dull=0.5)
    foot = [(x, y) for x, y in rounded(0.17, 0.075, 0.03)]
    t.add(sweep([(0, 0, 0), (0, 0, 0.008), (0, 0, 0.012)], foot, up=(0, 1, 0), sizes=(1, 1, 0.94)), zinc)
    horn = [(-0.16, 0.088), (-0.155, 0.0875), (-0.12, 0.081), (-0.07, 0.073), (-0.03, 0.070), (0.03, 0.070), (0.07, 0.073), (0.12, 0.081), (0.155, 0.0875), (0.16, 0.088)]
    sizes = [0.55, 0.85, 1.0, 1.12, 1.2, 1.2, 1.12, 1.0, 0.85, 0.55]
    t.add(rod([(x, 0, z) for x, z in horn], 0.0135, 12, up=(0, 0, 1), sizes=sizes), zinc)
    for x in (-0.042, 0.042):
        lean = 0.018 if x < 0 else -0.018
        rows = [[(x + lean * (z / 0.07) * -1 + a * s, b * s2, z) for a, b in ring(0.013, 12)] for z, s, s2 in ((0.008, 1.9, 1.9), (0.018, 1.25, 1.3), (0.035, 1.0, 1.0), (0.052, 1.05, 0.95), (0.066, 1.4, 0.9))]
        t.add(loft(rows), zinc)
        for y in (-0.024, 0.024):
            t.add(lathe([(0, 0), (0.0085, 0), (0.0085, 0.005), (0.005, 0.007), (0, 0.007)], 6), zinc, at(x * 1.55, y, 0.011), details="n")
    t.shell_box(0.17, 0.075, 0.014, at(0, 0, 0.007))
    t.shell_box(0.115, 0.03, 0.07, at(0, 0, 0.041))
    t.shell([(x, y, z) for x, z in ((-0.16, 0.080), (0.16, 0.080), (-0.05, 0.057), (0.05, 0.057), (-0.16, 0.096), (0.16, 0.096), (-0.04, 0.086), (0.04, 0.086)) for y in (-0.013, 0.013)])
    t.finish(folder, 512, shade=0.05, far=180)


def jetty(folder):
    """A bay of 6 m: planks on two beams, on four pairs of piles. Several stand in a row at 6 m."""
    t = Thing("jetty", 71)
    random = np.random.default_rng(12)
    planks = [wood(f"deck{i}", "wood_planks_grey", 0.85, tint=c, grey=0.45, deep=0.002, varied=0.22, round_=0.006)
              for i, c in enumerate(((2.3, 2.2, 2.0), (2.0, 1.95, 1.85), (2.5, 2.3, 2.0)))]
    pitch = 6 / 39
    rows = [[] for _ in range(9)]
    order = [int(i) for i in random.permutation(np.arange(39) % 9)]
    for i in range(39):
        rows[order[i]].append(at(random.normal(0, 0.006), -3 + pitch * (i + 0.5), 0.4775 + random.normal(0, 0.0012), ry=0, rz=random.normal(0, 0.12) + 180 * int(random.integers(2))))
    for k, places in enumerate(rows):
        t.add(box(1.6, 0.145, 0.045, faces=(0, 1, 2, 3, 4, 5)), planks[k % 3], *places, weights={5: 1.0, 4: 0.3, 2: 0.6, 3: 0.6}, strips=(0.17, 5))
    screws = [at(x, -3 + pitch * (i + 0.5) + dy, 0.4998) for i in range(39) for x in (-0.62, 0.62) for dy in (-0.036, 0.036)]
    t.add(lathe([(0, 0), (0.007, 0), (0.005, 0.0016), (0, 0.0016)], 6), rusty("screw", 0.35, (0.3, 0.3, 0.3)), *screws, details="n", weight=0.5)
    beam = wood("beam", tint=(0.72, 0.66, 0.56), green=0.02, deep=0.004)
    t.add(sweep([(0, -3, 0), (0, 3, 0)], rectangle(0.075, 0.195), up=(0, 0, 1)), beam, at(-0.62, 0, 0.357), at(0.62, 0, 0.357, rz=180), weight=0.7)
    pile, zinc = wood("pile", tint=(0.62, 0.57, 0.48), green=-0.02, deep=0.006), galvanised("bolt")
    for y in (-1.5, 1.5):
        t.add(box(1.52, 0.07, 0.17), beam, *[at(0, y + s * 0.118, 0.174) for s in (-1, 1)], weights={5: 0.5, 4: 0.4})
        for x in (-0.62, 0.62):
            t.add(pole(2.76, 0.080, 0.076, random, 12, 8, bow=0.006, knots=0.02), pile, at(x, y, -2.5), weight=0.75)
            t.add(lathe([(0, 0), (0.022, 0), (0.022, 0.004), (0.012, 0.004), (0.012, 0.014), (0, 0.014)], 8), zinc, at(x, y - 0.153, 0.175, rx=90), at(x, y + 0.153, 0.175, rx=-90), details="n")
    # The deck and the two beams below it are one box, open below to nobody but fish.
    t.shell_box(1.61, 6.0, 0.240, at(0, 0, 0.380))
    for x in (-0.62, 0.62):
        for y in (-1.5, 1.5):
            t.shell_rod((x, y, -2.5), (x, y, 0.26), 0.080, 10)
    for y in (-1.5, 1.5):
        t.shell_box(1.52, 0.306, 0.17, at(0, y, 0.174))
    t.finish(folder, 1024, shade=0.4, mid=1500, far=900)


def fence(folder):
    """A bay of 2.4 m of a gärdsgård: slanting rails between pairs of stakes, tied with withies.
    The next bay stands 2.4 m further along X, its rails run between these."""
    t = Thing("fence", 81)
    random = np.random.default_rng(17)
    grey = wood("rail", tint=(1.02, 1.02, 1.0), grey=0.55, deep=0.005, varied=0.20)
    bark = wood("stake", tint=(0.80, 0.78, 0.74), grey=0.45, deep=0.006, green=-0.10, varied=0.15)
    slope, long, count = math.radians(15.0), 3.5, 6
    ends = []
    for k in range(count):
        middle = (k + 0.5) * 2.4 / count - 1.2 + random.normal(0, 0.008)
        turn = at(0, 0, 0, ry=90 - math.degrees(slope))
        rail = pole(long, random.uniform(0.040, 0.047), random.uniform(0.028, 0.033), random, 9, 9, bow=0.022, knots=0.06)
        start = Matrix.Translation((middle, random.normal(0, 0.002), 0.615)) @ turn @ Matrix.Translation((0, 0, -long / 2))
        t.add(rail, grey, start, weight=1.0)
        a, b = (np.array(start @ Matrix.Translation((0, 0, z)))[:3, 3] for z in (0, long))
        ends += [p + (0, y, z) for p, r in ((a, 0.044), (b, 0.033)) for y in (-r, r) for z in (-r, r)]
    # The rails lie so close that they are one board to all that runs into them. They reach into the
    # next bays, their shell must not: shells that stand in each other would push the bays apart. In a
    # row the rails of the next bays fill the corners of this box.
    (_, y0, z0), (_, y1, z1) = np.min(ends, 0), np.max(ends, 0)
    t.shell([(x, y, z) for x in (-1.17, 1.17) for y in (y0, y1) for z in (z0, z1)])
    withy = wood("withy", tint=(0.62, 0.47, 0.34), grey=0.1, deep=0.002)
    for x in (-0.6, 0.6):
        for y in (-0.094, 0.094):
            high = random.uniform(1.42, 1.72)
            lean = at(x + random.normal(0, 0.02), y, -0.5, rx=random.normal(0, 0.5) , ry=random.normal(0, 0.8))
            t.add(pole(high + 0.5, 0.034, 0.024, random, 8, 7, bow=0.012, knots=0.05), bark, lean, weight=0.9)
            a, b = (np.array(lean @ Matrix.Translation((0, 0, z)))[:3, 3] for z in (0, high + 0.5))
            t.shell_rod(a, b, 0.036, 6, 0.028)
        # Twisted spruce withies hold the stakes together, and the rails lie in them.
        for z in (0.34, 0.68, 1.02):
            path = []
            for a in np.linspace(0, math.tau * 2, 27)[:-1]:
                # Straight between the stakes, round behind each.
                y = 0.094 * math.tanh(4 * math.sin(a)) + 0.042 * math.sin(a)
                path.append((x + 0.038 * math.tanh(3 * math.cos(a)), y, z + 0.018 * math.sin(a * 0.5) + 0.012 * math.cos(a)))
            t.add(rod(path, 0.0085, 6, up=(0, 0, 1)), withy, details="nm", weight=0.8)
    t.finish(folder, 1024, shade=0.3, mid=1600, far=700)


FIRST = [parking_sign, accessible_sign, slip_sign, wheel_stop, bollard, quay_block, quay_ladder, picnic_table, litter_bin]
THEN = [bench, mooring_post, cleat, jetty, fence]


if __name__ == "__main__":
    folder, names = arguments()
    failed = []
    for make in FIRST + THEN:
        if not names or make.__name__ in names:
            try:
                make(folder)
            except Exception:
                traceback.print_exc()
                failed.append(make.__name__)
    if failed:
        raise SystemExit(f"failed: {failed}")
