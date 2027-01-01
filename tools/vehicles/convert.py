# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["numpy==2.3.5", "pillow==12.0.0", "embreex==2.17.7.post7"]
# ///
"""Makes the models of vehicles for the game out of free ones.

    uv run tools/vehicles/convert.py [--from FOLDER] [NAME ...]

It fetches each source once into the folder, cuts it into the parts that move, and
writes `crates/oxel-scene-render/assets/vehicle/fleet/<name>.glb`: one node for each part, with its joint as
the origin and without a turn of its own. What a part hangs on and points at stands in the
`extras` of its node, so that the game has nothing to guess:

- `on`: what it moves with. `body`; `slides0`, the hub of wheel 0 without its steering;
  `hub0`, with it; `steer0`, which turns with that wheel but does not slide; `wheel0`,
  which rolls too; or the name of another node.
- `aims`: a place and what that is on. The part turns about its joint and points there.
- `coil`: a spring from its joint to `aims`: radius, wire, turns, and how much of the way
  is no coil at its start and its end. It has no mesh, the game bends it itself.
- `lamp`: `head` or `brake`. `helm`: the axis of a steering wheel. `stand`: the axis and
  the angle of a side stand.
- `glass`: panes, whose colour is the share of light that they let through.
- `spare`: the closed tyre skin of a wheel carried on the body.

A node without a mesh is a place: grips, pegs and seats.
Colours, and the pictures on what has no more than a few triangles, go into the corners,
with how much of the surroundings each one sees. Beside a colour, where others have how
opaque it is, stands how much of a clear coat lies over it.
"""

import argparse
import io
import json
import math
import re
import struct
import urllib.request
from pathlib import Path

import numpy as np

ROOT = Path(__file__).parents[2]
KINDS = {5120: "i1", 5121: "u1", 5122: "<i2", 5123: "<u2", 5125: "<u4", 5126: "<f4"}
WIDTHS = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}


class Source:
    """A glTF file with every mesh in the axes of the whole."""

    def __init__(self, path, middle):
        """`middle` is between the axles, from where the game counts."""
        data = path.read_bytes()
        size = struct.unpack("<I", data[12:16])[0]
        self.json, self.bytes = json.loads(data[20 : 20 + size]), data[28 + size :]
        self.pictures = {}
        self.nodes = {}
        for root in self.json["scenes"][self.json.get("scene", 0)]["nodes"]:
            start = np.eye(4)
            start[2, 3] = -middle
            self.walk(root, start)

    def walk(self, index, above):
        node = self.json["nodes"][index]
        x, y, z, w = node.get("rotation", [0, 0, 0, 1])
        turn = np.eye(4)
        turn[:3, :3] = [
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
        ]
        turn[:3, :3] *= node.get("scale", [1, 1, 1])
        turn[:3, 3] = node.get("translation", [0, 0, 0])
        here = above @ turn
        self.nodes[node["name"]] = (index, here)
        for child in node.get("children", []):
            self.walk(child, here)

    def read(self, index):
        a = self.json["accessors"][index]
        view = self.json["bufferViews"][a["bufferView"]]
        kind, width = np.dtype(KINDS[a["componentType"]]), WIDTHS[a["type"]]
        step = view.get("byteStride") or width * kind.itemsize
        start = view.get("byteOffset", 0) + a.get("byteOffset", 0)
        at = np.arange(a["count"])[:, None] * step + np.arange(width * kind.itemsize)
        raw = np.frombuffer(self.bytes, np.uint8)[start:][at].copy()
        out = raw.view(kind).reshape(a["count"], width)
        if a.get("normalized"):
            out = out.astype("f4") / np.iinfo(kind).max
        return out

    def picture(self, texture):
        """Linear colours of a picture."""
        from PIL import Image

        source = self.json["textures"][texture["index"]]["source"]
        if source not in self.pictures:
            view = self.json["bufferViews"][self.json["images"][source]["bufferView"]]
            start = view.get("byteOffset", 0)
            data = self.bytes[start : start + view["byteLength"]]
            rgb = np.asarray(Image.open(io.BytesIO(data)).convert("RGB")) / 255.0
            low = rgb / 12.92
            self.pictures[source] = np.where(
                rgb <= 0.04045, low, ((rgb + 0.055) / 1.055) ** 2.4
            )
        return self.pictures[source]

    def pieces(self, name):
        """The meshes of a node by material: places, normals, colours and triangles."""
        index, here = self.nodes[name]
        mesh = self.json["nodes"][index].get("mesh")
        if mesh is None:
            return
        turn = np.linalg.inv(here[:3, :3]).T
        for part in self.json["meshes"][mesh]["primitives"]:
            of = part["attributes"]
            material = self.json["materials"][part["material"]]
            # Shapes for bumps, and the shine and dust of the author's own animations.
            if re.match("Collision|Halo|Dust|Glow", material["name"]):
                continue
            pbr = material.get("pbrMetallicRoughness", {})
            places = self.read(of["POSITION"]) @ here[:3, :3].T + here[:3, 3]
            normals = self.read(of["NORMAL"]) @ turn.T
            normals /= np.linalg.norm(normals, axis=1, keepdims=True) + 1e-12
            faces = self.read(part["indices"]).reshape(-1, 3).astype(np.int64)
            colour = np.ones((len(places), 3)) * pbr.get("baseColorFactor", [1] * 4)[:3]
            if "baseColorTexture" in pbr:
                picture = self.picture(pbr["baseColorTexture"])
                uv = self.read(of["TEXCOORD_0"])
                if len(faces) <= 8:
                    places, normals, uv, faces = finer(places, normals, uv, faces)
                    colour = np.ones((len(places), 3)) * colour[0]
                    colour = colour * sample(picture, uv)
                else:
                    # Grain that is finer than the corners would only be noise there.
                    colour = colour * picture.mean((0, 1))
            piece = Piece(material["name"], pbr, places, normals, colour, faces)
            coat = material.get("extensions", {}).get("KHR_materials_clearcoat", {})
            piece.coat = coat.get("clearcoatFactor", float(piece.name in COATED))
            if piece.name in CLEAR:
                piece = sheet(piece)
                piece.clear = CLEAR[piece.name]
            yield piece


