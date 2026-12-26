"""One texture for the clothes of Einar, with only the pieces that are worn.

    blender -b clothes.blend --python cut.py -- <out.blend> [side of the textures]

Keeps the half of jacket and trousers that `tailor.py` mirrors, packs what is
left into the texture coordinates "Final" and bakes his materials there, from
the shapes with all their wrinkles. Packs the images into the file as
"cloth-colour", "cloth-rough" and "cloth-normal".
"""
import os
import sys

import bpy
import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import export as X
from parts import *
from pieces import half, pieces

args = sys.argv[sys.argv.index("--") + 1:]
OUT, SIDE = args[0], int(args[1]) if len(args) > 1 else 2048
OVER = 1  # 2 bakes finer and averages, and takes 10 GB of memory
scene = bpy.context.scene
# Share of the texture for each area, by how near the eye comes.
SIZE = {"hat": 1.25, "collar": 1.25, "glove": 1.5, "sole": 0.55, "belts": 1.1, "zipper": 0.8, "button": 0.8, "sweater": 1.25,
        "boot_main": 1.1, "pants_main": 0.92}
METAL = ("button", "buckle", "jacket_zipper")

cloth = {}
for o in list(O):
    if o.type != "MESH" or o.name.endswith("-fine"):
        continue
    if o.name.startswith("satchel") or o.name == "fingers":
        continue
    cloth[o.name] = o
for name in ("jacket_main", "pants_main"):
    half(cloth[name])
# Only the collar and the front of the sweater are ever seen, and one sole and one boot.
sweater = cloth["sweater"]
piece, p = pieces(sweater), X.positions(sweater)
kept = np.zeros(len(p), bool)
for k in np.unique(piece):
    v = np.unique([i for f in np.flatnonzero(piece == k) for i in sweater.data.polygons[f].vertices])
    if p[v][:, 2].mean() > 1.42 and abs(p[v][:, 0].mean()) < 0.03:
        kept[v] = True
trim(sweater, kept)
for name in ("boot_main.L", "boot_sole.L"):
    bpy.data.objects.remove(cloth.pop(name))
names = sorted(cloth)


def edit(objects):
    bpy.ops.object.select_all(action="DESELECT")
    for o in objects:
        o.hide_set(False)
        o.select_set(True)
    bpy.context.view_layer.objects.active = objects[0]
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.select_all(action="SELECT")


all_ = [cloth[n] for n in names]
for o in all_:
    uv = np.empty(len(o.data.loops) * 2)
    o.data.uv_layers["UVMap"].data.foreach_get("uv", uv)
    layer = o.data.uv_layers.new(name="Final", do_init=False)
    layer.data.foreach_set("uv", uv)
    o.data.uv_layers.active = layer
    for other in o.data.uv_layers:
        other.active_render = other.name == "UVMap"
edit(all_)
bpy.ops.uv.average_islands_scale()
bpy.ops.object.mode_set(mode="OBJECT")
for o in all_:
    size = next((v for k, v in SIZE.items() if k in o.name), 1.0)
    uv = np.empty(len(o.data.loops) * 2)
    layer = o.data.uv_layers["Final"]
    layer.data.foreach_get("uv", uv)
    layer.data.foreach_set("uv", uv * size * 0.25)
edit(all_)
bpy.ops.uv.pack_islands(rotate=True, scale=True, margin_method="FRACTION", margin=4.0 / SIDE)
bpy.ops.object.mode_set(mode="OBJECT")

scene.render.engine = "CYCLES"
card = bpy.context.preferences.addons["cycles"].preferences
for kind in ("OPTIX", "CUDA", "HIP", "ONEAPI", "METAL"):
    try:
        card.compute_device_type = kind
        break
    except TypeError:
        continue
card.get_devices()
for d in card.devices:
    d.use = d.type != "CPU"
scene.cycles.device = "GPU" if any(d.use for d in card.devices) and os.environ.get("BAKE_ON") != "CPU" else "CPU"
scene.cycles.use_denoising = False
scene.render.use_simplify = False
bake = scene.render.bake
bake.use_clear, bake.margin = False, 0
bake.cage_extrusion, bake.max_ray_distance = 0.005, 0.012
bake.use_pass_direct = bake.use_pass_indirect = False
bake.use_pass_color = True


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


