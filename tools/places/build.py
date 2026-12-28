"""Things put together from planks, tubes, turned parts and plates. Runs inside Blender 5.3.

Every part brings two texture places: `atlas`, unrolled in metres, which gets packed and baked, and
`grain`, in metres too, which the materials use. Copies of a part share its place in the atlas.
"""
import math

import bpy
import numpy as np
from mathutils import Matrix

from shared import bake, corners, fresh, packed, save


# Longer walls get cut into pieces of this length in the atlas, in metres. One long tube would
# shrink all the rest.
LONGEST = 0.8


class Part:
    def __init__(self):
        self.places, self.faces, self.atlas, self.grain, self.group = [], [], [], [], []

    def face(self, corner, atlas, grain, group):
        self.faces.append(list(corner))
        self.atlas.append([tuple(map(float, a)) for a in atlas])
        self.grain.append([tuple(map(float, g)) for g in grain])
        self.group.append(group)

    def closed(self):
        """Turns the skin outwards, and the texture so that it is not seen in a mirror."""
        self.places = np.asarray(self.places, float).reshape(-1, 3)
        sides = [(f[i - 1], f[i]) for f in self.faces for i in range(len(f)) if f[i - 1] != f[i]]
        if len(set(sides)) != len(sides) or {(b, a) for a, b in sides} != set(sides):
            raise ValueError("the skin of a part has a hole, or some of its faces look inwards")
        volume = sum(np.dot(self.places[f[0]], np.cross(self.places[f[i]], self.places[f[i + 1]]))
                     for f in self.faces for i in range(1, len(f) - 1))
        if volume < 0:
            for rows in (self.faces, self.atlas, self.grain):
                for row in rows:
                    row.reverse()
        area = {}
        for group, uv in zip(self.group, self.atlas):
            turn = sum(uv[i - 1][0] * uv[i][1] - uv[i][0] * uv[i - 1][1] for i in range(len(uv)))
            area[group] = area.get(group, 0) + turn
        for i, group in enumerate(self.group):
            if area[group] < 0:
                self.atlas[i] = [(-u, v) for u, v in self.atlas[i]]
        return self


def box(x, y, z, along=None, faces=range(6)):
    """A board around the origin. The grain runs along its longest side."""
    size = np.array([x, y, z], float)
    along = int(size.argmax()) if along is None else along
    part = Part()
    part.places = [size / 2 * [(i & 1) * 2 - 1, (i & 2) - 1, (i & 4) / 2 - 1] for i in range(8)]
    for number in faces:
        axis, up = divmod(number, 2)
        b, c = [a for a in range(3) if a != axis]
        if b == along:
            b, c = c, b
        ring = [(0, 0), (1, 0), (1, 1), (0, 1)]
        corner = [(up << axis) | (i << b) | (j << c) for i, j in ring]
        flat = [(part.places[k][b], part.places[k][c]) for k in corner]
        sign = np.sign(np.dot(np.cross(np.eye(3)[b], np.eye(3)[c]), np.eye(3)[axis])) * (1 if up else -1)
        if sign < 0:
            corner.reverse()
            flat.reverse()
        part.face(corner, flat, flat, number)
    return part.closed()


def ring(radius, sides, turn=0.0):
    return [(radius * math.cos(turn + math.tau * i / sides), radius * math.sin(turn + math.tau * i / sides)) for i in range(sides)]


def rectangle(x, y, cut=0.0):
    """An outline with its corners cut off."""
    x, y = x / 2, y / 2
    if not cut:
        return [(x, y), (-x, y), (-x, -y), (x, -y)]
    return [(x, y - cut), (x - cut, y), (cut - x, y), (-x, y - cut), (-x, cut - y), (cut - x, -y), (x - cut, -y), (x, cut - y)]