# What one looks through, and the share of light that comes out behind it. Windows of cars
# let 70 % through at the least (ECE R43).
CLEAR = {"Glass": 0.72, "Lens": 0.88, "Screen": 0.52}
# Paint under a clear coat in the one model that does not say so itself.
COATED = ("Paint_Graphite", "Paint_Sand", "Carbon")


def sheet(piece):
    """A pane of one sheet: of one that was made with two faces, that which looks away from
    the middle of the vehicle."""
    corners = piece.places[piece.faces]
    flat = np.cross(corners[:, 1] - corners[:, 0], corners[:, 2] - corners[:, 0])
    area = np.linalg.norm(flat, axis=1)
    flat /= area[:, None] + 1e-15
    start = corners.mean(1) - flat * 1e-4
    far = scene_of([piece]).run(
        start.astype("f4"), -flat.astype("f4"), query="DISTANCE"
    )
    if area[far < 0.02].sum() < 0.5 * area.sum():
        return piece
    return piece.take((flat * (corners.mean(1) - [0, 0.6, 0])).sum(1) > 0)


def finer(places, normals, uv, faces, cut=40):
    """Cut large triangles with a picture so that their corners can carry it."""
    rows = [[], [], []]
    out = []
    for face in faces:
        base, index = sum(map(len, rows[0])), {}
        steps = [(i, j) for i in range(cut + 1) for j in range(cut + 1 - i)]
        for k, step in enumerate(steps):
            index[step] = base + k
        share = np.array([[1 - (i + j) / cut, i / cut, j / cut] for i, j in steps])
        for row, of in zip(rows, (places, normals, uv)):
            row.append(share @ of[face])
        for i, j in steps:
            if i + j < cut:
                out.append([index[i, j], index[i + 1, j], index[i, j + 1]])
            if i + j < cut - 1:
                out.append([index[i + 1, j], index[i + 1, j + 1], index[i, j + 1]])
    return *(np.concatenate(row) for row in rows), np.array(out)


def sample(picture, uv):
    high, wide = picture.shape[:2]
    x = np.clip(uv[:, 0] % 1.0 * wide, 0, wide - 1).astype(int)
    y = np.clip(uv[:, 1] % 1.0 * high, 0, high - 1).astype(int)
    return picture[y, x]


