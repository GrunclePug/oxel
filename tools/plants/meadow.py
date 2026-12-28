"""The meadow, built in metres. Growth forms and dimensions are in data/MEADOW.md.

A strip stores its two margins relative to the midrib. A whole culm (leaves
and inflorescence) or frond (rachis and pinnae) shares one root and rank.
All its parts bend together, and it can never lose its stalk before its tip.
"""
from math import cos, hypot, pi, remainder, sin, sqrt, tau
from random import Random
from struct import pack

# The last four tones in the opaque page are dry chaff, brown seed, white
# florets and tawny panicles. They do not take the colour of the leaves.
CHAFF, SEED, WHITE, PLUME = range(252, 256)
STEP = pi * (3 - sqrt(5))


def offset(p, yaw, run, up):
    return p[0] + run * cos(yaw), p[1] + up, p[2] + run * sin(yaw)


class Tuft:
    def __init__(self, name, high, colour, cover):
        self.rng = Random(name)
        self.high, self.colour, self.cover = high, colour, cover
        self.vertices, self.indices, self.ends = bytearray(), [], []
        self.radius = self.tall = 0.

    def start(self, foot, rank):
        if self.indices:
            self.ends.append((self.rank, len(self.indices)))
        self.foot, self.rank, self.yaw = foot, rank, None

    def strip(self, points, widths, yaw, tone, roll=0.55, widen=1.):
        """Midrib samples, full widths and turn. One triangle at a pointed end."""
        yaw = remainder(yaw, tau)
        if self.yaw is None:
            self.yaw = yaw
        c, s = cos(yaw), sin(yaw)
        # Only a few fine blades blend to form a wider distant one.
        # A broad reed leaf already has enough width.
        widen = min(widen, .009 / max(widths))
        x, _, z = self.foot
        for j, (p, width) in enumerate(zip(points, widths, strict=True)):
            base = len(self.vertices) // 24
            a, b = points[max(0, j - 1)], points[min(len(points) - 1, j + 1)]
            dy = b[1] - a[1]
            run = (b[0] - a[0]) * c + (b[2] - a[2]) * s
            length = max(hypot(dy, run), 1e-5)
            for side in ((-1, 1) if width > 0 else (0,)):
                dx, dz = -s * side * width / 2, c * side * width / 2
                q = p[0] + dx, p[1], p[2] + dz
                self.tall = max(self.tall, q[1])
                self.radius = max(self.radius, hypot(q[0], q[2]))
                n = (-c * dy / length - side * roll * s, run / length + 0.42,
                     -s * dy / length + side * roll * c)
                t = max(0., min(1., p[1] / self.high))
                self.vertices.extend(pack(
                    '<6h2H4b4B', *(round(v * 8192) for v in q), round(32767 * self.rank),
                    round(x * 8192), round(z * 8192),
                    *(32768 + round(v * widen * 1048576) for v in (dx, dz)),
                    *(round(127 * v / hypot(*n)) for v in n), round(127 * self.yaw / pi),
                    round(255 * t ** 1.5), round(67 + 188 * t), tone, 127))
            if j:
                self.indices.extend([base - 2, base - 1, base])
                if width > 0:
                    self.indices.extend([base, base - 1, base + 1])

    def leaf(self, p, yaw, run, rise, droop, width, tone, broad=False):
        # Three of the leaves also serve as the distant clump. Make
        # those broad, with the joint where the blade starts to droop.
        if self.rank == 0 and not broad:
            along, profile = (0, .63, 1), (1., .77, 0.)
        else:
            along = (0, .45, .8, 1.)
            profile = (.15, 1., .64, 0.) if broad else (1., .82, .48, 0.)
        centre = [offset(p, yaw, run * t * (.25 + .75 * t), rise * t - droop * t * t)
                  for t in along]
        self.strip(centre, [width * f for f in profile], yaw, tone, widen=0.1 if broad else 1.)

    def pack(self, ranks=(1.01, 0.43, 0.15, 0.01)):
        self.ends.append((self.rank, len(self.indices)))
        levels = [(0, max(n for rank, n in self.ends if rank <= keep), 0, keep)
                  for keep in ranks]
        assert len(self.indices) <= 900, len(self.indices) // 3
        look = [self.radius, self.tall, self.cover, *self.colour]
        return 0, look, self.vertices, pack(f'<{len(self.indices)}H', *self.indices), levels


