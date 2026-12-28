"""Rocks of glacial till from scans of Poly Haven.

    blender -b --factory-startup --python rocks.py -- FOLDER [NAME...]

Every scan is rounded where ice would have rounded it, coloured as grey granite or
gneiss with lichen and moss, and baked onto a light mesh with a texture of its own.
"""
import pathlib
import sys
import traceback

import bmesh
import bpy
import numpy as np
from mathutils import Euler, Matrix

sys.path.insert(0, str(pathlib.Path(__file__).parent))
from shared import SCANS, TEXTURES, Look, arguments, bake, changed, corners, fresh, only, packed, save

GRANITE = (0.235, 0.228, 0.215)
GNEISS = (0.250, 0.218, 0.192)

# scan: folder and object. long: metres of its longest side. turn: degrees, so that it lies as it
# would rest. flat: squeezes the height. soft: rounds of smoothing, as ice and water do it.
# keep: how much of the colours of the scan stay. lichen, moss: how much of the surface they take.
ROCKS = {
    "boulder_a": dict(scan="rock_moss_set_01", part="rock05", long=3.0, stone=GRANITE, keep=0.45, lichen=0.45, moss=0.35),
    "boulder_b": dict(scan="namaqualand_boulder_04", part="", long=2.7, stone=GRANITE, keep=0.10, lichen=0.70, moss=0.25, soft=4),
    "boulder_c": dict(scan="namaqualand_boulder_06", part="", long=2.6, stone=GNEISS, keep=0.12, lichen=0.55, moss=0.40),
    "rock_a": dict(scan="namaqualand_boulders_01", part="_b", long=1.4, stone=GRANITE, keep=0.15, lichen=0.60, moss=0.25),
    "rock_b": dict(scan="rock_moss_set_02", part="rock10", long=1.15, stone=GRANITE, keep=0.5, lichen=0.4, moss=0.35, soft=3),
    "rock_c": dict(scan="rock_moss_set_02", part="rock07", long=0.85, stone=GNEISS, keep=0.45, lichen=0.4, moss=0.15, soft=3),
    "cobble_a": dict(scan="namaqualand_boulders_01", part="_a", long=0.48, stone=GRANITE, keep=0.15, lichen=0.3, moss=0.05, soft=6),
    "cobble_b": dict(scan="namaqualand_boulders_01", part="_b", long=0.34, turn=(180, 0, 60), flat=0.75, stone=GNEISS, keep=0.15, lichen=0.12, moss=0.0, soft=4),
    "cobble_c": dict(scan="rock_moss_set_02", part="rock11", long=0.24, stone=GRANITE, keep=0.3, lichen=0.12, moss=0.0, soft=10),
}


def scan_of(rock):
    """The scan alone, closed, in metres, its foot at the origin."""
    path = SCANS / rock["scan"]
    bpy.ops.import_scene.gltf(filepath=str(path / f"{rock['scan']}.gltf"))
    found = [o for o in bpy.data.objects if o.type == "MESH"]
    obj = next(o for o in found if o.name.endswith(rock["part"]))
    obj.data.transform(obj.matrix_world)
    obj.parent = None
    obj.matrix_world.identity()
    for other in found:
        if other is not obj:
            bpy.data.objects.remove(other)
    mesh = bmesh.new()
    mesh.from_mesh(obj.data)
    bmesh.ops.remove_doubles(mesh, verts=mesh.verts, dist=1e-5)
    open_edges = [e for e in mesh.edges if e.is_boundary]
    closed = bmesh.ops.holes_fill(mesh, edges=open_edges, sides=0)["faces"]
    for face in closed:
        face.material_index = 1
    bmesh.ops.triangulate(mesh, faces=closed)
    for _ in range(rock.get("soft", 0)):
        bmesh.ops.smooth_vert(mesh, verts=mesh.verts, factor=0.5, use_axis_x=True, use_axis_y=True, use_axis_z=True)
    bmesh.ops.recalc_face_normals(mesh, faces=mesh.faces)
    mesh.transform(Euler(np.radians(rock.get("turn", (0, 0, 0)))).to_matrix().to_4x4())
    mesh.transform(Matrix.Diagonal((1, 1, rock.get("flat", 1), 1)))
    low, high = bounds(np.array([v.co for v in mesh.verts]))
    middle = (low + high) / 2
    mesh.transform(Matrix.Scale(rock["long"] / max(high - low), 4) @ Matrix.Translation((-middle[0], -middle[1], -low[2])))
    for face in mesh.faces:
        face.smooth = True
    mesh.to_mesh(obj.data)
    print("SCAN", rock["scan"], obj.name, "open edges", len(open_edges), "closed with", len(closed), flush=True)
    mesh.free()
    obj.name = "scan"
    return obj


def bounds(places):
    return places.min(0), places.max(0)


