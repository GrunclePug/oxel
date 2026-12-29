"""Fewer triangles, one texture for each layer, three levels, and the file.

    blender -b fine.blend --python bake.py -- <person.glb> [side of the textures] [folder for the pictures]

Colours and normals of the fine parts are baked onto the coarse ones with
Cycles. A layer whose pictures `cut.py` has made already keeps them. How much
of the sky each point sees is counted with rays and stored with the points,
so that mirrored parts may share their texture.
"""
import io
import math
import os
import sys

import bmesh
import bpy
import numpy as np
from mathutils import Vector
from mathutils.bvhtree import BVHTree
from mathutils.kdtree import KDTree
from PIL import Image, ImageFile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import export as X
import gear

ImageFile.MAXBLOCK = 1 << 24

args = sys.argv[sys.argv.index("--") + 1:]
OUT, SIDE = args[0], int(args[1]) if len(args) > 1 else 2048
KEEP = args[2] if len(args) > 2 else None
AT_SHOVEL = np.array([2.0, 0, 0])
# Shares of the triangles of the middle and the far level.
MIDDLE, FAR = 0.20, 0.062
# The strip along the lower edge of the second texture that hairs take their colour from.
STRIP = 0.012
# Width of one tile of the weaves in `assets/detail`, metres, in the order of the shader.
WEAVE = {"": (0, 1.0), "canvas": (1, 0.026), "knit": (2, 0.030), "textile": (3, 0.030), "leather": (4, 0.060), "skin": (5, 0.030)}
# The head begins over this slope, under the edge of the jersey.
NECK_AT, NECK_UP = (0, -0.09, 1.522), (0, -0.36, 1.0)
scene = bpy.context.scene
helpers = {o["fine"] for o in bpy.data.collections["Fine"].objects if "fine" in o}
fine = [o for o in bpy.data.collections["Fine"].objects if o.name not in helpers]
GIVEN = {0: "cloth"} if "cloth-colour" in bpy.data.images else {}


def overlap(o, name="src"):
    """Share of the texture that more than one triangle claims."""
    side = 384
    m = o.data
    m.calc_loop_triangles()
    loops = np.empty(len(m.loop_triangles) * 3, int)
    m.loop_triangles.foreach_get("loops", loops)
    uv = np.empty(len(m.loops) * 2)
    m.uv_layers[name].data.foreach_get("uv", uv)
    tri = uv.reshape(-1, 2)[loops].reshape(-1, 3, 2) * side
    hits = np.zeros((side, side), int)
    for a, b, c in tri:
        low = np.floor(np.minimum(np.minimum(a, b), c)).astype(int).clip(0, side - 1)
        high = np.ceil(np.maximum(np.maximum(a, b), c)).astype(int).clip(0, side - 1)
        area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        if abs(area) < 1e-9:
            continue
        x, y = np.meshgrid(np.arange(low[0], high[0] + 1) + 0.5, np.arange(low[1], high[1] + 1) + 0.5)
        u = ((b[0] - x) * (c[1] - y) - (b[1] - y) * (c[0] - x)) / area
        v = ((c[0] - x) * (a[1] - y) - (c[1] - y) * (a[0] - x)) / area
        inside = (u > 0) & (v > 0) & (u + v < 1)
        hits[low[1]:high[1] + 1, low[0]:high[0] + 1] += inside
    outside = ((tri < -0.5) | (tri > side + 0.5)).any()
    return (hits > 1).sum() / max(1, (hits > 0).sum()), outside


def edit(objects):
    bpy.ops.object.select_all(action="DESELECT")
    for o in objects:
        o.hide_set(False)
        o.select_set(True)
    bpy.context.view_layer.objects.active = objects[0]
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.select_all(action="SELECT")


def corner_uv(o, name, new=None):
    layer = o.data.uv_layers[name]
    if new is not None:
        layer.data.foreach_set("uv", np.asarray(new).reshape(-1))
        return new
    uv = np.empty(len(o.data.loops) * 2)
    layer.data.foreach_get("uv", uv)
    return uv.reshape(-1, 2)


def normals_like(low, o):
    """The coarse mesh is lit as the fine one is round."""
    m = o.data
    n = np.empty(len(m.vertices) * 3)
    m.vertices.foreach_get("normal", n)
    n = n.reshape(-1, 3)
    p = X.positions(o)
    t = BVHTree.FromPolygons([Vector(q) for q in p], [f.vertices[:] for f in m.polygons])
    out, own = [], np.empty(len(low.data.vertices) * 3)
    low.data.vertices.foreach_get("normal", own)
    for q, mine in zip(X.positions(low), own.reshape(-1, 3)):
        at, _, face, _ = t.find_nearest(Vector(q))
        v = list(m.polygons[face].vertices)
        d = 1 / (1e-6 + np.linalg.norm(p[v] - np.array(at), axis=1))
        a = (n[v] * d[:, None]).sum(0)
        a /= max(np.linalg.norm(a), 1e-9)
        # Two sides of a thin cloth lie close together. Stay on the own one.
        out.append(a if a @ mine > 0.2 else mine)
    low.data.normals_split_custom_set_from_vertices(out)


def neck_line(low):
    """A clean line where the head ends for its owner."""
    b = bmesh.new()
    b.from_mesh(low.data)
    bmesh.ops.bisect_plane(b, geom=b.verts[:] + b.edges[:] + b.faces[:], dist=1e-4, plane_co=NECK_AT, plane_no=NECK_UP)
    bmesh.ops.triangulate(b, faces=[f for f in b.faces if len(f.verts) > 3])
    b.to_mesh(low.data)
    b.free()


