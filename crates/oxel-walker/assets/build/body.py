"""The person and the clothes from the library, in the pose of the skeleton.

    blender -b --python body.py -- <folder with the unpacked packs> <out.blend>

Needs MPFB 2.0.18. Makes objects that have a vertex group for each joint of
`src/skeleton.rs`, and an armature "Bones" with those joints.
"""
import math
import sys

import bpy
import numpy as np
from bl_ext.user_default.mpfb.services.humanservice import HumanService
from bl_ext.user_default.mpfb.services.targetservice import TargetService
from mathutils import Matrix, Quaternion, Vector

# Where the fingers of the left hand bend, in Blender's axes. The hand is Einar's:
# `tailor.py` says so when it finds them elsewhere.
HAND = {
    "Thumb1": (0.328, -0.072, 0.878), "Thumb2": (0.328, -0.110, 0.840), "Thumb3": (0.327, -0.139, 0.807),
    "Index1": (0.360, -0.086, 0.800), "Index2": (0.348, -0.093, 0.757), "Index3": (0.340, -0.098, 0.730),
    "Middle1": (0.358, -0.063, 0.797), "Middle2": (0.350, -0.066, 0.750), "Middle3": (0.339, -0.069, 0.719),
    "Ring1": (0.351, -0.043, 0.801), "Ring2": (0.343, -0.039, 0.761), "Ring3": (0.338, -0.036, 0.732),
    "Little1": (0.340, -0.024, 0.811), "Little2": (0.334, -0.017, 0.773), "Little3": (0.325, -0.013, 0.751),
}
PACKS, OUT = sys.argv[sys.argv.index("--") + 1:][:2]
STATURE = 1.76
# Shoulder to elbow. The library's figure has 0.25 m, less than its forearm. People
# of this stature have 0.30 to 0.33 m (Drillis and Contini 1966).
UPPER_ARM = 0.31

# Blender: +X left, -Y forward, +Z up. The engine: +X left, +Y up, +Z forward.
WHO = {"gender": 0.85, "age": 0.58, "muscle": 0.6, "weight": 0.5, "height": 0.52, "proportions": 0.75}
RACE = {"asian": 0.12, "caucasian": 0.76, "african": 0.12}

WEAR = {
    "boots": "shoes03_ccby/clothes/mindfront_shoes_biker_boots_male/mindfront_shoes_biker_boots_male.mhclo",
    "gloves": "gloves01_cc0/clothes/toigo_gloves_short/toigo_gloves_short.mhclo",
    "eyes": "makehuman_system_assets_cc0/eyes/low-poly/low-poly.mhclo",
    "brows": "makehuman_system_assets_cc0/eyebrows/eyebrow010/eyebrow010.mhclo",
    "lashes": "makehuman_system_assets_cc0/eyelashes/eyelashes02/eyelashes02.mhclo",
}
SKIN = "skins02_cc0/skins/jartur69_middleage_slavic_male_with_genitals_and_beard/jartur69_middleage_slavic_male_with_genitals_and_beard.mhmat"
EYES = "makehuman_system_assets_cc0/eyes/materials/brownlight_eye.png"

# Our joint, its parent, and the bones of the game_engine rig that become it.
sides = lambda name, parent, bones, own=True: [
    (name + s, parent + s if own else parent, [b + "_" + s.lower() for b in bones]) for s in "LR"]
JOINTS = [
    ("Pelvis", None, ["pelvis", "Root"]),
    ("Spine", "Pelvis", ["spine_01", "spine_02"]),
    ("Chest", "Spine", ["spine_03"]),
    ("Neck", "Chest", ["neck_01"]),
    ("Head", "Neck", ["head"]),
    *sides("Clavicle", "Chest", ["clavicle"], False),
    *sides("UpperArm", "Clavicle", ["upperarm"]),
    *sides("Forearm", "UpperArm", ["lowerarm"]),
    *sides("Hand", "Forearm", ["hand"]),
    *sides("Thigh", "Pelvis", ["thigh"], False),
    *sides("Shin", "Thigh", ["calf"]),
    *sides("Foot", "Shin", ["foot"]),
    *sides("Toes", "Foot", ["ball"]),
    *[joint for finger, bone in (("Thumb", "thumb"), ("Index", "index"), ("Middle", "middle"), ("Ring", "ring"),
                                 ("Little", "pinky"))
      for k in (1, 2, 3) for joint in sides(f"{finger}{k}", f"{finger}{k - 1}" if k > 1 else "Hand",
                                            [f"{bone}_0{k}"])],
]


