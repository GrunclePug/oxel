# Converts an animation FBX (a skeleton and one action, such as a motion
# capture clip) to a glTF binary that `oxel retarget` reads: the skeleton's
# bones as nodes at their rest pose, and the action sampled at every frame.
# Meshes are left out. Run with Blender:
#
#   blender -b --python-exit-code 1 --python tools/anims/fbx_to_glb.py -- IN.fbx OUT.glb
#
# It prints the frame range and rate, which `oxel retarget --from/--to` count in.

import sys

import bpy

argv = sys.argv[sys.argv.index("--") + 1 :]
if len(argv) != 2:
    raise SystemExit("usage: blender -b --python tools/anims/fbx_to_glb.py -- IN.fbx OUT.glb")
src, out = argv

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.fbx(filepath=src)
rigs = [o for o in bpy.data.objects if o.type == "ARMATURE"]
if len(rigs) != 1:
    raise SystemExit(f"{src}: expected one skeleton, found {len(rigs)}")
rig = rigs[0]
for o in list(bpy.data.objects):
    if o is not rig:
        bpy.data.objects.remove(o, do_unlink=True)
action = rig.animation_data.action if rig.animation_data else None
if action is None:
    raise SystemExit(f"{src}: the skeleton has no animation")
first, last = (int(round(f)) for f in action.frame_range)
scene = bpy.context.scene
scene.frame_start, scene.frame_end = first, last
fps = scene.render.fps / scene.render.fps_base
bpy.ops.object.select_all(action="DESELECT")
rig.select_set(True)
bpy.context.view_layer.objects.active = rig
bpy.ops.export_scene.gltf(
    filepath=out,
    export_format="GLB",
    use_selection=True,
    export_yup=True,
    export_animations=True,
    export_force_sampling=True,
    export_frame_range=True,
    export_def_bones=False,
    export_leaf_bone=False,
    export_rest_position_armature=True,
    export_skins=True,
    export_morph=False,
)
print(f"frames {first}..{last} at {fps:g} fps; wrote {out}")
