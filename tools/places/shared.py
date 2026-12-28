"""What the makers of rocks and furniture share. Runs inside Blender 5.3.

Blender has Z up and shows its front along -Y. The files have Y up and +Z front,
so (x, y, z) becomes (x, z, -y) in `save`.
"""
import json
import os
import pathlib
import sys

import bpy
import numpy as np

CACHE = pathlib.Path(os.environ.get("TERRAIN_ASSETS", "~/.cache/terrain-assets")).expanduser()
SCANS = CACHE / "polyhaven/4k"
MODELS = CACHE / "polyhaven/2k-models"
TEXTURES = CACHE / "polyhaven/2k-textures"


def arguments():
    """The folder to write to, and the names asked for."""
    folder, *names = sys.argv[sys.argv.index("--") + 1:]
    folder = pathlib.Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    return folder, names


def fresh():
    """An empty scene that bakes on the graphics card, or on the processor without one."""
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    cycles = bpy.context.preferences.addons["cycles"].preferences
    cycles.compute_device_type = "OPTIX"
    cycles.get_devices()
    for device in cycles.devices:
        device.use = device.type == "OPTIX"
    scene.cycles.device = "GPU" if any(d.use for d in cycles.devices) else "CPU"
    scene.world = bpy.data.worlds.new("world")
    return scene


def only(obj):
    """Selects this object and nothing else."""
    # Removed objects stay in the list as nothing until the update.
    bpy.context.view_layer.update()
    for other in bpy.context.view_layer.objects:
        other.select_set(False)
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj


def changed(obj, kind, **settings):
    """Puts one modifier on and applies it."""
    modifier = obj.modifiers.new(kind, kind)
    for key, value in settings.items():
        setattr(modifier, key, value)
    only(obj)
    bpy.ops.object.modifier_apply(modifier=modifier.name)


def packed(obj, margin):
    """Lays the pieces of the active texture layer into the square. The packer of Blender leaves
    half of it empty with some shapes and settings, so this takes the best of several tries."""
    mesh = obj.data
    layer = mesh.uv_layers.active.name
    loops = len(mesh.loops)
    first = np.empty(loops * 2, np.float32)
    mesh.uv_layers[layer].uv.foreach_get("vector", first)
    mesh.calc_loop_triangles()
    corner = np.empty(len(mesh.loop_triangles) * 3, np.int32)
    mesh.loop_triangles.foreach_get("loops", corner)

    def run(turn, shape):
        mesh.uv_layers[layer].uv.foreach_set("vector", first)
        only(obj)
        bpy.ops.object.mode_set(mode="EDIT")
        bpy.ops.mesh.select_all(action="SELECT")
        bpy.ops.uv.select_all(action="SELECT")
        bpy.ops.uv.pack_islands(margin=margin, margin_method="FRACTION", rotate=True, rotate_method=turn, scale=True, shape_method=shape)
        bpy.ops.object.mode_set(mode="OBJECT")
        uv = np.empty(loops * 2, np.float32)
        mesh.uv_layers[layer].uv.foreach_get("vector", uv)
        uv = uv.reshape(-1, 2)
        a, b, c = uv[corner].reshape(-1, 3, 2).transpose(1, 0, 2)
        area = np.abs((b - a)[:, 0] * (c - a)[:, 1] - (b - a)[:, 1] * (c - a)[:, 0]).sum() / 2
        return (area if uv.min() > -1e-5 and uv.max() < 1 + 1e-5 else 0), uv.ravel()
    best = max((run(turn, shape) for turn in ("ANY", "AXIS_ALIGNED", "CARDINAL") for shape in ("CONCAVE", "CONVEX", "AABB")), key=lambda r: r[0])
    mesh.uv_layers[layer].uv.foreach_set("vector", best[1])
    print(f"PACKED {best[0]:.0%} of the texture", flush=True)


