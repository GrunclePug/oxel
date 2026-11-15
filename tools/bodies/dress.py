# Dresses a MakeHuman body for a game on oxel and exports it (SPEC 9.6): the
# generic half of every game's `bodies/<name>.py`. The game script names its
# sliders, its proxies and their maps, and any mesh edits as hooks, then calls
# `export(Body(...))`; this module does the rest:
#
#   - creates the body with MPFB2, fits MPFB's game-engine rig to it and puts
#     its feet on the ground through the rig, facing -Z, at the given height;
#   - fits each MakeHuman proxy (.mhclo) to it and weights it from the body;
#   - tags the body faces under each garment's delete group `skin~<garments>`;
#   - decimates every part to its three levels, named `<part>.lodK`;
#   - packs each part's maps into a map set,
#     `assets/material/<name>_<part>.{base,surface}.png`;
#   - exports `assets/body/<name>.glb` and writes `assets/body/SOURCES-<name>.txt`
#     with every input's URL, licence and SHA-256 and every output's SHA-256.
#
# The MakeHuman system assets are read from `target/makehuman-src` in the
# oxel checkout this file is in; `tools/bodies/fetch_makehuman.py <oxel>`
# fetches them. Run from Blender with MPFB2 enabled:
#
#   blender -b --python-exit-code 1 --python bodies/<name>.py -- assets/body/<name>.glb
#
# where the game script finds this module through $OXEL (the oxel checkout)
# and imports it; see docs/bodies.md.

import hashlib
import json
import math
import os
import struct
import sys
import zlib
from dataclasses import dataclass, field

import bpy
import numpy as np
from bl_ext.blender_org.mpfb.services.humanservice import HumanService

# The oxel checkout: two levels above this file.
OXEL = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
# The fetched system assets (tools/bodies/fetch_makehuman.py).
SRC = os.path.join(OXEL, "target", "makehuman-src")
FETCH = os.path.join(OXEL, "tools", "bodies", "fetch_makehuman.py")
PACK_URL = (
    "https://files.makehumancommunity.org/asset_packs/"
    "makehuman_system_assets/makehuman_system_assets_cc0.zip"
)
PACK_JSON = "packs/makehuman_system_assets.json"

# MakeHuman's macro sliders at their defaults (0..1); gender 0 is the female
# end, 1 the male.
DEFAULT_MACROS = {
    "gender": 0.0,
    "age": 0.5,
    "muscle": 0.5,
    "weight": 0.5,
    "proportions": 0.5,
    "height": 0.5,
    "cupsize": 0.5,
    "firmness": 0.5,
    "race": {"asian": 0.33, "caucasian": 0.33, "african": 0.33},
}


@dataclass
class Maps:
    """A material's map set: its size in texels (a divisor of the source's),
    roughness, and what its base alpha holds: "ao" (the source's AO map, or
    1) or "cutout" (the texture's coverage). `relief` > 0 derives normals
    from the albedo's fine relief when the source has no normal map."""

    size: int
    roughness: float
    alpha: str = "ao"
    relief: float = 0.0


@dataclass
class Part:
    """A MakeHuman proxy worn by the body. `kind` is MakeHuman's asset type
    (Eyes, Eyebrows, Eyelashes, Hair, Clothes); `mhclo` and `mhmat` are paths
    in the system assets (`mhmat` None: the .mhclo's own); `cap` is the most
    triangles its full detail keeps; a garment hides the skin it covers."""

    name: str
    kind: str
    mhclo: str
    maps: Maps
    mhmat: str | None = None
    cap: int | None = None
    garment: bool = False


@dataclass
class Body:
    """What a game's body script describes. `hooks` maps a part name to a
    function `hook(ctx, part)` run on the fitted, unrigged-in-place meshes
    before the skin is tagged; `ctx` is a `Fitted`."""

    name: str
    skin: str
    skin_maps: Maps
    parts: list
    macros: dict = field(default_factory=lambda: dict(DEFAULT_MACROS))
    height: float = 1.7
    body_levels: list = field(default_factory=lambda: [12000, 6000, 3000])
    part_levels: list = field(default_factory=lambda: [1.0, 0.5, 0.25])
    hooks: dict = field(default_factory=dict)
    # Who SOURCES-<name>.txt says the files are for, for example "the demo's woman".
    who: str | None = None


