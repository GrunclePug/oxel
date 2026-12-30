# /// script
# requires-python = "==3.12.*"
# dependencies = ["numpy==2.6.0", "pillow==13.0.0"]
# ///
"""Build the lab's measured course. Run from the root with uv run tools/places/playground.py.

One metre per unit, +Y up and +Z down a lane. The same eight corners give the solid and
its visible faces. The stripes, screws and trim do not have contacts of their own.
"""
import math
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

from glb import Glb

OUTPUT = Path("games/lab/data/playground")
# Station lettering, drawn on a grid four units wide and six high.
LETTERS = {
    "A": "0603204346 0444", "B": "06003041423303 033344453606", "C": "4130100105163645",
    "D": "06002041452606", "E": "40000646 0333", "F": "400006 0333",
    "G": "41301001051636454323", "H": "0006 4046 0343", "I": "0040 2026 0646",
    "J": "00404145361605", "K": "0006 400346", "L": "000646", "M": "0600234046",
    "N": "06004640", "O": "103041453616050110", "P": "06003041423303", "Q": "103041453616050110 2446",
    "R": "06003041423303 2346", "S": "413010010213334445361605", "T": "0040 2026",
    "U": "000516364540", "V": "002640", "W": "0006234640", "X": "0046 4006",
    "Y": "002340 2326", "Z": "00400646", "0": "103041453616050110 0541", "1": "022026 0646",
    "2": "011030414223050646", "3": "004023334445361605", "4": "3630030444",
    "5": "400003334445361605", "6": "40300205163645443303", "7": "004016",
    "8": "103041423313020110 1304051636454433", "9": "43230201103041452606",
    "+": "2125 0343", "-": "0343", "/": "0640", ".": "2526", "°": "10203122120110",
}
WHITE = (241, 241, 220)
ORANGE = (248, 127, 37)
TEAL = (31, 190, 170)
BLUE = (72, 163, 228)
YELLOW = (252, 198, 55)
INK = (22, 37, 47)


def type_on(draw, text, box, colour):
    """Fit the capitals and figures inside one line, giving the decimal point less room."""
    left, top, width, height = box
    advances = [3 if c in " ." else 6 for c in text]
    unit = min(height / 7, width / sum(advances))
    x = left + (width - (sum(advances) - 2) * unit) / 2
    y = top + (height - 6 * unit) / 2
    for c, advance in zip(text, advances):
        if c != " ":
            for path in LETTERS[c].split():
                pts = [(round(x + (int(a) - (2 if c == "." else 0)) * unit),
                        round(y + int(b) * unit)) for a, b in zip(path[::2], path[1::2])]
                draw.line(pts, fill=colour, width=round(1.12 * unit), joint="curve")
        x += unit * advance