class Look:
    """A material as nodes, written as calls. Colours are linear."""

    def __init__(self, name):
        self.material = bpy.data.materials.new(name)
        self.material.use_nodes = True
        self.tree = self.material.node_tree
        self.shader = next(n for n in self.tree.nodes if n.type == "BSDF_PRINCIPLED")

    def node(self, kind, inputs=(), **settings):
        """`inputs` maps the place or the name of an input to a value or an output."""
        node = self.tree.nodes.new(kind)
        for key, value in settings.items():
            setattr(node, key, value)
        for key, value in dict(inputs).items():
            self.put(node.inputs[key], value)
        return node

    def put(self, socket, value):
        if isinstance(value, bpy.types.NodeSocket):
            self.tree.links.new(value, socket)
        elif socket.type == "RGBA" and not isinstance(value, (int, float)):
            socket.default_value = (*value, 1)[:4]
        elif socket.type == "RGBA":
            socket.default_value = (value, value, value, 1)
        else:
            socket.default_value = value

    def math(self, what, a, b=0.0, c=0.0, clamp=False):
        return self.node("ShaderNodeMath", {0: a, 1: b, 2: c}, operation=what, use_clamp=clamp).outputs[0]

    def mix(self, amount, a, b, blend="MIX"):
        node = self.node("ShaderNodeMix", data_type="RGBA", blend_type=blend)
        inputs = [s for s in node.inputs if s.type == "RGBA"]
        self.put(node.inputs[0], amount)
        self.put(inputs[0], a)
        self.put(inputs[1], b)
        return next(s for s in node.outputs if s.type == "RGBA")

    def step(self, value, low, high, to_low=0.0, to_high=1.0):
        """A soft step from `low` to `high`."""
        inputs = {0: value, 1: low, 2: high, 3: to_low, 4: to_high}
        return self.node("ShaderNodeMapRange", inputs, interpolation_type="SMOOTHSTEP").outputs[0]

    def noise(self, size, detail=5.0, rough=0.55, seed=0.0, at=None, stretch=(1, 1, 1)):
        """Noise with lumps of `size` metres, about 0.5 in the middle."""
        at = at or self.node("ShaderNodeTexCoord").outputs["Object"]
        at = self.node("ShaderNodeMapping", {"Vector": at, "Location": (seed, seed * 1.7, -seed), "Scale": stretch})
        inputs = {"Vector": at.outputs[0], "Scale": 1 / size, "Detail": detail, "Roughness": rough}
        return self.node("ShaderNodeTexNoise", inputs).outputs[0]

    def picture(self, path, at=None, data=False, around=False, scale=(1, 1, 1), moved=(0, 0, 0)):
        """A texture file. `around` projects it from three sides."""
        image = bpy.data.images.load(str(path), check_existing=True)
        image.colorspace_settings.name = "Non-Color" if data else "sRGB"
        node = self.node("ShaderNodeTexImage", image=image)
        if around:
            node.projection, node.projection_blend = "BOX", 0.3
            at = self.node("ShaderNodeTexCoord").outputs["Object"]
        if at is not None:
            at = self.node("ShaderNodeMapping", {"Vector": at, "Scale": scale, "Location": moved})
            self.tree.links.new(at.outputs[0], node.inputs[0])
        return node.outputs[0]

    def light(self, colour):
        """How bright a colour is."""
        return self.node("ShaderNodeRGBToBW", {0: colour}).outputs[0]

    def finish(self, colour, rough, metal=0.0, normal=None):
        self.put(self.shader.inputs["Base Color"], colour)
        self.put(self.shader.inputs["Roughness"], rough)
        self.put(self.shader.inputs["Metallic"], metal)
        if normal is not None:
            self.put(self.shader.inputs["Normal"], normal)
        return self.material

    def bump(self, height, strength, distance, under=None):
        inputs = {"Height": height, "Strength": strength, "Distance": distance}
        if under is not None:
            inputs["Normal"] = under
        return self.node("ShaderNodeBump", inputs).outputs[0]


def shown(material, channel):
    """Lets the material glow with one of its own inputs, for the bake. Returns the way back."""
    tree = material.node_tree
    shader = next(n for n in tree.nodes if n.type == "BSDF_PRINCIPLED")
    output = next(n for n in tree.nodes if n.type == "OUTPUT_MATERIAL")
    glow = tree.nodes.new("ShaderNodeEmission")
    made = [glow]

    def feed(name, socket):
        source = shader.inputs[name]
        if source.is_linked:
            tree.links.new(source.links[0].from_socket, socket)
        else:
            socket.default_value = source.default_value
    if channel == "colour":
        feed("Base Color", glow.inputs[0])
    else:
        both = tree.nodes.new("ShaderNodeCombineColor")
        made.append(both)
        feed("Roughness", both.inputs[1])
        feed("Metallic", both.inputs[2])
        tree.links.new(both.outputs[0], glow.inputs[0])
    tree.links.new(glow.outputs[0], output.inputs[0])

    def back():
        tree.links.new(shader.outputs[0], output.inputs[0])
        for node in made:
            tree.nodes.remove(node)
    return back


def filled(pixels):
    """Spreads the colours into the empty parts, so that small mip levels stay clean."""
    levels = [pixels]
    while levels[-1].shape[0] > 1:
        p = levels[-1]
        p = p[0::2, 0::2] + p[1::2, 0::2] + p[0::2, 1::2] + p[1::2, 1::2]
        levels.append(p / np.maximum(p[..., 3:], 1))
    for fine, coarse in zip(levels[-2::-1], levels[:0:-1]):
        fine += (1 - np.minimum(fine[..., 3:], 1)) * coarse.repeat(2, 0).repeat(2, 1)
    return pixels[..., :3]


