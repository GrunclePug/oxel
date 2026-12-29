"""A reference body on the same bones, permanently in fitted boxer shorts.

    blender -b body.blend --python shorts.py -- <out.blend>
"""
import os
import sys

import bmesh
import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import export as X
import head
from parts import *

HEM, WAIST = 0.768, 1.065


def cut(o, heights):
    b = bmesh.new()
    b.from_mesh(o.data)
    for z in heights:
        bmesh.ops.bisect_plane(b, geom=b.verts[:] + b.edges[:] + b.faces[:], dist=1e-5,
                               plane_co=(0, 0, z), plane_no=(0, 0, 1))
    b.to_mesh(o.data)
    b.free()


skin = head.face()
# The skeleton stands in boots. Let the ankles down to give the bare soles the
# same contact plane while keeping the knee, hip and every bind matrix in place.
p = X.positions(skin)
p[:, 2] -= p[:, 2].min() * (1 - ease_in((p[:, 2] - 0.095) / 0.26))
move(skin, p)

# MPFB's default weights have a sharp cliff in the armpit crease that stretches
# skin >4x when an arm reaches overhead while swimming. Smooth weights smoothly
# around the major joints before copying the shorts so both share the transition.
bone_at = {b.name: np.array(b.head_local) for b in O["Bones"].data.bones}
w, e = X.weights(skin), edges_of(skin)
for s in "LR":
    near = np.linalg.norm(p - bone_at[f"UpperArm{s}"], axis=1)
    active = [J[k] for k in ("Chest", "Spine", f"Clavicle{s}", f"UpperArm{s}")]
    smoothed = smooth(w[:, active], e, len(p), 520)
    blend = (1.0 - ease_in((near - 0.115) / 0.070))[:, None]
    w[:, active] = w[:, active] * (1.0 - blend) + smoothed * blend
    near = np.linalg.norm(p - bone_at[f"Thigh{s}"], axis=1)
    active = [J[k] for k in ("Pelvis", "Spine", f"Thigh{s}")]
    smoothed = smooth(w[:, active], e, len(p), 140)
    blend = (1.0 - ease_in((near - 0.085) / 0.055))[:, None]
    w[:, active] = w[:, active] * (1.0 - blend) + smoothed * blend
near = np.min([np.linalg.norm(p - bone_at[j], axis=1) for j in ("ForearmL", "ForearmR", "ShinL", "ShinR")], axis=0)
active = np.flatnonzero(w[near < 0.110].max(0) > 1e-4)
smoothed = smooth(w[:, active], e, len(p), 20)
blend = (1.0 - ease_in((near - 0.060) / 0.050))[:, None]
w[:, active] = w[:, active] * (1.0 - blend) + smoothed * blend
w /= np.maximum(w.sum(1, keepdims=True), 1e-9)
X.set_weights(skin, w)

# A continuous piece over the hips and upper thighs. It takes its weights
# from the same rings of vertices as the legs, even along the inseam.
trunks = X.copy(skin, "shorts")
for key in list(trunks.keys()):
    del trunks[key]
trunks.data.materials.clear()
trim(trunks, (np.abs(p[:, 0]) < 0.245) & (p[:, 2] > HEM - 0.05) & (p[:, 2] < WAIST + 0.05))
cut(trunks, [HEM, HEM + 0.012, WAIST - 0.035, WAIST])
z = X.positions(trunks)[:, 2]
trim(trunks, (z >= HEM - 1e-5) & (z <= WAIST + 1e-5))
p = X.positions(trunks)
z = p[:, 2]
e = edges_of(trunks)
# Bridge concave hollows without pulling the shorts into convex hips or back.
give = ease_in((z - HEM) / 0.060) * ease_in((WAIST - z) / 0.075)
relaxed = smooth(p, e, len(p), 12)
n = normals_of(trunks)
out = np.maximum(0.0, ((relaxed - p) * n).sum(1))[:, None] * n
p += give[:, None] * out
p += (0.003 + 0.004 * give)[:, None] * n
move(trunks, p)
unfold(trunks)
plain = colour("#304054")
band = colour("#222f40")
middle = np.array([f.center.z for f in trunks.data.polygons])
edge = (middle > WAIST - 0.035) | (middle < HEM + 0.012)
tint = faces_to_corners(trunks, np.where(edge[:, None], band, plain))
paint(trunks, tint * corners(trunks, 1 + 0.045 * rough_noise(p, 54))[:, None], 0.82)
part(trunks, kind="body", layer=0, budget=6500, detail="textile", lip=True,
     bump=0.00024, bump_scale=760.)

# The covered part is absent from the delivered mesh and from its baked maps.
# Tuck the short overlap rims slightly inward so deep crouches never poke through.
cut(skin, [HEM, HEM + 0.025, WAIST - 0.025, WAIST])
p = X.positions(skin)
trim(skin, (np.abs(p[:, 0]) > 0.245) | (p[:, 2] < HEM + 0.0251) | (p[:, 2] > WAIST - 0.0251))
p, n = X.positions(skin), normals_of(skin)
tuck_top = (np.abs(p[:, 0]) < 0.245) & (p[:, 2] > WAIST - 0.03) & (p[:, 2] < WAIST)
tuck_bot = (np.abs(p[:, 0]) < 0.245) & (p[:, 2] > HEM) & (p[:, 2] < HEM + 0.03)
p[tuck_top] -= n[tuck_top] * (0.003 * ease_in((WAIST - p[tuck_top, 2]) / 0.025))[:, None]
p[tuck_bot] -= n[tuck_bot] * (0.003 * ease_in((p[tuck_bot, 2] - HEM) / 0.025))[:, None]
move(skin, p)
head.eyes()
head.strands()
keep_parts(sys.argv[sys.argv.index("--") + 1])