class Piece:
    def __init__(self, name, pbr, places, normals, colour, faces):
        self.name, self.places, self.normals = name, places, normals
        self.colour, self.faces = colour, faces
        self.metal = pbr.get("metallicFactor", 1.0)
        self.rough = pbr.get("roughnessFactor", 1.0)
        self.coat, self.clear = 0.0, None

    def take(self, chosen):
        """The same with some of its triangles."""
        piece = object.__new__(Piece)
        piece.__dict__.update(self.__dict__)
        used, piece.faces = np.unique(self.faces[chosen], return_inverse=True)
        piece.faces = piece.faces.reshape(-1, 3)
        for key in ("places", "normals", "colour"):
            setattr(piece, key, getattr(self, key)[used])
        return piece

    def lumps(self):
        """A number for each triangle that those which touch have in common."""
        near = np.round(self.places * 2e4).astype(np.int64)
        _, same = np.unique(near, axis=0, return_inverse=True)
        faces = same.ravel()[self.faces]
        group = np.arange(faces.max() + 1)
        while True:
            least = group[faces].min(1)
            after = group.copy()
            np.minimum.at(after, group[faces].ravel(), np.repeat(least, 3))
            after = after[after]
            if (after == group).all():
                return group[faces[:, 0]]
            group = after


def lumps_in(piece, low, high):
    """The triangles of the lumps of a piece that lie within a box as a whole."""
    lump = piece.lumps()
    corners = piece.places[piece.faces]
    chosen = np.zeros(len(lump), bool)
    for one in np.unique(lump):
        of = corners[lump == one].reshape(-1, 3)
        if (of.min(0) >= low).all() and (of.max(0) <= high).all():
            chosen |= lump == one
    return chosen


# What each vehicle is made of -----------------------------------------------------

CREDIT = (
    "vinish.dev (https://vinish.dev/free-3d-models/), "
    "CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/)"
)


class Part:
    def __init__(self, joint, **extras):
        self.joint = np.array(joint, float)
        self.extras = extras
        self.pieces = []


def arms(source, parts, wheels):
    """Rods, cylinders and coils between the frame and the hubs, two by two."""
    for name in source.nodes:
        found = re.fullmatch(r"(Arm|Spring)_(\w\w)(_\d)?_Cylinder", name)
        if not found:
            continue
        what, corner, number = found[1], found[2], found[3] or ""
        rod = f"{what}_{corner}{number}_Rod"
        place = lambda n: source.nodes[n][1][:3, 3]
        above, below = place(name), place(rod)
        wheel = wheels[corner]
        # The fifth one steers.
        foot = f"hub{wheel}" if number == "_5" else f"slides{wheel}"
        key = f"{what}_{corner}{number}".lower()
        parts[f"{key}_top"] = top = Part(above, on="body", aims=[below, foot])
        parts[f"{key}_rod"] = low = Part(below, on=foot, aims=[above, "body"])
        top.pieces += source.pieces(name)
        low.pieces += source.pieces(rod)
        if what == "Spring":
            coil(source, parts, f"{name[:-9]}_Coil", key, above, below, foot, top)


def coil(source, parts, node, key, above, below, foot, plates):
    """Measure a coil, and leave its mesh away."""
    for piece in source.pieces(node):
        if not re.search("Sun|Bone|Yellow|White|Orange", piece.name):
            plates.pieces.append(piece)
            continue
        parts[f"{key}_coil"] = measured(piece, above, below, foot)


def measured(piece, above, below, foot):
    way = below - above
    long = np.linalg.norm(way)
    way = way / long
    corners = piece.places - above
    along = corners @ way
    aside = corners - along[:, None] * way
    far = np.linalg.norm(aside, axis=1)
    # Its wire is what lies between the inside and the outside.
    wire = (np.percentile(far, 98) - np.percentile(far, 2)) / 2
    radius = (np.percentile(far, 98) + np.percentile(far, 2)) / 2
    side = np.cross(way, [0.3, 0.5, 0.8])
    side /= np.linalg.norm(side)
    angle = np.arctan2(aside @ np.cross(way, side), aside @ side)
    # Along the coil the angle grows evenly: the rate at which the corners line up best.
    span = np.ptp(along)
    rates = np.linspace(-14, 14, 11201)
    best = max(
        rates[np.abs(rates) > 2],
        key=lambda n: np.abs(np.exp(1j * (angle - 2 * np.pi * n * along / span)).sum()),
    )
    part = Part(
        above,
        on="body",
        aims=[below, foot],
        coil=[radius, wire, best, along.min(), long - along.max()],
    )
    part.colour, part.metal, part.rough = piece.colour[0], piece.metal, piece.rough
    return part


