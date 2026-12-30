"""Replace grass pictures in a packed floor with opaque strips.

Run on floor.bin alone to rebuild without the source scans. Keep the sampled
colour and the area used to sow each tuft, so the same places grow grass.
"""
import math
import random
import struct
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from plants.meadow import litter, moss, nettle, varieties


def tuft(name, height, radius):
    rng = random.Random(name)
    vertices = bytearray()
    indices = []
    cuts = []
    # Each coarser cut is a prefix. Spread even the first few roots over the tuft.
    for i in range(60):
        angle = i * 2.39996 + rng.uniform(-0.3, 0.3)
        r = math.sqrt(rng.random())
        reach = radius * 0.49 * r
        x, z = reach * math.cos(angle), reach * math.sin(angle)
        yaw = math.remainder(angle + rng.uniform(-1.3, 1.3), math.tau)
        c, s = math.cos(yaw), math.sin(yaw)
        high = height * rng.uniform(0.62, 1.0) * (1 - 0.23 * r)
        bend = min(radius * 0.47, high * rng.uniform(0.22, 0.92))
        width = rng.uniform(0.002, 0.0048)
        if name in (b'grass-short', b'marram'):
            width *= 0.72
        rank = max(0, i - 4) / 56
        tone = rng.randrange(242)
        base = len(vertices) // 24
        # The two margins roll away from the midrib. UV stores their offset
        # in metres so the shader can widen a blade without changing its arc.
        for j, t in enumerate((0, 0.45, 0.78, 1)):
            slope = bend * (0.2 + 1.6 * t) / high
            for side in ((0,) if j == 3 else (-1, 1)):
                along = bend * t * (0.2 + 0.8 * t)
                edge = side * width * (1 - t * t)
                dx, dz = -s * edge, c * edge
                normal = (-c - side * 0.55 * s, slope + 0.75, -s + side * 0.55 * c)
                length = math.hypot(*normal)
                point = (x + along * c + dx, high * t - 0.009 * (1 - t), z + along * s + dz)
                vertices.extend(struct.pack(
                    '<6h2H4b4B', *(round(v * 8192) for v in point), round(rank * 32767),
                    round(x * 8192), round(z * 8192),
                    *(32768 + round(v * 1048576) for v in (dx, dz)),
                    *(round(127 * v / length) for v in normal), round(127 * yaw / math.pi),
                    round(255 * t ** 1.5), round(64 + 191 * t), tone, 127))
        indices.extend(base + k for k in (0, 1, 2, 2, 1, 3, 2, 3, 4, 4, 3, 5, 4, 5, 6))
    for count in (60, 28, 12, 5):
        cuts.append((count * 15, (count - 4) / 56))
    return vertices, struct.pack(f'<{len(indices)}H', *indices), cuts


def unpack(data):
    models, count, vertices, triangles = struct.unpack_from('<4I', data, 4)
    table = 24 + models * 56
    start = table + count * 20
    split = start + vertices * 24
    for i in range(models):
        name, first, many, stands, *look = struct.unpack_from('<16s3I6f', data, 24 + i * 56)
        at = table + first * 20
        index, _, base = struct.unpack_from('<3I', data, at)
        end, top = triangles * 3, vertices
        if first + many < count:
            end, _, top = struct.unpack_from('<3I', data, at + many * 20)
        cuts = []
        for j in range(many):
            k, size, b, _, until = struct.unpack_from('<4If', data, at + j * 20)
            cuts.append((k - index, size, b - base, until))
        points = data[start + base * 24:start + top * 24]
        faces = data[split + index * 2:split + end * 2]
        yield name.rstrip(b'\0'), (stands, look, points, faces, cuts)


