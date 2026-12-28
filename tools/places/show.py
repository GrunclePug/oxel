"""Pictures to judge the files by: four sides, 1 m, 5 m, 40 m, the shells, and a photo of the real thing.

    blender -b --factory-startup --python show.py -- SHEET_FOLDER GLB_FOLDER PHOTO_FOLDER [NAME...]

Photos are called NAME.jpg. `far` shows at 40 m, `mid` at 12 m, `near` closer.
"""
import math
import pathlib
import sys

import bpy
import numpy as np
from mathutils import Vector
from PIL import Image, ImageDraw

sys.path.insert(0, str(pathlib.Path(__file__).parent))
from shared import CACHE, TEXTURES, Look, arguments, fresh

WIDE, HIGH = 520, 400


def world(scene):
    nodes = scene.world.node_tree.nodes
    scene.world.use_nodes = True
    sky = nodes.new("ShaderNodeTexEnvironment")
    sky.image = bpy.data.images.load(str(CACHE / "polyhaven/skies/kloofendal_48d_partly_cloudy_puresky/kloofendal_48d_partly_cloudy_puresky.hdr"))
    ground = next(n for n in nodes if n.type == "BACKGROUND")
    scene.world.node_tree.links.new(sky.outputs[0], ground.inputs[0])
    scene.render.film_transparent = False
    scene.view_settings.view_transform = "AgX"
    scene.view_settings.exposure = 0.0
    scene.cycles.samples = 40
    scene.cycles.use_denoising = True
    scene.render.use_persistent_data = True
    look = Look("floor")
    path = next((TEXTURES / "forrest_ground_01/textures").glob("*diff*"))
    look.finish(look.picture(path, around=True, scale=(0.5,) * 3), 0.95)
    bpy.ops.mesh.primitive_plane_add(size=300)
    bpy.context.object.data.materials.append(look.material)
    return bpy.context.object


def shot(scene, eye, at, angle, size, path):
    camera = scene.camera
    camera.location = eye
    camera.rotation_euler = (Vector(at) - Vector(eye)).to_track_quat("-Z", "Y").to_euler()
    camera.data.angle = math.radians(angle)
    camera.data.clip_start = 0.02
    scene.render.resolution_x, scene.render.resolution_y = size
    scene.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)
    return Image.open(path).convert("RGB")


def sheet(scene, floor, folder, glb, photos):
    name = glb.stem
    old = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(glb))
    new = {o.name.split(".")[0]: o for o in bpy.data.objects if o not in old}
    low = np.min([new["near"].bound_box[i] for i in range(8)], 0)
    high = np.max([new["near"].bound_box[i] for i in range(8)], 0)
    size = high - low
    middle = (low + high) / 2
    # A jetty stands in water: the bed lies at the foot of its posts, not on its deck.
    # A quay does the same, and there the eye goes along its wall.
    floor.location.z = {"jetty": -2.0, "quay_block": -3.3, "quay_ladder": -3.3}.get(name, 0)
    quay = name.startswith("quay")
    # So far off that all above the ground fits, 38 degrees wide.
    away = max(float(np.hypot(size[0], size[1])) * 1.5, float(high[2] - max(low[2], floor.location.z)) * 2.1)
    middle[2] = max(middle[2], high[2] / 2) if not quay else -1.4
    hulls = [o for n, o in new.items() if n.startswith("hull")]
    details = {n: new[n] for n in ("near", "mid", "far") if n in new}

    def use(objects):
        for o in new.values():
            o.hide_render = o not in objects
    take = lambda want: [details.get(want) or details.get("far" if want == "mid" else "mid") or details["near"]]
    file = folder / f"{name}.part.png"
    made = []
    use(take("near"))
    for turn, label in ((30, "front"), (120, "right"), (210, "back"), (300, "left")):
        a = math.radians(turn)
        eye = middle + np.array([math.sin(a), -math.cos(a), 0.42]) * away
        made.append((label, shot(scene, eye, middle, 38, (WIDE, HIGH), file)))
    a = math.radians(20 if not quay else 65)
    aim = np.array([middle[0], middle[1], min(max(middle[2], high[2] * 0.75), 2.6)])
    side = np.array([math.sin(a), -math.cos(a), 0])
    reach = min(size[0], size[1]) / 2
    if quay:
        aim[2] = -0.5
    eye = aim + side * (reach + 1.0) + (0, 0, 0.35)
    made.append(("1 m", shot(scene, eye, aim, 55, (WIDE, HIGH), file)))
    eye = aim + side * (reach + 5.0)
    eye[2] = 1.7
    made.append(("5 m", shot(scene, eye, middle, 55, (WIDE, HIGH), file)))
    use(take("mid"))
    eye = middle + side * 12
    eye[2] = 1.7
    made.append(("mid at 12 m, 3x", shot(scene, eye, middle, 20, (WIDE, HIGH), file)))
    use(take("far"))
    eye = middle + side * 40
    eye[2] = 1.7
    small = shot(scene, eye, middle, 60 / 1920 * WIDE / 3, (WIDE // 3, HIGH // 3), file)
    made.append(("far at 40 m, 3x", small.resize((WIDE, HIGH), Image.NEAREST)))
    use(hulls)
    for i, o in enumerate(hulls):
        look = Look("shell")
        rest = math.modf(i * 0.618)[0] * 6.28
        look.finish([0.4 + 0.35 * math.cos(rest + k) for k in (0, 2.1, 4.2)], 0.8)
        o.data.materials.clear()
        o.data.materials.append(look.material)
    a = math.radians(30)
    eye = middle + np.array([math.sin(a), -math.cos(a), 0.42]) * away
    made.append((f"{len(hulls)} shells", shot(scene, eye, middle, 38, (WIDE, HIGH), file)))
    if (photos / f"{name}.jpg").exists():
        photo = Image.open(photos / f"{name}.jpg").convert("RGB")
        photo.thumbnail((WIDE, HIGH))
        made.append(("photo", photo))
    file.unlink()
    whole = Image.new("RGB", (WIDE * 5, (HIGH + 16) * 2), (30, 30, 30))
    draw = ImageDraw.Draw(whole)
    for i, (label, picture) in enumerate(made):
        x, y = i % 5 * WIDE, i // 5 * (HIGH + 16)
        whole.paste(picture, (x, y + 16))
        draw.text((x + 4, y + 2), f"{name}: {label}", fill=(255, 255, 255))
    whole.save(folder / f"{name}.jpg", quality=88)
    for o in new.values():
        bpy.data.objects.remove(o)
    bpy.ops.outliner.orphans_purge(do_recursive=True)
    print("SHEET", name, flush=True)


def main():
    folder, (files, photos, *names) = arguments()
    scene = fresh()
    floor = world(scene)
    scene.camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
    scene.collection.objects.link(scene.camera)
    for glb in sorted(pathlib.Path(files).glob("*.glb")):
        if not names or glb.stem in names:
            sheet(scene, floor, folder, glb, pathlib.Path(photos))


main()
