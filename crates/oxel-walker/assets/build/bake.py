"""Fewer triangles, one atlas for each layer, and the file.

    blender -b dressed.blend --python bake.py -- <person.glb> [side of the textures] [blend to keep]

Colours, normals and occlusion of the fine parts are baked onto the coarse
ones with Cycles.
"""
import io
import math
import os
import sys

import bpy
import numpy as np
from PIL import Image

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import export as X

args = sys.argv[sys.argv.index("--") + 1:]
OUT, SIDE = args[0], int(args[1]) if len(args) > 1 else 2048
KEEP = args[2] if len(args) > 2 else None
AT_SHOVEL = np.array([2.0, 0, 0])
FAR = 0.115
scene = bpy.context.scene
fine = list(bpy.data.collections["Fine"].objects)


def overlap(o):
    """Share of the texture that more than one triangle claims."""
    side = 384
    m = o.data
    m.calc_loop_triangles()
    loops = np.empty(len(m.loop_triangles) * 3, int)
    m.loop_triangles.foreach_get("loops", loops)
    uv = np.empty(len(m.loops) * 2)
    m.uv_layers["src"].data.foreach_get("uv", uv)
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
        o.select_set(True)
    bpy.context.view_layer.objects.active = objects[0]
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.select_all(action="SELECT")


coarse = {}
for o in fine:
    low = X.copy(o, o.name + "-low")
    X.reduce(low, int(o["budget"]))
    doubled, outside = overlap(low)
    layer = low.data.uv_layers.new(name="UVMap")
    low.data.uv_layers.active = layer
    print(f"{o.name:14} {X.triangles(low):6} triangles, {100 * doubled:.0f} % of the texture used twice")
    if doubled > 0.03 or outside:
        edit([low])
        bpy.ops.uv.smart_project(angle_limit=math.radians(66), island_margin=0.002)
        bpy.ops.object.mode_set(mode="OBJECT")
    else:
        uv = np.empty(len(low.data.loops) * 2)
        low.data.uv_layers["src"].data.foreach_get("uv", uv)
        layer = low.data.uv_layers["UVMap"]
        layer.data.foreach_set("uv", uv)
    low.data.shade_smooth()
    coarse[o.name] = low

layers = [[o for o in fine if int(o.get("layer", 0)) == k] for k in (0, 1)]
layers = [parts for parts in layers if parts]
for parts in layers:
    lows = [coarse[o.name] for o in parts]
    edit(lows)
    bpy.ops.uv.average_islands_scale()
    bpy.ops.object.mode_set(mode="OBJECT")
    for o, low in zip(parts, lows):
        uv = np.empty(len(low.data.loops) * 2)
        layer = low.data.uv_layers["UVMap"]
        layer.data.foreach_get("uv", uv)
        layer.data.foreach_set("uv", uv * float(o.get("size", 1.0)) * 0.25)
    edit(lows)
    bpy.ops.uv.pack_islands(rotate=True, scale=True, margin_method="FRACTION", margin=5.0 / SIDE)
    bpy.ops.object.mode_set(mode="OBJECT")