def pack(models):
    table, cuts, points, faces = (bytearray() for _ in range(4))
    for name, (stands, look, own, indices, levels) in models.items():
        table += struct.pack('<16s3I6fI', name, len(cuts) // 20, len(levels), stands, *look, 0)
        for first, size, base, until in levels:
            cuts += struct.pack('<4If', first + len(faces) // 2, size, base + len(points) // 24, 0, until)
        points.extend(own)
        faces.extend(indices)
    return (struct.pack('<4s5I', b'FLOR', len(models), len(cuts) // 20,
                        len(points) // 24, len(faces) // 6, 0) + table + cuts + points + faces)


def rounded(raw, position, index, targets):
    from outline import shell

    points, faces = bytearray(raw.tobytes()), bytearray(index.tobytes())
    cuts = [(0, index.size, 0, 1e9)]
    for triangles, start in targets:
        chosen, xyz, mesh, pixel = shell(position, triangles)
        part = raw[chosen].copy()
        part[:, :6] = xyz.view('u1')
        cuts[-1] = (*cuts[-1][:3], max(start, 1.05 * pixel))
        cuts.append((len(faces) // 2, mesh.size, len(points) // 24, 1e9))
        points.extend(part.tobytes())
        faces.extend(mesh.astype('<u2').tobytes())
    return points, faces, cuts


def solid(name, points, faces, levels):
    # Use the near scan itself. Decimating three independent copies moves
    # the ends of logs and even loses whole branches. Except on rounded
    # pebbles and cones, only the indices vary between cuts.
    import numpy as np
    from outline import thin

    size = levels[0][1]
    index = np.frombuffer(faces[:2 * size], '<u2').reshape(-1, 3)
    points = points[:24 * (1 + int(index.max()))]
    raw = np.frombuffer(points, np.uint8).reshape(-1, 24)
    position = raw[:, :6].view('<i2').astype(np.float32) / 8192
    if name.startswith(b'stone-'):
        return rounded(raw, position, index, ((64, 0.0035), (28, 0.011), (12, 0.024)))
    if name == b'cone':
        return rounded(raw, position, index, ((48, 0.0035), (20, 0.006)))
    normal = raw[:, 16:19].view(np.int8).astype(np.float32) / 127
    uv = raw[:, 12:16].view('<u2').astype(np.float32) / 65535
    # Narrow branches need a few more faces than a stone of the same size.
    long = name.startswith((b'log', b'branch', b'drift'))
    spacing = (0.008, 0.028) if long or name == b'stump' else (0.0035, 0.012)
    targets = (len(index), len(index) // 4, max(24, len(index) // (8 if long else 14)))
    if name.startswith(b'bark-'):
        spacing, targets = (0.004,), (len(index), 36)
    faces, cuts = bytearray(), []
    for j, (count, until) in enumerate(zip(targets, (*spacing, 1e9))):
        kept = index if not j else thin(position, normal, uv, index, count, 0.42 * spacing[j - 1])
        if cuts and kept.size >= cuts[-1][1]:
            # A hard seam may have stopped the collapse early. Keep the
            # more accurate cut longer instead of drawing a duplicate.
            cuts[-1] = (*cuts[-1][:3], until)
            continue
        cuts.append((len(faces) // 2, kept.size, 0, until))
        faces.extend(kept.astype('<u2').tobytes())
    return points, faces, cuts


def blades(data, solids=False):
    models = dict(unpack(data))
    for name, (stands, look, points, faces, levels) in models.items():
        if name in (b'grass-short', b'grass-tall', b'grass-dry', b'marram'):
            points, faces, cuts = tuft(name, look[1], look[0])
            levels = [(0, size, 0, until) for size, until in cuts]
        elif name == b'nettle':
            _, look, points, faces, levels = nettle(points)
        elif name in (b'moss-a', b'moss-b'):
            look[1], points, faces, levels = moss(name, points)
        elif name in (b'needles', b'litter-birch', b'litter-oak'):
            points, faces, levels = litter(points)
        elif stands == 2 and solids:
            points, faces, levels = solid(name, points, faces, levels)
        models[name] = (stands, look, points, faces, levels)
    models.update(varieties(models[b'fern'][2]))
    return pack(models)


if __name__ == '__main__':
    path = Path(sys.argv[1])
    path.write_bytes(blades(path.read_bytes(), '--solids' in sys.argv))