def flare(body, hub):
    """A lip of black plastic around the arch over a wheel, as cars for gravel have it. It
    follows the body and covers the edge, which is torn in the model."""
    angles = np.radians(np.linspace(-17, 197, 108))
    way = np.stack([np.zeros_like(angles), np.sin(angles), np.cos(angles)], 1)
    side, whole = np.sign(hub[0]), scene_of(body.pieces)

    def stands(r):
        """How far out the body is around the hub, without its creases."""
        start = hub + r * way
        start[:, 0] = 2 * side
        into = np.broadcast_to([-side, 0, 0], start.shape)
        out = 2 - whole.run(start.astype("f4"), into.astype("f4"), query="DISTANCE")
        out = np.where(out > 0.5, out, np.nan)
        row = np.pad(out, 4, "edge")
        row = [np.nanmedian(row[i : i + 9]) for i in range(len(out))]
        return np.convolve(np.pad(row, 4, "edge"), np.ones(9) / 9, "valid")

    edge = stands(0.475)
    most = np.array([edge] + [stands(r) for r in np.arange(0.4, 0.475, 0.008)])
    most = np.where(np.isnan(most), 0, most).max(0)
    # Past its lower ends there is nothing to follow but the floor.
    there = (most > np.median(most) - 0.12) & ~np.isnan(edge)
    way, edge, most = way[there], edge[there], most[there]
    edge = np.maximum(edge, most - 0.05)
    # Radius, how far it stands out, and whether from the body at its edge or from where
    # that is widest. From the outer edge around to the inside.
    cut = np.array(
        [
            [0.476, -0.015, 0],
            [0.474, 0.006, 0],
            [0.458, 0.01, 1],
            [0.415, 0.014, 1],
            [0.39, 0.009, 1],
            [0.385, -0.003, 1],
            [0.385, -0.08, 1],
        ]
    )
    along = np.gradient(cut, axis=0)
    looks = np.stack([along[:, 1], -along[:, 0]], 1)
    looks /= np.linalg.norm(looks, axis=1, keepdims=True)
    places, normals = [], []
    for w, low, high in zip(way, edge, most):
        for (r, out, wide), (up, aside) in zip(cut, looks):
            x = (high if wide else low) + out
            places.append(hub * [0, 1, 1] + r * w + [side * x, 0, 0])
            normals.append(up * w + [side * aside, 0, 0])
    places, normals = np.array(places), np.array(normals)
    n, faces = len(cut), []
    for i in range(len(way) - 1):
        for k in range(n - 1):
            a, b = i * n + k, (i + 1) * n + k
            faces += [[a, b, a + 1], [a + 1, b, b + 1]]
    faces = np.array(faces)
    corners = places[faces]
    flat = np.cross(corners[:, 1] - corners[:, 0], corners[:, 2] - corners[:, 0])
    turned = (flat * normals[faces[:, 0]]).sum(1) < 0
    faces[turned] = faces[turned][:, ::-1]
    colour = np.full((len(places), 3), 0.012)
    pbr = {"metallicFactor": 0.0, "roughnessFactor": 0.55}
    body.pieces.append(Piece("Flare", pbr, places, normals, colour, faces))


def wheeled(corners, hips, floor, nearer, flares=False):
    """A car from the racers of that author: hubs, wheels, arms, springs. The hips of its
    driver are here, and their feet so far below. Nobody there reaches the steering wheel,
    so it comes `nearer` by some metres, and its column with it."""

    def build(source):
        wheels = {corner: i for i, corner in enumerate(corners)}
        parts = {"body": Part([0, 0, 0], on="body")}
        at = lambda n: source.nodes[n][1][:3, 3]
        helm = source.nodes["Steering_Wheel"][1]
        hub, axis = helm[:3, 3], helm[:3, 2] * np.sign(helm[1, 2])
        for node in source.nodes:
            # Dust, sparks and shine of the author's own animations.
            if re.search("Glow|Dust|Gravel|Indicator|Splash|Smoke|Cable$", node):
                continue
            if re.match("Arm_|Spring_", node):
                continue
            corner = node[-2:]
            if re.match("Hub_", node):
                key = f"hub_{corner}".lower()
                parts[key] = Part(at(node), on=f"slides{wheels[corner]}")
            elif re.match("Wheel_", node):
                key = f"wheel_{corner}".lower()
                parts[key] = Part(at(node), on=f"wheel{wheels[corner]}")
            elif node == "Steering_Wheel":
                pieces = list(source.pieces(node))
                far = max(np.linalg.norm(p.places - hub, axis=1).max() for p in pieces)
                for piece in pieces:
                    piece.places = piece.places + nearer * axis
                key = "steering_wheel"
                parts[key] = Part(hub + nearer * axis, on="body", helm=axis)
                parts[key].pieces = pieces
                for hand, way in (("left", 1), ("right", -1)):
                    # The middle of the rim, which is 22 mm thick.
                    place = parts[key].joint + (far - 0.011) * way * helm[:3, 0]
                    parts[f"grip_{hand}"] = Part(place, on=key)
                continue
            else:
                key = "body"
            parts[key].pieces += source.pieces(node)
        for piece in parts["body"].pieces:
            along = (piece.places - hub) @ axis
            aside = np.linalg.norm(piece.places - hub - along[:, None] * axis, axis=1)
            end = (aside < 0.03) & (abs(along) < 0.03)
            piece.places = piece.places + nearer * end[:, None] * axis
        if flares:
            for corner in corners:
                flare(parts["body"], at(f"Hub_{corner}"))
        arms(source, parts, wheels)
        parts["seat_driver"] = Part(hips, on="body")
        for foot, side in (("left", 0.12), ("right", -0.1)):
            at = np.add(hips, [side, -floor, 0.8])
            parts[f"pedal_{foot}"] = Part(at, on="body")
        return parts

    return build


