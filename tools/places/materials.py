"""Wood, metal, concrete and paint for things of `build.py`. Runs inside Blender 5.3.

Every material rounds the edges of the parts by some millimetres in the normal texture.
"""
import bpy

from shared import CACHE, TEXTURES, Look

GRANITE = CACHE / "ambientcg/1k/Granite002A/Granite002A_1K-JPG_Color.jpg"


def scan(name):
    return next((TEXTURES / name / "textures").glob("*diff*"))


class Skin(Look):
    def __init__(self, name, round_=0.003):
        super().__init__(name)
        self.name = name
        self.grain = self.node("ShaderNodeUVMap", uv_map="grain").outputs[0]
        tone = self.node("ShaderNodeAttribute", attribute_name="tone")
        self.tone = tone.outputs["Fac"]
        self.edge = self.node("ShaderNodeBevel", {"Radius": round_}, samples=6).outputs[0]
        place = self.node("ShaderNodeTexCoord").outputs["Object"]
        self.place = place
        self.x, self.y, self.z = self.node("ShaderNodeSeparateXYZ", {0: place}).outputs
        sharp = self.node("ShaderNodeNewGeometry").outputs["Normal"]
        self.up = self.node("ShaderNodeSeparateXYZ", {0: sharp}).outputs[2]

    def dirt(self, reach=0.05, power=1.0):
        """1 in corners that nobody wipes, 0 in the open."""
        found = self.node("ShaderNodeAmbientOcclusion", {"Distance": reach}, samples=8).outputs["AO"]
        return self.math("POWER", self.math("SUBTRACT", 1, found, clamp=True), power)

    def times(self, colour, factor):
        return self.mix(1.0, colour, factor, "MULTIPLY")

    def varied(self, colour, by):
        """Each part a little lighter or darker."""
        return self.times(colour, self.math("MULTIPLY_ADD", self.tone, by, 1))


def wood(name, picture="rough_wood", size=1.0, tint=(1, 1, 1), grey=0.3, deep=0.003, green=None, varied=0.16, round_=0.004, rough=0.84):
    """Weathered timber. `green`: below this height algae grow on it, and it is dark from water."""
    s = Skin(name, round_)
    colour = s.picture(scan(picture), at=s.grain, scale=(1 / size,) * 3)
    light = s.light(colour)
    colour = s.times(s.mix(grey, colour, light), tint)
    colour = s.varied(colour, varied)
    colour = s.times(colour, s.step(s.noise(0.35, 4, seed=3), 0.3, 0.7, 0.82, 1.14))
    colour = s.mix(s.math("MULTIPLY", s.dirt(0.04), 0.7), colour, (0.028, 0.026, 0.02))
    if green is not None:
        line = s.math("ADD", s.z, s.math("MULTIPLY", s.noise(0.12, 5, seed=9), 0.22))
        wet = s.step(line, green + 0.02, green + 0.30, 1, 0)
        algae = s.mix(s.noise(0.05, 5, seed=5), (0.016, 0.022, 0.009), (0.050, 0.062, 0.022))
        colour = s.mix(s.math("MULTIPLY", wet, 0.86), colour, algae)
        rough = s.step(wet, 0, 1, rough, 0.62)
    return done(s, colour, rough, 0.0, s.bump(light, 0.9, deep * 6, s.edge))


def done(s, *what):
    s.finish(*what)
    return s


def galvanised(name, round_=0.002, dull=0.35):
    """Hot-dipped steel after some winters: flowers of zinc, dull patches, dirt in the corners."""
    s = Skin(name, round_)
    flowers = s.node("ShaderNodeTexVoronoi", {"Vector": s.place, "Scale": 85.0, "Randomness": 1.0}).outputs["Color"]
    flower = s.node("ShaderNodeSeparateColor", {0: flowers}).outputs[0]
    cloud = s.noise(0.09, 6, 0.65, seed=2)
    patch = s.step(cloud, 0.42, 0.68)
    colour = s.mix(flower, (0.40, 0.42, 0.43), (0.55, 0.57, 0.58))
    colour = s.mix(s.math("MULTIPLY", patch, dull), colour, (0.42, 0.43, 0.43))
    dirt = s.math("MULTIPLY", s.dirt(0.03), 0.8)
    colour = s.mix(dirt, s.varied(colour, 0.06), (0.09, 0.075, 0.055))
    rough = s.math("MULTIPLY_ADD", flower, 0.10, 0.40)
    rough = s.math("ADD", rough, s.math("MULTIPLY", patch, 0.20))
    rough = s.math("ADD", rough, s.math("MULTIPLY", dirt, 0.25), clamp=True)
    metal = s.math("SUBTRACT", 1.0, s.math("MAXIMUM", s.math("MULTIPLY", patch, 0.35), dirt), clamp=True)
    return done(s, colour, rough, metal, s.bump(s.noise(0.012, 3, seed=4), 0.12, 0.002, s.edge))