def sweep(path, outline, up=None, loop=False, sizes=None, caps=True):
    """Pulls an outline along a path. `up`: where the second axis of the outline points."""
    path = np.asarray(path, float)
    outline = np.asarray(outline, float)
    if not loop:
        sizes = np.ones(len(path)) if sizes is None else np.asarray(sizes, float)
        rows = [np.array([*path[0], sizes[0]])]
        for a, b in zip(np.column_stack([path, sizes]), np.column_stack([path, sizes])[1:]):
            count = max(math.ceil(np.linalg.norm(b[:3] - a[:3]) / LONGEST), 1)
            rows += [a + (b - a) * (i + 1) / count for i in range(count)]
        path, sizes = np.array(rows)[:, :3], np.array(rows)[:, 3]
    count, sides = len(path), len(outline)
    if loop:
        ahead = np.roll(path, -1, 0) - np.roll(path, 1, 0)
    else:
        ahead = np.gradient(path, axis=0) if count > 2 else np.repeat(path[1:] - path[:1], 2, 0)
        if count > 2:
            step = np.diff(path, axis=0)
            step /= np.linalg.norm(step, axis=1, keepdims=True)
            ahead[1:-1] = step[1:] + step[:-1]
    ahead /= np.linalg.norm(ahead, axis=1, keepdims=True)
    if up is None:
        up = np.eye(3)[np.abs(ahead).sum(0).argmin()]
    part = Part()
    turned = np.asarray(up, float)
    rows = []
    for i in range(count):
        turned = turned - ahead[i] * np.dot(turned, ahead[i])
        turned = turned / np.linalg.norm(turned)
        side = np.cross(ahead[i], turned)
        size = 1.0 if sizes is None else sizes[i]
        rows.append(path[i] + (outline[:, :1] * side + outline[:, 1:] * turned) * size)
    part.places = np.concatenate(rows)
    if loop:
        rows.append(rows[0])
    round_ = np.concatenate([[0], np.cumsum(np.linalg.norm(np.roll(outline, -1, 0) - outline, axis=1))])
    long = np.concatenate([[0], np.cumsum([np.linalg.norm((b - a).mean(0)) for a, b in zip(rows, rows[1:])])])
    piece = pieces(long)
    for i in range(len(rows) - 1):
        for j in range(sides):
            k = (j + 1) % sides
            corner = [i * sides + j, i * sides + k, (i + 1) % count * sides + k, (i + 1) % count * sides + j]
            flat = [(round_[j], long[i]), (round_[j + 1], long[i]), (round_[j + 1], long[i + 1]), (round_[j], long[i + 1])]
            part.face(corner, flat, flat, piece[i])
    if caps and not loop:
        for group, first, size in ((1, 0, sizes[0] if sizes is not None else 1), (2, (count - 1) * sides, sizes[-1] if sizes is not None else 1)):
            corner = [first + j for j in range(sides)]
            flat = [tuple(o * size) for o in outline]
            if group == 1:
                corner.reverse()
                flat.reverse()
            part.face(corner, flat, flat, group)
    return part.closed()


def pieces(long):
    """Which piece of the atlas each step of a wall belongs to: 0, then 100, 200, ..."""
    found, start, piece = [], 0.0, 0
    for a, b in zip(long, long[1:]):
        if b - start > LONGEST * 1.02 and a > start:
            start, piece = a, piece + 100
        found.append(piece)
    return found


def rod(path, radius, sides=10, **more):
    return sweep(path, ring(radius, sides), **more)


def lathe(profile, sides=24):
    """Turns a profile of (radius, height) around Z. It has to come back to the axis or to its start."""
    steps = [profile[0]]
    for a, b in zip(profile, profile[1:]):
        count = max(math.ceil(math.dist(a, b) / LONGEST), 1) if max(a[0], b[0]) > 1e-6 else 1
        steps += [tuple(p + (q - p) * (i + 1) / count for p, q in zip(a, b)) for i in range(count)]
    profile = steps
    part = Part()
    rows = []
    for radius, z in profile:
        if radius < 1e-6:
            rows.append([len(part.places)] * (sides + 1))
            part.places.append((0, 0, z))
        else:
            first = len(part.places)
            part.places += [(x, y, z) for x, y in ring(radius, sides)]
            rows.append([first + j for j in range(sides)] + [first])
    long = 0.0
    if profile[0][0] > 1e-6:
        rows.append(rows[0])
        profile = [*profile, profile[0]]
    widest = max(r for r, _ in profile)
    group, last, piece, run = 0, None, 0, 0.0
    for i in range(len(rows) - 1):
        (r0, z0), (r1, z1) = profile[i], profile[i + 1]
        if max(r0, r1) < 1e-6:
            continue
        step = math.hypot(r1 - r0, z1 - z0)
        way = math.atan2(z1 - z0, r1 - r0)
        # Flat discs lie in the atlas as they are, only walls get unrolled.
        disc = abs(z1 - z0) < 0.35 * abs(r1 - r0)
        if last is None or disc or last[1] or abs(way - last[0]) > 1.2:
            group += 1
            long = 0.0
            piece = 0
        elif long + step > LONGEST * 1.02:
            piece += 100
            long = 0.0
        last = way, disc
        for j in range(sides):
            corner = [rows[i][j], rows[i][j + 1], rows[i + 1][j + 1], rows[i + 1][j]]
            if disc:
                flat = grain = [tuple(part.places[k][:2]) for k in corner]
            else:
                u0, u1 = (widest * math.tau * t / sides for t in (j, j + 1))
                flat = [(u0, long), (u1, long), (u1, long + step), (u0, long + step)]
                grain = [(u, v + run - long) for u, v in flat]
            if r0 < 1e-6:
                corner, flat, grain = corner[1:], flat[1:], grain[1:]
            elif r1 < 1e-6:
                corner, flat, grain = corner[:3], flat[:3], grain[:3]
            part.face(corner, flat, grain, piece + group)
        long += step
        run += step
    return part.closed()


