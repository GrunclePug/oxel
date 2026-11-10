# The demo's woman: an adult female MakeHuman body dressed from MakeHuman's
# CC0 system assets (skin, eyes, eyebrows, eyelashes, hair, a blouse and
# skirt, leggings and boots). `make bodies` runs it; oxel's
# tools/bodies/dress.py does the export (docs/bodies.md, SPEC 9.6):
#
#   blender -b --python-exit-code 1 --python games/demo/bodies/woman.py -- games/demo/assets/body/woman.glb

import os
import sys

import bmesh

sys.dont_write_bytecode = True
OXEL = os.environ.get("OXEL") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..")
sys.path.insert(0, os.path.join(OXEL, "tools", "bodies"))
import dress  # noqa: E402
from dress import Maps, Part  # noqa: E402

# The leggings are the sports suit's lower half: its islands that reach
# below this fraction of the body's height (the cropped top doesn't).
LEGGINGS_BELOW = 0.5


def leggings_only(ctx, name):
    """Deletes the sports suit's islands that don't reach below the cut, and
    the top half of its delete group (its top's stays with the top)."""
    cut = ctx.zmin + LEGGINGS_BELOW * (ctx.zmax - ctx.zmin)
    obj = ctx.objs[name]
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    bm.verts.ensure_lookup_table()
    seen = set()
    drop = []
    world = obj.matrix_world
    for start in bm.verts:
        if start.index in seen:
            continue
        island = []
        stack = [start]
        seen.add(start.index)
        while stack:
            v = stack.pop()
            island.append(v)
            for e in v.link_edges:
                o = e.other_vert(v)
                if o.index not in seen:
                    seen.add(o.index)
                    stack.append(o)
        if min((world @ v.co).z for v in island) > cut:
            drop.extend(island)
    bmesh.ops.delete(bm, geom=drop, context="VERTS")
    bm.to_mesh(obj.data)
    bm.free()
    obj.data.update()
    body = ctx.body
    vg = body.vertex_groups.get(ctx.delete[name])
    if vg is not None:
        vg.remove([v.index for v in body.data.vertices if (body.matrix_world @ v.co).z > cut])


dress.export(
    dress.Body(
        name="woman",
        who="the demo's woman",
        height=1.7,
        skin="skins/young_caucasian_female/young_caucasian_female.mhmat",
        skin_maps=Maps(512, 0.5, "ao", relief=6.0),
        parts=[
            Part("eyes", "Eyes", "eyes/low-poly/low-poly.mhclo", Maps(128, 0.15), mhmat="eyes/materials/brown.mhmat"),
            Part("brows", "Eyebrows", "eyebrows/eyebrow001/eyebrow001.mhclo", Maps(256, 0.8, "cutout")),
            Part("lashes", "Eyelashes", "eyelashes/eyelashes01/eyelashes01.mhclo", Maps(256, 0.8, "cutout")),
            Part("hair", "Hair", "hair/braid01/braid01.mhclo", Maps(512, 0.45, "cutout"), cap=3000),
            Part("dress", "Clothes", "clothes/female_elegantsuit01/female_elegantsuit01.mhclo", Maps(512, 0.85), garment=True),
            Part("leggings", "Clothes", "clothes/female_sportsuit01/female_sportsuit01.mhclo", Maps(512, 0.75), garment=True),
            Part("boots", "Clothes", "clothes/shoes03/shoes03.mhclo", Maps(256, 0.5), cap=2000, garment=True),
        ],
        hooks={"leggings": leggings_only},
    )
)
