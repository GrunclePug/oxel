# Builds one adult female MakeHuman body with MPFB2 and exports it as OBJ at
# four detail levels.
#
#   blender -b --python prototypes/makehuman/make_body.py -- <out-dir>
#
# Uses the user's Blender config (the MPFB2 extension must be enabled), so no
# --factory-startup. Writes body_full.obj, body_12k.obj, body_6k.obj and
# body_3k.obj into <out-dir>
# (default target/prototypes/makehuman). Only MPFB2's CC0 core assets are used:
# the base mesh and its macro targets. No clothes, hair, skins or rig.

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
HEIGHT_M = 1.8
# Decimated copies: file name and target triangle count.
LEVELS = [("body_12k.obj", 12000), ("body_6k.obj", 6000), ("body_3k.obj", 3000)]


def main():
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    out = os.path.abspath(argv[0] if argv else "target/prototypes/makehuman")
    os.makedirs(out, exist_ok=True)

    for obj in list(bpy.data.objects):
        bpy.data.objects.remove(obj, do_unlink=True)

    body = HumanService.create_human(
        mask_helpers=True,
        detailed_helpers=False,
        extra_vertex_groups=True,
        feet_on_ground=True,
        scale=0.1,
        macro_detail_dict=MACROS,
    )
    bpy.context.view_layer.objects.active = body
    body.select_set(True)

    # Bake the macro targets into the mesh, then delete the helper geometry
    # (everything outside the "body" vertex group) for real.
    if body.data.shape_keys:
        body.shape_key_add(name="baked", from_mix=True)
        keys = body.data.shape_keys.key_blocks
        for key in [k for k in keys if k.name != "baked"]:
            body.shape_key_remove(key)
        body.shape_key_remove(body.data.shape_keys.key_blocks["baked"])
    for mod in list(body.modifiers):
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

    # Exactly HEIGHT_M tall, feet at 0, centred on x and y (Blender is Z up).
    zs = [v.co.z for v in body.data.vertices]
    xs = [v.co.x for v in body.data.vertices]
    ys = [v.co.y for v in body.data.vertices]
    k = HEIGHT_M / (max(zs) - min(zs))
    cx, cy, z0 = (max(xs) + min(xs)) / 2, (max(ys) + min(ys)) / 2, min(zs)
    for v in body.data.vertices:
        v.co.x = (v.co.x - cx) * k
        v.co.y = (v.co.y - cy) * k
        v.co.z = (v.co.z - z0) * k
    body.data.update()

    def export(name):
        bpy.ops.object.select_all(action="DESELECT")
        body.select_set(True)
        bpy.ops.wm.obj_export(
            filepath=os.path.join(out, name),
            export_selected_objects=True,
            export_uv=False,
            export_normals=False,
            export_materials=False,
            export_triangulated_mesh=True,
            apply_modifiers=True,
            forward_axis="NEGATIVE_Z",
            up_axis="Y",
        )

    tris = sum(len(p.vertices) - 2 for p in body.data.polygons)
    export("body_full.obj")
    print(f"body_full: {len(body.data.vertices)} vertices, {tris} triangles")

    dec = body.modifiers.new("reduce", "DECIMATE")
    dec.decimate_type = "COLLAPSE"
    for name, target in LEVELS:
        dec.ratio = target / tris
        export(name)
        print(f"{name}: ratio {dec.ratio:.4f}")


main()