def aim(bone, direction, roll=0.0):
    """Turn a pose bone about its head until it points along `direction`."""
    bpy.context.view_layer.update()
    m = bone.matrix
    now = (bone.tail - bone.head).normalized()
    turn = now.rotation_difference(Vector(direction).normalized())
    turn = Quaternion(Vector(direction).normalized(), roll) @ turn
    at = Matrix.Translation(bone.head)
    bone.matrix = at @ turn.to_matrix().to_4x4() @ at.inverted() @ m
    bpy.context.view_layer.update()


def spin(bone, axis, angle):
    bpy.context.view_layer.update()
    at = Matrix.Translation(bone.head)
    bone.matrix = at @ Matrix.Rotation(angle, 4, Vector(axis)) @ at.inverted() @ bone.matrix
    bpy.context.view_layer.update()


def tall_of(o):
    """Height of the skin, without the helpers of the library."""
    masks = [m for m in o.modifiers if m.type == "MASK" and m.show_viewport]
    for m in masks:
        m.show_viewport = False
    group = o.vertex_groups["body"].index
    own = [v.index for v in o.data.vertices if any(g.group == group for g in v.groups)]
    e = o.evaluated_get(bpy.context.evaluated_depsgraph_get())
    z = [(e.matrix_world @ e.data.vertices[i].co).z for i in own]
    for m in masks:
        m.show_viewport = True
    return max(z) - min(z)


for o in list(bpy.data.objects):
    bpy.data.objects.remove(o)
who = TargetService.get_default_macro_info_dict()
who.update(WHO)
who["race"].update(RACE)
body = HumanService.create_human(macro_detail_dict=who)
rig = HumanService.add_builtin_rig(body, "game_engine")
HumanService.set_character_skin(f"{PACKS}/{SKIN}", body, skin_type="MAKESKIN")
worn = {}
for name, path in WEAR.items():
    kind = {"eyes": "Eyes", "brows": "Eyebrows", "lashes": "Eyelashes"}.get(name, "Clothes")
    worn[name] = HumanService.add_mhclo_asset(f"{PACKS}/{path}", body, asset_type=kind, subdiv_levels=0)
    worn[name].name = name
worn["body"] = body
body.name = "body"

pose = rig.pose.bones
bpy.context.view_layer.update()
for s, x in (("l", 1), ("r", -1)):
    # Standing, feet under the hips and straight ahead.
    aim(pose["thigh_" + s], (0.004 * x, 0.0, -0.43))
    aim(pose["calf_" + s], (0.004 * x, 0.022, -0.41))
    foot = pose["foot_" + s]
    bpy.context.view_layer.update()
    level = rig.data.bones["foot_" + s].tail_local - rig.data.bones["foot_" + s].head_local
    aim(foot, (0.045 * x * math.hypot(level.x, level.y), -math.hypot(level.x, level.y), level.z))
    # Arms hang a little away from the body and hardly bent.
    aim(pose["clavicle_" + s], (0.166 * x, 0.012, -0.022))
    aim(pose["upperarm_" + s], (0.080 * x, 0.004, -0.28))
    aim(pose["lowerarm_" + s], (0.045 * x, -0.045, -0.255))
bpy.context.view_layer.update()
# The whole arm below moves along, nothing but the upper arm gets longer.
tall = tall_of(body)
for s in "lr":
    bone, fore = pose["upperarm_" + s], pose["lowerarm_" + s]
    rig.data.bones["lowerarm_" + s].inherit_scale = "NONE"
    now = (fore.head - bone.head).length * STATURE / tall
    bone.scale.y *= UPPER_ARM / now