coarse = {}
for o in fine:
    low = X.copy(o, o.name + "-low")
    if o["kind"] == "strand":
        low.data.uv_layers.new(name="Final")
        uv = corner_uv(low, "src")
        corner_uv(low, "Final", np.stack([0.02 + 0.96 * uv[:, 0], np.full(len(uv), 0.5 * STRIP)], 1))
        coarse[o.name] = low
        continue
    low.data.shade_smooth()
    X.reduce(low, int(o["budget"]))
    X.textured_like(low, o, [n for n in ("Final", "Alignment") if n in o.data.uv_layers])
    if o.get("split"):
        neck_line(low)
    normals_like(low, o)
    if "Final" not in low.data.uv_layers:
        source = "src" if "src" in low.data.uv_layers else "UVMap"
        doubled, outside = (0, False) if o.get("reuse") else overlap(low, source) if not o.get("fine") == "pack-fine" else (1, True)
        low.data.uv_layers.active = low.data.uv_layers.new(name="Final")
        print(f"{o.name:14} {X.triangles(low):6} triangles, {100 * doubled:.0f} % of the texture used twice")
        if doubled > 0.03 or outside:
            edit([low])
            bpy.ops.uv.smart_project(angle_limit=math.radians(82 if o.get("fine") == "pack-fine" else 66), island_margin=0.002)
            bpy.ops.object.mode_set(mode="OBJECT")
        else:
            corner_uv(low, "Final", corner_uv(low, source))
    coarse[o.name] = low

if "jacket_main" in coarse:
    fit = gear.panels([low for name, low in coarse.items() if name.startswith("jacket")])
    for o in fine:
        if "outward" in o.data.attributes:
            low = coarse[o.name]
            fit(low)
            normals_like(low, o)

count = 1 + max(int(o.get("layer", 0)) for o in fine)
layers = [[o for o in fine if int(o.get("layer", 0)) == k] for k in range(count)]
for k, parts in enumerate(layers):
    if k in GIVEN:
        continue
    lows = [coarse[o.name] for o in parts if o["kind"] != "strand"]
    for low in lows:
        low.data.uv_layers.active = low.data.uv_layers["Final"]
    edit(lows)
    bpy.ops.uv.average_islands_scale()
    bpy.ops.object.mode_set(mode="OBJECT")
    for low in lows:
        corner_uv(low, "Final", corner_uv(low, "Final") * float(low.get("size", 1.0)) * 0.25)
    edit(lows)
    bpy.ops.uv.pack_islands(rotate=True, scale=True, margin_method="FRACTION", margin=5.0 / SIDE)
    bpy.ops.object.mode_set(mode="OBJECT")
    if any(o["kind"] == "strand" for o in parts):
        for low in lows:
            corner_uv(low, "Final", corner_uv(low, "Final") * (1 - STRIP) + np.array([0, STRIP]))


# How the fine parts look -----------------------------------------------------------
O = bpy.data.objects


def plain(tree):
    """Colour without metal, gloss or light from below the surface."""
    for n in tree.nodes:
        if n.type == "BSDF_PRINCIPLED":
            for key in ("Metallic", "Subsurface Weight", "Sheen Weight", "Coat Weight", "Transmission Weight"):
                s = n.inputs.get(key)
                if s:
                    for l in list(s.links):
                        tree.links.remove(l)
                    s.default_value = 0
        elif n.type == "GROUP" and n.node_tree:
            plain(n.node_tree)


def mean_of(image):
    a = np.array(image.pixels[:]).reshape(-1, image.channels)
    c = a[:, :3]
    c = np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)
    return float((c @ [0.2126, 0.7152, 0.0722])[a[:, -1] > 0.5].mean())


def theirs(o):
    """A part that keeps the materials it came with."""
    source = O.get(o.get("fine", ""), o)
    for m in {s.material for s in source.material_slots if s.material}:
        plain(m.node_tree)
    return None, {"color", "finish"}