def plate(outline, thick):
    """A flat piece in X and Z whose front looks along -Y. Its front lies at y = 0."""
    count = len(outline)
    part = Part()
    part.places = [(x, 0, z) for x, z in outline] + [(x, thick, z) for x, z in outline]
    flat = [tuple(o) for o in outline]
    part.face(range(count), flat, flat, 0)
    part.face(range(2 * count - 1, count - 1, -1), flat[::-1], flat[::-1], 1)
    along = 0.0
    for i in range(count):
        k = (i + 1) % count
        step = math.dist(outline[i], outline[k])
        rim = [(along + step, 0), (along, 0), (along, thick), (along + step, thick)]
        part.face([k, i, count + i, count + k], rim, rim, 2)
        along += step
    return part.closed()


def loft(rows, caps=True):
    """A closed skin over rings of equal count, such as a hewn stone."""
    rows = [np.asarray(r, float) for r in rows]
    sides = len(rows[0])
    part = Part()
    part.places = np.concatenate(rows)
    long = np.concatenate([[0], np.cumsum([np.linalg.norm(b - a, axis=1).mean() for a, b in zip(rows, rows[1:])])])
    widest = max(rows, key=lambda r: np.ptp(r, 0).sum())
    round_ = np.concatenate([[0], np.cumsum(np.linalg.norm(np.roll(widest, -1, 0) - widest, axis=1))])
    piece = pieces(long)
    for i in range(len(rows) - 1):
        for j in range(sides):
            k = (j + 1) % sides
            flat = [(round_[j], long[i]), (round_[j + 1], long[i]), (round_[j + 1], long[i + 1]), (round_[j], long[i + 1])]
            part.face([i * sides + j, i * sides + k, (i + 1) * sides + k, (i + 1) * sides + j], flat, flat, piece[i])
    if caps:
        for group, row, first in ((1, rows[0], 0), (2, rows[-1], (len(rows) - 1) * sides)):
            axes = np.linalg.svd(row - row.mean(0))[2]
            flat = [tuple((p - row.mean(0)) @ axes[:2].T) for p in row]
            corner = [first + j for j in range(sides)]
            if group == 1:
                corner.reverse()
                flat.reverse()
            part.face(corner, flat, flat, group)
    return part.closed()


def bent(points, radius, steps=4):
    """A path through the points with round corners."""
    points = [np.asarray(p, float) for p in points]
    path = [points[0]]
    for before, corner, after in zip(points, points[1:], points[2:]):
        a, b = before - corner, after - corner
        reach = min(radius, np.linalg.norm(a) * 0.49, np.linalg.norm(b) * 0.49)
        a, b = corner + a / np.linalg.norm(a) * reach, corner + b / np.linalg.norm(b) * reach
        for t in np.linspace(0, 1, steps + 1):
            path.append((1 - t) ** 2 * a + 2 * t * (1 - t) * corner + t * t * b)
    return [*path, points[-1]]


def at(x=0, y=0, z=0, rx=0, ry=0, rz=0):
    """A place and turns in degrees, first around X, then Y, then Z."""
    turn = Matrix.Rotation(math.radians(rz), 4, "Z") @ Matrix.Rotation(math.radians(ry), 4, "Y") @ Matrix.Rotation(math.radians(rx), 4, "X")
    return Matrix.Translation((x, y, z)) @ turn