# Culm height, leaf height and width, outward reach, head length, number
# of leaves and flowering culms, habit, linear reflectance of the foliage.
GRASSES = {
    b'fescue':     (.60, .34, .0019, .22, .13, 38, 4, 'open', (.120, .190, .054)),
    b'bent':       (.50, .20, .0037, .18, .12, 35, 4, 'open', (.115, .213, .042)),
    b'meadow-grass':(.43, .22, .0037, .19, .09, 37, 4, 'open', (.067, .153, .048)),
    b'hair-grass': (1.15, .49, .0037, .32, .29, 37, 4, 'open', (.092, .142, .030)),
    b'cocksfoot':  (.88, .48, .0085, .30, .14, 36, 4, 'cluster', (.114, .171, .070)),
    b'timothy':    (.98, .22, .0074, .23, .11, 36, 5, 'spike', (.118, .196, .046)),
    b'sedge':      (.49, .43, .0042, .23, .08, 37, 4, 'sedge', (.098, .143, .045)),
    b'rush':       (.77, .71, .0037, .13, .05, 32, 4, 'rush', (.053, .095, .029)),
    b'reed':       (2.30, 1.52, .032, .46, .30, 12, 4, 'reed', (.105, .165, .045)),
    b'cattail':    (1.92, 1.57, .022, .40, .20, 25, 3, 'cigar', (.061, .148, .043)),
    b'cogon':      (.97, .57, .012, .23, .15, 35, 4, 'silk', (.183, .234, .064)),
}