def rusty(name, much=0.5, coat=(0.10, 0.11, 0.115)):
    """Steel whose coat has gone where water and ropes got at it."""
    s = Skin(name, 0.004)
    blot = s.math("ADD", s.noise(0.10, 8, 0.7, seed=6), s.math("MULTIPLY", s.dirt(0.05), 0.4))
    rust = s.step(blot, 0.72 - 0.4 * much, 0.80 - 0.4 * much)
    tone = s.mix(s.noise(0.02, 6, 0.7, seed=8), (0.055, 0.020, 0.010), (0.24, 0.092, 0.034))
    colour = s.mix(rust, coat, tone)
    rough = s.step(rust, 0, 1, 0.5, 0.9)
    metal = s.step(rust, 0, 1, 0.8, 0.0)
    height = s.math("MULTIPLY", rust, s.noise(0.006, 4, 0.7, seed=1))
    return done(s, colour, rough, metal, s.bump(height, 0.5, 0.004, s.edge))


def painted(name, colour, rough=0.45, worn=0.12, round_=0.003, metal=0.0, dirt=0.6):
    s = Skin(name, round_)
    cloud = s.noise(0.15, 6, 0.6, seed=5)
    shade = s.times(s.varied(colour, 0.05), s.step(cloud, 0.3, 0.7, 1 - worn, 1 + worn))
    shade = s.mix(s.math("MULTIPLY", s.dirt(0.03), dirt), shade, (0.05, 0.043, 0.032))
    return done(s, shade, s.step(cloud, 0.3, 0.7, rough + 0.10, rough - 0.05), metal, s.bump(s.noise(0.004, 2, seed=1), 0.05, 0.001, s.edge))


def rubber(name, colour=(0.018, 0.018, 0.019), rough=0.82):
    return painted(name, colour, rough, 0.18, 0.004, dirt=0.5)


def printed(name, picture, width):
    """A plate with a picture of `width` metres around the origin of its grain."""
    s = Skin(name, 0.0015)
    moved = s.node("ShaderNodeMapping", {"Vector": s.grain, "Scale": (1 / width,) * 3, "Location": (0.5, 0.5, 0)}).outputs[0]
    image = bpy.data.images.load(str(picture), check_existing=True)
    colour = s.node("ShaderNodeTexImage", {0: moved}, image=image, extension="EXTEND").outputs[0]
    # Rain leaves dust below the upper edge, and the sheeting is a little uneven.
    film = s.noise(0.10, 6, 0.6, seed=7)
    streak = s.noise(0.05, 4, 0.6, seed=2, stretch=(1, 1, 0.12))
    dust = s.math("MULTIPLY", s.step(s.math("ADD", film, streak), 0.95, 1.3), 0.22)
    colour = s.mix(dust, colour, (0.20, 0.19, 0.165))
    return done(s, colour, s.step(dust, 0, 0.22, 0.34, 0.6), 0.0, s.bump(film, 0.03, 0.002, s.edge))


