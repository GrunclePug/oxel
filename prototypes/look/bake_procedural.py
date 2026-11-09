"""Bake the look prototype's procedural materials (docs/look.md).

Run with Blender (5.2 here):

    blender -b --factory-startup --python-exit-code 1 \
        --python prototypes/look/bake_procedural.py -- prototypes/look/materials/procedural

Each surface (stone, floor, wood, metal) is a Cycles shader-node tree on a
plane whose UV square is one 2 m tile. Its albedo, height, roughness and
metallic outputs are baked one at a time through an emission shader at
twice the map size, then box-filtered to 512 texels (256 per metre, as the
scanned set). Normals and ambient occlusion are derived from the height in
numpy, with wrap-around, so they tile. Every noise is sampled on a torus in
4D (u and v each go once round a circle), so every map tiles.

The output is the committed layout `oxel look` reads, written with a PNG
writer below rather than Blender's, so a rerun gives identical bytes:
<surface>.base.png (sRGB albedo, AO in alpha) and <surface>.surface.png
(normal x and y in OpenGL convention, roughness, metallic).
"""

import math
import os
import struct
import sys
import zlib

import bpy
import numpy as np

SIZE = 512
BAKE = SIZE * 2
TILE_M = 2.0
TEXELS_PER_M = SIZE / TILE_M
TAU = 2.0 * math.pi


# ---------------------------------------------------------------- nodes


class Tree:
    """A small helper for building one material's node tree."""

    def __init__(self, name):
        self.mat = bpy.data.materials.new(name)
        self.nt = self.mat.node_tree
        for n in list(self.nt.nodes):
            self.nt.nodes.remove(n)
        coords = self.node("ShaderNodeTexCoord")
        sep = self.node("ShaderNodeSeparateXYZ")
        self.link(coords.outputs["UV"], sep.inputs[0])
        self.u = sep.outputs["X"]
        self.v = sep.outputs["Y"]
        self.out = self.node("ShaderNodeOutputMaterial")
        self.emit = self.node("ShaderNodeEmission")
        self.link(self.emit.outputs[0], self.out.inputs["Surface"])

    def node(self, kind):
        return self.nt.nodes.new(kind)

    def link(self, a, b):
        self.nt.links.new(a, b)

    def val(self, x):
        """A socket or a constant, as a socket."""
        if isinstance(x, (int, float)):
            n = self.node("ShaderNodeValue")
            n.outputs[0].default_value = float(x)
            return n.outputs[0]
        return x

    def math(self, op, a, b=None, clamp=False):
        n = self.node("ShaderNodeMath")
        n.operation = op
        n.use_clamp = clamp
        self.link(self.val(a), n.inputs[0])
        if b is not None:
            self.link(self.val(b), n.inputs[1])
        return n.outputs[0]

    def add(self, a, b):
        return self.math("ADD", a, b)

    def mul(self, a, b):
        return self.math("MULTIPLY", a, b)

    def mix(self, a, b, t):
        """a + (b - a) * t, on floats."""
        return self.add(a, self.mul(self.math("SUBTRACT", b, a), t))

    def smooth(self, x, lo, hi):
        n = self.node("ShaderNodeMapRange")
        n.interpolation_type = "SMOOTHSTEP"
        self.link(self.val(x), n.inputs["Value"])
        n.inputs["From Min"].default_value = lo
        n.inputs["From Max"].default_value = hi
        return n.outputs["Result"]

    def rgb(self, r, g, b):
        n = self.node("ShaderNodeCombineXYZ")
        for i, c in enumerate((r, g, b)):
            self.link(self.val(c), n.inputs[i])
        return n.outputs[0]

    def scale_rgb(self, color, k):
        n = self.node("ShaderNodeVectorMath")
        n.operation = "SCALE"
        self.link(color, n.inputs[0])
        self.link(self.val(k), n.inputs["Scale"])
        return n.outputs[0]

    def mix_rgb(self, a, b, t):
        n = self.node("ShaderNodeMix")
        n.data_type = "RGBA"
        self.link(self.val(t), n.inputs["Factor"])
        self.link(a, n.inputs["A"])
        self.link(b, n.inputs["B"])
        return n.outputs["Result"]

    def torus(self, ru, rv, offset=0.0):
        """The UV square on a torus in 4D: (vector, w). A noise of scale 1
        then has about TAU*r features across the tile in each direction."""
        au = self.mul(self.u, TAU)
        av = self.mul(self.v, TAU)
        x = self.mul(self.math("COSINE", au), ru)
        y = self.mul(self.math("SINE", au), ru)
        z = self.mul(self.math("COSINE", av), rv)
        w = self.add(self.mul(self.math("SINE", av), rv), offset)
        vec = self.node("ShaderNodeCombineXYZ")
        self.link(x, vec.inputs[0])
        self.link(y, vec.inputs[1])
        self.link(z, vec.inputs[2])
        return vec.outputs[0], w

    def noise(self, features_u, features_v, detail=4.0, roughness=0.55, offset=0.0):
        vec, w = self.torus(features_u / TAU, features_v / TAU, offset)
        n = self.node("ShaderNodeTexNoise")
        n.noise_dimensions = "4D"
        self.link(vec, n.inputs["Vector"])
        self.link(w, n.inputs["W"])
        n.inputs["Scale"].default_value = 1.0
        n.inputs["Detail"].default_value = detail
        n.inputs["Roughness"].default_value = roughness
        return n.outputs["Fac"]

    def voronoi(self, features, feature, offset=0.0):
        vec, w = self.torus(features / TAU, features / TAU, offset)
        n = self.node("ShaderNodeTexVoronoi")
        n.voronoi_dimensions = "4D"
        n.feature = feature
        self.link(vec, n.inputs["Vector"])
        self.link(w, n.inputs["W"])
        n.inputs["Scale"].default_value = 1.0
        return n

    def bricks(self, width, height, mortar, smooth):
        """Running-bond bricks over the 2 m tile; whole bricks fit it, so it
        tiles. Returns the mortar factor (1 in the joints)."""
        pos = self.node("ShaderNodeCombineXYZ")
        self.link(self.mul(self.u, TILE_M), pos.inputs[0])
        self.link(self.mul(self.v, TILE_M), pos.inputs[1])
        n = self.node("ShaderNodeTexBrick")
        n.offset = 0.5
        n.offset_frequency = 2
        self.link(pos.outputs[0], n.inputs["Vector"])
        n.inputs["Scale"].default_value = 1.0
        n.inputs["Mortar Size"].default_value = mortar
        n.inputs["Mortar Smooth"].default_value = smooth
        n.inputs["Brick Width"].default_value = width
        n.inputs["Row Height"].default_value = height
        n.inputs["Color1"].default_value = (1, 1, 1, 1)
        n.inputs["Color2"].default_value = (1, 1, 1, 1)
        return n.outputs["Fac"]