def look(o):
    m = bpy.data.materials.new(o.name + "-fine")
    m.use_nodes = True
    t = m.node_tree
    t.nodes.clear()
    new, link = t.nodes.new, t.links.new

    def attribute(name):
        n = new("ShaderNodeAttribute")
        n.attribute_name = name
        return n.outputs["Color"]

    def math_(kind, a, b, clamp=False):
        n = new("ShaderNodeMath")
        n.operation, n.use_clamp = kind, clamp
        for i, v in enumerate((a, b)):
            if isinstance(v, (int, float)):
                n.inputs[i].default_value = v
            else:
                link(v, n.inputs[i])
        return n.outputs[0]

    def times(colour, factor):
        n = new("ShaderNodeVectorMath")
        n.operation = "SCALE" if factor.type == "VALUE" else "MULTIPLY"
        link(colour, n.inputs[0])
        link(factor, n.inputs["Scale"] if factor.type == "VALUE" else n.inputs[1])
        return n.outputs["Vector"]

    where = new("ShaderNodeUVMap")
    where.uv_map = "src"
    space = new("ShaderNodeTexCoord").outputs["Object"]

    def picture(name, colour=True):
        n = new("ShaderNodeTexImage")
        n.image = bpy.data.images[name]
        n.image.colorspace_settings.name = "sRGB" if colour else "Non-Color"
        link(where.outputs[0], n.inputs[0])
        return n

    outputs = {}
    if o.get("theirs"):
        return theirs(o)
    colour, grey, photo = attribute("tint"), None, None
    if "photo" in o:
        photo = picture(o["photo"])
        bw = new("ShaderNodeRGBToBW")
        link(photo.outputs["Color"], bw.inputs[0])
        grey = bw.outputs[0]
        if int(o.get("layer", 0)) == 1:
            source = photo.outputs["Color"]
            if "plain" in o.data.attributes:
                n = new("ShaderNodeAttribute")
                n.attribute_name = "plain"
                mix = new("ShaderNodeMix")
                mix.data_type = "RGBA"
                link(n.outputs["Fac"], mix.inputs[0])
                link(source, mix.inputs[6])
                mix.inputs[7].default_value = (0.58, 0.43, 0.31, 1)
                source = mix.outputs[2]
            colour = times(colour, source)
        else:
            # Keep the wear and the seams of the cloth, not its dye.
            ratio = math_("DIVIDE", grey, mean_of(photo.image))
            ratio = math_("MINIMUM", math_("MAXIMUM", ratio, 0.35), 1.9)
            colour = times(colour, math_("POWER", ratio, float(o.get("photo_gain", 0.7))))
    normal = None
    if "normal" in o:
        n = new("ShaderNodeNormalMap")
        n.uv_map = "src"
        link(picture(o["normal"], False).outputs["Color"], n.inputs["Color"])
        normal = n.outputs[0]
    for height, scale in (("bump", "bump_scale"), ("relief", None)):
        if height not in o:
            continue
        b = new("ShaderNodeBump")
        b.inputs["Distance"].default_value = float(o[height])
        if scale:
            noise = new("ShaderNodeTexNoise")
            noise.inputs["Scale"].default_value = float(o[scale])
            noise.inputs["Detail"].default_value = 1.0
            link(space, noise.inputs["Vector"])
            link(noise.outputs[0], b.inputs["Height"])
        else:
            link(grey, b.inputs["Height"])
        if normal:
            link(normal, b.inputs["Normal"])
        normal = b.outputs[0]
    if "pores" in o:
        # Pores a third of a millimetre wide between fine creases.
        cells = new("ShaderNodeTexVoronoi")
        cells.inputs["Scale"].default_value = 1150.0
        link(space, cells.inputs["Vector"])
        creases = new("ShaderNodeTexVoronoi")
        creases.feature = "DISTANCE_TO_EDGE"
        creases.inputs["Scale"].default_value = 620.0
        link(space, creases.inputs["Vector"])
        height = math_("ADD", math_("MINIMUM", cells.outputs["Distance"], 0.45), math_("MINIMUM", math_("MULTIPLY", creases.outputs["Distance"], 3.0), 0.5))
        b = new("ShaderNodeBump")
        b.inputs["Distance"].default_value = float(o["pores"])
        link(height, b.inputs["Height"])
        if normal:
            link(normal, b.inputs["Normal"])
        normal = b.outputs[0]
    end = new("ShaderNodeOutputMaterial")
    solid = new("ShaderNodeBsdfPrincipled")
    if normal:
        link(normal, solid.inputs["Normal"])
    emit = new("ShaderNodeEmission")
    outputs["color"], outputs["finish"] = colour, attribute("finish")
    o.data.materials.clear()
    o.data.materials.append(m)

    def show(what):
        if what == "normal":
            link(solid.outputs[0], end.inputs["Surface"])
        else:
            link(outputs[what], emit.inputs["Color"])
            link(emit.outputs[0], end.inputs["Surface"])
    return show, set(outputs)


shows = {o.name: look(o) for o in fine if int(o.get("layer", 0)) not in GIVEN and o["kind"] != "strand"}
scene.render.engine = "CYCLES"
preferences = bpy.context.preferences.addons["cycles"].preferences
for kind in ("OPTIX", "CUDA", "HIP", "ONEAPI", "METAL"):
    try:
        preferences.compute_device_type = kind
        break
    except TypeError:
        continue
preferences.get_devices()
for d in preferences.devices:
    d.use = d.type != "CPU"
# BAKE_ON=CPU when the graphics card has no memory to spare.
card = any(d.use for d in preferences.devices) and os.environ.get("BAKE_ON") != "CPU"
scene.cycles.device = "GPU" if card else "CPU"
scene.cycles.use_denoising = False
bake = scene.render.bake
bake.use_selected_to_active, bake.use_clear, bake.margin = True, False, 0
bake.cage_extrusion, bake.max_ray_distance = 0.006, 0.016
bake.use_pass_direct = bake.use_pass_indirect = False
bake.use_pass_color = True
for o in bpy.data.objects:
    o.hide_render = True


def baked(parts, what, samples):
    image = bpy.data.images.new(what, SIDE, SIDE, alpha=True, float_buffer=True)
    image.colorspace_settings.name = "Non-Color"
    image.pixels.foreach_set(np.zeros(SIDE * SIDE * 4, "f4"))
    scene.cycles.samples = samples
    for o in parts:
        if o.name not in shows:
            continue
        show, has = shows[o.name]
        if what != "normal" and what not in has:
            continue
        source = O[o["fine"]] if "fine" in o else o
        if show:
            show(what)
            kind = {"normal": "NORMAL"}.get(what, "EMIT")
        else:
            kind = {"normal": "NORMAL", "color": "DIFFUSE", "finish": "ROUGHNESS"}[what]
        far = 0.02 if "fine" in o and o["fine"] == "pack-fine" else 0.006
        bake.cage_extrusion, bake.max_ray_distance = far, 2.6 * far
        low = coarse[o.name]
        m = bpy.data.materials.new("target")
        m.use_nodes = True
        node = m.node_tree.nodes.new("ShaderNodeTexImage")
        node.image = image
        m.node_tree.nodes.active = node
        low.data.materials.clear()
        low.data.materials.append(m)
        low.data.uv_layers.active = low.data.uv_layers["Final"]
        low.data.uv_layers["Final"].active_render = True
        low.hide_render = source.hide_render = False
        source.hide_set(False)
        bpy.ops.object.select_all(action="DESELECT")
        source.select_set(True)
        low.select_set(True)
        bpy.context.view_layer.objects.active = low
        try:
            bpy.ops.object.bake(type=kind)
        except RuntimeError as e:
            # Others may have filled the graphics card.
            if scene.cycles.device == "CPU":
                raise
            print("baking on without the graphics card:", e)
            scene.cycles.device = "CPU"
            bpy.ops.object.bake(type=kind)
        low.hide_render = source.hide_render = True
    a = np.empty(SIDE * SIDE * 4, "f4")
    image.pixels.foreach_get(a)
    a = np.nan_to_num(a, nan=0.0, posinf=1.0, neginf=0.0)
    bpy.data.images.remove(image)
    return a.reshape(SIDE, SIDE, 4)[::-1]