def brightness(path):
    """The mean of a colour texture where the scan covers it, linear."""
    image = bpy.data.images.load(str(path), check_existing=True)
    pixels = np.empty(len(image.pixels), np.float32)
    image.pixels.foreach_get(pixels)
    pixels = pixels.reshape(-1, 4)[::7, :3]
    pixels = np.where(pixels < 0.04, pixels / 12.92, ((pixels + 0.055) / 1.055) ** 2.4)
    light = pixels @ (0.2126, 0.7152, 0.0722)
    return float(light[light > 0.004].mean())


def stone(rock, name, seed, scanned):
    """Grey stone with the light and dark of the scan, lichen in patches and moss on top."""
    look = Look(name)
    lichens = TEXTURES / "mossy_rock/textures/mossy_rock_diff_2k.jpg"
    # The same lichen has the same size on a cobble and on a boulder.
    crust = look.picture(lichens, around=True, scale=(0.75,) * 3, moved=(seed * 0.37, seed * 0.61, seed * 0.13))
    crust = look.mix(0.45, crust, look.light(crust))
    grain = look.noise(0.004 + rock["long"] * 0.0012, 2, 0.7, seed)
    speckle = look.step(grain, 0.36, 0.64, 0.72, 1.28)
    normal = None
    rough = 0.82
    if scanned:
        folder = SCANS / rock["scan"] / "textures"
        colour_file = next(folder.glob("*_diff_4k.jpg"))
        uv = look.node("ShaderNodeUVMap", uv_map="UVMap").outputs[0]
        colour = look.picture(colour_file, at=uv)
        relief = look.math("DIVIDE", look.light(colour), brightness(colour_file))
        relief = look.math("POWER", relief, 0.8)
        grey = look.mix(1.0, rock["stone"], relief, "MULTIPLY")
        ground = look.mix(rock["keep"], grey, colour)
        file = look.picture(next(folder.glob("*_nor_gl_4k.jpg")), at=uv, data=True)
        normal = look.node("ShaderNodeNormalMap", {"Color": file, "Strength": 1.0}, uv_map="UVMap").outputs[0]
    else:
        lump = look.noise(rock["long"] * 0.12, 6, 0.6, seed + 3)
        ground = look.mix(1.0, rock["stone"], look.step(lump, 0.3, 0.7, 0.6, 1.2), "MULTIPLY")
        normal = look.bump(lump, 0.6, rock["long"] * 0.03)
        relief = 1.0
    ground = look.mix(1.0, ground, speckle, "MULTIPLY")
    patches = look.noise(0.22 + rock["long"] * 0.10, 6, 0.62, seed + 11)
    edge = 0.68 - 0.36 * rock["lichen"]
    taken = look.step(patches, edge - 0.05, edge + 0.07, 0, 0.85)
    crust = look.mix(1.0, crust, look.math("MULTIPLY", relief, 1.05), "MULTIPLY")
    ground = look.mix(taken, ground, crust)
    if rock["moss"]:
        up = look.node("ShaderNodeNewGeometry").outputs["Normal"]
        up = look.node("ShaderNodeSeparateXYZ", {0: up}).outputs[2]
        high = look.node("ShaderNodeSeparateXYZ", {0: look.node("ShaderNodeTexCoord").outputs["Object"]}).outputs[2]
        wet = look.noise(0.30, 6, 0.65, seed + 23)
        # It holds where the stone lies flat, and higher up than the splash of the ground.
        wish = look.math("ADD", look.math("MULTIPLY", up, 0.55), look.math("MULTIPLY", wet, 1.3))
        wish = look.math("ADD", wish, look.math("MULTIPLY", look.step(high, 0.0, rock["long"] * 0.4), 0.10))
        edge = 1.42 - 0.75 * rock["moss"]
        moss = look.step(wish, edge, edge + 0.10)
        leaves = look.picture(CACHE_MOSS, around=True, scale=(2.2,) * 3)
        leaves = look.mix(0.35, leaves, look.light(leaves))
        leaves = look.mix(1.0, leaves, (0.62, 0.58, 0.40), "MULTIPLY")
        ground = look.mix(moss, ground, leaves)
        rough = look.step(moss, 0, 1, rough, 0.97)
        cushion = look.math("MULTIPLY", moss, look.noise(0.012, 3, 0.7, seed + 31))
        normal = look.bump(cushion, 0.7, 0.012, normal)
    normal = look.bump(grain, 0.25, 0.002 + rock["long"] * 0.0006, normal)
    return look.finish(ground, rough, 0.0, normal)


CACHE_MOSS = TEXTURES.parents[1] / "ambientcg/1k/Moss001/Moss001_1K-JPG_Color.jpg"