def bake(low, size, high=None, reach=0.0, shade=1.0):
    """The three textures of `low`, from its own materials or from those of `high`.

    `reach`: how far the two surfaces may lie apart. `shade`: how far crevices look for light, in m.
    """
    scene = bpy.context.scene
    scene.world.light_settings.distance = shade
    settings = scene.render.bake
    settings.margin, settings.margin_type = size // 24, "EXTEND"
    settings.use_clear = False
    settings.use_selected_to_active = high is not None
    settings.cage_extrusion, settings.max_ray_distance = reach, reach * 2.5
    settings.normal_space, settings.normal_g = "TANGENT", "POS_Y"
    if high is not None:
        low.data.materials.clear()
        low.data.materials.append(Look("target").material)
    only(low)
    if high is not None:
        high.select_set(True)
    sources = [m for m in (high or low).data.materials if m]

    def run(kind, samples, channel=None):
        image = bpy.data.images.new("bake", size, size, alpha=True, float_buffer=True)
        image.generated_color = (0, 0, 0, 0)
        image.colorspace_settings.name = "Non-Color"
        for material in low.data.materials:
            node = material.node_tree.nodes.new("ShaderNodeTexImage")
            node.image = image
            material.node_tree.nodes.active = node
        ways_back = [shown(m, channel) for m in sources] if channel else []
        scene.cycles.samples = samples
        bpy.ops.object.bake(type=kind)
        for back in ways_back:
            back()
        for material in low.data.materials:
            material.node_tree.nodes.remove(material.node_tree.nodes.active)
        pixels = np.empty(size * size * 4, np.float32)
        image.pixels.foreach_get(pixels)
        bpy.data.images.remove(image)
        return filled(pixels.reshape(size, size, 4)[::-1].copy())
    colour = np.clip(run("EMIT", 8, "colour"), 0, 1)
    finish = np.clip(run("EMIT", 4, "finish"), 0, 1)
    finish[..., 0] = np.clip(run("AO", 96), 0, 1)[..., 0]
    normal = run("NORMAL", 16)
    normal = normal * 2 - 1
    normal /= np.maximum(np.linalg.norm(normal, axis=2, keepdims=True), 1e-6)
    # Where two parts touch, the rounding of the edges sees the other one from behind. Flat there.
    normal[normal[..., 2] < 0.15] = (0, 0, 1)
    colour = np.where(colour < 0.0031308, colour * 12.92, 1.055 * colour ** (1 / 2.4) - 0.055)
    whole = lambda a: (np.clip(a, 0, 1) * 255 + 0.5).astype(np.uint8)
    return {"colour": whole(colour), "normal": whole(normal / 2 + 0.5), "finish": whole(finish)}


def corners(obj):
    """Position, normal and texture place of each corner of each triangle, Z up."""
    mesh = obj.data
    mesh.calc_loop_triangles()
    loops = np.empty(len(mesh.loop_triangles) * 3, np.int32)
    mesh.loop_triangles.foreach_get("loops", loops)
    of = np.empty(len(mesh.loops), np.int32)
    mesh.loops.foreach_get("vertex_index", of)
    place = np.empty(len(mesh.vertices) * 3, np.float32)
    mesh.vertices.foreach_get("co", place)
    normal = np.empty(len(mesh.loops) * 3, np.float32)
    mesh.corner_normals.foreach_get("vector", normal)
    uv = np.empty(len(mesh.loops) * 2, np.float32)
    mesh.uv_layers["atlas"].uv.foreach_get("vector", uv)
    return (place.reshape(-1, 3)[of[loops]], normal.reshape(-1, 3)[loops], uv.reshape(-1, 2)[loops])


def turned(a):
    """From Z up to Y up."""
    return np.stack([a[..., 0], a[..., 2], -a[..., 1]], -1)


def save(folder, name, maps, parts, hulls=(), **facts):
    """Writes what `pack.py` makes a file from.

    `parts`: for each detail the three arrays of `corners`. `hulls`: clouds of points, one for each
    convex shell. Without any, `pack.py` finds them. `facts`: what it has to know.
    """
    arrays = {f"map_{k}": v for k, v in maps.items()}
    for detail, (place, normal, uv) in parts.items():
        arrays[f"{detail}_place"], arrays[f"{detail}_normal"] = turned(place), turned(normal)
        arrays[f"{detail}_uv"] = np.stack([uv[:, 0], 1 - uv[:, 1]], 1)
    for i, points in enumerate(hulls):
        arrays[f"hull_{i:03}"] = turned(np.asarray(points, np.float32))
    np.savez(folder / f"{name}.npz", facts=json.dumps(facts), **arrays)
    print("MADE", name, {k: len(v[0]) // 3 for k, v in parts.items()}, flush=True)