class Thing:
    """Collects parts, then bakes and saves them as one thing."""

    def __init__(self, name, seed=1):
        fresh()
        self.name, self.parts, self.hulls = name, [], []
        self.random = np.random.default_rng(seed)
        self.materials = {}

    def add(self, part, look, *places, details="nmf", weight=1.0, weights={}, strips=None, still=False):
        """`places`: where it stands, the first is the one that gets baked. `details`: near, mid, far.
        `weight`: how fine its texture is, `weights` for single sides. `strips`: (width of a board in
        the picture, count) in metres, so that no gap between boards runs over it. `still`: the grain
        stays where it is, for pictures."""
        self.materials.setdefault(look.name, look)
        self.parts.append(dict(part=part, look=look.name, places=[Matrix(p) for p in places] or [Matrix()],
                               details=details, weight=weight, weights=weights, strips=strips, still=still,
                               tone=self.random.uniform(-1, 1)))

    def shell(self, points, place=Matrix()):
        points = np.asarray(points, float)
        place = np.array(place)
        self.hulls.append(points @ place[:3, :3].T + place[:3, 3])

    def shell_box(self, x, y, z, place=Matrix()):
        self.shell([(i * x / 2, j * y / 2, k * z / 2) for i in (-1, 1) for j in (-1, 1) for k in (-1, 1)], place)

    def shell_rod(self, a, b, radius, sides=8, end=None):
        part = sweep([a, b], ring(radius * (1 + 1.6 / sides ** 2), sides), sizes=(1, (end or radius) / radius))
        self.shell(part.places)

    def mesh(self, name, wanted):
        """One mesh of some (part, place). Keeps which part each face comes from."""
        looks = list(self.materials)
        places, faces, atlas, grain, slots, tones, numbers = [], [], [], [], [], [], []
        for number, place in wanted:
            row = self.parts[number]
            part = row["part"]
            first = sum(map(len, places))
            turn = np.array(place)
            places.append(part.places @ turn[:3, :3].T + turn[:3, 3])
            moved, island = {}, {g: i for i, g in enumerate(sorted(set(part.group)))}
            # Pieces of one wall share the place of their grain, so that no seam shows.
            sides = [g % 100 for g in part.group]
            for face, a, g, whole, group in zip(part.faces, part.atlas, part.grain, part.group, sides):
                if group not in moved:
                    random = self.random.random(2)
                    width, count = row["strips"] or (0, 0)
                    middle = np.mean([p[0] for f, q in zip(part.grain, sides) if q == group for p in f])
                    if row["still"]:
                        moved[group] = (0, 0)
                    elif row["strips"]:
                        moved[group] = ((int(random[0] * count) + 0.5) * width - middle, random[1] * 3)
                    else:
                        moved[group] = tuple(random * 3)
                size = row["weight"] * row["weights"].get(group, 1.0)
                # Pieces that touch in the mesh have to lie apart, or the packer takes them for one.
                shift = island[whole] % 16 * 11.0
                faces.append([first + k for k in face])
                atlas += [(u * size + shift, v * size + shift) for u, v in a]
                grain += [(u + moved[group][0], v + moved[group][1]) for u, v in g]
                slots.append(looks.index(row["look"]))
                tones.append(row["tone"])
                numbers.append(number)
        mesh = bpy.data.meshes.new(name)
        mesh.from_pydata(np.concatenate(places).tolist(), [], faces)
        for layer, values in (("atlas", atlas), ("grain", grain)):
            mesh.uv_layers.new(name=layer).uv.foreach_set("vector", np.asarray(values, np.float32).ravel())
        for look in looks:
            mesh.materials.append(self.materials[look].material)
        mesh.polygons.foreach_set("material_index", slots)
        mesh.polygons.foreach_set("use_smooth", [True] * len(faces))
        mesh.attributes.new("tone", "FLOAT", "FACE").data.foreach_set("value", tones)
        mesh.attributes.new("part", "INT", "FACE").data.foreach_set("value", numbers)
        mesh.set_sharp_from_angle(angle=math.radians(47))
        mesh.update()
        obj = bpy.data.objects.new(name, mesh)
        bpy.context.collection.objects.link(obj)
        return obj

    def finish(self, folder, size, shade=0.5, **facts):
        first = self.mesh("first", [(i, p["places"][0]) for i, p in enumerate(self.parts)])
        copies = [(i, place) for i, p in enumerate(self.parts) for place in p["places"][1:]]
        if copies:
            self.mesh("copies", copies)
        first.data.uv_layers.active = first.data.uv_layers["atlas"]
        packed(first, 2.5 / size)
        first.data.uv_layers["atlas"].active_render = True
        maps = bake(first, size, shade=shade)
        place, normal, uv = corners(first)
        mesh = first.data
        polygon = np.empty(len(mesh.loop_triangles), np.int32)
        mesh.loop_triangles.foreach_get("polygon_index", polygon)
        number = np.empty(len(mesh.polygons), np.int32)
        mesh.attributes["part"].data.foreach_get("value", number)
        number = number[polygon].repeat(3)
        parts = {}
        for detail, letter in (("near", "n"), ("mid", "m"), ("far", "f")):
            rows = []
            for i, part in enumerate(self.parts):
                if letter not in part["details"]:
                    continue
                own = number == i
                for where in part["places"]:
                    move = np.array(where @ part["places"][0].inverted())
                    turn = move[:3, :3] / np.cbrt(np.linalg.det(move[:3, :3]))
                    rows.append((place[own] @ move[:3, :3].T + move[:3, 3], normal[own] @ turn.T, uv[own]))
            if rows and (letter == "n" or facts.get(detail)):
                parts[detail] = tuple(np.concatenate(r).astype(np.float32) for r in zip(*rows))
        save(folder, self.name, maps, parts, self.hulls, **facts)