@dataclass
class Fitted:
    """A hook's view of the body: the body object, the low and high z of its
    own vertices (helpers left out), and each part's object and delete group
    name (`Delete.<asset>`, a vertex group on the body, possibly absent)."""

    body: object
    zmin: float
    zmax: float
    objs: dict
    delete: dict


def output_path():
    """The output .glb from the command line after `--`."""
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    if len(argv) != 1:
        raise SystemExit("usage: blender -b --python bodies/<name>.py -- <out.glb>")
    return os.path.abspath(argv[0])


def select_only(*objs):
    bpy.ops.object.select_all(action="DESELECT")
    for obj in objs:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]


def triangles(obj):
    return sum(len(p.vertices) - 2 for p in obj.data.polygons)


def sha256(path):
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


class Sources:
    """The third-party files used, each checked to be CC0."""

    def __init__(self, src):
        self.src = src
        index = os.path.join(src, PACK_JSON)
        if not os.path.exists(index):
            raise SystemExit(f"{src}: no system assets; run python3 {FETCH} {OXEL}")
        with open(index, encoding="utf-8") as f:
            self.pack = json.load(f)
        self.files = []

    def use(self, rel):
        path = os.path.join(self.src, rel)
        if not os.path.exists(path):
            raise SystemExit(f"{rel}: missing from {self.src}; run tools/bodies/fetch_makehuman.py")
        # The asset's entry in the pack's index says CC0, and so does the
        # file's own header where it has one (text files).
        asset = os.path.basename(os.path.dirname(rel))
        if rel.startswith("eyes/materials/"):
            # brown.mhmat and its brown_eye.png are the asset "brown".
            asset = os.path.splitext(os.path.basename(rel))[0].removesuffix("_eye")
        entry = self.pack.get(asset)
        if entry is None or entry.get("license") != "CC0":
            raise SystemExit(f"{rel}: the pack index doesn't list {asset!r} as CC0")
        if rel.endswith((".mhclo", ".mhmat", ".obj")):
            with open(path, encoding="utf-8", errors="replace") as f:
                head = f.read(2000)
            if "released as CC0" not in head and rel.endswith((".mhclo", ".mhmat")):
                raise SystemExit(f"{rel}: its header doesn't say it was released as CC0")
        if rel not in [r for r, _ in self.files]:
            self.files.append((rel, sha256(path)))
        return path


def mhmat(sources, rel):
    """A .mhmat's texture file names, by key."""
    path = sources.use(rel)
    out = {}
    with open(path, encoding="utf-8") as f:
        for line in f:
            fields = line.split()
            if len(fields) == 2 and fields[0].endswith("Texture"):
                out[fields[0]] = os.path.join(os.path.dirname(rel), fields[1])
    return out


def mhclo_material(sources, rel):
    with open(sources.use(rel), encoding="utf-8") as f:
        for line in f:
            fields = line.split()
            if len(fields) == 2 and fields[0] == "material":
                return os.path.join(os.path.dirname(rel), fields[1])
    raise SystemExit(f"{rel}: names no material")


# --- Map sets --------------------------------------------------------------


def read_png(path):
    """An image's raw pixels as float RGBA rows, top row first."""
    img = bpy.data.images.load(os.path.abspath(path))
    img.colorspace_settings.name = "Non-Color"
    w, h = img.size
    px = np.empty(w * h * 4, dtype=np.float32)
    img.pixels.foreach_get(px)
    bpy.data.images.remove(img)
    return px.reshape(h, w, 4)[::-1].astype(np.float64)


def box(a, size):
    """Box-filters a square power-of-two image down to `size`."""
    h, w = a.shape[:2]
    if h != w or h % size:
        raise SystemExit(f"a {w}x{h} map can't be box-filtered to {size}")
    k = h // size
    return a.reshape(size, k, size, k, -1).mean(axis=(1, 3))


def to_linear(c):
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def to_srgb(c):
    c = np.clip(c, 0.0, 1.0)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - 0.055)


def write_png(path, rgba):
    """An 8-bit RGBA PNG, written the same way every time."""
    h, w = rgba.shape[:2]
    data = np.clip(np.round(rgba * 255.0), 0, 255).astype(np.uint8)
    raw = b"".join(b"\0" + data[y].tobytes() for y in range(h))

    def chunk(kind, body):
        c = struct.pack(">I", len(body)) + kind + body
        return c + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF)

    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(raw, 9))
    png += chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(png)