def motorcycle(source):
    parts = {}
    at = lambda n: source.nodes[n][1][:3, 3]
    parts["body"] = body = Part([0, 0, 0], on="body")
    parts["steer"] = steer = Part(at("Fork"), on="steer0")
    parts["fork"] = fork = Part(at("Wheel_Front"), on="hub0")
    parts["wheel_front"] = Part(at("Wheel_Front"), on="wheel0")
    parts["wheel_rear"] = Part(at("Wheel_Rear"), on="wheel1")
    parts["swingarm"] = Part(
        at("Swingarm"), on="body", aims=[at("Wheel_Rear"), "slides1"]
    )
    parts["stand"] = Part(at("Side_Stand"), on="body", stand=[[0.1, 0, 1.0], -1.6])
    parts["wheel_front"].pieces += source.pieces("Wheel_Front")
    parts["wheel_rear"].pieces += source.pieces("Wheel_Rear")
    parts["swingarm"].pieces += source.pieces("Swingarm")
    parts["stand"].pieces += source.pieces("Side_Stand")
    # Of the fork, what lies below the seals slides with the wheel.
    inverse = np.linalg.inv(source.nodes["Fork"][1])
    for piece in source.pieces("Fork"):
        lump = piece.lumps()
        own = piece.places @ inverse[:3, :3].T + inverse[:3, 3]
        low = np.zeros(len(lump), bool)
        for one in np.unique(lump):
            of = own[piece.faces[lump == one]].reshape(-1, 3)
            if (
                of[:, 1].max() < -0.29
                and piece.name != "Seal"
                or piece.name == "Fork_Slide"
            ):
                low |= lump == one
        # The mudguard under the headlamp and its stays go with the wheel.
        for on, chosen in ((fork, low), (steer, ~low)):
            if chosen.any():
                on.pieces.append(piece.take(chosen))
    # The damper stands between the frame and the arm.
    above, below = np.array([0, 0.72, -0.17]), np.array([0, 0.45, -0.3])
    parts["shock_top"] = top = Part(above, on="body", aims=[below, "swingarm"])
    parts["shock_rod"] = rod = Part(below, on="swingarm", aims=[above, "body"])
    for piece in source.pieces("Body"):
        if piece.name == "Spring_Yellow":
            parts["shock_coil"] = measured(piece, above, below, "swingarm")
            continue
        # Cases for luggage: they hide how the wheel moves, and hit the ground first.
        gone = np.zeros(len(piece.faces), bool)
        for low, high in CASES:
            gone |= lumps_in(piece, low, high)
        upper = lumps_in(piece, [-0.045, 0.57, -0.21], [0.045, 0.74, -0.12])
        lower = lumps_in(piece, [-0.045, 0.43, -0.34], [0.045, 0.58, -0.24])
        for on, chosen in ((top, upper), (rod, lower), (body, ~(upper | lower | gone))):
            if chosen.any():
                on.pieces.append(piece.take(chosen))
    up = lambda x, y, z: source.nodes["Fork"][1][:3, :3] @ [x, y, z] + at("Fork")
    parts["grip_left"] = Part(up(0.36, 0.337, -0.01), on="steer")
    parts["grip_right"] = Part(up(-0.36, 0.337, -0.01), on="steer")
    parts["peg_left"] = Part([0.2, 0.385, -0.12], on="body")
    parts["peg_right"] = Part([-0.2, 0.37, -0.12], on="body")
    parts["seat"] = Part([0, 0.985, -0.32], on="body")
    return parts


