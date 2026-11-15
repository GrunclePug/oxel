"""Generated quadruped bodies. No imported assets; coordinates are +Y up, -Z forward."""
import hashlib
import json
import struct
from pathlib import Path

import bpy
from mathutils import Vector


def export(out, *, shoulder=0.8, length=0.9, neck=0.25, head=0.25,
           leg_width=0.075, tail=0.45):
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    # Blender Z-up to engine Y-up, preserving -Z forward on export.
    def xyz(p):
        return Vector((p[0], -p[2], p[1]))

    bones = []
    points = {}
    def bone(name, parent, p, end):
        points[name] = p
        bones.append((name, parent, p, end))

    hip, front = length * 0.5, -length * 0.5
    bone("pelvis", None, (0, shoulder - 0.04, hip), (0, shoulder, hip - 0.12))
    for i in range(1, 4):
        z = hip - length * i / 3
        bone(f"spine_0{i}", "pelvis" if i == 1 else f"spine_0{i-1}",
             (0, shoulder, z), (0, shoulder, z - 0.1))
    bone("neck", "spine_03", (0, shoulder + 0.09, front - 0.08),
         (0, shoulder + neck, front - 0.18))
    bone("head", "neck", (0, shoulder + neck, front - 0.18),
         (0, shoulder + neck, front - 0.18 - head))
    bone("jaw", "head", (0, shoulder + neck - 0.07, front - 0.21),
         (0, shoulder + neck - 0.07, front - 0.18 - head))
    for i in range(1, 4):
        p = (0, shoulder - 0.08 - i * 0.08, hip + i * tail / 3)
        bone(f"tail_0{i}", "pelvis" if i == 1 else f"tail_0{i-1}", p,
             (0, p[1] - 0.06, p[2] + 0.08))
    for leg in ["fl", "fr", "hl", "hr"]:
        x = -0.15 if leg.endswith("l") else 0.15
        z = front if leg.startswith("f") else hip
        upper = (x, shoulder, z)
        knee = (x, shoulder * 0.53, z + (0.05 if leg.startswith("f") else -0.13))
        foot = (x, 0.055, z + 0.04)
        toe = (x, 0.035, z - 0.09)
        for part, parent, a, b in [
            ("upperleg", "spine_03" if leg.startswith("f") else "pelvis", upper, knee),
            ("lowerleg", f"upperleg_{leg}", knee, foot),
            ("foot", f"lowerleg_{leg}", foot, toe),
            ("toe", f"foot_{leg}", toe, (x, 0.035, z - 0.14)),
        ]:
            bone(f"{part}_{leg}", parent, a, b)

    pieces = []
    def ellipsoid(p, size, segments=24, rings=16):
        bpy.ops.mesh.primitive_uv_sphere_add(segments=segments, ring_count=rings, location=xyz(p))
        obj = bpy.context.object
        obj.scale = (size[0], size[2], size[1])
        bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
        pieces.append(obj)

    ellipsoid((0, shoulder - 0.06, 0), (0.235, 0.28, length * 0.66))
    ellipsoid((0, shoulder, front), (0.23, 0.30, 0.25))
    ellipsoid((0, shoulder + neck * 0.5, front - 0.11), (0.17, neck * 0.85, 0.20))
    hp = points["head"]
    ellipsoid((0, hp[1], hp[2] - 0.04), (0.15, 0.17, 0.20))
    ellipsoid((0, hp[1] - 0.045, hp[2] - head * 0.8), (0.085, 0.075, head * 0.75))
    for x in [-0.10, 0.10]:
        # Tapered upright ears, joined into the skull by the remesh.
        bpy.ops.mesh.primitive_cone_add(vertices=12, radius1=0.075, radius2=0.008,
                                        depth=0.22, location=xyz((x, hp[1] + 0.19, hp[2] + 0.02)))
        pieces.append(bpy.context.object)
    for name, _, a, b in bones:
        if name.startswith(("upperleg", "lowerleg", "tail")):
            a, b = Vector(a), Vector(b)
            width = leg_width * (1.3 if name.startswith("upperleg") else 0.8)
            if name.startswith("tail"):
                width = 0.09 - int(name[-1]) * 0.014
            for t in range(5):
                p = a.lerp(b, t / 4)
                ellipsoid(p, (width, width * 1.3, width))
        if name.startswith("foot_"):
            ellipsoid((a[0], 0.045, b[2]), (0.073, 0.055, 0.12))
    bpy.ops.object.select_all(action="DESELECT")
    for obj in pieces:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = pieces[0]
    bpy.ops.object.join()
    mesh = bpy.context.object
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    remesh = mesh.modifiers.new("unified_surface", "REMESH")
    remesh.mode = "VOXEL"
    remesh.voxel_size = 0.018
    bpy.ops.object.modifier_apply(modifier=remesh.name)
    smooth = mesh.modifiers.new("smooth", "SMOOTH")
    smooth.factor, smooth.iterations = 1.0, 5
    bpy.ops.object.modifier_apply(modifier=smooth.name)
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.mesh.quads_convert_to_tris()
    bpy.ops.object.mode_set(mode="OBJECT")

    rig_data = bpy.data.armatures.new("quadruped")
    rig = bpy.data.objects.new("quadruped", rig_data)
    bpy.context.collection.objects.link(rig)
    bpy.context.view_layer.objects.active = rig
    bpy.ops.object.mode_set(mode="EDIT")
    for name, parent, a, b in bones:
        edit = rig_data.edit_bones.new(name)
        edit.head, edit.tail = xyz(a), xyz(b)
        if parent:
            edit.parent = rig_data.edit_bones[parent]
    bpy.ops.object.mode_set(mode="OBJECT")
    for name, _, _, _ in bones:
        mesh.vertex_groups.new(name=name)
    for vertex in mesh.data.vertices:
        distances = []
        for name, _, a, b in bones:
            a, b = xyz(a), xyz(b)
            ab = b - a
            t = max(0, min(1, (vertex.co - a).dot(ab) / ab.length_squared))
            distances.append(((vertex.co - a - ab * t).length, name))
        nearest = sorted(distances)[:4]
        weights = [1 / max(d, 0.015)**4 for d, _ in nearest]
        total = sum(weights)
        for (_, name), w in zip(nearest, weights):
            mesh.vertex_groups[name].add([vertex.index], w / total, "REPLACE")
    # Material regions are generated from vertex positions, without texture sources.
    for name in ["coat", "belly", "dark", "eye"]:
        mat = bpy.data.materials.new(name)
        mesh.data.materials.append(mat)
    for poly in mesh.data.polygons:
        p = sum((mesh.data.vertices[i].co for i in poly.vertices), Vector()) / len(poly.vertices)
        poly.material_index = 1 if p.z < shoulder - 0.12 else 0
        if p.y > -hp[2] + head * 0.95:
            poly.material_index = 2
        poly.use_smooth = True
    for level, budget in enumerate([6000, 3000, 1500]):
        obj = mesh.copy()
        obj.data = mesh.data.copy()
        bpy.context.collection.objects.link(obj)
        obj.name = f"body.lod{level}"
        obj.data.name = obj.name
        bpy.context.view_layer.objects.active = obj
        decimate = obj.modifiers.new("detail", "DECIMATE")
        decimate.ratio = min(1, budget / len(obj.data.polygons))
        bpy.ops.object.modifier_apply(modifier=decimate.name)
        arm = obj.modifiers.new("skin", "ARMATURE")
        arm.object = rig
        obj.parent = rig
    bpy.data.objects.remove(mesh, do_unlink=True)
    # Separate small eyes are included in each level as always-worn parts.
    for level in range(3):
        eyes = []
        for x in [-0.135, 0.135]:
            ellipsoid((x, hp[1] + 0.025, hp[2] - 0.105), (0.018, 0.018, 0.021),
                      segments=[16, 12, 8][level], rings=[10, 8, 6][level])
            eye = pieces[-1]
            eye.data.materials.append(bpy.data.materials["eye"])
            eye.vertex_groups.new(name="head").add(list(range(len(eye.data.vertices))), 1, "REPLACE")
            eyes.append(eye)
        bpy.ops.object.select_all(action="DESELECT")
        for eye in eyes:
            eye.select_set(True)
        bpy.context.view_layer.objects.active = eyes[0]
        bpy.ops.object.join()
        eye = bpy.context.object
        bpy.ops.object.mode_set(mode="EDIT")
        bpy.ops.mesh.select_all(action="SELECT")
        bpy.ops.mesh.quads_convert_to_tris()
        bpy.ops.object.mode_set(mode="OBJECT")
        bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
        eye.name = f"eyes.lod{level}"
        eye.data.name = eye.name
        eye.parent = rig
        eye.modifiers.new("skin", "ARMATURE").object = rig
    out = Path(out).resolve()
    out.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.export_scene.gltf(filepath=str(out), export_format="GLB", export_yup=True,
        export_animations=False, export_skins=True, export_def_bones=True,
        export_rest_position_armature=True, export_leaf_bone=False,
        export_materials="EXPORT", export_vertex_color="NONE")
    # Blender may enumerate identical eye triangles in different orders.
    # Canonicalize oriented triangles without changing vertices or winding.
    data = bytearray(out.read_bytes())
    json_size = struct.unpack_from("<I", data, 12)[0]
    document = json.loads(data[20:20 + json_size])
    binary_start = 28 + json_size
    for mesh in document["meshes"]:
        for primitive in mesh["primitives"]:
            accessor = document["accessors"][primitive["indices"]]
            view = document["bufferViews"][accessor["bufferView"]]
            assert "byteStride" not in view
            code = {5121: "B", 5123: "H", 5125: "I"}[accessor["componentType"]]
            fmt = "<" + code * 3
            width = struct.calcsize(fmt)
            start = binary_start + view.get("byteOffset", 0) + accessor.get("byteOffset", 0)
            size = accessor["count"] // 3 * width
            triangles = [min(t, t[1:] + t[:1], t[2:] + t[:2])
                         for t in struct.iter_unpack(fmt, data[start:start + size])]
            for i, triangle in enumerate(sorted(triangles)):
                struct.pack_into(fmt, data, start + i * width, *triangle)
    out.write_bytes(data)
    digest = hashlib.sha256(out.read_bytes()).hexdigest()
    out.with_name(f"SOURCES-{out.stem}.txt").write_text(
        "Generated by tools/creatures/generate.py and creatures/" + out.stem + ".py.\n"
        "Third-party files: none. Mesh, rig and material regions generated from parameters.\n"
        + digest + "  " + out.name + "\n", encoding="utf-8")
