"""blender -b --factory-startup -P tools/vehicles/sedan/build.py -- /path/to/previews"""

import sys
from pathlib import Path

import bpy

sys.dont_write_bytecode = True
here = Path(__file__).resolve().parent
sys.path.insert(0, str(here))
from export import export
from interior import inside
from shell import exterior, lights
from shop import point, scene
from wheels import wheels

exterior()
shell = list(bpy.data.objects)
inside()
wheels()
lights()


def aim(obj, at):
    obj.rotation_euler = (point(at) - obj.location).to_track_quat("-Z", "Y").to_euler()


def studio(folder):
    folder.mkdir(parents=True, exist_ok=True)
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 4
    scene.cycles.use_denoising = True
    scene.cycles.max_bounces = 5
    scene.render.resolution_percentage = 100
    scene.render.resolution_x = 900
    scene.render.resolution_y = 550
    scene.world = bpy.data.worlds.new("World")
    scene.world.color = (0.32, 0.35, 0.4)
    scene.view_settings.look = "AgX - Medium High Contrast"
    bpy.ops.mesh.primitive_plane_add(size=2000, location=(0, 0, -0.001))
    ground = bpy.data.materials.new("Floor")
    ground.diffuse_color = (0.205, 0.213, 0.23, 1.0)
    bpy.context.object.data.materials.append(ground)
    for at, w, h, energy in [
        ((1, 1, 6), 7, 2.5, 730),
        ((4, -1, 2.7), 4, 0.9, 340),
        ((-3, -1, 3), 6, 1.3, 580),
        ((0, 5, 1.8), 3, 2, 160),
    ]:
        bpy.ops.object.light_add(type="AREA", location=point(at))
        obj = bpy.context.object
        obj.data.shape = "RECTANGLE"
        obj.data.size = w
        obj.data.size_y = h
        obj.data.energy = energy
        aim(obj, (0, 0, 0.66))
    bpy.ops.object.camera_add()
    cam = scene.camera = bpy.context.object
    for name, at, to, lens in [
        ("front", (4.72, 6.42, 2.3), (0, -0.05, 0.72), 59),
        ("side", (8.3, 0, 1.42), (0, -0.05, 0.72), 57),
        ("back", (-4.52, -6.6, 2.16), (0, -0.06, 0.69), 59),
        ("driver", (0.375, -0.11, 1.196), (0.19, 0.88, 0.925), 19),
        ("seats", (2.8, 1.25, 3.61), (0, -0.3, 0.6), 44),
    ]:
        if name == "seats":
            for obj in shell:
                obj.hide_render = True
        if name == "driver":
            # Avoid the forward softbox shining straight into the camera.
            for light in bpy.data.objects:
                if light.type == "LIGHT":
                    light.visible_transmission = False
            bpy.ops.object.light_add(type="AREA", location=point((0.1, -0.06, 1.29)))
            fill = bpy.context.object
            fill.data.size = 0.65
            fill.data.energy = 11
            aim(fill, (0.19, 0.65, 0.7))
        cam.location = point(at)
        cam.data.lens = lens
        cam.data.clip_start = 0.015
        aim(cam, to)
        scene.render.filepath = str(folder / (name + ".png"))
        bpy.ops.render.render(write_still=True)
        if name == "driver":
            bpy.data.objects.remove(fill, do_unlink=True)


export()

if "--" in sys.argv:
    studio(Path(sys.argv[sys.argv.index("--") + 1]))