CASES = [
    ([0.235, 0.4, -1.1], [0.55, 0.92, -0.5]),
    ([-0.55, 0.4, -1.1], [-0.235, 0.92, -0.5]),
    ([-0.25, 0.985, -1.2], [0.25, 1.3, -0.7]),
]

HOST = "https://vinish-characters.pages.dev/premium-off-road-racers"
VEHICLES = {
    "motorcycle": (
        "Adventure Motorcycle",
        "https://models.vinish.dev/motorcycles/adventure-motorcycle.glb",
        0.0,
        motorcycle,
    ),
    "buggy": (
        "Desert Buggy",
        f"{HOST}/desert-buggy.glb",
        0.16,
        wheeled(["FR", "FL", "RR", "RL"], [0.32, 0.82, -0.42], 0.22, 0.26),
    ),
    "sixwheeler": (
        "Six-Wheel Explorer",
        f"{HOST}/six-wheel-explorer.glb",
        0.29,
        wheeled(["FR", "FL", "MR", "ML", "RR", "RL"], [0.42, 1.32, 0.74], 0.32, 0.16),
    ),
    "rally": (
        "Rally Car",
        f"{HOST}/rally-car.glb",
        0.01,
        wheeled(["FR", "FL", "RR", "RL"], [0.33, 0.56, -0.29], 0.16, 0.18, True),
    ),
}

# Shade ------------------------------------------------------------------------------

RAYS = 96
REACH = 0.7


def rays():
    """Ways over a half ball, more of them near its top, in the same order each time."""
    i = np.arange(RAYS) + 0.5
    far, turn = np.sqrt(i / RAYS), np.pi * (1 + 5**0.5) * i
    return np.stack([far * np.cos(turn), far * np.sin(turn), np.sqrt(1 - far**2)], 1)


def seen(scene, places, normals):
    """Of each place, the share of its surroundings that is open, and whether any ray
    gets out of the vehicle."""
    aside = np.where(np.abs(normals[:, :1]) < 0.9, [[1.0, 0, 0]], [[0, 1.0, 0]])
    x = np.cross(normals, aside)
    x /= np.linalg.norm(x, axis=1, keepdims=True) + 1e-12
    y = np.cross(normals, x)
    open_, out = np.zeros(len(places)), np.zeros(len(places), bool)
    start = (places + normals * 2e-3).astype("f4")
    for a, b, c in rays():
        way = (x * a + y * b + normals * c).astype("f4")
        far = scene.run(start, way, query="DISTANCE")
        open_ += np.clip(far / REACH, 0, 1) ** 0.5
        out |= far > 20
    return open_ / RAYS, out


def scene_of(pieces):
    from embreex import rtcore_scene
    from embreex.mesh_construction import TriangleMesh

    scene = rtcore_scene.EmbreeScene()
    faces = np.concatenate([p.places[p.faces] for p in pieces]).astype("f4")
    TriangleMesh(scene, faces)
    return scene


def shaded(parts):
    """Darken what is in a corner, and drop triangles that nobody outside can see: no ray
    gets out from any of their corners or their middles, on either side."""
    still = [p for part in parts.values() for p in part.pieces if p.clear is None]
    wheels = [k for k, p in parts.items() if p.extras["on"].startswith("wheel")]
    whole = scene_of(still)
    dropped = 0
    for key, part in parts.items():
        if not part.pieces:
            continue
        panes = [p for p in part.pieces if p.clear is not None]
        part.pieces = [p for p in part.pieces if p.clear is None]
        # A wheel turns, so only what turns with it may darken it.
        scene = scene_of(part.pieces) if key in wheels else whole
        kept = []
        for piece in part.pieces:
            open_, _ = seen(scene, piece.places, piece.normals)
            corners = piece.places[piece.faces]
            flat = np.cross(
                corners[:, 1] - corners[:, 0], corners[:, 2] - corners[:, 0]
            )
            flat /= np.linalg.norm(flat, axis=1, keepdims=True) + 1e-12
            live = np.zeros(len(piece.faces), bool)
            for side in (1, -1):
                live |= seen(whole, piece.places, side * piece.normals)[1][
                    piece.faces
                ].any(1)
                live |= seen(whole, corners.mean(1), side * flat)[1]
            # Its other side turns up as the wheel rolls.
            live |= key in wheels
            dropped += (~live).sum()
            piece.colour = np.column_stack([piece.colour, open_])
            if live.any():
                kept.append(piece.take(live))
        for pane in panes:
            pane.colour = np.ones((len(pane.places), 4))
            pane.colour[:, :3] = pane.clear
        part.pieces = kept + panes
    print(f"  {dropped} triangles that nobody can see are gone")