def relief_normals(albedo_linear, strength):
    """Tangent-space normals from the albedo's fine relief: luminance less
    its local mean, as height (OpenGL convention, +y up the image)."""
    lum = albedo_linear[..., :3] @ np.array([0.2126, 0.7152, 0.0722])
    blur = lum.copy()
    for _ in range(4):
        blur = (
            np.roll(blur, 1, 0) + np.roll(blur, -1, 0) + np.roll(blur, 1, 1) + np.roll(blur, -1, 1) + blur
        ) / 5.0
    height = lum - blur
    dx = (np.roll(height, -1, 1) - np.roll(height, 1, 1)) * 0.5
    dy = (np.roll(height, -1, 0) - np.roll(height, 1, 0)) * 0.5
    # Image rows run down, so +y (up the image) is minus the row derivative.
    n = np.stack([-dx * strength, dy * strength, np.ones_like(dx)], axis=-1)
    return n / np.linalg.norm(n, axis=-1, keepdims=True)


def write_maps(sources, out_dir, prefix, key, maps, textures):
    """Packs one material's base (sRGB albedo, AO or coverage in alpha) and
    surface (normal x and y, roughness, metalness) maps."""
    size = maps.size
    diffuse = read_png(sources.use(textures["diffuseTexture"]))
    albedo = box(to_linear(diffuse[..., :3]), size)
    if maps.alpha == "cutout":
        a = box(diffuse[..., 3:4], size)
    elif "aomapTexture" in textures:
        a = box(read_png(sources.use(textures["aomapTexture"]))[..., :1], size)
    else:
        a = np.ones((size, size, 1))
    if "normalmapTexture" in textures:
        src = read_png(sources.use(textures["normalmapTexture"]))[..., :3] * 2.0 - 1.0
        n = box(src, size)
        n /= np.maximum(np.linalg.norm(n, axis=-1, keepdims=True), 1e-9)
    elif maps.relief > 0.0:
        n = relief_normals(albedo, maps.relief)
    else:
        n = np.zeros((size, size, 3))
        n[..., 2] = 1.0
    base = np.concatenate([to_srgb(albedo), a], axis=-1)
    surface = np.concatenate(
        [n[..., :2] * 0.5 + 0.5, np.full((size, size, 1), maps.roughness), np.zeros((size, size, 1))],
        axis=-1,
    )
    outputs = []
    for kind, img in [("base", base), ("surface", surface)]:
        path = os.path.join(out_dir, f"{prefix}_{key}.{kind}.png")
        write_png(path, img)
        outputs.append(path)
    return outputs


# --- The body --------------------------------------------------------------