# ------------------------------------------------------------ materials
# Each returns (tree, outputs) with outputs albedo (linear colour socket),
# height (0..1), roughness, metallic, and the relief depth in metres.


def stone():
    t = Tree("stone")
    mortar = t.bricks(0.5, 0.25, 0.022, 0.4)
    lo = t.noise(3.0, 3.0, detail=2.0)
    hi = t.noise(40.0, 40.0, detail=6.0, roughness=0.6, offset=3.0)
    blocks = t.noise(9.0, 9.0, detail=1.0, offset=7.0)
    wet = t.smooth(t.noise(2.0, 2.0, detail=3.0, offset=11.0), 0.56, 0.64)
    shade = t.mul(t.add(0.55, t.mul(blocks, 0.7)), t.add(0.75, t.mul(hi, 0.5)))
    shade = t.mul(shade, t.add(1.0, t.mul(wet, -0.35)))
    stone_col = t.scale_rgb(t.rgb(0.30, 0.28, 0.26), shade)
    mortar_col = t.scale_rgb(t.rgb(0.16, 0.15, 0.13), t.add(0.7, t.mul(lo, 0.6)))
    albedo = t.mix_rgb(stone_col, mortar_col, mortar)
    height = t.mul(t.math("SUBTRACT", 1.0, mortar), t.add(0.55, t.mul(hi, 0.45)))
    rough = t.mix(t.add(0.78, t.mul(hi, 0.18)), 0.32, wet)
    return t, dict(albedo=albedo, height=height, rough=rough, metal=t.val(0.0), depth=0.025)