# Writing ----------------------------------------------------------------------------


def lamp(name):
    if re.fullmatch("Lamp_Red|Lens_Red", name):
        return "brake"
    if re.fullmatch("Lamp_LED|Lens_Bright|LED", name):
        return "head"
    return None


def plain(value):
    if isinstance(value, np.ndarray):
        return [round(float(v), 5) for v in value]
    if isinstance(value, (list, tuple)):
        return [plain(v) for v in value]
    return round(float(value), 5) if isinstance(value, (float, np.floating)) else value


def separate_spare(out):
    """The six-wheeler carries another of its tyres on the roof.
    It shares the rubber of the road wheels. Keep the material and its
    triangles intact, but let the game draw its two walls from outside.
    """
    nodes, meshes = out["nodes"], out["meshes"]
    body = next(n for n in nodes if n["name"] == "body")
    front = next(n for n in nodes if n["extras"].get("on") == "wheel0" and "mesh" in n)
    material = meshes[front["mesh"]]["primitives"][0]["material"]
    pieces = meshes[body["mesh"]]["primitives"]
    (rubber,) = [part for part in pieces if part["material"] == material]
    bounds = out["accessors"][rubber["attributes"]["POSITION"]]
    assert bounds["min"][1] * body["scale"][1] / 32767 > 2.4
    pieces.remove(rubber)
    out["scenes"][0]["nodes"].append(len(nodes))
    nodes.append(
        {
            **body,
            "name": "spare",
            "extras": {"on": "body", "spare": True},
            "mesh": len(meshes),
        }
    )
    meshes.append({"primitives": [rubber]})


