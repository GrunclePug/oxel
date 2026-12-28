"""The clothes of Einar, out of his rig and with the arm down.

    blender -b --enable-autoexec einar_release_v1.blend --python undress.py -- <clothes.blend>

Leaves plain meshes in one collection "Clothes", with their materials, texture
coordinates and the weights of his bones, and the large ones once more with all
their wrinkles as "<name>-fine", to bake from. His rig moves the cloth, so folds and
seams stay as his makers wanted them.
"""
import sys

import bpy
from mathutils import Matrix, Vector

OUT = sys.argv[sys.argv.index("--") + 1]
# Not the arm, the tyres, the tape, the darts and what hangs on them.
LEAVE = ("tire", "tape", "dart", "wrench", "surfdef", "WGT", "carabiner", "loop", "backstrap")
FROM = ("boots", "human_hand", "jacket", "pants", "sweater", "PR-satchel")
MORE = ("GEO-einar_hat", "GEO-satchel_button1_base", "GEO-satchel_button2_base", "GEO-satchel_openers")
# Once more divided than the cage. Small and flat things stay as they are.
ROUND = ("jacket_main", "collar", "sweater", "pants_main", "hat", "glove", "fingers", "boot_main", "satchel_outer")
FINE = ("jacket_main", "collar", "sweater", "pants_main", "hat", "glove", "fingers", "boot_main")
UPPER, FORE = Vector((-0.080, 0.004, -0.28)), Vector((-0.045, -0.045, -0.255))

rig = bpy.data.objects["RIG-einar"]
bones = rig.pose.bones
scene = bpy.context.scene
scene.render.use_simplify = False
switches = next(b for b in bones if "ik_right_upperarm" in b)
switches["ik_right_upperarm"] = 0.0
rig.update_tag()
bpy.context.view_layer.update()


def aim(name, end, direction):
    bone = bones[name]
    now = (bones[end].head - bones[name].head).normalized()
    turn = now.rotation_difference(direction.normalized())
    at = Matrix.Translation(bone.head)
    bone.matrix = at @ turn.to_matrix().to_4x4() @ at.inverted() @ bone.matrix
    bpy.context.view_layer.update()


for _ in range(3):
    aim("FK-UpperArm.R", "DEF-Forearm.R", UPPER)
    aim("FK-Forearm.R", "DEF-Wrist.R", FORE)
for b in ("DEF-UpperArm.R", "DEF-Forearm.R", "DEF-Wrist.R"):
    print(b, bones[b].head[:], bones[b].tail[:])

wanted = [o for c in FROM for o in bpy.data.collections[c].all_objects] + [bpy.data.objects[n] for n in MORE]
wanted = [o for o in dict.fromkeys(wanted) if o.type == "MESH" and not any(w in o.name for w in LEAVE)]
for o in wanted:
    # Drivers of the rig hide small parts and the finer cage from its animators.
    for path in ("hide_viewport", "hide_render"):
        o.driver_remove(path)
    o.hide_viewport = False
    o.hide_set(False)
    for m in o.modifiers:
        for path in ("show_viewport", "levels", "render_levels"):
            if hasattr(m, path):
                m.driver_remove(path)
        m.show_viewport = m.show_render
        if m.type == "SUBSURF":
            m.levels = m.render_levels = 1 if any(r in o.name for r in ROUND) else 0
bpy.context.view_layer.update()
made = []


def freeze(o, end=""):
    graph = bpy.context.evaluated_depsgraph_get()
    e = o.evaluated_get(graph)
    mesh = bpy.data.meshes.new_from_object(e, preserve_all_data_layers=True, depsgraph=graph)
    mesh.transform(o.matrix_world)
    c = bpy.data.objects.new(o.name.replace("GEO-", "").replace("einar_", "") + end, mesh)
    for g in o.vertex_groups:
        c.vertex_groups.new(name=g.name)
    for s, t in zip(o.material_slots, range(len(mesh.materials))):
        mesh.materials[t] = s.material
    made.append(c)


for o in wanted:
    freeze(o)
for o in wanted:
    if any(r in o.name for r in FINE):
        for m in o.modifiers:
            if m.type == "SUBSURF":
                m.levels = 3
        bpy.context.view_layer.update()
        freeze(o, "-fine")
        for m in o.modifiers:
            if m.type == "SUBSURF":
                m.levels = 0
# The bones, for whoever fits the cloth to others.
places = {b.name: (list(rig.matrix_world @ b.head), list(rig.matrix_world @ b.tail)) for b in bones if b.name.startswith("DEF-")}
for o in list(bpy.data.objects):
    if o not in made:
        bpy.data.objects.remove(o)
for c in list(bpy.data.collections):
    bpy.data.collections.remove(c)
home = bpy.data.collections.new("Clothes")
scene.collection.children.link(home)
for c in made:
    home.objects.link(c)
import json
bpy.data.texts.new("bones").write(json.dumps(places))
for t in list(bpy.data.texts):
    if t.name != "bones":
        bpy.data.texts.remove(t)
bpy.data.texts["bones"].use_fake_user = True
bpy.ops.outliner.orphans_purge(do_local_ids=True, do_linked_ids=True, do_recursive=True)
for c in made:
    low = [min(v.co[k] for v in c.data.vertices) for k in range(3)]
    high = [max(v.co[k] for v in c.data.vertices) for k in range(3)]
    print(f"{c.name:28}", len(c.data.polygons), [round(v, 3) for v in low + high])
bpy.ops.wm.save_as_mainfile(filepath=OUT, compress=True)