bpy.context.view_layer.update()
for s, x in (("l", 1), ("r", -1)):
    hand, fore = pose["hand_" + s], pose["lowerarm_" + s]
    # Palms to the thighs: the row of knuckles runs from front to back.
    along = (pose["middle_01_" + s].head - hand.head).normalized()
    want = Vector((0.030 * x, -0.02, -0.085)).normalized()
    turn = along.rotation_difference(want)
    at = Matrix.Translation(hand.head)
    hand.matrix = at @ turn.to_matrix().to_4x4() @ at.inverted() @ hand.matrix
    bpy.context.view_layer.update()
    row = pose["index_01_" + s].head - pose["pinky_01_" + s].head
    row -= want * row.dot(want)
    front = Vector((-0.25 * x, -1, 0))
    front -= want * front.dot(want)
    angle = row.angle(front)
    if row.cross(front).dot(want) < 0:
        angle = -angle
    print("palm", s, math.degrees(angle))
    # The forearm shares the turn, as real ones do.
    down = (fore.tail - fore.head).normalized()
    at = Matrix.Translation(fore.head)
    keep = hand.matrix.copy()
    fore.matrix = at @ Matrix.Rotation(angle * 0.5, 4, down) @ at.inverted() @ fore.matrix
    bpy.context.view_layer.update()
    at = Matrix.Translation(hand.head)
    hand.matrix = at @ Matrix.Rotation(angle, 4, want) @ at.inverted() @ keep
    bpy.context.view_layer.update()
    # Relaxed fingers, side by side.
    for f, lean in (("index", -0.03), ("middle", -0.01), ("ring", 0.01), ("pinky", 0.03)):
        b = pose[f"{f}_01_{s}"]
        across = (pose["index_01_" + s].head - pose["pinky_01_" + s].head).normalized()
        d = (b.tail - b.head).normalized()
        aim(b, d - across * (d.dot(across) - want.dot(across) + lean))
    row = (pose["index_01_" + s].head - pose["pinky_01_" + s].head).normalized()
    for f, curl in (("index", (10, 16, 10)), ("middle", (14, 20, 12)), ("ring", (17, 22, 14)), ("pinky", (20, 22, 14))):
        for n, degrees in enumerate(curl, 1):
            spin(pose[f"{f}_0{n}_{s}"], row, math.radians(degrees) * x)

    # The thumb lies along the hand.
    b = pose["thumb_01_" + s]
    d = (b.tail - b.head).normalized()
    aim(b, d + 0.9 * want)

# Freeze the pose into every mesh.
depsgraph = bpy.context.evaluated_depsgraph_get()
heads = {b.name: b.head.copy() for b in pose}
tails = {b.name: b.tail.copy() for b in pose}
for name, o in worn.items():
    if o.data.shape_keys:
        bpy.context.view_layer.objects.active = o
        TargetService.bake_targets(o) if name == "body" else o.shape_key_clear()
    for m in list(o.modifiers):
        if m.type not in ("ARMATURE",):
            o.modifiers.remove(m)
    if not any(m.type == "ARMATURE" for m in o.modifiers):
        raise SystemExit(f"{name} has no bones")
    depsgraph = bpy.context.evaluated_depsgraph_get()
    e = o.evaluated_get(depsgraph)
    co = np.empty(len(o.data.vertices) * 3)
    e.data.vertices.foreach_get("co", co)
    matrix = np.array(o.matrix_world)
    co = co.reshape(-1, 3) @ matrix[:3, :3].T + matrix[:3, 3]
    o["posed"] = True
    o.data.vertices.foreach_set("co", co.reshape(-1))
    o.modifiers.clear()
    o.parent = None
    o.matrix_world = Matrix.Identity(4)
    o.data.update()

