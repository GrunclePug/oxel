"""Draws what grows and lies on the ground as cut-outs, in Blender without a window.

blender -b -P floor_pictures.py -- SCANS OUT [name...]

SCANS is what floor_fetch.py and floor_cut.py filled. Each picture becomes OUT/<name>-colour.png,
sRGB with its cover as alpha and no light in it but the dark between things that lie close, and
OUT/<name>-normal.png with the normal in its own axes. Plants are seen from the side with their
foot in the middle of the lower edge, mats from above. Sizes are in metres.
"""
import json
import math
import pathlib
import random
import sys

import bpy
from mathutils import Matrix, Vector

SCANS, OUT = map(pathlib.Path, sys.argv[sys.argv.index("--") + 1:][:2])
WANTED = sys.argv[sys.argv.index("--") + 3:]
CUT = json.loads((SCANS / "cut" / "cut.json").read_text())
R = random.Random(1)


# --- Matter -------------------------------------------------------------------------------------

def image(path, colour):
    img = bpy.data.images.load(str(path), check_existing=True)
    img.colorspace_settings.name = "sRGB" if colour else "Non-Color"
    return img


def matter(name, diff=None, normal=None, alpha=None, dye=(1, 1, 1), grey=0.0, spread=0.12):
    """Shows its colour, or its normal while `SHOWS` is 1. `alpha` is a picture, or True for that
    of `diff`. `grey` takes colour away, `spread` is how much brightness differs between copies."""
    key = f"{name}-{dye}-{grey}"
    if key in bpy.data.materials:
        return bpy.data.materials[key]
    m = bpy.data.materials.new(key)
    m.use_nodes = True
    t, link = m.node_tree, m.node_tree.links.new
    t.nodes.clear()
    new = t.nodes.new

    def maths(kind, op, *into):
        n = new(kind)
        n.operation = op
        for socket, v in zip(n.inputs, into):
            if isinstance(v, bpy.types.NodeSocket):
                link(v, socket)
            else:
                socket.default_value = v
        return n.outputs["Value" if op == "DOT_PRODUCT" or kind.endswith("Math") and "Vector" not in kind else "Vector"]

    if diff:
        tex = new("ShaderNodeTexImage")
        tex.image = image(diff, True)
        colour = tex.outputs["Color"]
    else:
        rgb = new("ShaderNodeRGB")
        rgb.outputs[0].default_value = (1, 1, 1, 1)
        colour = rgb.outputs[0]
    hue = new("ShaderNodeHueSaturation")
    hue.inputs["Saturation"].default_value = 1 - grey
    link(colour, hue.inputs["Color"])
    info = new("ShaderNodeObjectInfo")
    bright = maths("ShaderNodeMath", "MULTIPLY_ADD", info.outputs["Random"], 2 * spread, 1 - spread)
    dark = new("ShaderNodeAmbientOcclusion")
    dark.inputs["Distance"].default_value = 0.03
    dark.samples = 6
    deep = maths("ShaderNodeMath", "MULTIPLY_ADD", dark.outputs["AO"], 0.6, 0.4)
    scale = maths("ShaderNodeMath", "MULTIPLY", bright, deep)
    dyed = maths("ShaderNodeVectorMath", "MULTIPLY", hue.outputs[0], dye)
    shown = new("ShaderNodeVectorMath")
    shown.operation = "SCALE"
    link(dyed, shown.inputs[0])
    link(scale, shown.inputs["Scale"])

    if normal:
        tex = new("ShaderNodeTexImage")
        tex.image = image(normal, False)
        bend = new("ShaderNodeNormalMap")
        link(tex.outputs["Color"], bend.inputs["Color"])
        n = bend.outputs[0]
    else:
        n = new("ShaderNodeNewGeometry").outputs["Normal"]
    axes = [maths("ShaderNodeVectorMath", "DOT_PRODUCT", n, tuple(a)) for a in AXES]
    side = maths("ShaderNodeMath", "SIGN", axes[2])
    parts = [maths("ShaderNodeMath", "MULTIPLY_ADD", maths("ShaderNodeMath", "MULTIPLY", a, side), 0.5, 0.5)
             for a in axes]
    join = new("ShaderNodeCombineXYZ")
    for part, socket in zip(parts, join.inputs):
        link(part, socket)

    pick = new("ShaderNodeMix")
    pick.data_type = "VECTOR"
    which = new("ShaderNodeValue")
    which.name = "SHOWS"
    link(which.outputs[0], pick.inputs["Factor"])
    a, b = [s for s in pick.inputs if s.type == "VECTOR" and s.name in "AB"]
    link(shown.outputs[0], a)
    link(join.outputs[0], b)
    glow = new("ShaderNodeEmission")
    link([o for o in pick.outputs if o.type == "VECTOR"][0], glow.inputs["Color"])
    out = new("ShaderNodeOutputMaterial")
    if alpha:
        if alpha is True:
            cover = next(x for x in t.nodes if x.type == "TEX_IMAGE").outputs["Alpha"]
        else:
            tex = new("ShaderNodeTexImage")
            tex.image = image(alpha, False)
            cover = tex.outputs["Color"]
        cover = maths("ShaderNodeMath", "GREATER_THAN", cover, 0.45)
        mix = new("ShaderNodeMixShader")
        link(cover, mix.inputs[0])
        link(new("ShaderNodeBsdfTransparent").outputs[0], mix.inputs[1])
        link(glow.outputs[0], mix.inputs[2])
        link(mix.outputs[0], out.inputs[0])
    else:
        link(glow.outputs[0], out.inputs[0])
    return m