def floor():
    t = Tree("floor")
    cells = t.voronoi(5.0, "DISTANCE_TO_EDGE")
    tint = t.voronoi(5.0, "F1")
    groove = t.math("SUBTRACT", 1.0, t.smooth(cells.outputs["Distance"], 0.0, 0.06))
    hi = t.noise(50.0, 50.0, detail=6.0, roughness=0.6, offset=5.0)
    puddle = t.smooth(t.noise(2.5, 2.5, detail=3.0, offset=13.0), 0.6, 0.66)
    sep = t.node("ShaderNodeSeparateColor")
    t.link(tint.outputs["Color"], sep.inputs[0])
    shade = t.mul(t.add(0.7, t.mul(sep.outputs[0], 0.5)), t.add(0.8, t.mul(hi, 0.4)))
    shade = t.mul(shade, t.add(1.0, t.mul(puddle, -0.3)))
    slab = t.scale_rgb(t.rgb(0.27, 0.25, 0.22), shade)
    joint = t.scale_rgb(t.rgb(0.10, 0.09, 0.08), t.add(0.8, t.mul(hi, 0.4)))
    albedo = t.mix_rgb(slab, joint, groove)
    height = t.mul(t.math("SUBTRACT", 1.0, groove), t.add(0.7, t.mul(hi, 0.3)))
    rough = t.mix(t.add(0.7, t.mul(hi, 0.2)), 0.18, puddle)
    return t, dict(albedo=albedo, height=height, rough=rough, metal=t.val(0.0), depth=0.02)


def wood():
    t = Tree("wood")
    joint = t.bricks(1.0, 0.2, 0.008, 0.2)
    grain = t.noise(1.5, 40.0, detail=5.0, roughness=0.5, offset=2.0)
    fine = t.noise(6.0, 120.0, detail=3.0, offset=9.0)
    plank = t.noise(1.0, 10.0, detail=1.0, offset=4.0)
    rings = t.math("SINE", t.mul(t.add(grain, t.mul(plank, 0.5)), 40.0))
    streak = t.add(0.5, t.mul(rings, 0.5))
    shade = t.mul(t.add(0.55, t.mul(streak, 0.35)), t.add(0.75, t.mul(plank, 0.5)))
    shade = t.mul(shade, t.add(0.85, t.mul(fine, 0.3)))
    board = t.scale_rgb(t.rgb(0.26, 0.14, 0.07), shade)
    gap = t.rgb(0.03, 0.02, 0.015)
    albedo = t.mix_rgb(board, gap, joint)
    height = t.mul(t.math("SUBTRACT", 1.0, joint), t.add(0.8, t.mul(streak, 0.2)))
    rough = t.add(0.55, t.mul(t.math("SUBTRACT", 1.0, streak), 0.25))
    return t, dict(albedo=albedo, height=height, rough=rough, metal=t.val(0.0), depth=0.01)


def metal():
    t = Tree("metal")
    lo = t.noise(4.0, 4.0, detail=4.0, roughness=0.6)
    hi = t.noise(60.0, 60.0, detail=6.0, roughness=0.6, offset=6.0)
    rust = t.smooth(t.add(lo, t.mul(hi, 0.25)), 0.55, 0.65)
    iron = t.scale_rgb(t.rgb(0.42, 0.41, 0.40), t.add(0.85, t.mul(hi, 0.3)))
    rust_col = t.scale_rgb(t.rgb(0.32, 0.13, 0.05), t.add(0.6, t.mul(hi, 0.8)))
    albedo = t.mix_rgb(iron, rust_col, rust)
    height = t.add(t.mul(rust, t.add(0.4, t.mul(hi, 0.6))), t.mul(hi, 0.15))
    rough = t.mix(t.add(0.3, t.mul(hi, 0.15)), 0.88, rust)
    metal = t.math("SUBTRACT", 1.0, rust)
    return t, dict(albedo=albedo, height=height, rough=rough, metal=metal, depth=0.004)


# ---------------------------------------------------------------- baking


def setup():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 1
    scene.cycles.use_denoising = False
    scene.cycles.seed = 0
    scene.render.bake.margin = 0
    bpy.ops.mesh.primitive_plane_add(size=TILE_M)
    return bpy.context.active_object