def grass(name, spec):
    high, tall, width, radius, length, leaves, stems, form, colour = spec
    plant = Tuft(name, high, colour, pi * radius ** 2 * 0.67)
    u = plant.rng.uniform
    for i in range(stems + leaves):
        # Alternate stalks and blades so that a distant clump still has
        # the whole profile, including some green below a brown ear.
        head = i % 5 == 0 and i // 5 < stems
        yaw = STEP * i + u(-0.4, 0.4)
        r = sqrt(plant.rng.random())
        foot = offset((0., -0.007, 0.), yaw, r * radius * 0.7, 0.)
        plant.start(foot, max(0., i - 3) / (stems + leaves - 3))
        yaw += u(-0.9, 0.9)
        tone = plant.rng.randrange(230)
        if not head:
            h = tall * u(0.62, 1.) * (1. - 0.2 * r)
            run = radius * u(0.25, 1.1)
            if form == 'rush':
                # Green, almost upright cylindrical shoots, no leaf blades.
                tip = offset(foot, yaw, run, h)
                for a in (yaw, yaw + pi / 2):
                    plant.strip([foot, offset(foot, yaw, run * 0.3, h * 0.74), tip],
                                [width, width * 0.78, 0.], a, tone)
            else:
                plant.leaf(foot, yaw, run, h, u(.04, .39) * h, width * u(.65, 1.08), tone)
            continue
        height = high * (1. if i == 0 else u(.68, .97))
        run = radius * u(.1, .72)
        bract = .17 if form == 'rush' else 0.
        base = offset(foot, yaw, run, height - length - bract)
        end = offset(base, yaw, 0.21 * run, length)
        thick = .011 if form in ('reed', 'cigar') else .0032
        # The culm is round. A single plane leaves the ear in the
        # air if that plane happens to lie along the line of sight.
        # Give alternate leaves nodes on the culm itself. The nonlinear
        # wind bend then carries the start of each leaf with its node.
        nodes = [offset(foot, yaw, run * t, (height - length) * t)
                 for t in (.24, .40, .56, .72, .88)] if form == 'reed' else []
        stalk = [foot, *nodes, base]
        top = offset(end, yaw, 0., bract)
        diameters = [thick * (1. - .16 * j / (len(stalk) - 1)) for j in range(len(stalk))]
        plant.strip([*stalk, top], [*diameters, 0.], yaw, tone)
        plant.strip(stalk, diameters, yaw + pi / 2, tone)
        for k, start in enumerate(nodes):
            plant.leaf(start, yaw + k * pi + u(-.4, .4), u(.30, .53), .31, u(.18, .38), width, tone)
        if form == 'silk':
            # The pale hairs follow the rising rachis. Individual
            # spikelets splay out and taper before the next begins.
            for k in range(4 if i == 0 else 7):
                t = k / 8
                a = yaw + k * STEP
                start = offset(base, yaw, .21 * run * t, length * t)
                tip = offset(end, a, .012, -.15 * t * length)
                half = offset(start, a, .008, .37 * (1. - t) * length)
                plant.strip([start, half, tip], [.0016, .008, 0.], a, WHITE, widen=.05)
        elif form in ('spike', 'cigar'):
            wide = .009 if form == 'spike' else .024
            colour = CHAFF if form == 'spike' else SEED
            for a in (yaw, yaw + pi / 2):
                plant.strip([base, offset(base, yaw, .16 * run, .85 * length), end],
                            [wide, wide * .88, 0.], a, colour, widen=.05)
        else:
            count = 3 if i == 0 else 5 if form in ('open', 'reed') else 4
            for k in range(count):
                t = k / count
                a = yaw + k * STEP
                start = offset(base, yaw, .21 * run * t, length * t)
                span = {'sedge': .11, 'cluster': .23, 'rush': .58}.get(form, .46)
                tip = offset(start, a, span * (1. - t) * length, .47 * (1. - t) * length)
                w = {'reed': .016, 'cluster': .012, 'sedge': .006}.get(form, .004)
                colour = SEED if form in ('sedge', 'rush') else PLUME if form == 'reed' else CHAFF
                if i == 0:
                    plant.strip([start, tip], [w, 0.], a, colour, widen=.18)
                else:
                    plant.strip([start, offset(start, a, .32 * span * length * (1. - t), .1 * length), tip],
                                [.002, w, 0.], a, colour, widen=.2)
    return plant.pack()


def herb(yarrow):
    plant = Tuft(b'yarrow' if yarrow else b'plantain', .63 if yarrow else .31,
                 (.096, .175, .041) if yarrow else (.086, .158, .016), .045)
    u = plant.rng.uniform
    foot = (0., -.006, 0.)
    for i in range(3):
        plant.start(foot, .37 * i)
        yaw = STEP * i
        tip = offset(foot, yaw, u(.016, .11), plant.high * (1. - .12 * i))
        join = .046 if yarrow else .037
        fork = tuple(v + (w - v) * join / (tip[1] - foot[1]) for v, w in zip(tip, foot))
        nodes = [tuple(q + t * (r - q) for q, r in zip(foot, fork))
                 for t in (.19, .36, .52, .69, .83)] if yarrow else []
        stalk = [foot, *nodes, fork]
        widths = [.004 - .0017 * j / (len(stalk) - 1) for j in range(len(stalk))]
        for a in (yaw, yaw + pi / 2):
            plant.strip(stalk, widths, a, 132)
        if yarrow:
            # A flat compound head, its stalks branching below the flowers.
            for k in range(6):
                a = k * STEP
                p = offset(tip, a, .017 * sqrt(k), u(.0, .01))
                plant.strip([fork, p], [.002, .001], a, 174)
                plant.strip([offset(p, a, -.012, -.005), p, offset(p, a, .012, -.004)],
                            [.013, .022, .012], a, WHITE, widen=0.)
            for k, p in enumerate(nodes):
                a, t = k * STEP + yaw, p[1] / tip[1]
                end = offset(p, a, .105 * (1. - t), .068)
                plant.strip([p, end], [.005, .001], a, 87)
                for k in range(6):
                    side = a + (.88 if k % 2 else -.88)
                    q = tuple(v + (w - v) * (k + 1) / 8 for v, w in zip(p, end))
                    plant.strip([q, offset(q, side, .024, .008)], [.005, 0.], side, 115)
        else:
            # Ribwort has a short dark spike and a conspicuous pale ring.
            for a in (yaw, yaw + pi / 2):
                plant.strip([fork, tip], [.009, .006], a, SEED, widen=0.)
                plant.strip([offset(tip, yaw, -.001, -.009), offset(tip, yaw, -.001, -.005)],
                            [.014, .014], a, WHITE, widen=0.)
            for k in range(5):
                plant.leaf(foot, yaw + k * 1.36, u(.063, .17), u(.055, .14), .042,
                           u(.014, .037), plant.rng.randrange(225), broad=True)
    return plant.pack()