def spread(a, known, steps):
    """Continue the islands over their edges, then fill the rest evenly."""
    a, known = a.astype("f4"), known.copy()
    average = a[known].mean(0)
    for _ in range(steps):
        total, count = np.zeros_like(a), np.zeros(known.shape, "f4")
        for dy, dx in ((0, 1), (0, -1), (1, 0), (-1, 0), (1, 1), (1, -1), (-1, 1), (-1, -1)):
            k = np.roll(known, (dy, dx), (0, 1))
            total += np.roll(a, (dy, dx), (0, 1)) * k[..., None]
            count += k
        new = ~known & (count > 0)
        a[new] = total[new] / count[new][:, None]
        known |= new
    a[~known] = average
    return a


def encoded(a, kind, quality=90, sharp=False):
    f = io.BytesIO()
    i = Image.fromarray(np.round(np.clip(a, 0, 1) * 255).astype("u1"))
    if kind == "PNG":
        i.save(f, "PNG", optimize=True)
        return "image/png", f.getvalue()
    i.save(f, "JPEG", quality=quality, subsampling=0 if sharp else 2, optimize=True)
    return "image/jpeg", f.getvalue()


def halved(a):
    return a.reshape(a.shape[0] // 2, 2, a.shape[1] // 2, 2, -1).mean((1, 3))


def srgb(c):
    c = np.clip(c, 0, 1)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - 0.055)


def covered(parts, meshes):
    """The texels of some parts."""
    from PIL import ImageDraw
    out = Image.new("L", (SIDE, SIDE), 0)
    draw = ImageDraw.Draw(out)
    for o in parts:
        low = meshes[o.name]
        uv = corner_uv(low, "Final") * [SIDE, -SIDE] + [0, SIDE]
        for f in low.data.polygons:
            draw.polygon([tuple(uv[i]) for i in f.loop_indices], fill=255, outline=255)
    return np.asarray(out) > 0


def given(name):
    i = bpy.data.images[name]
    a = np.empty(i.size[0] * i.size[1] * 4, "f4")
    i.pixels.foreach_get(a)
    a = a.reshape(i.size[1], i.size[0], 4)[::-1, :, :3]
    assert i.size[0] == SIDE, "the pictures of cut.py have another size"
    return a


from grade import grade, hexed

file = X.glb.Glb()
file.bones(X.bones(bpy.data.objects["Bones"]))
for k, parts in enumerate(layers):
    metal = [o for o in parts if o.get("theirs") and o.get("metal")]
    if k in GIVEN:
        base, rough, n = given("cloth-colour"), given("cloth-rough")[..., 0], given("cloth-normal")
        mine = {o.name: o for o in parts}
        own = {o.name: covered([o], mine) for o in parts}
        base = grade(base, own)
        # The rims of his pieces are dark. Go on from a little inside of them.
        known = sum(own.values()) > 0
        for _ in range(3):
            known &= np.roll(known, 1, 0) & np.roll(known, -1, 0) & np.roll(known, 1, 1) & np.roll(known, -1, 1)
        base, n = spread(base, known, 20), spread(n, known, 20)
        rough = spread(rough[..., None], known, 20)[..., 0]
        f = np.stack([np.ones_like(rough), rough, np.zeros_like(rough)], -1)
    else:
        colour, finish = baked(parts, "color", 12), baked(parts, "finish", 4)
        normal = baked(parts, "normal", 16)
        known = colour[..., 3] > 0.5
        print("layer", k, "uses", round(100 * known.mean()), "% of the texture")
        for o in parts:
            if "tone" in o:
                # Another person's skin in the tone of ours. Creases and nails stay.
                own = covered([o], coarse) & known
                c = np.maximum(colour[own, :3], 1e-4)
                colour[own, :3] = (c / np.exp(np.log(c).mean(0))) ** 0.6 * hexed(o["tone"])
        base = spread(srgb(colour[..., :3]), known, 24)
        finish[..., 0] = 1
        for o in parts:
            if o.get("theirs"):
                own = covered([o], coarse)
                finish[own, 2] = 0
                if "rough" in o:
                    finish[own, 1] = o["rough"]
        f = spread(finish[..., :3], known, 24)
        n = spread(normal[..., :3], known, 24)
        if k == 1:
            # The skin is opaque. Individual hairs take their colour from this ramp.
            f[..., 2] = 1
            tall = int(SIDE * STRIP)
            for o in parts:
                if o["kind"] == "strand":
                    tint = np.empty(len(o.data.loops) * 4, "f4")
                    o.data.attributes["tint"].data.foreach_get("color", tint)
                    ramp = tint[:3] * (0.45 + 1.5 * np.linspace(0, 1, SIDE)[:, None] ** 1.5)
                    base[-tall:], f[-tall:], n[-tall:] = srgb(ramp)[None], (1, 0.48, 1), (0.5, 0.5, 1)
    if metal:
        f[covered(metal, coarse), 2] = 1
    images = encoded(base, "JPEG", 87), encoded(halved(f), "JPEG", 84), encoded(n, "JPEG", 80, True)
    print("bytes", [len(i[1]) for i in images])
    if KEEP:
        for name, i in zip(("base", "finish", "normal"), images):
            with open(f"{KEEP}/{name}{k}.jpg", "wb") as g:
                g.write(i[1])
    file.material(("outfit", "head", "gear")[k], *images)