for m in bpy.data.materials:
    if m.node_tree:
        plain(m.node_tree)
big = SIDE * OVER
def aim_at(o, image):
    for m in {s.material for s in o.material_slots if s.material}:
        t = m.node_tree
        n = t.nodes.get("bake target") or t.nodes.new("ShaderNodeTexImage")
        n.name, n.image = "bake target", image
        t.nodes.active = n
        n.select = True


for o in O:
    o.hide_render = True
def spread(a, known, steps):
    """Continue the islands over their edges."""
    a, known = a.astype("f4"), known.copy()
    average = a[known].mean(0)
    for _ in range(steps):
        total, count = np.zeros_like(a), np.zeros(known.shape, "f4")
        for dy, dx in ((0, 1), (0, -1), (1, 0), (-1, 0)):
            k = np.roll(known, (dy, dx), (0, 1))
            total += np.roll(a, (dy, dx), (0, 1)) * k[..., None]
            count += k
        new = ~known & (count > 0)
        a[new] = total[new] / count[new][:, None]
        known |= new
    a[~known] = average
    return a


def keep(name, a):
    i = bpy.data.images.new(name, SIDE, SIDE, alpha=True, float_buffer=False)
    i.colorspace_settings.name = "Non-Color"
    i.alpha_mode = "CHANNEL_PACKED"
    i.pixels.foreach_set(np.concatenate([a, np.ones((SIDE, SIDE, 4 - a.shape[2]))], 2).astype("f4").reshape(-1))
    i.file_format = "PNG"
    i.pack()
    i.use_fake_user = True


def baked(what, kind, samples):
    """One picture at a time, because each of them fills a gigabyte while it is made."""
    image = bpy.data.images.new("big", big, big, alpha=True, float_buffer=True)
    image.colorspace_settings.name = "Non-Color"
    image.pixels.foreach_set(np.zeros(big * big * 4, "f4"))
    scene.cycles.samples = samples
    for name in names:
        o, fine = cloth[name], O.get(name + "-fine")
        o.data.uv_layers.active = o.data.uv_layers["Final"]
        o.hide_render = False
        kept = [s.material for s in o.material_slots]
        bpy.ops.object.select_all(action="DESELECT")
        if fine:
            fine.hide_render = False
            fine.hide_set(False)
            fine.select_set(True)
            for s in o.material_slots:
                s.material = target
        o.select_set(True)
        bpy.context.view_layer.objects.active = o
        bake.use_selected_to_active = bool(fine)
        aim_at(o, image)
        bpy.ops.object.bake(type=kind)
        print("  ", name, flush=True)
        for s, m in zip(o.material_slots, kept):
            s.material = m
        o.hide_render = True
        if fine:
            fine.hide_render = True
    a = np.empty(big * big * 4, "f4")
    image.pixels.foreach_get(a)
    bpy.data.images.remove(image)
    a = np.nan_to_num(a, copy=False, nan=0.0, posinf=1.0, neginf=0.0).reshape(SIDE, OVER, SIDE, OVER, 4)
    cover = a[..., 3:].sum((1, 3))
    a[..., :3] *= a[..., 3:]
    a = a[..., :3].sum((1, 3)) / np.maximum(cover, 1e-6)
    known = cover[..., 0] > 0.5
    print("baked", what, "over", round(100 * known.mean()), "% of the texture")
    if what == "colour":
        a = np.where(a <= 0.0031308, a * 12.92, 1.055 * np.maximum(a, 0) ** (1 / 2.4) - 0.055)
    keep("cloth-" + what, spread(a, known, 16))


target = bpy.data.materials.new("target")
target.use_nodes = True
baked("colour", "DIFFUSE", 16)
baked("rough", "ROUGHNESS", 8)
baked("normal", "NORMAL", 24)
for o in list(O):
    o.hide_render = False
    if o.name.endswith("-fine") and o.name != "fingers-fine" or o.name.startswith("satchel"):
        bpy.data.objects.remove(o)
bpy.ops.outliner.orphans_purge(do_local_ids=True, do_linked_ids=True, do_recursive=True)
bpy.ops.wm.save_as_mainfile(filepath=OUT, compress=True)