def bake(plane, tree, socket):
    """Bakes `socket` through the emission shader: a (BAKE, BAKE, 3) array,
    rows top-down (v up the image)."""
    img = bpy.data.images.new("bake", BAKE, BAKE, float_buffer=True)
    img.colorspace_settings.name = "Non-Color"
    tex = tree.node("ShaderNodeTexImage")
    tex.image = img
    tree.nt.nodes.active = tex
    tree.link(socket, tree.emit.inputs["Color"])
    plane.data.materials.clear()
    plane.data.materials.append(tree.mat)
    bpy.ops.object.bake(type="EMIT")
    px = np.empty(BAKE * BAKE * 4, dtype=np.float32)
    img.pixels.foreach_get(px)
    tree.nt.nodes.remove(tex)
    bpy.data.images.remove(img)
    a = px.reshape(BAKE, BAKE, 4)[::-1, :, :3].astype(np.float64)
    # Box filter to the map size.
    return a.reshape(SIZE, 2, SIZE, 2, 3).mean(axis=(1, 3))


def blur(h, r):
    """Box blur with wrap-around, radius r texels."""
    acc = np.zeros_like(h)
    for dy in range(-r, r + 1):
        acc += np.roll(h, dy, axis=0)
    h2 = acc / (2 * r + 1)
    acc = np.zeros_like(h)
    for dx in range(-r, r + 1):
        acc += np.roll(h2, dx, axis=1)
    return acc / (2 * r + 1)


def derive(height, depth):
    """OpenGL normals and occlusion from a 0..1 height of `depth` metres."""
    h = height * depth * TEXELS_PER_M  # in texels
    dx = (np.roll(h, -1, axis=1) - np.roll(h, 1, axis=1)) / 2.0
    # Rows go down the image; +y points up it.
    dy = (np.roll(h, 1, axis=0) - np.roll(h, -1, axis=0)) / 2.0
    n = np.stack([-dx, -dy, np.ones_like(h)], axis=-1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    cavity = np.maximum(blur(height, 6) - height, 0.0) + 0.5 * np.maximum(
        blur(height, 2) - height, 0.0
    )
    ao = np.clip(1.0 - 2.2 * cavity, 0.25, 1.0)
    return n, ao


def to_srgb(c):
    c = np.clip(c, 0.0, 1.0)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * np.power(c, 1.0 / 2.4) - 0.055)


def byte(x):
    return np.clip(np.round(np.asarray(x) * 255.0), 0, 255).astype(np.uint8)


def write_png(path, rgba):
    """An 8-bit RGBA PNG with the Sub filter on every row, deterministic."""
    h, w, _ = rgba.shape
    rows = rgba.astype(np.int16)
    sub = rows.copy()
    sub[:, 1:, :] = rows[:, 1:, :] - rows[:, :-1, :]
    sub = (sub % 256).astype(np.uint8).reshape(h, w * 4)
    raw = np.concatenate([np.ones((h, 1), dtype=np.uint8), sub], axis=1).tobytes()

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(raw, 9))
    png += chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(png)


def main():
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    out = argv[0] if argv else "prototypes/look/materials/procedural"
    os.makedirs(out, exist_ok=True)
    plane = setup()
    for name, build in [("stone", stone), ("floor", floor), ("wood", wood), ("metal", metal)]:
        tree, o = build()
        albedo = bake(plane, tree, o["albedo"])
        height = bake(plane, tree, o["height"])[..., 0]
        rough = bake(plane, tree, o["rough"])[..., 0]
        metal_map = bake(plane, tree, o["metal"])[..., 0]
        normal, ao = derive(height, o["depth"])
        base = np.concatenate([byte(to_srgb(albedo)), byte(ao)[..., None]], axis=-1)
        surface = np.stack(
            [
                byte(normal[..., 0] * 0.5 + 0.5),
                byte(normal[..., 1] * 0.5 + 0.5),
                byte(rough),
                byte(metal_map),
            ],
            axis=-1,
        )
        write_png(os.path.join(out, f"{name}.base.png"), base)
        write_png(os.path.join(out, f"{name}.surface.png"), surface)
        print(f"{name}: baked")


main()