def scan(name, **looks):
    """The meshes of a scan from Poly Haven, standing at their own zero, not in the scene."""
    folder = SCANS / "ph" / name
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(folder / f"{name}.gltf"))
    got = [o for o in bpy.data.objects if o not in before]
    meshes = sorted((o for o in got if o.type == "MESH"), key=lambda o: o.name)
    out = []
    for o in meshes:
        me = o.data
        me.transform(o.matrix_world.to_3x3().to_4x4())
        for slot, m in enumerate(me.materials):
            part = m.name.split(".")[0]
            pictures = {k: next(iter(folder.glob(f"textures/{part}*{k}*.jpg")), None) for k in ("diff", "nor_gl")}
            cover = folder / "textures" / ("alpha.jpg" if part == name else f"{part.removeprefix(name + '_')}_alpha.jpg")
            me.materials[slot] = matter(part, pictures["diff"], pictures["nor_gl"],
                                        cover if cover.exists() else None, **looks)
        out.append(me)
    for o in got:
        bpy.data.objects.remove(o)
    return out


def leaf(kind, n, long, bend=0.0, across=4, along=6, wide=None, **looks):
    """One cut piece as a sheet of that length with its stalk at zero, up along Z, facing -Y.
    With a width it becomes narrower than its scan, and curls over no more than that."""
    w, h = CUT[kind][n]
    over = wide or long
    wide = wide or long * w / h
    me = bpy.data.meshes.new(f"{kind}-{n}")
    curl = R.uniform(-1, 1)
    at = []
    for j in range(along + 1):
        for i in range(across + 1):
            u, v = i / across - 0.5, j / along
            out = -bend * (long * v * v + over * (0.8 * curl * u * u * 4 * 0.3 + 0.5 * u * v * curl))
            at.append((u * wide, out, v * long))
    row = across + 1
    faces = [(j * row + i, j * row + i + 1, (j + 1) * row + i + 1, (j + 1) * row + i)
             for j in range(along) for i in range(across)]
    me.from_pydata(at, [], faces)
    uv = me.uv_layers.new()
    for loop in me.loops:
        k = loop.vertex_index
        uv.data[loop.index].uv = (k % row / across, k // row / along)
    me.shade_smooth()
    path = SCANS / "cut" / f"{kind}-{n}"
    me.materials.append(matter(path.name, f"{path}.png", f"{path}-normal.png", True, **looks))
    return me


def rod(points, radius, m, sides=5):
    """A stalk through these points, thinner towards its end."""
    curve = bpy.data.curves.new("rod", "CURVE")
    curve.dimensions, curve.bevel_depth, curve.bevel_resolution = "3D", radius, max(0, sides // 2 - 1)
    line = curve.splines.new("POLY")
    line.points.add(len(points) - 1)
    for i, (p, at) in enumerate(zip(line.points, points)):
        p.co, p.radius = (*at, 1), 1 - 0.65 * i / max(1, len(points) - 1)
    curve.materials.append(m)
    o = bpy.data.objects.new("rod", curve)
    bpy.context.scene.collection.objects.link(o)
    return o


def put(me, at=(0, 0, 0), turn=(0, 0, 0), size=1.0, matrix=None):
    o = bpy.data.objects.new(me.name, me)
    o.matrix_world = matrix or (Matrix.Translation(at) @ (Matrix.Rotation(turn[2], 4, "Z") @ Matrix.Rotation(
        turn[0], 4, "X") @ Matrix.Rotation(turn[1], 4, "Y")) @ Matrix.Scale(size, 4))
    bpy.context.scene.collection.objects.link(o)
    return o


# --- The eye ------------------------------------------------------------------------------------

AXES = [Vector((1, 0, 0)), Vector((0, 0, 1)), Vector((0, -1, 0))]
SIDE = AXES
ABOVE = [Vector((1, 0, 0)), Vector((0, 1, 0)), Vector((0, 0, 1))]


def draw(name, wide, high, texels, samples=24):
    """The scene into `texels` by whatever fits, from the side or from above."""
    s = bpy.context.scene
    cam = bpy.data.objects.new("eye", bpy.data.cameras.new("eye"))
    s.collection.objects.link(cam)
    s.camera = cam
    cam.data.type = "ORTHO"
    cam.data.ortho_scale = max(wide, high)
    cam.data.clip_end = 50
    right, up, back = AXES
    middle = up * (0.5 * high if up.z else 0)
    cam.matrix_world = Matrix.Translation(middle + back * 10) @ Matrix((right, up, back)).transposed().to_4x4()
    r = s.render
    r.engine = "CYCLES"
    s.cycles.device = "CPU"
    s.cycles.samples, s.cycles.use_denoising = samples, False
    s.cycles.use_adaptive_sampling = False
    s.cycles.transparent_max_bounces, s.cycles.max_bounces = 96, 0
    s.cycles.pixel_filter_type, s.cycles.filter_width = "BLACKMAN_HARRIS", 1.2
    r.film_transparent = True
    r.resolution_x, r.resolution_y, r.resolution_percentage = texels, round(texels * high / wide), 100
    r.image_settings.file_format, r.image_settings.color_mode = "PNG", "RGBA"
    s.display_settings.display_device = "sRGB"
    s.view_settings.look = "None"
    for shows, kind, view in ((0, "colour", "Standard"), (1, "normal", "Raw")):
        s.view_settings.view_transform = view
        for m in bpy.data.materials:
            node = m.node_tree and m.node_tree.nodes.get("SHOWS")
            if node:
                node.outputs[0].default_value = shows
        r.filepath = str(OUT / f"{name}-{kind}.png")
        bpy.ops.render.render(write_still=True)


# --- What is on the ground ----------------------------------------------------------------------

GREEN, DRY = (1.0, 1.0, 1.0), (1.0, 1.0, 1.0)


def scatter(count, wide, ragged=0.75):
    """Places on a round mat with a ragged edge, denser within."""
    lobes = [(R.uniform(0, 6.283), R.uniform(0.05, 0.13), k) for k in range(2, 8)]
    done = 0
    while done < count:
        a, r = R.uniform(0, 6.283), math.sqrt(R.random())
        edge = 0.5 * wide * (0.74 + sum(h * math.sin(k * a + p) for p, h, k in lobes) * 0.7)
        if r > ragged and R.random() < (r - ragged) / (1 - ragged) * 0.8:
            continue
        done += 1
        yield Vector((r * edge * math.cos(a), r * edge * math.sin(a), 0)), r


def tuft(blades, count, wide, high, lean=0.45, foot=0.035):
    """Blades that rise from a narrow foot and lean outwards."""
    for _ in range(count):
        me = R.choice(blades)
        way = R.uniform(-1, 1)
        long = max(v.co.z for v in me.vertices)
        size = high * R.uniform(0.5, 1.0) / long
        # The picture is flat, so they lean to its sides, and towards the eye a little.
        put(me, (R.gauss(0, foot), R.uniform(-0.02, 0.02), -0.012),
            (R.uniform(-0.25, 0.25), lean * way * wide / high, R.uniform(-0.9, 0.9)), size)


def grass_tall(dry=False, heads=0, count=170):
    straw = dict(dye=(2.3, 1.45, 0.75), grey=0.5)
    fresh = dict(dye=(1.35, 1.15, 0.6), grey=0.15)

    # Those of the scan are of a wide grass. In a wood they are 3 to 5 mm.
    def blade(n, looks):
        return leaf("Foliage001", n % 8, 0.5, R.uniform(0.1, 0.9), along=10, wide=R.uniform(0.005, 0.009), **looks)
    # Some of last year stand in every tuft.
    blades = [blade(n, straw if dry or n % 6 == 5 else fresh) for n in range(24)]
    if dry:
        blades += [leaf("Foliage005", n % len(CUT["Foliage005"]), 0.45, R.uniform(0.1, 0.5), along=10,
                        wide=R.uniform(0.003, 0.005), dye=(1.5, 1.2, 0.8), grey=0.2) for n in range(4)]
    tuft(blades, count, 0.5, 0.52)
    for _ in range(heads):
        me = leaf("Foliage002", R.randrange(4), 0.62, R.uniform(0.05, 0.2), along=10, dye=(1.05, 0.95, 0.75))
        me.transform(Matrix.Diagonal((0.5, 1, 1, 1)))
        put(me, (R.gauss(0, 0.03), 0, 0), (0, R.uniform(-0.3, 0.3), 0), R.uniform(0.75, 1.0))


def grass_short(count=64):
    # The scan has some dry rosettes that lie flat. Those that stand serve here.
    blades = [me for me in scan("grass_bermuda_01", grey=0.1, dye=(1.2, 1.15, 0.65))
              if max(v.co.z for v in me.vertices) > 0.065][:5]
    fine = [leaf("Foliage007", n % len(CUT["Foliage007"]), 0.16, 0.3, dye=(1.15, 1.1, 0.6)) for n in range(8)]
    for me in fine:
        me.transform(Matrix.Diagonal((0.6, 1, 1, 1)))
    for _ in range(count):
        me = R.choice(blades + fine + fine + fine)
        long = max((v.co.z for v in me.vertices), default=0.1)
        put(me, (R.gauss(0, 0.05), R.uniform(-0.02, 0.02), -0.01), (0, R.uniform(-0.6, 0.6), R.uniform(0, 6.28)),
            0.2 * R.uniform(0.5, 1.0) / max(long, 0.03))


def lady_fern(n):
    """A frond of lady fern, whose leaflets are fronds themselves: small copies of the scan."""
    path = SCANS / "ph" / "fern_02" / "textures"
    dye = [(0.98, 1.05, 0.72), (0.88, 1.0, 0.75), (1.75, 0.85, 0.42)][n]
    stalk = matter("rachis", dye=[(0.13, 0.16, 0.05), (0.12, 0.13, 0.05), (0.16, 0.09, 0.04)][n], spread=0.05)
    pieces = []
    for left, right, low, high in ((0.32, 0.45, 0.30, 0.98), (0.51, 0.63, 0.10, 0.48), (0.73, 0.85, 0.24, 0.90)):
        me = bpy.data.meshes.new("leaflet")
        wide = 1.45 * (right - left) / (high - low)
        # Folded a little along its rib.
        me.from_pydata([(-wide / 2, 0.02, 0), (0, 0, 0), (wide / 2, 0.02, 0), (-wide / 2, 0.05, 1), (0, 0.03, 1), (wide / 2, 0.05, 1)],
                       [], [(0, 1, 4, 3), (1, 2, 5, 4)])
        uv, middle = me.uv_layers.new(), (left + right) / 2
        for i, at in enumerate([(left, low), (middle, low), (middle, high), (left, high),
                                (middle, low), (right, low), (right, high), (middle, high)]):
            uv.data[i].uv = at
        me.materials.append(matter("leaflet", path / "fern_02_diff_2k.jpg", path / "fern_02_nor_gl_2k.jpg",
                                   path / "alpha.jpg", dye=dye, grey=0.1 if n < 2 else 0.35, spread=0.18))
        pieces.append(me)
    long, points = 0.70, []
    for i in range(41):
        v = i / 40
        points.append((0.02 * math.sin(2.2 * v + n), 0, v * long - 0.005))
    rod(points, 0.0022, stalk)
    pairs = 25
    for i in range(pairs):
        v = 0.13 + 0.86 * (i / pairs) ** 0.93
        # Longest at two fifths of the blade, short at its foot.
        size = 0.118 * min(1, 0.35 + 2.3 * (v - 0.13)) * (1 - ((v - 0.13) / 0.88) ** 2.1) + 0.006
        x = 0.02 * math.sin(2.2 * v + n)
        for side in (-1, 1):
            turn = side * (1.36 - 0.55 * v + R.gauss(0, 0.06))
            put(R.choice(pieces), matrix=Matrix.Translation((x, R.uniform(-0.002, 0.002), v * long + 0.006 * side)) @ Matrix.Rotation(
                turn, 4, "Y") @ Matrix.Rotation(R.gauss(0, 0.2), 4, "Z") @ Matrix.Scale(size * R.uniform(0.92, 1.06), 4))


def bilberry(n):
    """A sprig of bilberry: green angular twigs that fork, oval leaves of 1 to 2.5 cm on both sides."""
    bark = matter("bilberry-twig", dye=(0.10, 0.17, 0.035), spread=0.2)
    leaves = [leaf("LeafSet014", k, 0.021, 0.35, across=2, along=3, dye=(0.42, 0.62, 0.34), grey=0.05, spread=0.3)
              for k in range(len(CUT["LeafSet014"])) for _ in range(2)]
    leaves += [leaf("LeafSet014", k, 0.018, 0.4, across=2, along=3, dye=(0.95, 0.42, 0.2), grey=0.05, spread=0.3)
               for k in range(1)]

    def grow(at, way, long, thick, deep):
        points, p = [at], Vector(at)
        steps = max(3, int(long / 0.012))
        for i in range(steps):
            way = (way + Vector((R.gauss(0, 0.16), R.gauss(0, 0.16), 0.09))).normalized()
            p = p + way * long / steps
            points.append(tuple(p))
            if deep < 2 and i > 1 and R.random() < 0.42:
                out = Vector((R.uniform(-1, 1), R.uniform(-0.7, 0.7), 0.35)).normalized()
                grow(tuple(p), (way * 0.6 + out).normalized(), long * R.uniform(0.35, 0.6), thick * 0.7, deep + 1)
            if deep > 0 or i > steps // 2:
                side = 1 if i % 2 else -1
                turn = Matrix.Rotation(R.uniform(0.6, 1.2) * side, 4, "Y") @ Matrix.Rotation(R.uniform(-1.1, 0.4), 4, "X")
                put(R.choice(leaves), matrix=Matrix.Translation(p) @ turn @ Matrix.Rotation(
                    R.uniform(-0.8, 0.8), 4, "Z") @ Matrix.Scale(R.uniform(0.6, 1.15), 4))
        rod(points, thick, bark)

    for _ in range(3):
        grow((R.gauss(0, 0.012), 0, -0.01), Vector((R.uniform(-0.55, 0.55), R.uniform(-0.3, 0.3), 1)).normalized(),
             R.uniform(0.15, 0.2), 0.0011, 0)


def heather(n):
    """A tuft of ling: thin woody shoots, tiny leaves pressed to them, and bells near the ends."""
    wood = matter("heather-wood", dye=(0.12, 0.075, 0.05), spread=0.2)
    needle = matter("heather-leaf", dye=(0.075, 0.11, 0.04), spread=0.35)
    bell = matter("heather-bell", dye=(0.42, 0.16, 0.34), spread=0.3)

    def bit(m, long, wide):
        me = bpy.data.meshes.new("bit")
        me.from_pydata([(-wide, 0, 0), (0, -wide, 0.4 * long), (wide, 0, 0), (0, 0, long)], [], [(0, 1, 3), (1, 2, 3)])
        me.materials.append(m)
        return me
    leafs, bells = bit(needle, 0.0045, 0.0011), bit(bell, 0.0048, 0.0021)
    for _ in range(9):
        way = Vector((R.uniform(-0.6, 0.6), R.uniform(-0.3, 0.3), 1)).normalized()
        long, p = R.uniform(0.16, 0.3), Vector((R.gauss(0, 0.01), 0, -0.01))
        points = [tuple(p)]
        steps = int(long / 0.0035)
        for i in range(steps):
            way = (way + Vector((R.gauss(0, 0.05), R.gauss(0, 0.05), 0.02))).normalized()
            p = p + way * long / steps
            points.append(tuple(p))
            t = i / steps
            if t < 0.3:
                continue
            flowers = 0.55 < t < 0.93 and n == 1
            for _ in range(4):
                out = Matrix.Rotation(R.uniform(0, 6.283), 4, "Z") @ Matrix.Rotation(R.uniform(0.5, 1.2), 4, "X")
                put(bells if flowers and R.random() < 0.5 else leafs,
                    matrix=Matrix.Translation(p) @ way.to_track_quat("Z", "Y").to_matrix().to_4x4() @ out)
        rod(points, 0.0011, wood, 4)


def herb(name, wide, count, size, extra=None):
    """A cushion of low herbs from above."""
    plants = scan(name, grey=0.06)
    for at, r in scatter(count, wide * 0.85):
        me = R.choice(plants)
        lift = 0.05 * (1 - r)
        tilt = 0.45 * r
        out = math.atan2(at.y, at.x)
        put(me, matrix=Matrix.Translation(at + Vector((0, 0, lift))) @ Matrix.Rotation(out, 4, "Z") @ Matrix.Rotation(
            tilt, 4, "Y") @ Matrix.Rotation(R.uniform(0, 6.283), 4, "Z") @ Matrix.Scale(size * R.uniform(0.7, 1.15), 4))


def sorrel(wide, count, flowers):
    """Wood sorrel from above: three hearts on each stalk, white flowers among them."""
    green = [matter(f"sorrel{k}", dye=d, spread=0.25) for k, d in enumerate([(0.13, 0.25, 0.045), (0.17, 0.30, 0.055)])]
    white = matter("sorrel-flower", dye=(0.75, 0.72, 0.74), spread=0.05)
    heart = [(0, 0), (0.45, 0.45), (0.62, 0.85), (0.35, 1.05), (0, 0.86), (-0.35, 1.05), (-0.62, 0.85), (-0.45, 0.45)]

    def flat(outline, m, size, fold):
        me = bpy.data.meshes.new("heart")
        me.from_pydata([(x * size, y * size, -abs(x) * size * fold) for x, y in outline], [],
                       [(0, 1, 2, 3, 4), (0, 4, 5, 6, 7)])
        me.materials.append(m)
        return me
    hearts = [flat(heart, m, 0.0135, 0.45) for m in green]
    petal = flat([(0, 0), (0.25, 0.4), (0.33, 0.8), (0.15, 1), (0, 1), (-0.15, 1), (-0.33, 0.8), (-0.25, 0.4)], white, 0.0125, -0.3)
    for at, r in scatter(count, wide * 0.9, 0.6):
        base = Matrix.Translation(at + Vector((0, 0, R.uniform(0.02, 0.055) * (1.1 - 0.6 * r)))) @ Matrix.Rotation(
            R.gauss(0, 0.25), 4, "X") @ Matrix.Rotation(R.gauss(0, 0.25), 4, "Y") @ Matrix.Rotation(R.uniform(0, 6.28), 4, "Z")
        size = R.uniform(0.75, 1.25)
        me = R.choice(hearts)
        for k in range(3):
            put(me, matrix=base @ Matrix.Rotation(k * 2.094, 4, "Z") @ Matrix.Rotation(-0.25, 4, "X") @ Matrix.Scale(size, 4))
    for at, r in scatter(flowers, wide * 0.8, 0.6):
        for k in range(5):
            put(petal, matrix=Matrix.Translation(at + Vector((0, 0, 0.075))) @ Matrix.Rotation(
                k * 1.2566, 4, "Z") @ Matrix.Rotation(0.35, 4, "X"))


def moss(wide, count, seed_tint):
    """A cushion of feather moss from above, shoot by shoot."""
    shoots = [me for me in scan("moss_01", dye=seed_tint, grey=0.05, spread=0.3)]
    # Feather moss is flatter than the scan, and its shoots of 3 to 6 cm lean over each other.
    for at, r in scatter(count, wide, 0.7):
        me = R.choice(shoots)
        long = max(max(v.co[k] for v in me.vertices) - min(v.co[k] for v in me.vertices) for k in range(3))
        low = min(v.co.z for v in me.vertices)
        size = R.uniform(0.028, 0.05) / long
        lie = Matrix.Rotation(R.uniform(0, 6.283), 4, "Z") @ Matrix.Rotation(R.uniform(0.35, 1.25), 4, "X") @ Matrix.Rotation(
            R.uniform(0, 6.283), 4, "Z")
        high = 0.03 * (1 - r ** 3) + R.uniform(0, 0.012)
        put(me, matrix=Matrix.Translation(at + Vector((0, 0, high))) @ lie @ Matrix.Scale(size, 4) @ Matrix.Translation(
            (0, 0, -low)))


def moss_side(wide, count):
    shoots = scan("moss_01", dye=(1.6, 1.5, 0.8), grey=0.05, spread=0.3)
    for _ in range(count):
        me = R.choice(shoots)
        low, top = min(v.co.z for v in me.vertices), max(v.co.z for v in me.vertices)
        size = R.uniform(0.028, 0.05) / max(top - low, 0.012)
        put(me, matrix=Matrix.Translation((R.uniform(-0.42, 0.42) * wide, R.uniform(-0.01, 0.01), -0.004)) @ Matrix.Rotation(
            R.gauss(0, 0.35), 4, "Y") @ Matrix.Rotation(R.uniform(0, 6.283), 4, "Z") @ Matrix.Scale(size, 4) @ Matrix.Translation((0, 0, -low)))


def needles(wide, count, long, dyes, thick=0.0006, pairs=False, high=0.012):
    kinds = []
    for k, dye in enumerate(dyes):
        me = bpy.data.meshes.new("needle")
        at, faces = [], []
        for side in ((-1, 1) if pairs else (0,)):
            f = len(at)
            for i in range(5):
                v = i / 4
                x = side * 0.09 * long * v * (1.6 - v) + 0.04 * long * math.sin(3 * v)
                w = thick * (1 - 0.75 * v ** 3)
                at += [(x - w, 0, v * long), (x, -w, v * long), (x + w, 0, v * long)]
            for i in range(4):
                a = f + 3 * i
                faces += [(a, a + 1, a + 4, a + 3), (a + 1, a + 2, a + 5, a + 4)]
        me.from_pydata(at, [], faces)
        me.materials.append(matter(f"needle-{pairs}-{k}", dye=dye, spread=0.35))
        kinds.append(me)
    for at, r in scatter(count, wide, 0.55):
        put(R.choice(kinds), matrix=Matrix.Translation(at + Vector((0, 0, R.uniform(0, high) * (1 - 0.7 * r)))) @ Matrix.Rotation(
            R.uniform(0, 6.283), 4, "Z") @ Matrix.Rotation(1.571 + R.gauss(0, 0.1), 4, "X") @ Matrix.Rotation(
            R.uniform(0, 6.283), 4, "Z") @ Matrix.Scale(R.uniform(0.7, 1.15), 4))


def sticks(wide, count, long, dye):
    kinds = [leaf("StickSet001", n, 1.0, 0.0, dye=dye, grey=0.35) for n in range(len(CUT["StickSet001"]))]
    for me in kinds:
        me.transform(Matrix.Diagonal((0.55, 1, 1, 1)))
    for at, r in scatter(count, wide, 0.6):
        size = long * R.lognormvariate(0, 0.5)
        put(R.choice(kinds), matrix=Matrix.Translation(at * 0.8 + Vector((0, 0, R.uniform(0.01, 0.02)))) @ Matrix.Rotation(
            R.uniform(0, 6.283), 4, "Z") @ Matrix.Rotation(1.571, 4, "X") @ Matrix.Translation((0, 0, -size / 2)) @ Matrix.Scale(size, 4))


def litter(wide, kinds, count, high=0.03, ragged=0.5):
    """Dead leaves as they fell, the lower ones darker. `kinds` have the set, their length, how
    many of them, and their colour."""
    all_of = []
    for name, long, share, looks in kinds:
        for n in range(len(CUT[name])):
            for _ in range(2):
                all_of.append((share / len(CUT[name]), leaf(name, n, long, R.uniform(0.05, 0.45), spread=0.3, **looks)))
    weights, meshes = zip(*all_of)
    for at, r in scatter(count, wide, ragged):
        z = high * R.random() * (1 - 0.8 * r)
        put(R.choices(meshes, weights)[0], matrix=Matrix.Translation(at + Vector((0, 0, z))) @ Matrix.Rotation(
            R.uniform(0, 6.283), 4, "Z") @ Matrix.Rotation(1.571 + R.gauss(0, 0.28), 4, "X") @ Matrix.Rotation(
            R.choice((0, math.pi)) + R.gauss(0, 0.25), 4, "Z") @ Matrix.Scale(R.uniform(0.7, 1.15), 4) @ Matrix.Translation((0, 0, -0.03)))


# Leaves of last autumn: they have lost their yellow, and most of them are brown or grey.
BIRCH = [("LeafSet014", 0.045, 1.0, dict(dye=(0.62, 0.37, 0.24), grey=0.8)), ("LeafSet014", 0.05, 0.8, dict(dye=(0.36, 0.22, 0.15), grey=0.85)),
         ("LeafSet014", 0.04, 0.12, dict(dye=(1.3, 0.66, 0.25), grey=0.3)), ("LeafSet014", 0.05, 0.5, dict(dye=(0.66, 0.50, 0.38), grey=0.85)),
         ("LeafSet009", 0.055, 0.35, dict(dye=(0.52, 0.31, 0.22), grey=0.8))]
OAK = [("LeafSet012", 0.10, 1.0, dict(dye=(0.72, 0.62, 0.55), grey=0.1)), ("LeafSet012", 0.09, 0.8, dict(dye=(0.42, 0.37, 0.34), grey=0.2)),
       ("LeafSet012", 0.08, 0.5, dict(dye=(0.75, 0.75, 0.78), grey=0.45)), ("LeafSet009", 0.075, 0.35, dict(dye=(0.50, 0.29, 0.20), grey=0.8))]
SPRUCE = [(0.20, 0.105, 0.045), (0.14, 0.07, 0.032), (0.28, 0.16, 0.075), (0.085, 0.05, 0.028)]
PINE = [(0.30, 0.16, 0.065), (0.22, 0.115, 0.05), (0.36, 0.21, 0.10), (0.12, 0.07, 0.035)]


def fir():
    parts = scan("fir_sapling", dye=(0.85, 1.0, 0.85), grey=0.05)
    me = min(parts, key=lambda me: max(v.co.z for v in me.vertices))
    top = max(v.co.z for v in me.vertices)
    put(me, size=0.42 / top)


def seedling(n):
    """A young birch or oak: a stem of two years with a few leaves."""
    bark = matter("seedling-stem", dye=(0.13, 0.075, 0.04), spread=0.1)
    name, long, dye = [("LeafSet014", 0.05, (0.40, 0.52, 0.26)), ("LeafSet016", 0.085, (0.42, 0.52, 0.30))][n]
    leaves = [leaf(name, k, long, 0.3, dye=dye, grey=0.05, spread=0.2) for k in range(len(CUT[name])) for _ in range(2)]
    p, way = Vector((0, 0, -0.01)), Vector((0.05, 0, 1))
    points = [tuple(p)]
    for i in range(16):
        way = (way + Vector((R.gauss(0, 0.12), R.gauss(0, 0.05), 0.05))).normalized()
        p = p + way * 0.021
        points.append(tuple(p))
        if i > 3:
            side = 1 if i % 2 else -1
            for _ in range(2 if i > 10 else 1):
                put(R.choice(leaves), matrix=Matrix.Translation(p) @ Matrix.Rotation(side * R.uniform(0.7, 1.7), 4, "Y") @ Matrix.Rotation(
                    R.uniform(-0.9, 0.5), 4, "X") @ Matrix.Rotation(R.uniform(-0.7, 0.7), 4, "Z") @ Matrix.Scale(R.uniform(0.6, 1.1), 4))
    rod(points, 0.002, bark)


def nettle():
    plants = sorted(scan("nettle_plant", grey=0.05, dye=(0.95, 1.0, 0.85)), key=lambda m: -max(v.co.z for v in m.vertices))
    top = max(v.co.z for v in plants[0].vertices)
    put(plants[0], (0, 0, 0), (0, 0, 0.6), 0.5 / top)


def dandelion():
    plants = scan("dandelion_01", grey=0.05)
    for me, at in zip(plants, ((0, 0), (0.05, 0.04), (-0.06, 0.02), (0.02, -0.06), (-0.03, -0.05))):
        put(me, (*at, 0), (0, 0, R.uniform(0, 6.283)), 1.0)


def ribbon(long, wide, m):
    """A flat strip of weed that dried as it lay, along X."""
    me = bpy.data.meshes.new("ribbon")
    at, bend, way, p = [], 0.0, 0.0, Vector((0, 0, 0))
    steps = max(5, int(long / 0.012))
    for i in range(steps + 1):
        w = 0.5 * wide * min(1.0, 0.35 + 3 * min(i, steps - i) / steps)
        roll = 0.9 * math.sin(i * 0.9 + long * 90)
        out = Vector((-math.sin(way), math.cos(way), 0))
        for side in (-1, 0, 1):
            at.append(tuple(p + out * (side * w * math.cos(roll)) + Vector((0, 0, side * w * math.sin(roll) + 0.15 * w * (side == 0)))))
        bend = 0.8 * bend + R.gauss(0, 0.13)
        way += bend
        p = p + Vector((math.cos(way), math.sin(way), 0)) * (long / steps)
    me.from_pydata(at, [], [(3 * i + k, 3 * i + k + 1, 3 * i + k + 4, 3 * i + k + 3) for i in range(steps) for k in (0, 1)])
    me.materials.append(m)
    me.shade_smooth()
    return me


def wrack(wide, high, count, tufts):
    """What the last high water left: blades of sea grass, brown to black, and torn gulfweed with
    its bladders. It lies along the shore, which is along X."""
    dyes = [(0.050, 0.030, 0.018), (0.085, 0.050, 0.026), (0.030, 0.020, 0.014), (0.17, 0.105, 0.055), (0.33, 0.25, 0.16)]
    strips = [ribbon(R.uniform(0.06, 0.26), R.uniform(0.004, 0.010), matter(f"weed{k}", dye=dyes[k], spread=0.35))
              for k in (0, 0, 0, 1, 1, 1, 2, 2, 3, 3, 4) for _ in range(5)]
    gold = [matter(f"gulfweed{k}", dye=d, spread=0.3) for k, d in enumerate([(0.17, 0.085, 0.020), (0.10, 0.052, 0.018)])]
    leaves = [ribbon(R.uniform(0.02, 0.035), 0.007, m) for m in gold for _ in range(4)]
    bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=2, radius=0.0032)
    ball = bpy.context.object.data
    bpy.data.objects.remove(bpy.context.object)
    ball.materials.append(gold[0])

    def lie(at, turn, me, tilt=0.08):
        put(me, matrix=Matrix.Translation(at) @ Matrix.Rotation(turn, 4, "Z") @ Matrix.Rotation(R.gauss(0, tilt), 4, "Y"))
    for at, r in scatter(count, 1.0, 0.45):
        lie(Vector((at.x * wide, at.y * high, R.uniform(0, 0.035) * (1.05 - r))), R.gauss(0, 0.6) + R.choice((0, math.pi)), R.choice(strips))
    for at, r in scatter(tufts, 0.85, 0.5):
        for _ in range(26):
            near = Vector((at.x * wide + R.gauss(0, 0.022), at.y * high + R.gauss(0, 0.016), R.uniform(0.02, 0.045)))
            lie(near, R.uniform(0, 6.283), R.choice(leaves), 0.4)
            if R.random() < 0.35:
                put(ball, near + Vector((0, 0, 0.004)))


def marram(count):
    """A tuft of dune grass: stiff blades of 3 to 6 mm, rolled in and grey green, straw at the foot."""
    fresh, straw = dict(dye=(1.45, 1.35, 1.15), grey=0.6), dict(dye=(2.4, 1.75, 1.05), grey=0.55)
    blades = [leaf("Foliage001", n % 8, 0.8, R.uniform(0.2, 1.0), along=12, wide=R.uniform(0.005, 0.008),
                   **(straw if n % 5 == 0 else fresh)) for n in range(25)]
    tuft(blades, count, 0.72, 0.80, foot=0.03)


# Name: seen from above, width and height, texels across, and what is there.
PICTURES = {
    "grass-tall-a": (False, 0.46, 0.50, 512, lambda: grass_tall()),
    "grass-tall-b": (False, 0.46, 0.50, 512, lambda: grass_tall(heads=3, count=150)),
    "grass-dry": (False, 0.46, 0.50, 512, lambda: grass_tall(dry=True, heads=2, count=150)),
    "grass-short-a": (False, 0.32, 0.20, 384, lambda: grass_short()),
    "grass-short-b": (False, 0.32, 0.20, 384, lambda: grass_short(54)),
    "fern-a": (False, 0.25, 0.71, 288, lambda: lady_fern(0)),
    "fern-b": (False, 0.25, 0.71, 288, lambda: lady_fern(1)),
    "fern-dry": (False, 0.25, 0.71, 208, lambda: lady_fern(2)),
    "bilberry-a": (False, 0.28, 0.28, 384, lambda: bilberry(0)),
    "bilberry-b": (False, 0.28, 0.28, 384, lambda: bilberry(1)),
    "heather-a": (False, 0.24, 0.30, 288, lambda: heather(0)),
    "heather-b": (False, 0.24, 0.30, 288, lambda: heather(1)),
    "nettle": (False, 0.22, 0.52, 208, nettle),
    "fir": (False, 0.40, 0.44, 320, fir),
    "birchling": (False, 0.22, 0.38, 208, lambda: seedling(0)),
    "oakling": (False, 0.24, 0.40, 208, lambda: seedling(1)),
    "moss-side": (False, 0.24, 0.05, 320, lambda: moss_side(0.24, 60)),
    "sorrel": (True, 0.44, 0.44, 448, lambda: sorrel(0.44, 330, 9)),
    "celandine": (True, 0.50, 0.50, 416, lambda: herb("celandine_01", 0.50, 18, 0.72)),
    "dandelion": (True, 0.36, 0.36, 320, dandelion),
    "moss-a": (True, 0.90, 0.90, 704, lambda: moss(0.90, 5200, (1.75, 1.6, 0.8))),
    "moss-b": (True, 0.90, 0.90, 640, lambda: moss(0.90, 5200, (1.25, 1.4, 0.8))),
    "needles": (True, 0.90, 0.90, 704, lambda: (needles(0.9, 17000, 0.017, SPRUCE), needles(0.9, 700, 0.055, PINE, 0.0008, True),
                                                sticks(0.8, 16, 0.12, (0.45, 0.40, 0.36)), litter(0.8, BIRCH, 12, 0.01))),
    "litter-birch": (True, 0.90, 0.90, 704, lambda: (needles(0.8, 1200, 0.017, SPRUCE), litter(0.9, BIRCH, 1150), sticks(0.8, 14, 0.14, (0.42, 0.38, 0.36)))),
    "litter-oak": (True, 0.90, 0.90, 704, lambda: (litter(0.9, OAK, 430), litter(0.8, BIRCH, 90), sticks(0.8, 12, 0.16, (0.42, 0.38, 0.36)))),
    "wrack": (True, 1.24, 0.88, 768, lambda: wrack(1.05, 0.62, 1500, 9)),
    "marram": (False, 0.90, 0.80, 544, lambda: marram(110)),
    "leaf-birch": (True, 0.056, 0.056, 112, lambda: litter(0.004, BIRCH[:1], 1, 0.001)),
    "leaf-oak": (True, 0.11, 0.11, 144, lambda: litter(0.004, OAK[:1], 1, 0.001)),
}


def main():
    global AXES
    OUT.mkdir(parents=True, exist_ok=True)
    sizes = {}
    for name, (above, wide, high, texels, make) in PICTURES.items():
        if WANTED and name not in WANTED:
            continue
        bpy.ops.wm.read_factory_settings(use_empty=True)
        AXES = ABOVE if above else SIDE
        # Each has chance of its own, or a new one would change all after it.
        R.seed(name)
        make()
        draw(name, wide, high, texels)
        (OUT / f"{name}.json").write_text(json.dumps(dict(size=[wide, high], above=above)))
        print("DREW", name, flush=True)


main()