def lip(o):
    """Turn open edges in, so that the cloth has a thickness. The turned part
    takes the colour of the edge."""
    import bmesh
    b = bmesh.new()
    b.from_mesh(o.data)
    uvs = b.loops.layers.uv.active
    weights = b.verts.layers.deform.verify()
    b.normal_update()
    ring = [e for e in b.edges if e.is_boundary]
    # Which way the cloth goes on from its edge.
    inward = {}
    for e in ring:
        f = e.link_faces[0]
        middle = (e.verts[0].co + e.verts[1].co) / 2
        along = (e.verts[1].co - e.verts[0].co).normalized()
        d = f.calc_center_median() - middle
        d -= along * d.dot(along)
        for v in e.verts:
            inward[v] = inward.get(v, d * 0) + d.normalized()
    at = {v: next(l[uvs].uv.copy() for l in v.link_loops) for v in inward}
    last = {v: v for v in inward}
    for deep, sunk in ((0.0, 0.0035), (0.024, 0.0055)):
        new = {}
        for v in inward:
            q = b.verts.new(v.co + inward[v].normalized() * deep - v.normal * sunk)
            for g, x in v[weights].items():
                q[weights][g] = x
            new[v] = q
        for e in ring:
            u, v = e.verts
            # Opposite to the face on the other side of the edge.
            l = next(l for l in e.link_loops)
            if l.vert is not u:
                u, v = v, u
            f = b.faces.new((last[v], last[u], new[u], new[v]))
            f.smooth = True
            for l, w in zip(f.loops, (v, u, u, v)):
                l[uvs].uv = at[w]
        last = new
    b.to_mesh(o.data)
    b.free()


# How the fine parts look -----------------------------------------------------------
def mean_of(image):
    a = np.array(image.pixels[:]).reshape(-1, image.channels)
    c = a[:, :3]
    c = np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)
    return float((c @ [0.2126, 0.7152, 0.0722])[a[:, -1] > 0.5].mean())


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
    colour, grey, photo = attribute("tint"), None, None
    if "photo" in o:
        photo = picture(o["photo"])
        bw = new("ShaderNodeRGBToBW")
        link(photo.outputs["Color"], bw.inputs[0])
        grey = bw.outputs[0]
        if int(o.get("layer", 0)) == 1:
            colour = times(colour, photo.outputs["Color"])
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
    end = new("ShaderNodeOutputMaterial")
    solid = new("ShaderNodeBsdfPrincipled")
    if normal:
        link(normal, solid.inputs["Normal"])
    emit = new("ShaderNodeEmission")
    outputs["color"], outputs["finish"] = colour, attribute("finish")
    if "coverage" in o:
        outputs["coverage"] = photo.outputs["Alpha"]
    o.data.materials.clear()
    o.data.materials.append(m)

    def show(what):
        if what in ("normal", "ao"):
            link(solid.outputs[0], end.inputs["Surface"])
        else:
            link(outputs[what], emit.inputs["Color"])
            link(emit.outputs[0], end.inputs["Surface"])
    return show, set(outputs)


shows = {o.name: look(o) for o in fine}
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
world = bpy.data.worlds.new("Reach of the occlusion")
scene.world = world
world.light_settings.distance = 0.12
bake = scene.render.bake
bake.use_selected_to_active, bake.use_clear, bake.margin = True, False, 0
bake.cage_extrusion, bake.max_ray_distance = 0.006, 0.016
if hasattr(bake, "margin_type"):
    bake.margin_type = "EXTEND"
for low in coarse.values():
    low.hide_render = True


def baked(parts, what, samples):
    image = bpy.data.images.new(f"{what}", SIDE, SIDE, alpha=True, float_buffer=True)
    image.colorspace_settings.name = "Non-Color"
    image.pixels.foreach_set(np.zeros(SIDE * SIDE * 4, "f4"))
    scene.cycles.samples = samples
    for o in parts:
        show, has = shows[o.name]
        if what not in ("normal", "ao") and what not in has:
            continue
        for q in fine:
            if what == "ao":
                shows[q.name][0]("ao")
        show(what)
        low = coarse[o.name]
        m = bpy.data.materials.new("target")
        m.use_nodes = True
        node = m.node_tree.nodes.new("ShaderNodeTexImage")
        node.image = image
        m.node_tree.nodes.active = node
        low.data.materials.clear()
        low.data.materials.append(m)
        low.data.uv_layers.active = low.data.uv_layers["UVMap"]
        low.data.uv_layers["UVMap"].active_render = True
        low.hide_render = False
        bpy.ops.object.select_all(action="DESELECT")
        o.select_set(True)
        low.select_set(True)
        bpy.context.view_layer.objects.active = low
        bpy.ops.object.bake(type={"normal": "NORMAL", "ao": "AO"}.get(what, "EMIT"))
        low.hide_render = True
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