def write(path, title, parts, *, generator="tools/vehicles/convert.py"):
    out = {
        "asset": {
            "version": "2.0",
            "generator": generator,
        },
        "extensionsUsed": ["KHR_mesh_quantization"],
        "extensionsRequired": ["KHR_mesh_quantization"],
        "scene": 0,
        "scenes": [{"nodes": []}],
        "nodes": [],
        "meshes": [],
        "materials": [],
        "accessors": [],
        "bufferViews": [],
    }
    if title is not None:
        out["asset"]["copyright"] = f'"{title}" by {CREDIT}, cut into parts, colours in corners'
    data, materials, meshes, count = bytearray(), {}, [], 0

    def put(array, kind, width, target, **more):
        while len(data) % 4:
            data.append(0)
        raw = array.tobytes()
        view = {"buffer": 0, "byteOffset": len(data), "byteLength": len(raw)}
        if array.ndim == 2:
            view["byteStride"] = array.shape[1] * array.itemsize
        out["bufferViews"].append({**view, "target": target})
        data.extend(raw)
        out["accessors"].append(
            {
                "bufferView": len(out["bufferViews"]) - 1,
                "componentType": kind,
                "count": len(array),
                "type": width,
                **more,
            }
        )
        return len(out["accessors"]) - 1

    def add(name, joint, extras, pieces):
        nonlocal count
        node = {"name": name, "translation": plain(joint), "extras": extras}
        if pieces:
            size = float(max(np.abs(p.places - joint).max() for p in pieces))
            # Up, or the farthest corner would not fit.
            node["scale"] = [math.ceil(size * 1e5) / 1e5] * 3
            size = node["scale"][0]
            # Wheels that are alike have one mesh.
            corners = np.concatenate([p.places for p in pieces]) - joint
            for other, mesh, large in meshes:
                same = other.shape == corners.shape
                if same and np.abs(other - corners).max() < 1e-4:
                    node["mesh"], node["scale"] = mesh, large
                    out["scenes"][0]["nodes"].append(len(out["nodes"]))
                    out["nodes"].append(node)
                    return
            meshes.append((corners, len(out["meshes"]), node["scale"]))
            primitives = []
            for (metal, rough), group in grouped(pieces).items():
                key = (round(metal, 3), round(rough, 3))
                if key not in materials:
                    materials[key] = len(materials)
                    pbr = {"metallicFactor": key[0], "roughnessFactor": key[1]}
                    out["materials"].append({"pbrMetallicRoughness": pbr})
                places = np.concatenate([p.places for p in group]) - joint
                normals = np.concatenate([p.normals for p in group])
                normals /= np.linalg.norm(normals, axis=1, keepdims=True).clip(1e-9)
                colour = np.concatenate([p.colour for p in group])
                first = np.cumsum([0] + [len(p.places) for p in group])
                faces = np.concatenate([p.faces + f for p, f in zip(group, first)])
                # sRGB would keep more of the dark, but the standard wants linear.
                rgb = colour[:, :3] * colour[:, 3:]
                # In a corner the coat has nothing bright to mirror.
                coat = np.concatenate([np.full(len(p.places), p.coat) for p in group])
                coat = coat * colour[:, 3]
                row = np.round(
                    np.column_stack([places / size, np.zeros(len(places))]) * 32767
                ).astype("<i2")
                far = np.round(
                    np.column_stack([normals, np.zeros(len(places))]) * 32767
                ).astype("<i2")
                ink = np.round(
                    np.column_stack([np.clip(rgb, 0, 1), coat]) * 65535
                ).astype("<u2")
                corners = np.column_stack([row, far, ink.view("<i2")])
                corners, same = np.unique(corners, axis=0, return_inverse=True)
                faces = same.ravel()[faces]
                row, far = corners[:, :4].copy(), corners[:, 4:8].copy()
                ink = corners[:, 8:].copy().view("<u2")
                flat = (
                    (faces[:, 0] == faces[:, 1])
                    | (faces[:, 1] == faces[:, 2])
                    | (faces[:, 2] == faces[:, 0])
                )
                faces = faces[~flat]
                if not len(faces):
                    continue
                count += len(faces)
                wide = len(row) > 65535
                primitives.append(
                    {
                        "attributes": {
                            "POSITION": put(
                                row,
                                5122,
                                "VEC3",
                                34962,
                                normalized=True,
                                min=row[:, :3].min(0).tolist(),
                                max=row[:, :3].max(0).tolist(),
                            ),
                            "NORMAL": put(far, 5122, "VEC3", 34962, normalized=True),
                            "COLOR_0": put(ink, 5123, "VEC4", 34962, normalized=True),
                        },
                        "indices": put(
                            faces.ravel().astype("<u4" if wide else "<u2"),
                            5125 if wide else 5123,
                            "SCALAR",
                            34963,
                        ),
                        "material": materials[key],
                    }
                )
            node["mesh"] = len(out["meshes"])
            out["meshes"].append({"primitives": primitives})
        out["scenes"][0]["nodes"].append(len(out["nodes"]))
        out["nodes"].append(node)

    for name, part in parts.items():
        extras = {k: plain(v) for k, v in part.extras.items()}
        if "coil" in extras:
            extras["colour"] = plain(part.colour)
            extras["metal"], extras["rough"] = plain(part.metal), plain(part.rough)
        solid = [p for p in part.pieces if p.clear is None]
        add(name, part.joint, extras, [p for p in solid if not lamp(p.name)])
        panes = [p for p in part.pieces if p.clear is not None]
        if panes:
            add(f"{name}_glass", part.joint, {**extras, "glass": True}, panes)
        for kind in ("head", "brake"):
            lit = [p for p in solid if lamp(p.name) == kind]
            if lit:
                add(f"{name}_{kind}", part.joint, {**extras, "lamp": kind}, lit)
    while len(data) % 4:
        data.append(0)
    if path.stem == "sixwheeler":
        separate_spare(out)
    out["buffers"] = [{"byteLength": len(data)}]
    text = json.dumps(out, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(
        struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(data))
        + struct.pack("<I4s", len(text), b"JSON")
        + text
        + struct.pack("<I4s", len(data), b"BIN\0")
        + data
    )
    print(f"  {count} triangles, {path.stat().st_size / 1e6:.2f} MB: {path}")


def grouped(pieces):
    groups = {}
    for piece in pieces:
        groups.setdefault((piece.metal, piece.rough), []).append(piece)
    return groups


def main():
    asked = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    asked.add_argument("names", nargs="*", default=list(VEHICLES))
    asked.add_argument(
        "--from", dest="folder", type=Path, default=ROOT / "target/models"
    )
    asked = asked.parse_args()
    for name in asked.names:
        title, url, middle, build = VEHICLES[name]
        print(name)
        source = asked.folder / url.rsplit("/", 1)[1]
        if not source.exists():
            source.parent.mkdir(parents=True, exist_ok=True)
            ask = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
            with urllib.request.urlopen(ask, timeout=300) as answer:
                source.write_bytes(answer.read())
        parts = build(Source(source, middle))
        shaded(parts)
        write(ROOT / f"crates/oxel-scene-render/assets/vehicle/fleet/{name}.glb", title, parts)


if __name__ == "__main__":
    main()