def nettle(source):
    """Six opposite leaf pairs per shoot. Reuse the serrated blades in the scan."""
    from struct import unpack_from

    # Atlas coordinates in the original 208 x 492 crop. Each row runs
    # from petiole to tip, with the two margins at each station.
    leaves = (((99, 147, 158), (48, 112, 149), (0, 106, 186)),
              ((103, 145, 161), (144, 108, 139), (208, 104, 168)),
              ((107, 368, 386), (71, 359, 400), (35, 358, 417)))
    # A fresh pack starts at the lower left of the whole scan. When
    # rebuilding the existing mesh its first vertex is on the stalk.
    u0, v0 = unpack_from('<2H', source, 12)
    pixel = 65536 // 2048
    if len(source) == 6 * 8 * 24:
        left, top = u0, v0 - 492 * pixel
    else:
        left, top = u0 - 111.5 * pixel, v0 - 387 * pixel
    # Area and mean linear colour measured with floor_pack.seen_from_above at 1 mm.
    plant = Tuft('stinging nettle', .50, (.060344283, .089021109, .020583184), .068195)
    u = plant.rng.uniform

    def point(p, normal, uv, t):
        plant.radius = max(plant.radius, hypot(p[0], p[2]))
        plant.tall = max(plant.tall, p[1])
        x, _, z = plant.foot
        t = min(1., max(0., t))
        plant.vertices.extend(pack(
            '<6h2H4b4B', *(round(v * 8192) for v in p), round(plant.rank * 32767),
            round(x * 8192), round(z * 8192),
            round(left + pixel * uv[0]), round(top + pixel * uv[1]),
            *(round(127 * v / hypot(*normal)) for v in normal), round(127 * remainder(yaw, tau) / pi),
            round(128 * t ** 1.5), round(65 + 190 * t), tone, source[23]))

    def quad():
        n = len(plant.vertices) // 24
        plant.indices.extend([n - 4, n - 3, n - 1, n - 4, n - 1, n - 2])

    # Rank, direction and relative height. The central shoot lasts longest.
    shoots = ((0., 0., 1.), (.08, 2.42, .90), (.29, .50, .81), (.60, 4.52, .95))
    for i, (rank, yaw, size) in enumerate(shoots):
        c, s = cos(yaw), sin(yaw)
        r = .102 if i else .004
        plant.start((r * c, 0., r * s), rank)
        lean = u(.012, .046)
        tone = round(u(91, 164))
        nodes = []
        for y in (-.012, .082, .165, .250, .329, .397, .466):
            y += u(-.009, .009)
            t = y / plant.high
            nodes.append((r * c + c * lean * t * t, y * size, r * s + s * lean * t * t, t))
        # Cross two narrow strips along the stem between successive nodes.
        for dx, dz in ((c, s), (-s, c)):
            for k, (x, y, z, t) in enumerate(nodes):
                for sign in (-1, 1):
                    half = (.0032 - .00165 * t) * sign
                    point((x + dx * half, y, z + dz * half), (-dz, .32, dx),
                          (113 + 1.5 * sign, 387 - 8 * (k % 2)), t)
                if k:
                    quad()

        first = yaw + u(-.32, .32)
        for j, (x, y, z, t) in enumerate(nodes[1:]):
            angle = first + j * pi / 2 + u(-.18, .18)
            span = (.083, .105, .116, .112, .096, .070)[j] * 1.26 * size
            for side in (0, 1):
                a = angle + pi * side
                cx, cz = cos(a), sin(a)
                length = span * u(.90, 1.09)
                breadth = length * 1.1 * u(.47, .62)
                roll = u(-.54, .54)
                tilt = (j * .125 - .40 + u(-.18, .18)) * 1.50
                tilt += .30 if j == 5 else 0.
                blade = leaves[(j + i + side) % 3]
                for k, (along, lo, hi) in enumerate(blade):
                    f = (0., .52, 1.)[k]
                    run = length * f * cos(tilt)
                    rise = length * (f * sin(tilt) + .16 * (k == 1))
                    bend = .35 * f - .9 * sin(tilt)
                    normal = (cx * bend + cz * roll, 1., cz * bend - cx * roll)
                    for sign, edge in ((-1, lo), (1, hi)):
                        q = sign * breadth * (.12, .42, .68)[k]
                        point((x + cx * run - cz * q, y + rise + q * roll, z + cz * run + cx * q),
                              normal, (along, edge), t + .04 * f)
                    if k:
                        quad()
    return plant.pack((1.01, .50, .17, .01))


