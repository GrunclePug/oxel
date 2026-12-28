"""Replace grass pictures in a packed floor with opaque strips.

Run on floor.bin alone to rebuild without the source scans. Keep the sampled
colour and the area used to sow each tuft, so the same places grow grass.
"""
import math
import random
import struct
import sys
from pathlib import Path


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
        width = rng.uniform(0.006, 0.011) * (0.78 if name == b'grass-short' else 1)
        rank = max(0, i - 4) / 56
        tone = rng.randrange(256)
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


def blades(data):
    models, count, vertices, triangles = struct.unpack_from('<4I', data, 4)
    table = 24 + models * 56
    start = table + count * 20
    split = start + vertices * 24
    header = bytearray(data[:start])
    points, faces = bytearray(), bytearray()
    for i in range(models):
        name, first, many, _, radius, height = struct.unpack_from('<16s3I2f', data, 24 + i * 56)
        name = name.rstrip(b'\0')
        at = table + first * 20
        index, _, base = struct.unpack_from('<3I', data, at)
        if name in (b'grass-short', b'grass-tall', b'grass-dry', b'marram'):
            p, f, cuts = tuft(name, height, radius)
            assert many == len(cuts)
            for j, (size, until) in enumerate(cuts):
                struct.pack_into('<4If', header, at + j * 20, len(faces) // 2, size,
                                 len(points) // 24, 0, until)
        else:
            # Other models keep their own vertices, triangles and relative offsets.
            end, top = triangles * 3, vertices
            if first + many < count:
                end, _, top = struct.unpack_from('<3I', data, at + many * 20)
            p = data[start + base * 24:start + top * 24]
            f = data[split + index * 2:split + end * 2]
            for j in range(many):
                pos = at + j * 20
                k, size, b = struct.unpack_from('<3I', data, pos)
                struct.pack_into('<3I', header, pos, len(faces) // 2 + k - index,
                                 size, len(points) // 24 + b - base)
        points.extend(p)
        faces.extend(f)
    struct.pack_into('<2I', header, 12, len(points) // 24, len(faces) // 6)
    return header + points + faces


if __name__ == '__main__':
    path = Path(sys.argv[1])
    path.write_bytes(blades(path.read_bytes()))