# The real size, soles on the ground.
def bounds(o, group=None):
    co = np.array([v.co[:] for v in o.data.vertices])
    if group is not None:
        i = o.vertex_groups[group].index
        co = co[[any(g.group == i for g in v.groups) for v in o.data.vertices]]
    return co.min(0), co.max(0)

low, high = bounds(body, "body")
scale = STATURE / (high[2] - low[2])
floor = bounds(worn["boots"])[0][2]
lift = Vector((0, 0, -floor))
print("stature", high[2] - low[2], "scale", scale, "sole", (low[2] - floor) * scale)
move = Matrix.Scale(scale, 4) @ Matrix.Translation(lift)
for o in worn.values():
    o.data.transform(move)
heads = {k: move @ v for k, v in heads.items()}
tails = {k: move @ v for k, v in tails.items()}

at = {}
for name, _, bones in JOINTS:
    at[name] = heads[bones[0]]
hips = (at["ThighL"] + at["ThighR"]) / 2
at["Pelvis"] = Vector((0, hips.y, hips.z + 0.02))
for s in "LR":
    t = "_" + s.lower()
    at["Toes" + s].z = 0.045
# Left and right are mirror images.
for name in list(at):
    if name.endswith("L"):
        a, b = at[name], at[name[:-1] + "R"]
        x, y, z = (a.x - b.x) / 2, (a.y + b.y) / 2, (a.z + b.z) / 2
        at[name], at[name[:-1] + "R"] = Vector((x, y, z)), Vector((-x, y, z))
    elif not name.endswith("R"):
        at[name].x = 0
# The library's fingers go where the hands have theirs.
shift = {}
for name, (x, y, z) in HAND.items():
    for s, side in (("L", 1), ("R", -1)):
        shift[name + s] = Vector((x * side, y, z)) - at[name + s]
        at[name + s] = Vector((x * side, y, z))
# Whole millimetres, as `src/skeleton.rs` has them.
at = {k: Vector([round(c, 3) for c in v]) for k, v in at.items()}

# Weights of our joints instead of the rig's bones.
owner = {b: name for name, _, bones in JOINTS for b in bones}
for o in worn.values():
    names = {g.index: g.name for g in o.vertex_groups}
    sums = [{} for _ in o.data.vertices]
    for v in o.data.vertices:
        for g in v.groups:
            j = owner.get(names[g.group])
            if j:
                sums[v.index][j] = sums[v.index].get(j, 0) + g.weight
    for g in list(o.vertex_groups):
        if o is not body or g.name in owner:
            o.vertex_groups.remove(g)
    for name, _, _ in JOINTS:
        o.vertex_groups.new(name=name)
    for i, w in enumerate(sums):
        for j, value in w.items():
            o.vertex_groups[j].add([i], value, "REPLACE")
        total = sum(w.values())
        if total > 0:
            o.data.vertices[i].co += sum((shift[j] * (value / total) for j, value in w.items() if j in shift), Vector())

bones = bpy.data.armatures.new("Bones")
armature = bpy.data.objects.new("Bones", bones)
bpy.context.scene.collection.objects.link(armature)
bpy.context.view_layer.objects.active = armature
bpy.ops.object.mode_set(mode="EDIT")
for name, parent, _ in JOINTS:
    b = bones.edit_bones.new(name)
    b.head, b.tail = at[name], at[name] + Vector((0, 0, 0.05))
    if parent:
        b.parent = bones.edit_bones[parent]
bpy.ops.object.mode_set(mode="OBJECT")
bpy.data.objects.remove(rig)
for name in at:
    v = at[name]
    print(f"{name:10} [{v.x:.4f}, {v.z:.4f}, {-v.y:.4f}]")
for name, o in worn.items():
    low, high = bounds(o)
    print(name, len(o.data.vertices), len(o.data.polygons), low.round(3), high.round(3))
eye = bpy.data.images.load(f"{PACKS}/{EYES}")
eye.use_fake_user = True
bpy.ops.file.pack_all()
bpy.ops.wm.save_as_mainfile(filepath=OUT, compress=True)