def concrete(name, water=None, tint=(1.0, 1.0, 1.0), streaks=0.5, forms=None, rust=None):
    """Old cast concrete. `water`: the height of the water line, dark and green below.
    `forms`: metres between the marks of the boards it was cast in. `rust`: the height of steel
    that bleeds down over it."""
    s = Skin(name, 0.010)
    fine = s.picture(scan("granular_concrete"), around=True, scale=(1.1,) * 3)
    light = s.light(fine)
    colour = s.times(s.mix(0.5, fine, light), tuple(1.75 * t for t in tint))
    cloud = s.noise(0.55, 7, 0.62, seed=2)
    colour = s.times(colour, s.step(cloud, 0.28, 0.72, 0.66, 1.26))
    pits = s.step(s.noise(0.022, 3, 0.7, seed=12), 0.68, 0.76)
    pits = s.math("MULTIPLY", pits, s.step(s.noise(0.4, 3, seed=13), 0.42, 0.62))
    colour = s.times(colour, s.step(pits, 0, 1, 1, 0.45))
    chips = s.step(s.math("ADD", s.dirt(0.03), s.noise(0.05, 6, 0.7, seed=8)), 0.9, 1.1)
    colour = s.mix(s.math("MULTIPLY", chips, 0.6), colour, (0.06, 0.055, 0.045))
    wall = s.step(s.node("ShaderNodeMath", {0: s.up}, operation="ABSOLUTE").outputs[0], 0.5, 0.8, 1, 0)
    height = s.math("SUBTRACT", s.math("MULTIPLY", light, 0.5), s.math("MULTIPLY", pits, 0.6))
    run = s.noise(0.16, 6, 0.6, seed=4, stretch=(1, 1, 0.07))
    dark = s.math("MULTIPLY", s.math("MULTIPLY", s.step(run, 0.46, 0.70), wall), streaks)
    colour = s.mix(dark, colour, (0.055, 0.052, 0.043))
    if forms:
        turn = s.math("FRACT", s.math("DIVIDE", s.z, forms))
        seam = s.step(s.math("ABSOLUTE", s.math("SUBTRACT", turn, 0.5)), 0.482, 0.496)
        seam = s.math("MULTIPLY", seam, wall)
        colour = s.mix(s.math("MULTIPLY", seam, 0.5), colour, (0.07, 0.065, 0.055))
        height = s.math("SUBTRACT", height, s.math("MULTIPLY", seam, 0.7))
    if rust is not None:
        bleed = s.noise(0.09, 6, 0.65, seed=21, stretch=(1, 1, 0.05))
        near = s.step(s.z, rust - 0.9, rust, 0, 1)
        bleed = s.math("MULTIPLY", s.math("MULTIPLY", s.step(bleed, 0.52, 0.74), near), wall)
        colour = s.mix(s.math("MULTIPLY", bleed, 0.75), colour, (0.15, 0.062, 0.022))
    rough = 0.88
    if water is not None:
        line = s.math("ADD", s.z, s.math("MULTIPLY", s.noise(0.18, 6, 0.6, seed=17), 0.36))
        damp = s.step(line, water + 0.25, water + 0.75, 1, 0)
        colour = s.mix(s.math("MULTIPLY", damp, 0.62), colour, (0.055, 0.052, 0.040))
        under = s.step(line, water + 0.10, water + 0.30, 1, 0)
        algae = s.mix(s.step(s.noise(0.07, 7, 0.7, seed=19), 0.35, 0.65), (0.012, 0.015, 0.007), (0.052, 0.066, 0.020))
        colour = s.mix(s.math("MULTIPLY", under, 0.92), colour, algae)
        rough = s.step(under, 0, 1, rough, 0.55)
        height = s.math("ADD", height, s.math("MULTIPLY", under, s.noise(0.02, 5, 0.7, seed=20)))
    return done(s, colour, rough, 0.0, s.bump(height, 0.55, 0.008, s.edge))


def granite(name, green=0.0):
    """Hewn grey granite with the marks of the chisel."""
    s = Skin(name, 0.010)
    colour = s.picture(GRANITE, around=True, scale=(1.6,) * 3)
    colour = s.times(colour, (0.50, 0.485, 0.46))
    cloud = s.noise(0.20, 6, 0.6, seed=3)
    colour = s.times(colour, s.step(cloud, 0.3, 0.7, 0.72, 1.12))
    crust = s.picture(scan("mossy_rock"), around=True, scale=(1.0,) * 3)
    grown = s.math("ADD", s.noise(0.12, 7, 0.65, seed=8), s.math("MULTIPLY", s.up, 0.10))
    colour = s.mix(s.step(grown, 0.56, 0.66, 0, 0.75), colour, s.mix(0.4, crust, s.light(crust)))
    foot = s.step(s.math("ADD", s.z, s.math("MULTIPLY", s.noise(0.05, 5, seed=9), 0.10)), 0.04, 0.20, 1, 0)
    colour = s.mix(s.math("MULTIPLY", foot, 0.55), colour, (0.055, 0.052, 0.035))
    dents = s.math("ADD", s.noise(0.030, 4, 0.6, seed=5), s.math("MULTIPLY", s.noise(0.006, 2, seed=6), 0.25))
    return done(s, colour, 0.80, 0.0, s.bump(dents, 0.8, 0.012, s.edge))