# The openings --------------------------------------------------------------------------------
THICK, DEEP = 0.0032, 0.030


def rings(o):
    """Open edges as closed rings of points, with the way the cloth goes on from them."""
    b = bmesh.new()
    b.from_mesh(o.data)
    b.normal_update()
    inward, along = {}, {}
    for e in b.edges:
        if not e.is_boundary:
            continue
        f, l = e.link_faces[0], e.link_loops[0]
        middle = (e.verts[0].co + e.verts[1].co) / 2
        way = (e.verts[1].co - e.verts[0].co).normalized()
        d = f.calc_center_median() - middle
        d -= way * d.dot(way)
        for v in e.verts:
            inward[v.index] = inward.get(v.index, Vector()) + d.normalized()
        u, v = l.vert.index, l.link_loop_next.vert.index
        along[u] = v
    normal = {v.index: v.normal.copy() for v in b.verts if v.index in inward}
    b.free()
    out, left = [], set(along)
    while left:
        ring = [left.pop()]
        while along.get(ring[-1]) in left:
            ring.append(along[ring[-1]])
            left.discard(ring[-1])
        if len(ring) > 5:
            out.append((ring, [inward[i].normalized() for i in ring], [normal[i] for i in ring]))
    return out


def inside(low, ring, deep, p, w, uv, kind):
    """Where eyes look in from above, the cloth has an inner side down to `deep`."""
    away = np.linalg.norm(p[:, None] - ring[None], axis=2).min(1)
    tri = np.array([f.vertices[:] for f in low.data.polygons])
    # In front the jersey fills the opening.
    tri = tri[(away[tri] < deep).all(1) & (p[tri][..., 1] > -0.06).all(1)]
    keep, tri = np.unique(tri, return_inverse=True)
    n = np.empty(len(p) * 3)
    low.data.vertices.foreach_get("normal", n)
    n = n.reshape(-1, 3)[keep]
    joints, weights = X.four(w[keep])
    along = np.cross(n, [1.0, 0.0, 0.0])
    along /= np.maximum(np.linalg.norm(along, axis=1, keepdims=True), 1e-9)
    return {
        "kind": kind, "position": (p[keep] - n * THICK * 1.4) @ X.AXES.T, "normal": -n @ X.AXES.T,
        "tangent": np.concatenate([along @ X.AXES.T, np.ones((len(keep), 1))], 1), "uv": np.stack([uv[keep][:, 0], 1 - uv[keep][:, 1]], 1),
        "joints": joints, "weights": weights, "indices": tri.reshape(-1, 3)[:, ::-1],
        "shade": 0.40 - 0.28 * np.clip(away[keep] / 0.08, 0, 1), "detail": np.zeros((len(keep), 2)), "weave": np.zeros(len(keep), int),
    }


def lined(o, low, kind):
    """The turned edge of a cloth, its lining, and a dark floor that closes the opening."""
    p, w = X.positions(low), X.weights(low)
    uv = np.zeros((len(p), 2))
    loops = np.empty(len(low.data.loops), int)
    low.data.loops.foreach_get("vertex_index", loops)
    uv[loops] = corner_uv(low, "Final")
    made = []
    for ring, inward, normal in rings(low):
        q = p[ring]
        long = np.linalg.norm(q - np.roll(q, 1, 0), axis=1).sum()
        if long < 0.05:
            continue
        a, m = np.array(inward), np.array(normal)
        for _ in range(3):
            a = 0.5 * a + 0.25 * (np.roll(a, 1, 0) + np.roll(a, -1, 0))
            m = 0.5 * m + 0.25 * (np.roll(m, 1, 0) + np.roll(m, -1, 0))
        a /= np.linalg.norm(a, axis=1, keepdims=True)
        m /= np.linalg.norm(m, axis=1, keepdims=True)
        # A hem that is turned in already ends inside, where the cloth looks at the middle.
        turned = np.einsum("ij,ij->i", m, q.mean(0) - q).mean() > 0
        if turned and not o.get("floor"):
            continue
        if turned:
            deep = float(o.get("deep", DEEP))
            rows = [(q, m, 0.7), (q - a * deep * 0.5, m, 0.35), (q - a * deep, m, 0.14)]
            # A dark floor closes the opening.
            centre = rows[-1][0].mean(0) - a.mean(0) * deep * 0.4
            rows.append(((rows[-1][0] + centre) / 2 - a.mean(0) * deep * 0.13, a, 0.05))
            rows.append((np.repeat(centre[None], len(q), 0), a, 0.03))
        else:
            rows = [(q, m, 1.0), (q - m * THICK * 0.5 - a * THICK * 0.35, -a, 0.9), (q - m * THICK, -m, 0.75),
                    (q - m * THICK * 1.2 + a * 0.010, -m, 0.40)]
        print("  hem", o.name, "turned in" if turned else "cut", round(float(long), 2), q.mean(0).round(2), len(q))
        n, k = len(q), len(rows)
        tri = []
        for i in range(k - 1):
            for j in range(n):
                s = (j + 1) % n
                # The other way round than the face beyond the edge.
                tri += [((i * n) + s, (i * n) + j, (i + 1) * n + j), ((i * n) + s, (i + 1) * n + j, (i + 1) * n + s)]
        tangent = np.roll(q, -1, 0) - q
        tangent /= np.maximum(np.linalg.norm(tangent, axis=1, keepdims=True), 1e-9)
        tangent = np.concatenate([tangent @ X.AXES.T, np.ones((n, 1))], 1)
        joints, weights = X.four(w[ring])
        st = np.stack([uv[ring][:, 0], 1 - uv[ring][:, 1]], 1)
        made.append({
            "kind": kind, "position": np.concatenate([r[0] for r in rows]) @ X.AXES.T,
            "normal": np.concatenate([r[1] for r in rows]) @ X.AXES.T, "tangent": np.tile(tangent, (k, 1)), "uv": np.tile(st, (k, 1)),
            "joints": np.tile(joints, (k, 1)), "weights": np.tile(weights, (k, 1)), "indices": np.array(tri),
            "shade": np.repeat([r[2] for r in rows], n), "detail": np.zeros((k * n, 2)), "weave": np.zeros(k * n, int),
        })
        if o.get("lining") and not turned:
            made.append(inside(low, q, float(o["lining"]), p, w, uv, kind))
    return made