def atlas(plates, colour):
    # Upper half: two enamel plates. Lower half: colour, roughness and relief for the parts.
    rng = np.random.default_rng(28)
    canvas = Image.new("RGB", (512, 512), INK)
    draw = ImageDraw.Draw(canvas)
    for i, (heading, detail) in enumerate(plates):
        y = i * 128
        draw.rectangle((0, y, 511, y + 127), INK)
        draw.rectangle((7, y + 6, 504, y + 14), fill=colour)
        type_on(draw, heading, (19, y + 21, 474, 51), WHITE)
        type_on(draw, detail, (18, y + 78, 476, 36), colour)
        for x in [9, 502]:
            draw.ellipse((x - 3, y + 57, x + 3, y + 63), (178, 191, 184))
    base = np.array(canvas, dtype=float)
    rough = np.zeros_like(base)
    rough[:] = [255, 130, 16]
    normal = np.zeros_like(base)
    normal[:] = [128, 128, 255]
    y, x = np.indices((128, 128))
    grain = np.sin(y * 2.2 + np.sin(x / 32) + 0.04 * x + 1.9 * np.sin(y / 6 + x / 44))
    ribs = ((x + y) % 18 < 3) * ((x - y) % 24 < 15)
    noise = rng.normal(0, 1, x.shape)
    materials = [
        ("stone", (168, 161, 147), 202, 0, 12 * noise + 5 * np.sin(x / 7 + y / 12)),
        ("pine", (158, 110, 70), 172, 0, 10 * grain + 7 * noise + 6 * np.sin(y / 4)),
        ("rubber", (48, 59, 60), 202, 0, 8 * noise + 24 * ribs),
        ("steel", (116, 132, 140), 126, 140, 6 * noise + 34 * ribs),
        ("frame", (39, 57, 65), 150, 76, 5 * noise),
        ("paint", colour, 159, 8, 5 * noise),
        ("stripe", WHITE, 144, 0, 5 * noise),
        ("slick", (131, 180, 199), 48, 76, 3 * noise + 4 * np.sin(0.2 * x + y / 24)),
    ]
    uv = {}
    for i, (name, rgb, matte, metal, bump) in enumerate(materials):
        l, t = (i % 4) * 128, 256 + (i // 4) * 128
        patch = np.s_[t:t + 128, l:l + 128]
        base[patch] = rgb + bump[..., None]
        rough[patch] = (255, matte, metal)
        dy, dx = np.gradient(bump)
        normal[patch] = np.stack((128 - dx, 128 + dy, 254 + 0 * dx), -1)
        uv[name] = (l + 5, t + 5, 118, 118)
    for i in range(len(plates)):
        uv[i] = (2, 128 * i + 2, 508, 124)
    return uv, [np.clip(a, 0, 255).astype('uint8') for a in (base, rough, normal)]


class Model:
    def __init__(self, name, colour=ORANGE):
        self.name, self.colour = name, colour
        self.hulls, self.faces, self.plates = [], [], []

    def box(self, xyz, size, material, *, slope=0., solid=True, label=None):
        """xyz at the centre of the upper face. Slope is rise per metre towards +Z."""
        assert min(size) > 0
        mid = np.array(xyz) - [0, size[1] / 2, 0]
        span = np.diag(np.array(size) * .5)
        span[2, 1] = span[2, 2] * slope
        if solid:
            corners = [mid + np.array([a, b, c]) @ span
                       for c in (-1, 1) for b in (-1, 1) for a in (-1, 1)]
            self.hulls.append(corners)
        for side in (-1, 1):
            for axis in range(3):
                centre = mid + span[axis] * side
                a, b = span[(axis + 1) % 3] * side, span[(axis + 2) % 3]
                face = [centre - a + b, centre - a - b, centre + a - b, centre + a + b]
                tile = material
                if axis == 2 and label is not None:
                    tile = label
                elif size[(axis + 2) % 3] > size[(axis + 1) % 3]:
                    face = face[1:] + face[:1]
                self.faces.append((face, tile))

    def plate(self, x, z, title, detail, y=1.65, width=1.65):
        i = len(self.plates)
        assert i < 2
        self.plates.append((title, detail))
        high = width / 4
        self.box((x, y, z), (width, high, .054), "frame", label=i)
        for side in [-1, 1]:
            root = x + side * .33 * width
            self.box((root, y - high, z), (.052, y - high, .052), "frame")
            self.box((root, .06, z), (.18, .06, .24), "steel", solid=False)

    def save(self):
        uv, images = atlas(self.plates, self.colour)
        glb = Glb(self.name, "oxel tools/places/playground.py")
        base, finish, normal = [glb.picture(image, q, whole=True) for image, q in zip(images, [90, 76, 75])]
        glb.json["materials"].append({
            "name": self.name, "normalTexture": normal, "occlusionTexture": finish,
            "pbrMetallicRoughness": {"baseColorTexture": base, "metallicRoughnessTexture": finish}})
        points, normals, coords, triangles = [], [], [], []
        for face, tile in self.faces:
            p, q, r, _ = face
            vector = np.cross(q - p, r - p)
            unit = vector / np.linalg.norm(vector)
            i = len(points)
            points.extend(face)
            normals.extend([unit] * 4)
            l, t, w, h = uv[tile]
            coords.extend([(l, t), (l, t+h), (l+w, t+h), (l+w, t)])
            triangles.extend([i, i + 1, i + 2, i, i + 2, i + 3])
        glb.add("near", {"attributes": {"POSITION": glb.numbers(np.array(points), True),
                                         "NORMAL": glb.numbers(np.array(normals)),
                                         "TEXCOORD_0": glb.numbers(np.array(coords) / 512)},
                         "indices": glb.numbers(np.array(triangles)), "material": 0})
        order = np.array([0, 2, 3, 0, 3, 1, 4, 5, 7, 4, 7, 6, 0, 4, 6, 0, 6, 2, 1, 3, 7, 1, 7, 5,
                          0, 1, 5, 0, 5, 4, 2, 6, 7, 2, 7, 3])
        indices = glb.numbers(order)
        for i, hull in enumerate(self.hulls):
            glb.add(f"hull{i}", {"attributes": {"POSITION": glb.numbers(np.array(hull), True)},
                                 "indices": indices})
        glb.write(OUTPUT / (self.name + ".glb"))


def entrance():
    for name, title, detail, colour in [
        ("track", "40 M SPRINT", "5 M SPLITS / SHIFT", ORANGE),
        ("turn", "TURN BACK", "180° / 5 M", ORANGE),
        ("cut", "CUT LEFT", "90° / 5 M", ORANGE),
        ("boards", "LOOSE BOARDS", "1.60 X 0.32 M", BLUE),
    ]:
        m = Model(name, colour)
        m.plate(0, 0, title, detail, width=1.8)
        m.save()


def clearance():
    for name, title, space in [
        ("stand", "STAND", 2.03), ("stoop", "STOOP", 1.65),
        ("duck", "CROUCH", 1.38), ("crawl", "CRAWL", .60),
    ]:
        for tunnel in [False, True]:
            h = .50 if name == "crawl" and tunnel else space
            w = .5 if name == "crawl" and tunnel else 1.8
            length = 2.4 if tunnel else .12
            m = Model(name + ("_tube" if tunnel else "_bar"), TEAL)
            message = f"{h:.2f} M"
            if name == "duck":
                message += " / HOLD Q"
            # Even the edge of the sign clears the opening. Set the sign
            # before the mouth so both lines can be read on approach.
            m.plate(w / 2 + 1., -length / 2 - .44, title, message, width=1.44)
            for side in [-1, 1]:
                x = side * (w / 2 + .06)
                m.box((x, h, 0), (.12, h, length), "pine" if tunnel else "frame")
                m.box((x, .1, 0), (.27, .1, length + .1), "steel", solid=False)
                m.box((x, h, -.5 * length - .008), (.14, min(.27, h), .016), "paint", solid=False)
            m.box((0, h + .12, 0), (w + .24, .12, length), "paint")
            for side in [-1, 1]:
                for k in range(3):
                    m.box((side * (w / 2 - k * .12), h + .12, 0),
                          (.054, .12, length + .004), "stripe", solid=False)
            m.save()


def stairs(name, title, rise, going, width, count, open_risers=False, turn=False):
    m = Model(name, YELLOW)
    run = count * going
    back = (width + .25) if turn else 0.
    m.plate(back + width / 2 + .88, -1, title,
            f"{round(rise * 1000)} X {round(going * 1000)} MM", width=1.5)
    landing = 1.6
    top = count * rise
    m.box((back / 2, top, run + landing / 2), (width + back, top, landing), "stone")
    for descending in [False, True]:
        x = back if descending else 0
        direction = -1 if descending and not turn else 1
        start = 2 * run + landing if direction < 0 else 0.
        for k in range(count):
            z = start + direction * (k + .5) * going
            height = (k + 1) * rise
            deep = .058 if open_risers else height
            m.box((x, height, z), (width, deep, going), "steel" if open_risers else "stone")
            # A contrasting 50 mm nosing around the edge.
            m.box((x, height + .002, z - direction * (going / 2 - .023)), (width, .032, .05),
                  "paint" if k in (0, count - 1) else "stripe", solid=False)
        if open_risers:
            for side in [-1, 1]:
                xo = x + side * (width / 2 + .032)
                for lift in [0., .91]:
                    m.box((xo, lift + top / 2 + .09, start + direction * run / 2),
                          (.064, .08 if lift else .19, run), "paint" if lift else "frame",
                          slope=direction * rise / going)
                    if not descending:
                        m.box((xo, top + lift + .09, run + landing / 2),
                              (.064, .08 if lift else .19, landing), "paint" if lift else "frame")
                for end in [0., run]:
                    m.box((xo, .98 + end * rise / going, start + direction * end), (.06, .98, .06), "frame")
    m.save()


def ramp(name, surface, degrees, material, ground):
    m = Model(name, TEAL)
    m.plate(1.89, -1, f"{degrees}° {surface}", f"{ground} RUN UP / 3 M", width=1.45)
    grade = math.tan(math.radians(degrees))
    run = min(5., 2. / grade)
    top = run * grade
    landing = 1.6
    m.box((0, top, run + landing / 2), (2., top, landing), "stone")
    for side in [-1, 1]:
        z = run + landing / 2 - side * (landing + run) / 2
        slope = grade * side
        m.box((0, top / 2, z), (2., .14, run), material, slope=slope)
        for edge in [-1, 1]:
            x = edge * .95
            m.box((x, top / 2 + .002, z), (.09, .033, run), "paint", slope=slope, solid=False)
            for k in range(1, 5):
                h = k * top / 5 - .14
                if h > 0:
                    m.box((x, h, z + side * (k / 5 - .5) * run), (.1, h, .1), "frame")
        if material == "pine":
            for d in np.arange(.16, run, .16):
                m.box((0, d * grade + .003, z + side * (d - .5 * run)), (1.81, .012, .008),
                      "frame", slope=slope, solid=False)
    m.save()


def obstacles():
    m = Model("kerbs")
    m.plate(1.89, -1, "KERBS / CM", "10 / 15 / 20 / 30 / 40 / 50", width=1.48)
    for i, h in enumerate([.1, .15, .2, .3, .4, .5]):
        z = i * 2.6
        m.box((0, h, z), (2., h, .65), "stone")
        for side in [-1, 1]:
            m.box((0, h + .003, z + side * .298), (2., .04, .06), "paint", solid=False)
    m.save()
    m = Model("crates")
    m.plate(1.79, -1.5, "CRATES / CM", "45 / 60 / 75 / 90", width=1.64)
    for i, h in enumerate([.45, .60, .75, .90]):
        z = 4 * i
        m.box((0, h, z), (1.55, h, 1.35), "pine")
        for side in [-1, 1]:
            m.box((side * .7, h + .003, z), (.088, h, 1.375), "frame", solid=False)
            for y in [.09, h]:
                m.box((0, y, z + side * .687), (1.55, .085, .026), "paint", solid=False)
            for k in range(1, int(h * 8)):
                m.box((0, k * .12, z + side * .676), (1.3, .005, .003), "frame", solid=False)
    m.save()
    m = Model("ledges")
    m.plate(1.96, -1.5, "W + SPACE", "0.95 / 1.00 / 1.20 M", width=1.55)
    for i, h in enumerate([.95, 1., 1.2]):
        z = 5 * i
        m.box((0, h, z), (2.1, h, 2.2), "stone")
        m.box((0, h + .002, z - 1.073), (2.1, .075, .06), "paint", solid=False)
        for side in [-1, 1]:
            m.box((side * .94, h + .002, z), (.055, .02, 2.19), "stripe", solid=False)
    m.save()
    m = Model("fences")
    m.plate(1.98, -1, "FENCES", "0.75 / 0.95 / 1.35 M", width=1.62)
    for i, h in enumerate([.75, .95, 1.35]):
        z = 4 * i
        for side in [-1, 1]:
            m.box((side * .96, h + .05, z), (.14, h + .05, .14), "frame")
        m.box((0, h, z), (1.8, .12, .15), "paint")
        m.box((0, h * .48, z), (1.8, .12, .09), "pine")
    m.save()
    for n, h in enumerate([1., 1.9, 2.5]):
        m = Model(f"wall{n}")
        m.plate(1.99, -1, "WALL", f"{h:.2f} X 0.25 M", width=1.5)
        m.box((0, h, 0), (2.2, h, .25), "stone")
        m.box((0, h + .002, 0), (2.2, .085, .26), "paint", solid=False)
        for k in range(1, round(10 * h)):
            m.box((.94, .1 * k, -.127), (.26 if k % 5 == 0 else .11, .014, .006), "frame", solid=False)
        m.save()


def balance():
    m = Model("gaps", BLUE)
    m.plate(1.9, -2, "JUMP", "0.5 / 1 / 1.5 / 2 M", width=1.51)
    z = 0.
    for gap in [.5, 1., 1.5, 2., 0.]:
        m.box((0, .32, z), (2., .32, 2.), "stone")
        for d in [-.967, .967]:
            m.box((0, .323, z + d), (2., .049, .07), "paint", solid=False)
        z += gap + 2.
    m.save()
    for width, high in [(.32, .36), (.12, 1.)]:
        m = Model("beam" if width < .2 else "plank", BLUE)
        m.plate(1.4, -1.6, "BALANCE", f"{round(width*100)} CM / 8.50 M", width=1.5)
        m.box((0, high, 4.25), (width, .15, 8.5), "pine")
        m.box((0, .5 * high, -.7), (width, .12, 1.4), "steel", slope=high / 1.4)
        for z in [.09, 2.125, 4.25, 6.375, 8.41]:
            m.box((0, high - .15, z), (.12, high - .15, .14), "frame")
            m.box((0, .08, z), (.84, .08, .22), "paint", solid=False)
        m.save()
    m = Model("stones", BLUE)
    m.plate(1.4, -1, "STONES", "1.33 M APART / 18 CM", width=1.48)
    pitch = math.sqrt(1.33**2 - .34**2)
    for k in range(9):
        x, z = (-1) ** k * .17, pitch * k
        size = .58 if k < 4 else .18
        m.box((x, .18, z), (size, .18, size), "stone")
        m.box((x, .182, z), (size, .034, size + .006), "paint", solid=False)
    m.save()
    m = Model("slabs", BLUE)
    m.plate(1.93, -1, "BROKEN PAVING", "0.08 TO 0.26 M", width=1.6)
    for i in range(10):
        for k in range(2):
            h = .08 + .03 * ((i * 5 + k * 2) % 7)
            m.box((k - .5, h, 1.17 * i), (.964, h, 1.1), "stone")
    m.save()
    m = Model("loose", BLUE)
    m.box((0, .074, 0), (1.6, .074, .32), "pine")
    for x in [-.72, .72]:
        m.box((x, .075, 0), (.033, .01, .33), "paint", solid=False)
    m.save()
    m = Model("slide", BLUE)
    m.plate(2.04, -5.55, "SLIPPERY", "8 M / LOW GRIP", width=1.52)
    m.box((0, .045, 0), (2.3, .045, 8.), "slick")
    for x in [-1.1, 1.1]:
        m.box((x, .046, 0), (.10, .01, 8.), "stripe", solid=False)
        for i in range(10):
            m.box((x, .048, .82 * i - 3.7), (.10, .01, .38), "paint", solid=False)
    m.save()


if __name__ == "__main__":
    OUTPUT.mkdir(exist_ok=True, parents=True)
    entrance()
    clearance()
    stairs("garden", "GARDEN  2.40 M", .11, .45, 2.4, 6)
    stairs("switchback", "U TURN  1.60 M", .165, .3, 1.6, 8, turn=True)
    stairs("works", "OPEN  1.10 M", .2, .25, 1.1, 7, open_risers=True)
    stairs("ship", "SHIP  0.84 M", .25, .175, .84, 7, open_risers=True)
    for name, surface, degrees, material, ground in [
        ("gentle", "CONCRETE", 5, "stone", "ASPHALT"), ("wood", "TIMBER", 10, "pine", "GRAVEL"),
        ("steel", "TREAD PLATE", 20, "steel", "SAND"), ("rubber", "RUBBER", 30, "rubber", "DIRT"),
        ("steep", "ROUGH STONE", 40, "stone", "WET SAND"), ("limit", "RIBBED MAT", 50, "rubber", "MUD"),
    ]:
        ramp(name, surface, degrees, material, ground)
    obstacles()
    balance()
