# The demo's woman: an adult female MakeHuman body with MPFB's game-engine rig,
# smooth-shaded, at three detail levels, exported as one glTF binary.
#
#   blender -b --python-exit-code 1 --python games/demo/bodies/woman.py -- games/demo/assets/body/woman.glb
#
# `make bodies` runs it. It uses the user's Blender config (the MPFB2 extension
# must be enabled), so no --factory-startup. Only MPFB2's CC0 core assets are
# used: the base mesh, its macro targets, and the game-engine rig and weights.
# No clothes, hair or skins.

import math
import os
import sys

import bpy
from bl_ext.blender_org.mpfb.services.humanservice import HumanService

# The body, as MakeHuman macro slider values (0..1): gender 0 is the female
# end, 1 the male; every other macro at MakeHuman's default.
MACROS = {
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
# Standing height in metres, feet at 0.
HEIGHT_M = 1.7
# The detail levels, full detail first: object name and target triangle count.
LEVELS = [("lod0", 12000), ("lod1", 6000), ("lod2", 3000)]
# The one glTF material every face uses; the Body RON maps it to a game material.
MATERIAL = "skin"


def select_only(*objs):
    bpy.ops.object.select_all(action="DESELECT")
    for obj in objs:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]


def triangles(obj):
    return sum(len(p.vertices) - 2 for p in obj.data.polygons)


def main():
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    if len(argv) != 1:
        raise SystemExit("usage: blender -b --python woman.py -- <out.glb>")
    out = os.path.abspath(argv[0])
    os.makedirs(os.path.dirname(out), exist_ok=True)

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
        macro_detail_dict=MACROS,
    )
    select_only(body)

    # The rig is fitted to the shaped mesh, helpers included, and brings its
    # weights as vertex groups named after its bones.
    rig = HumanService.add_builtin_rig(body, "game_engine", import_weights=True)

    # Bake the macro targets into the mesh, then delete the helper geometry
    # (everything outside the "body" vertex group) for real.
    select_only(body)
    if body.data.shape_keys:
        body.shape_key_add(name="baked", from_mix=True)
        keys = body.data.shape_keys.key_blocks
        for key in [k for k in keys if k.name != "baked"]:
            body.shape_key_remove(key)
        body.shape_key_remove(body.data.shape_keys.key_blocks["baked"])
    for mod in list(body.modifiers):
        if mod.type != "ARMATURE":
            body.modifiers.remove(mod)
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
    bones = {b.name for b in rig.data.bones}
    for vg in list(body.vertex_groups):
        if vg.name not in bones:
            body.vertex_groups.remove(vg)

    # Turn her to face Blender's +Y, which the exporter makes -Z (the engine's
    # forward), and scale her to HEIGHT_M; apply both to the rig and the mesh.
    zs = [(body.matrix_world @ v.co).z for v in body.data.vertices]
    k = HEIGHT_M / (max(zs) - min(zs))
    rig.rotation_mode = "XYZ"
    rig.rotation_euler = (0.0, 0.0, math.pi)
    rig.scale = (k, k, k)
    bpy.context.view_layer.update()
    select_only(rig, body)
    bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
    # Feet at 0, centred on x and y.
    ws = [body.matrix_world @ v.co for v in body.data.vertices]
    xs, ys, zs = [w.x for w in ws], [w.y for w in ws], [w.z for w in ws]
    rig.location.x -= (max(xs) + min(xs)) / 2
    rig.location.y -= (max(ys) + min(ys)) / 2
    rig.location.z -= min(zs)
    bpy.context.view_layer.update()
    select_only(rig, body)
    bpy.ops.object.transform_apply(location=True, rotation=False, scale=False)

    # Smooth-shaded, one material.
    select_only(body)
    bpy.ops.object.shade_smooth()
    material = bpy.data.materials.new(MATERIAL)
    body.data.materials.clear()
    body.data.materials.append(material)
    for p in body.data.polygons:
        p.material_index = 0

    # The levels: copies of the body, each decimated to its target and skinned
    # to the same rig.
    full = triangles(body)
    print(f"full: {len(body.data.vertices)} vertices, {full} triangles")
    levels = []
    for name, target in LEVELS:
        obj = body.copy()
        obj.data = body.data.copy()
        obj.name = obj.data.name = name
        bpy.context.scene.collection.objects.link(obj)
        select_only(obj)
        dec = obj.modifiers.new("reduce", "DECIMATE")
        dec.decimate_type = "COLLAPSE"
        dec.use_collapse_triangulate = True
        dec.ratio = target / full
        bpy.ops.object.modifier_move_to_index(modifier="reduce", index=0)
        bpy.ops.object.modifier_apply(modifier="reduce")
        print(f"{name}: {len(obj.data.vertices)} vertices, {triangles(obj)} triangles")
        levels.append(obj)
    bpy.data.objects.remove(body, do_unlink=True)

    select_only(rig, *levels)
    bpy.ops.export_scene.gltf(
        filepath=out,
        export_format="GLB",
        use_selection=True,
        export_yup=True,
        export_apply=False,
        export_texcoords=False,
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


main()