# Light from the sky, for each point ------------------------------------------------------------
seed = np.random.default_rng(3)
WAYS = seed.normal(size=(48, 3))
WAYS /= np.linalg.norm(WAYS, axis=1, keepdims=True)
REACH = 0.14


def everything(shovel):
    """All that keeps light away, as one tree. The parts with a mirror image count twice."""
    points, faces = [], []
    for o in fine:
        if (o["kind"] == "shovel") != shovel or o["kind"] in ("strand", "hair", "lid"):
            continue
        low = coarse[o.name]
        p = X.positions(low)
        for flip in (1, -1) if o.get("mirror") else (1,):
            start = len(points)
            points += [Vector((q[0] * flip, q[1], q[2])) for q in p]
            faces += [[start + i for i in f.vertices] for f in low.data.polygons]
    return BVHTree.FromPolygons(points, faces)


def open_sky(a, t):
    """Share of the sky over each point, weighed by the angle, that nothing near covers."""
    back = np.linalg.inv(X.AXES)
    p, n = a["position"] @ back.T, a["normal"] @ back.T
    _, first, which = np.unique(np.round(np.concatenate([p * 5000, n * 8], 1)).astype(int), axis=0, return_index=True, return_inverse=True)
    out = np.empty(len(first))
    for i, k in enumerate(first):
        c = WAYS @ n[k]
        total = lost = 0.0
        start = Vector(p[k] + n[k] * 0.0015)
        for d, x in zip(WAYS, c):
            x = abs(x)
            total += x
            d = d if n[k] @ d > 0 else -d
            hit = t.ray_cast(start, Vector(d), REACH)
            if hit[0] is not None:
                lost += x * (1 - (hit[3] / REACH) ** 2)
        out[i] = 1 - lost / total
    return 0.12 + 0.88 * np.clip(out[which.reshape(-1)] * 1.12, 0, 1)