def export(desc, out=None):
    """Builds, dresses and exports `desc` (a Body) to `out` (default: the
    path after `--` on the command line), with its map sets in the
    `material` directory beside the .glb's and SOURCES-<name>.txt beside it.
    `desc.name` names the source record even when `out` has a different stem."""
    out = os.path.abspath(out) if out else output_path()
    body_dir = os.path.dirname(out)
    material_dir = os.path.join(os.path.dirname(body_dir), "material")
    os.makedirs(body_dir, exist_ok=True)
    os.makedirs(material_dir, exist_ok=True)
    sources = Sources(SRC)
    names = [p.name for p in desc.parts]
    if "body" in names or len(set(names)) != len(names):
        raise SystemExit(f"part names must be unique and not 'body': {names}")
    for key in desc.hooks:
        if key not in names:
            raise SystemExit(f"hook for unknown part {key!r}")

    for obj in list(bpy.data.objects):
        bpy.data.objects.remove(obj, do_unlink=True)

    body = HumanService.create_human(
        mask_helpers=True,
        # The joint-* vertex groups the rig is fitted from come with the
        # detailed helpers; without them every bone keeps the rig file's
        # default-body position. The helpers are deleted below.
        detailed_helpers=True,
        extra_vertex_groups=True,
        # MPFB's own feet_on_ground moves the mesh in a way its rig fitting
        # misses, leaving the bones below the body; the feet are put on the
        # ground below, through the rig.
        feet_on_ground=False,
        scale=0.1,
        macro_detail_dict=desc.macros,
    )
    select_only(body)

    # The rig is fitted to the shaped mesh, helpers included, and brings its
    # weights as vertex groups named after its bones.
    rig = HumanService.add_builtin_rig(body, "game_engine", import_weights=True)
    bones = {b.name for b in rig.data.bones}

    # The parts, fitted to the shaped body and weighted from its weights.
    # MakeHuman's delete groups land on the body as `Delete.<asset>`.
    parts = []
    for part in desc.parts:
        rel = part.mhclo
        path = sources.use(rel)
        obj_rel = os.path.join(os.path.dirname(rel), os.path.basename(rel).replace(".mhclo", ".obj"))
        sources.use(obj_rel)
        obj = HumanService.add_mhclo_asset(
            path,
            body,
            asset_type=part.kind,
            subdiv_levels=0,
            material_type="NONE",
            set_up_rigging=True,
            interpolate_weights=True,
            import_subrig=False,
            import_weights=False,
        )
        obj.name = obj.data.name = part.name
        delete = "Delete." + os.path.basename(rel).replace(".mhclo", "").replace(" ", "_")
        textures = mhmat(sources, part.mhmat or mhclo_material(sources, rel))
        parts.append({"part": part, "name": part.name, "obj": obj, "delete": delete, "textures": textures})

    # Bake the macro targets into the mesh.
    select_only(body)
    if body.data.shape_keys:
        body.shape_key_add(name="baked", from_mix=True)
        keys = body.data.shape_keys.key_blocks
        for key in [k for k in keys if k.name != "baked"]:
            body.shape_key_remove(key)
        body.shape_key_remove(body.data.shape_keys.key_blocks["baked"])
    for obj in [body] + [p["obj"] for p in parts]:
        for mod in list(obj.modifiers):
            if mod.type != "ARMATURE":
                obj.modifiers.remove(mod)

    # The game's mesh edits, given the body's own height range (not the
    # helpers').
    if desc.hooks:
        flesh = body.vertex_groups["body"].index
        zs = [
            (body.matrix_world @ v.co).z
            for v in body.data.vertices
            if any(g.group == flesh and g.weight > 0.0 for g in v.groups)
        ]
        ctx = Fitted(
            body=body,
            zmin=min(zs),
            zmax=max(zs),
            objs={p["name"]: p["obj"] for p in parts},
            delete={p["name"]: p["delete"] for p in parts},
        )
        for p in parts:
            hook = desc.hooks.get(p["name"])
            if hook is not None:
                hook(ctx, p["name"])

    # Which garments cover each body vertex, then each face: a face is
    # covered by a garment if any of its vertices is (MakeHuman's mask rule).
    group_of = {}
    for p in parts:
        vg = body.vertex_groups.get(p["delete"])
        if p["part"].garment and vg is not None:
            group_of[vg.index] = p["name"]
    covers = [set() for _ in body.data.vertices]
    for v in body.data.vertices:
        for g in v.groups:
            if g.group in group_of and g.weight > 0.0:
                covers[v.index].add(group_of[g.group])
    body.data.materials.clear()
    slots = {}
    for poly in body.data.polygons:
        under = set()
        for vi in poly.vertices:
            under |= covers[vi]
        name = "skin" if not under else "skin~" + "+".join(sorted(under))
        if name not in slots:
            slots[name] = len(slots)
            body.data.materials.append(bpy.data.materials.new(name))
        poly.material_index = slots[name]
    print("body material slots:", sorted(slots))

    # Delete the helper geometry (everything outside the "body" vertex
    # group) for real.
    group = body.vertex_groups["body"].index
    keep = set()
    for v in body.data.vertices:
        if any(g.group == group and g.weight > 0.0 for g in v.groups):
            keep.add(v.index)
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="DESELECT")
    bpy.ops.object.mode_set(mode="OBJECT")
    for v in body.data.vertices:
        v.select = v.index not in keep
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.delete(type="VERT")
    bpy.ops.object.mode_set(mode="OBJECT")
    for obj in [body] + [p["obj"] for p in parts]:
        for vg in list(obj.vertex_groups):
            if vg.name not in bones:
                obj.vertex_groups.remove(vg)

    # Turn the body to face Blender's +Y, which the exporter makes -Z (the
    # engine's forward), and scale it to the height; apply both to the rig
    # and meshes.
    meshes = [body] + [p["obj"] for p in parts]
    zs = [(body.matrix_world @ v.co).z for v in body.data.vertices]
    k = desc.height / (max(zs) - min(zs))
    rig.rotation_mode = "XYZ"
    rig.rotation_euler = (0.0, 0.0, math.pi)
    rig.scale = (k, k, k)
    bpy.context.view_layer.update()
    select_only(rig, *meshes)
    bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
    # Feet at 0, centred on x and y.
    ws = [body.matrix_world @ v.co for v in body.data.vertices]
    xs, ys, zs = [w.x for w in ws], [w.y for w in ws], [w.z for w in ws]
    rig.location.x -= (max(xs) + min(xs)) / 2
    rig.location.y -= (max(ys) + min(ys)) / 2
    rig.location.z -= min(zs)
    bpy.context.view_layer.update()
    select_only(rig, *meshes)
    bpy.ops.object.transform_apply(location=True, rotation=False, scale=False)

    # Smooth-shaded, one material per part.
    for p in parts:
        obj = p["obj"]
        obj.data.materials.clear()
        obj.data.materials.append(bpy.data.materials.new(p["name"]))
        for poly in obj.data.polygons:
            poly.material_index = 0
    for obj in meshes:
        select_only(obj)
        bpy.ops.object.shade_smooth()

    # The levels: copies of each part, each decimated and skinned to the rig.
    levels = []
    named = [("body", body, desc.body_levels)]
    for p in parts:
        full = triangles(p["obj"])
        cap = p["part"].cap
        top = min(full, cap) if cap else full
        named.append((p["name"], p["obj"], [max(1, round(top * f)) for f in desc.part_levels]))
    for name, src, targets in named:
        full = triangles(src)
        for i, target in enumerate(targets):
            obj = src.copy()
            obj.data = src.data.copy()
            obj.name = obj.data.name = f"{name}.lod{i}"
            bpy.context.scene.collection.objects.link(obj)
            select_only(obj)
            # Triangulate every level the same way, then reduce.
            obj.modifiers.new("tri", "TRIANGULATE")
            bpy.ops.object.modifier_move_to_index(modifier="tri", index=0)
            bpy.ops.object.modifier_apply(modifier="tri")
            if target < full:
                dec = obj.modifiers.new("reduce", "DECIMATE")
                dec.decimate_type = "COLLAPSE"
                dec.use_collapse_triangulate = True
                dec.ratio = target / full
                bpy.ops.object.modifier_move_to_index(modifier="reduce", index=0)
                bpy.ops.object.modifier_apply(modifier="reduce")
            print(f"{obj.name}: {len(obj.data.vertices)} vertices, {triangles(obj)} triangles")
            levels.append(obj)
    for obj in meshes:
        bpy.data.objects.remove(obj, do_unlink=True)

    select_only(rig, *levels)
    bpy.ops.export_scene.gltf(
        filepath=out,
        export_format="GLB",
        use_selection=True,
        export_yup=True,
        export_apply=False,
        export_texcoords=True,
        export_normals=True,
        export_tangents=False,
        export_materials="EXPORT",
        export_vertex_color="NONE",
        export_attributes=False,
        export_cameras=False,
        export_lights=False,
        export_extras=False,
        export_skins=True,
        export_influence_nb=4,
        export_all_influences=False,
        export_def_bones=True,
        export_leaf_bone=False,
        export_morph=False,
        export_animations=False,
        export_rest_position_armature=True,
    )
    print(f"bones: {len(rig.data.bones)}; wrote {out}")

    # The map sets.
    outputs = [out]
    skin = mhmat(sources, desc.skin)
    outputs += write_maps(sources, material_dir, desc.name, "skin", desc.skin_maps, skin)
    for p in parts:
        outputs += write_maps(sources, material_dir, desc.name, p["name"], p["part"].maps, p["textures"])

    with open(os.path.join(body_dir, f"SOURCES-{desc.name}.txt"), "w", encoding="utf-8") as f:
        f.write(
            f"# Third-party files {desc.who or desc.name} is made from (bodies/{desc.name}.py,\n"
            "# make bodies): MakeHuman's system assets, fetched by\n"
            "# tools/bodies/fetch_makehuman.py. The pack's index and each file's\n"
            "# header release them as CC0 1.0.\n"
            f"# pack {PACK_URL} sha256={sha256_pack()}\n"
            "# file licence url sha256\n"
        )
        for rel, sha in sorted(sources.files):
            f.write(f"{rel} CC0-1.0 {PACK_URL}#{rel} sha256={sha}\n")
        f.write("# Outputs (SHA-256 of the committed files).\n")
        for path in outputs:
            rel = os.path.relpath(path, os.path.dirname(body_dir))
            f.write(f"# {rel} sha256={sha256(path)}\n")


def sha256_pack():
    """The pack's pinned SHA-256, from the fetch script."""
    with open(FETCH, encoding="utf-8") as f:
        for line in f:
            if line.startswith("SHA256 = "):
                return line.split('"')[1]
    raise SystemExit(f"{FETCH} pins no SHA256")