def fern(name, source):
    """Fold the two green fronds from the floor atlas over different growth habits."""
    from struct import unpack_from
    # Each of the original green fronds uses six bays across a midrib.
    def page(i):
        left, bottom = unpack_from('<2H', source, 24 * i + 12)
        right, top = unpack_from('<2H', source, 24 * (i + 20) + 12)
        return left, bottom, right, top, source[24 * i + 23]

    leaves = sorted({page(21 * i) for i in range(10)})
    # Length along a frond, maximum breadth, angle from vertical at
    # the base, turn along the rachis, count and leaf reflectance.
    length, wide, lean, bend, count, colour = {
        b'fern-bracken': (.91, .435, .27, .85, 8, (.092, .142, .026)),
        b'fern-ostrich': (1.09, .25, .11, .66, 10, (.084, .191, .033)),
        b'fern-sword':   (.71, .135, .39, 1.45, 10, (.042, .125, .027)),
    }[name]
    plant = Tuft(name, length, colour, 0.41 * length ** 2)
    u = plant.rng.uniform
    steps = 7
    for i in range(count):
        # Keep an upright, a spreading and a drooping frond to the last.
        age = i % 3 / 3 + (i // 3) / count
        rank = max(0., (i - 2) / (count - 2))
        yaw = remainder(STEP * i + u(-.19, .19), tau)
        foot = offset((0., -.017, 0.), yaw, .016 + .031 * age, 0.)
        plant.start(foot, rank)
        span = length * (1. - .18 * age) * u(.94, 1.05)
        width = wide * u(.92, 1.12)
        tilt = lean * (.36 + 1.85 * age)
        turn = bend * (.49 + 1.37 * age)
        twist = u(-.45, .45)
        left, bottom, right, top, sheet = plant.rng.choice(leaves)
        tone = plant.rng.randrange(210)
        p = foot
        for j in range(steps + 1):
            t = j / steps
            if j:
                a = tilt + turn * ((j - .5) / steps) ** 1.45
                p = offset(p, yaw, sin(a) * span / steps, cos(a) * span / steps)
            # Open into a triangle, a vase or a long, parallel-sided blade.
            if name == b'fern-bracken':
                w = width * (1.24 - .9 * t)
            elif name == b'fern-ostrich':
                w = width * (.34 + 1.30 * t)
            else:
                w = width * (1.05 + .38 * abs(t - .45))
            base = len(plant.vertices) // 24
            a = tilt + turn * t ** 1.45
            for side in (-1, 0, 1):
                fold = .27 * abs(side) * sin(pi * t) + twist * t * side
                run = .5 * w * fold
                q = offset(p, yaw, run * cos(a), -run * sin(a))
                q = offset(q, yaw + pi / 2, side * .5 * w, 0.)
                plant.radius = max(plant.radius, hypot(q[0], q[2]))
                plant.tall = max(plant.tall, q[1])
                f = .67 * cos(a)
                n = (-cos(yaw) * f - .4 * side * sin(yaw), .71 + sin(a),
                     -sin(yaw) * f + .4 * side * cos(yaw))
                plant.vertices.extend(pack(
                    '<6h2H4b4B', *(round(v * 8192) for v in q), round(32767 * rank),
                    round(8192 * foot[0]), round(8192 * foot[2]),
                    round(left + (right - left) * (side + 1) / 2), round(bottom + (top - bottom) * t),
                    *(round(127 * v / hypot(*n)) for v in n), round(127 * yaw / pi),
                    round(196 * t ** 1.5), round(64 + 191 * t), tone, sheet))
            if j:
                for k in (base - 3, base - 2):
                    plant.indices.extend((k, k + 1, k + 4, k, k + 4, k + 3))
    return plant.pack()


def varieties(fronds):
    for name, spec in GRASSES.items():
        yield name, grass(name, spec)
    yield b'yarrow', herb(True)
    yield b'plantain', herb(False)
    for name in (b'fern-bracken', b'fern-ostrich', b'fern-sword'):
        yield name, fern(name, fronds)


def litter(points):
    """Keep the same hollows and crests even in a grazing view."""
    from struct import iter_unpack

    stride = '<6h2H4b4B'
    grid = list(iter_unpack(stride, points))
    # Four low corners and the four uneven heights around the centre.
    # Reloading an already cooked bed gives these eight first.
    core = (0, 5, 35, 30, 14, 15, 21, 20)
    bed = [grid[k] for k in core] if len(grid) >= 36 else grid[:8]
    shell = [(4, 6, 5), (4, 7, 6)]
    for a in range(4):
        b = (a + 1) % 4
        shell.extend(((a, b + 4, b), (a, a + 4, b + 4)))

    # Nearby, conform the bed to the actual ground every half edge.
    edges = {}

    def split(a, b):
        key = min(a, b), max(a, b)
        if key not in edges:
            edges[key] = len(bed)
            bed.append([round((u + v) / 2) for u, v in zip(bed[a], bed[b])])
        return edges[key]

    indices = bytearray()
    for a, b, c in shell:
        x, y, z = split(a, b), split(b, c), split(c, a)
        indices += pack('<12H', a, x, z, b, y, x, c, z, y, x, y, z)
    count = len(indices) // 2
    indices += b''.join(pack('<3H', *face) for face in shell)
    return (b''.join(pack(stride, *v) for v in bed), indices,
            [(0, count, 0, .018), (count, 3 * len(shell), 0, 1e9)])


def moss(name, points):
    """Follow the actual ragged outline of the moss on the packed floor sheet."""
    from pathlib import Path
    from struct import unpack_from

    from PIL import Image

    rng = Random(name)
    n = 7
    packed = '<6h2H4b4B'
    grid = [unpack_from(packed, points, 24 * i) for i in range(n * n + 4)]
    out = bytearray()
    indices = []
    # Each patch has lobes separated by clefts that can reach nearly
    # to the centre. A domed square leaves its skin hanging over those.
    root = Path(__file__).resolve().parents[2] / 'crates/oxel-plants/assets'
    page = 1 + (grid[0][-1] & 127)
    with Image.open(root / f'floor-{page}-relief.jpg') as image:
        left, top, right, bottom = (round(t * image.width / 65535)
                                    for k in (0, n * n - 1) for t in grid[k][6:8])
        patch = image.getchannel(2).crop((left, top, right, bottom))

    half = grid[n - 1][0] / 8192
    scale = (patch.width - 1) / (2 * half)

    def opaque(x, z):
        u, v = (round((p + half) * scale) for p in (x, z))
        return 0 <= u < patch.width and 0 <= v < patch.height and patch.getpixel((u, v)) >= 128

    def pad(x, z):
        if hypot(x, z) > .32:
            return 0.
        # A thick bed needs supporting shoots on all sides. Average a
        # palm-sized disk to see through single gaps between stems.
        cover = sum(opaque(x + t * cos(i * STEP), z + t * sin(i * STEP))
                    for i in range(81) for t in (.013 * sqrt(i),))
        return .084 * max(0., (cover - 41) / 40) ** 1.6

    heights = []
    for v in grid[:n * n]:
        x, z = v[0] / 8192, v[2] / 8192
        heights.append(pad(x, z) * rng.uniform(.76, 1.16))
    for j, old in enumerate(grid[:n * n]):
        v = list(old)
        v[1] = round(heights[j] * 8192)
        dx = heights[j - 1] - heights[j + 1] if 0 < j % n < n - 1 else 0.
        dz = heights[j - n] - heights[j + n] if 0 < j // n < n - 1 else 0.
        normal = dx, 4 * half / (n - 1), dz
        v[8:11] = [round(127 * t / hypot(*normal)) for t in normal]
        out += pack(packed, *v)
        if j % n < n - 1 and j // n < n - 1:
            # Drop whole unoccupied cells, even in the closest model.
            i, k = j % n, j // n
            span = patch.width / (n - 1)
            box = (int(i * span), int(k * span), int((i + 1) * span + 1), int((k + 1) * span + 1))
            if patch.crop(box).getextrema()[1] >= 64:
                indices.extend((j, j + n + 1, j + 1, j, j + n, j + n + 1))

    # Height of the triangular cap at the two ends of a row of shoots.
    def surface(x, z):
        u, v = ((1 + t / half) * (n - 1) / 2 for t in (x, z))
        i, j = int(u), int(v)
        a, b = u - i, v - j
        k = i + j * n
        middle = heights[k + (1 if a > b else n)]
        return (1 - max(a, b)) * heights[k] + abs(a - b) * middle + min(a, b) * heights[k + 1 + n]

    uv = [v[6:8] for v in grid[n * n:]]
    side = grid[n * n][-1]
    levels = [(0, len(indices), 0, .01)]
    for j in range(39):
        rank = (j + 1) / 40
        width = rng.uniform(.043, .079)
        for _ in range(100):
            x, z = rng.uniform(-.29, .29), rng.uniform(-.29, .29)
            yaw = rng.uniform(-pi, pi)
            ends = [offset((x, 0., z), yaw + pi / 2, sign * width, 0.) for sign in (-1, 1)]
            if opaque(x, z) and all(opaque(a, c) for a, _, c in ends):
                break
        else:
            raise ValueError('empty moss page')
        h = rng.uniform(.012, .034)
        tone = rng.randrange(230)
        k = len(out) // 24
        for i, (u, v) in enumerate(uv):
            a, _, c = ends[i % 2]
            y = surface(a, c) + (h if i > 1 else -.032)
            out += pack(packed, *(round(t * 8192) for t in (a, y, c)), round(rank * 32767),
                        round(x * 8192), round(z * 8192), u, v, round(61 * cos(yaw)), 110,
                        round(61 * sin(yaw)), 0, 0, 230 if i > 1 else 108, tone, side)
        indices.extend(k + i for i in (0, 1, 3, 0, 3, 2))
        if j in (12, 25, 38):
            levels.append((0, len(indices), 0, {12: .34, 25: .67, 38: 1.01}[j]))
    high = max(unpack_from('<h', out, i)[0] for i in range(2, len(out), 24)) / 8192
    return high, out, pack(f'<{len(indices)}H', *indices), levels[::-1]