def split(a):
    """The head over the throat, the throat, and a lid on it for who looks out of the head."""
    p = a["position"]
    height = (p @ np.linalg.inv(X.AXES).T - NECK_AT) @ NECK_UP
    over = height[a["indices"]].mean(1) > 0
    head, throat = dict(a), dict(a, kind="body")
    head["indices"], throat["indices"] = a["indices"][over], a["indices"][~over]
    # The lid lies over the points of the throat along the cut.
    edges = [e for e in borders(throat["indices"], p) if np.abs(height[e]).max() < 1e-3]
    ring = np.unique(np.concatenate(edges))
    q = p[ring]
    middle = q.mean(0)
    if "sweater" not in coarse:
        # The bare neck has no collar to fill. Use exactly the throat's rim and
        # weights so the cap cannot separate from it as the head nods.
        rim = np.array(edges)[:, ::-1].reshape(-1)
        front = ring[q[:, 2].argmax()]
        index = np.append(rim, front)
        lid = {k: a[k][index].copy() for k in a if isinstance(a[k], np.ndarray) and k != "indices"}
        lid["position"][-1] = middle
        lid["normal"][:] = [0, 1, 0]
        lid["shade"][:] = 0.55
        lid["uv"][:] = a["uv"][front]
        lid["indices"] = np.array([(i, i + 1, len(rim)) for i in range(0, len(rim), 2)])
        return [head, throat, dict(lid, kind="lid", material=a["material"])]
    # Points at even angles: along a seam of the texture the cut has each twice.
    n, turn = 56, np.arctan2(q[:, 0] - middle[0], q[:, 2] - middle[2])
    even = np.linspace(-math.pi, math.pi, n, endpoint=False)
    order = np.argsort(turn)
    q = np.stack([np.interp(even, turn[order], q[order, k], period=2 * math.pi) for k in range(3)], 1)
    out = q - middle
    out[:, 1] = 0
    out /= np.linalg.norm(out, axis=1, keepdims=True)
    # Around the neck it goes on under the edge of the clothes, whichever comes first.
    back = np.linalg.inv(X.AXES).T
    clothes = tree_of([o for o in fine if int(o.get("layer", 0)) == 0 and o["kind"] == "body"])
    low = q - np.interp(out[:, 2], [-0.1, 0.4], [0.012, 0.003])[:, None] * [0, 1, 0]
    hits = [clothes.ray_cast(Vector(v), Vector(d), 0.09)[3] for v, d in zip((low - out * 0.004) @ back, out @ back)]
    wide = np.array([h if h is not None else 0.05 for h in hits])
    # In front the collar of the jersey lies close to the skin.
    wide = np.minimum(wide, np.interp(out[:, 2], [-0.1, 0.4], [0.09, 0.005]))[:, None]
    up = np.array([0, 1.0, 0])
    rows = [(low + out * (wide + 0.002) - up * 0.004, up + 0.4 * out, 0.06), (low + out * wide * 0.5, up + 0.6 * out, 0.12), (q, up * 0.6 + out, 0.30)]
    rows += [(middle + (q - middle) * r + up * 0.012 * (1 - r * r), up + 0.7 * r * out, 0.34 + 0.16 * (1 - r)) for r in (0.97, 0.75, 0.45, 0.05)]
    front = ring[p[ring][:, 2].argmax()]
    index = np.full(n * len(rows), front)
    lid = {k: a[k][index].copy() for k in a if isinstance(a[k], np.ndarray) and k != "indices"}
    lid["position"] = np.concatenate([r[0] for r in rows])
    normal = np.concatenate([r[1] for r in rows])
    lid["normal"] = normal / np.linalg.norm(normal, axis=1, keepdims=True)
    lid["shade"] = np.repeat([r[2] for r in rows], n)
    # It stays in the collar when the head bends, so it moves as the jersey does.
    jersey = coarse["sweater"]
    w, at = X.weights(jersey), KDTree(len(jersey.data.vertices))
    for i, v in enumerate(X.positions(jersey)):
        at.insert(Vector(v), i)
    at.balance()
    near = np.array([w[[i for _, i, _ in at.find_n(Vector(v), 6)]].mean(0) for v in q @ back])
    for _ in range(8):
        near = 0.5 * near + 0.25 * (np.roll(near, 1, 0) + np.roll(near, -1, 0))
    share = np.array([0, 0, 0, 0, 0.2, 0.6, 1.0])[:, None, None]
    lid["joints"], lid["weights"] = X.four((near[None] * (1 - share) + near.mean(0) * share).reshape(len(index), -1))
    lid["indices"] = np.array([t for i in range(len(rows) - 1) for j in range(n) for k in [(j + 1) % n]
                               for t in ((i * n + j, i * n + k, (i + 1) * n + j), (i * n + k, (i + 1) * n + k, (i + 1) * n + j))]
                              + [((len(rows) - 1) * n, (len(rows) - 1) * n + j, (len(rows) - 1) * n + j + 1) for j in range(1, n - 1)])
    lid["kind"], lid["material"] = "lid", a["material"]
    return [head, throat, lid]


def tree_of(parts):
    points, faces = [], []
    for o in parts:
        start = len(points)
        points += [Vector(q) for q in X.positions(coarse[o.name])]
        faces += [[start + i for i in f.vertices] for f in coarse[o.name].data.polygons]
    return BVHTree.FromPolygons(points, faces)


def hem_line(low, height):
    """A clean ring of edges around the trunk at `height`, where each point follows two bones at most."""
    w = X.weights(low)
    arm = w[:, [i for i, n in enumerate(X.NAMES) if n[:-1] in ("UpperArm", "Forearm", "Hand")]].sum(1) > 0.5
    b = bmesh.new()
    b.from_mesh(low.data)
    b.verts.ensure_lookup_table()
    faces = [f for f in b.faces if not any(arm[v.index] for v in f.verts)]
    edges = list({e for f in faces for e in f.edges})
    points = list({v for f in faces for v in f.verts})
    bmesh.ops.bisect_plane(b, geom=points + edges + faces, dist=2e-3, plane_co=(0, 0, height), plane_no=(0, 0, 1), use_snap_center=True)
    bmesh.ops.triangulate(b, faces=[f for f in b.faces if len(f.verts) > 3])
    b.to_mesh(low.data)
    b.free()
    w = X.weights(low)
    ring = np.abs(X.positions(low)[:, 2] - height) < 1e-5
    w[ring] = np.where(w[ring] >= np.sort(w[ring], 1)[:, -2:-1], w[ring], 0)
    X.set_weights(low, w / w.sum(1, keepdims=True))


def hem(a, height):
    """The cloth of the trunk under `height` as a part of its own."""
    arms = [i for i, n in enumerate(X.NAMES) if n[:-1] in ("UpperArm", "Forearm", "Hand") or i >= 21]
    arm = (np.isin(a["joints"], arms) * a["weights"]).sum(1) > 0.5
    under = (a["position"][a["indices"]][..., 1] < height + 1e-5).all(1) & ~arm[a["indices"]].any(1)
    return [dict(a, indices=a["indices"][~under]), dict(a, indices=a["indices"][under], loose="hem")]


def used(a):
    """Without the points that no triangle has."""
    keep, index = np.unique(a["indices"], return_inverse=True)
    out = {k: v[keep] if isinstance(v, np.ndarray) and k != "indices" else v for k, v in a.items()}
    return dict(out, indices=index.reshape(-1, 3))


def borders(tri, p):
    """Edges that only one triangle has, by the places of their ends."""
    _, same = np.unique(np.round(p * 20000).astype(int), axis=0, return_inverse=True)
    same = same.reshape(-1)
    uses = {}
    for t in tri:
        for i in range(3):
            e = (t[i], t[(i + 1) % 3])
            uses.setdefault(tuple(sorted((same[e[0]], same[e[1]]))), []).append(e)
    return [np.array(v[0]) for v in uses.values() if len(v) == 1]