def encoded(a, kind, quality=90):
    f = io.BytesIO()
    i = Image.fromarray(np.round(np.clip(a, 0, 1) * 255).astype("u1"))
    if kind == "PNG":
        i.save(f, "PNG", optimize=True)
        return "image/png", f.getvalue()
    i.save(f, "JPEG", quality=quality, subsampling=0, optimize=True)
    return "image/jpeg", f.getvalue()


file = X.glb.Glb()
file.bones(X.bones(bpy.data.objects["Bones"]))
for k, parts in enumerate(layers):
    colour, finish = baked(parts, "color", 8), baked(parts, "finish", 4)
    normal, ao = baked(parts, "normal", 8), baked(parts, "ao", 64)
    known = colour[..., 3] > 0.5
    print("layer", k, "uses", round(100 * known.mean()), "% of the texture")
    c = np.clip(colour[..., :3], 0, 1)
    c = np.where(c <= 0.0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - 0.055)
    c = spread(c, known, 24)
    f = spread(np.stack([ao[..., 0], finish[..., 1], finish[..., 2]], -1), known, 24)
    n = spread(normal[..., :3], known, 24)
    if k == 1:
        cover = np.ones((SIDE, SIDE, 1))
        a = baked(parts, "coverage", 16)
        cards = a[..., 3] > 0.5
        cover[cards, 0] = a[cards, 0]
        base = encoded(np.concatenate([c, cover], -1), "PNG")
    else:
        base = encoded(c, "JPEG", 90)
    images = base, encoded(f, "JPEG", 88), encoded(n, "JPEG", 92)
    print([len(i[1]) for i in images])
    folder = os.path.dirname(os.path.abspath(KEEP)) if KEEP else None
    if folder:
        for name, i in zip(("base", "finish", "normal"), images):
            with open(f"{folder}/{name}{k}.{i[0][6:]}", "wb") as g:
                g.write(i[1])
    file.material(("outfit", "head")[k], *images, holes=k == 1)


for o in fine:
    if o.get("lip"):
        low = coarse[o.name]
        low.data.uv_layers.active = low.data.uv_layers["UVMap"]
        lip(low)


def merged(parts):
    out = dict(parts[0])
    start = np.cumsum([0] + [len(p["position"]) for p in parts])
    for key in ("position", "normal", "tangent", "uv", "joints", "weights"):
        out[key] = np.concatenate([p[key] for p in parts])
    out["indices"] = np.concatenate([p["indices"] + s for p, s in zip(parts, start)])
    out["position"][:, 1] = np.maximum(out["position"][:, 1], 0)
    return out


for name, share in (("near", 1.0), ("far", FAR), ("shovel", 1.0)):
    groups = {}
    for o in fine:
        if (o["kind"] == "shovel") != (name == "shovel") or (name == "far" and o["kind"] == "hair"):
            continue
        low = coarse[o.name]
        if share < 1:
            low = X.copy(low)
            X.reduce(low, max(24, int(X.triangles(low) * share)))
        k = int(o.get("layer", 0))
        kind = "body" if name == "shovel" else o["kind"]
        a = X.arrays(low, material=k, kind=kind)
        if name == "shovel":
            a["position"] = a["position"] - AT_SHOVEL
            a["joints"][:], a["weights"][:] = 0, [1, 0, 0, 0]
        groups.setdefault((kind, k), []).append(a)
    ready = [merged(g) for _, g in sorted(groups.items())]
    file.mesh(name, ready, skinned=name != "shovel")
    print(name, sum(len(p["indices"]) for p in ready), "triangles,", sum(len(p["position"]) for p in ready), "points")
print(file.write(OUT), "bytes")
if KEEP:
    bpy.ops.wm.save_as_mainfile(filepath=KEEP, compress=True)