def light_mesh(scan, rock, triangles):
    """One closed skin around the scan with few triangles."""
    low = scan.copy()
    low.data = scan.data.copy()
    low.name = "low"
    bpy.context.collection.objects.link(low)
    changed(low, "REMESH", mode="VOXEL", voxel_size=rock["long"] / 130)
    mesh = bmesh.new()
    mesh.from_mesh(low.data)
    mesh.verts.ensure_lookup_table()
    left = set(mesh.verts)
    largest = []
    while left:
        group, front = [], [left.pop()]
        while front:
            vert = front.pop()
            group.append(vert)
            for edge in vert.link_edges:
                other = edge.other_vert(vert)
                if other in left:
                    left.remove(other)
                    front.append(other)
        largest = max(largest, group, key=len)
    keep = set(largest)
    bmesh.ops.delete(mesh, geom=[v for v in mesh.verts if v not in keep], context="VERTS")
    count = sum(len(f.verts) - 2 for f in mesh.faces)
    mesh.to_mesh(low.data)
    mesh.free()
    changed(low, "DECIMATE", ratio=triangles / count, use_collapse_triangulate=True)
    low.data.polygons.foreach_set("use_smooth", [True] * len(low.data.polygons))
    return low


def six_sides(low):
    """Texture places in six pieces, one for each side the stone turns to. Few seams let the far
    details share the texture."""
    mesh = low.data
    places = np.array([v.co for v in mesh.vertices])
    edges = np.array([e.vertices[:] for e in mesh.edges])
    count = np.maximum(np.bincount(edges.ravel(), minlength=len(places)), 1)[:, None]
    for _ in range(40):
        total = np.zeros_like(places)
        np.add.at(total, edges[:, 0], places[edges[:, 1]])
        np.add.at(total, edges[:, 1], places[edges[:, 0]])
        places = (places + total / count) / 2
    faces = np.array([p.vertices[:] for p in mesh.polygons])
    a, b, c = (places[faces[:, i]] for i in range(3))
    normal = np.cross(b - a, c - a)
    normal /= np.maximum(np.linalg.norm(normal, axis=1, keepdims=True), 1e-12)
    side = np.argmax(np.concatenate([normal, -normal], 1), 1)
    borders = {}
    for f, face in enumerate(faces):
        for i in range(3):
            borders.setdefault(tuple(sorted((face[i], face[i - 1]))), []).append(f)
    beside = [[] for _ in faces]
    for pair in borders.values():
        for f in pair:
            beside[f] += [g for g in pair if g != f]
    # Islands of a few faces join the side around them.
    for _ in range(8):
        group = np.full(len(faces), -1)
        groups = []
        for start in range(len(faces)):
            if group[start] >= 0:
                continue
            group[start], members = len(groups), [start]
            for f in members:
                for g in beside[f]:
                    if group[g] < 0 and side[g] == side[start]:
                        group[g] = len(groups)
                        members.append(g)
            groups.append(members)
        small = [m for m in groups if len(m) < len(faces) * 0.03]
        if not small:
            break
        for members in small:
            around = [side[g] for f in members for g in beside[f] if side[g] != side[members[0]]]
            if around:
                side[members] = np.bincount(around).argmax()
    seams = {pair for pair, f in borders.items() if len({side[g] for g in f}) > 1}
    for edge in mesh.edges:
        edge.use_seam = tuple(sorted(edge.vertices)) in seams
    for layer in list(mesh.uv_layers):
        mesh.uv_layers.remove(layer)
    mesh.uv_layers.new(name="atlas")
    only(low)
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.unwrap(method="ANGLE_BASED", margin=0.004)
    bpy.ops.uv.select_all(action="SELECT")
    bpy.ops.uv.average_islands_scale()
    bpy.ops.object.mode_set(mode="OBJECT")
    packed(low, 0.004)


def make(folder, name, seed):
    rock = ROCKS[name]
    fresh()
    scan = scan_of(rock)
    scan.data.materials.clear()
    scan.data.materials.append(stone(rock, "scanned", seed, True))
    scan.data.materials.append(stone(rock, "closed", seed, False))
    long = rock["long"]
    triangles = 5600 if long > 2 else 3600 if long > 0.6 else 1500
    low = light_mesh(scan, rock, triangles)
    six_sides(low)
    maps = bake(low, 1024 if long > 0.6 else 512, scan, long * 0.02, long * 0.4)
    save(folder, name, maps, {"near": corners(low)}, smooth=True, within=0.05 if long > 0.6 else 0.02,
         mid=800 if long > 2 else 600 if long > 0.6 else 300, far=150 if long > 0.6 else 80)


folder, names = arguments()
failed = []
for seed, name in enumerate(ROCKS):
    if not names or name in names:
        try:
            make(folder, name, seed * 7.3 + 1)
        except Exception:
            traceback.print_exc()
            failed.append(name)
if failed:
    raise SystemExit(f"failed: {failed}")