def mirror(a):
    out = dict(a)
    flip = np.array([-1, 1, 1])
    out["position"], out["normal"] = a["position"] * flip, a["normal"] * flip
    out["tangent"] = a["tangent"] * np.array([-1, 1, 1, -1])
    index = np.array([X.NAMES.index(n[:-1] + {"L": "R", "R": "L"}[n[-1]]) if n[-1] in "LR" else i for i, n in enumerate(X.NAMES)])
    out["joints"] = np.where(a["weights"] > 0, index[a["joints"]], 0)
    out["indices"] = a["indices"][:, ::-1]
    return out


def merged(parts):
    out = dict(parts[0])
    start = np.cumsum([0] + [len(p["position"]) for p in parts])
    for key in ("position", "normal", "tangent", "uv", "joints", "weights", "shade", "detail", "weave", "piece"):
        out[key] = np.concatenate([p[key] for p in parts])
    out["indices"] = np.concatenate([p["indices"] + s for p, s in zip(parts, start)])
    out["position"][:, 1] = np.maximum(out["position"][:, 1], 0)
    return out


ready = {}
for shovel in (False, True):
    around = everything(shovel)
    for o in fine:
        if (o["kind"] == "shovel") != shovel or o["kind"] == "strand":
            continue
        for level, share in (("shovel", 1.0),) if shovel else (("near", 1.0), ("middle", MIDDLE), ("far", FAR)):
            if o["kind"] == "hair" and level == "far":
                continue
            low = coarse[o.name]
            # From afar nobody sees a button.
            if share < 1 and (o.get("metal") and level == "far" or X.triangles(low) * share < 6):
                continue
            if share < 1:
                low = X.copy(low)
                low.data.shade_smooth()
                X.reduce(low, max(24, int(X.triangles(low) * share)))
                X.textured_like(low, coarse[o.name], [n for n in ("Final", "Alignment") if n in low.data.uv_layers])
                if o.get("split"):
                    neck_line(low)
                normals_like(low, o)
            if "hem" in o and level != "far":
                low = X.copy(low) if low is coarse[o.name] else low
                hem_line(low, o["hem"])
                normals_like(low, o)
            k = int(o.get("layer", 0))
            kind = "body" if shovel else o["kind"]
            weave, tile = WEAVE[o.get("detail", "")]
            lines = "Alignment" if "Alignment" in low.data.uv_layers else "Final"
            made = [X.arrays(low, uv="Final", material=k, kind=kind, weave=weave, lines=lines, tile=tile)]
            made[0]["shade"] = open_sky(made[0], around)
            if o.get("lip", k in GIVEN and not o.get("metal")) and level != "far":
                made += lined(o, low, kind)
            if o.get("split"):
                made = split(made[0]) + made[1:]
            if "hem" in o and level != "far":
                made = [part for a in made for part in hem(a, o["hem"]) if len(part["indices"])]
            if o.get("loose") and level != "far":
                made = [dict(a, loose=o["loose"]) for a in made]
            if o.get("mirror"):
                made += [mirror(a) for a in made]
            for a in made:
                a["material"] = k
                # Keep the maker's part number in a spare byte. It lets the fitting
                # rig measure the finished, reduced mesh without extra draw calls.
                a["piece"] = np.full(len(a["position"]), int(o.get("piece", 0)))
                if shovel:
                    a["position"] = a["position"] - AT_SHOVEL
                    a["joints"][:], a["weights"][:] = 0, [1, 0, 0, 0]
                ready.setdefault(level, {}).setdefault((a["kind"], k, a.get("loose", "")), []).append(used(a))
for o in fine:
    if o["kind"] == "strand":
        # Five points of each blade: two at the root, two in the middle, the tip.
        p = X.positions(o).reshape(-1, 5, 3) @ X.AXES.T
        lit = np.empty(len(o.data.vertices) * 3)
        o.data.attributes["lit"].data.foreach_get("vector", lit)
        uv = np.empty((len(o.data.vertices), 2))
        loops = np.empty(len(o.data.loops), int)
        o.data.loops.foreach_get("vertex_index", loops)
        uv[loops] = corner_uv(coarse[o.name], "Final")
        joints, weights = X.four(X.weights(o)[::5])
        root = p[:, :2].mean(1)
        file.hairs("hairs", {
            "kind": "strand", "material": int(o["layer"]), "position": root, "normal": lit.reshape(-1, 5, 3)[:, 4] @ X.AXES.T,
            "middle": p[:, 2:4].mean(1) - root, "tip": p[:, 4] - root, "side": (p[:, 1] - p[:, 0]) / 2,
            "uv": np.stack([uv[::5, 0], 1 - uv[::5, 1]], 1), "joints": joints, "weights": weights})
        print("hairs", len(root))
for name in ("near", "middle", "far", "shovel"):
    if name not in ready:
        continue
    groups = [merged(g) for _, g in sorted(ready[name].items())]
    # Fewer triangles cut the lowest points of the soles off. They stand on the ground all the same.
    low = min(p["position"][:, 1].min() for p in groups)
    for p in groups:
        y = p["position"][:, 1]
        p["position"][:, 1] = y - low * np.clip(1 - y / 0.10, 0, 1)
    file.mesh(name, groups, skinned=name != "shovel")
    print(name, sum(len(p["indices"]) for p in groups), "triangles,", sum(len(p["position"]) for p in groups), "points")
print(file.write(OUT), "bytes")
