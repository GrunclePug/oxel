"""Writes the player's animations, games/demo/assets/anim/{idle,walk,run,sprint}.ron,
on skeleton/woman.

Run from the repository root:  python games/demo/anims/gen_anims.py
Then check them with `cargo test -p oxel-demo --test anims` (loops, strides)
and `make preview ASSET=anim/<name>` (frame strips).

Keys are offsets from rest about the body's axes (X right, Y up, Z back; SPEC
9.6). A positive pitch swings a down-pointing bone forward (-Z).

Legs are planar (y, z) two-bone IK: the ball of a planted foot moves back at
the gait's speed, so it holds still on the ground while the body walks at that
speed; the heel lifts before toe-off and the swing foot arcs forward. The hips
bob, lowered where a planted leg needs the reach. The rest positions below are
the woman's bones in body space at rest (bodies/woman.py); change them if the
body is re-exported with different proportions.
"""

import math

OUT = "games/demo/assets/anim/"

# Rest positions (y, z) of the right leg's pivots; the left mirrors x only.
H0 = (0.925, 0.102)  # thigh
K0 = (0.508, 0.067)  # calf
A0 = (0.074, 0.083)  # foot (ankle)
B0 = (0.010, -0.042)  # ball
# The left arm's rest directions: upper arm and forearm (the right mirrors x).
UP = (-0.172, -0.193, -0.001)
LO = (-0.130, -0.133, -0.174)


def sub(a, b):
    return (a[0] - b[0], a[1] - b[1])


def add(a, b):
    return (a[0] + b[0], a[1] + b[1])


def length(a):
    return math.hypot(a[0], a[1])


def ang(a):
    return math.atan2(a[1], a[0])


def rot(v, t):
    c, s = math.cos(t), math.sin(t)
    return (v[0] * c - v[1] * s, v[0] * s + v[1] * c)


def wrap(a):
    while a > math.pi:
        a -= 2 * math.pi
    while a < -math.pi:
        a += 2 * math.pi
    return a


def smooth(x):
    x = max(0.0, min(1.0, x))
    return x * x * (3 - 2 * x)


T0, S0, F0 = sub(K0, H0), sub(A0, K0), sub(B0, A0)
LT, LS = length(T0), length(S0)
LMAX = LT + LS


def ik(hip, ankle):
    """Thigh and calf world pitch offsets (radians) reaching ankle, knee forward."""
    dv = sub(ankle, hip)
    d = min(length(dv), LMAX * 0.99995)
    cd = max(-1.0, min(1.0, (LT * LT + d * d - LS * LS) / (2 * LT * d)))
    psi_t = ang(dv) + math.acos(cd)
    knee = add(hip, (LT * math.cos(psi_t), LT * math.sin(psi_t)))
    psi_s = ang(sub(ankle, knee))
    return wrap(psi_t - ang(T0)), wrap(psi_s - ang(S0))


class Gait:
    """length: ticks per cycle; v: m/s; duty: share of the cycle a foot is planted;
    center: where the stance sits along z, from the hip; roll: share of the stance
    the heel spends lifting; toe: heel lift at toe-off (degrees); lift: swing
    height (m); peak: < 1 lifts the swing foot early; base, bob: hip height offset
    and its bob (m); reach: share of the leg's length a planted leg may stretch;
    arm, lower: arm swing and how far the arms come down from rest (degrees);
    elbow, elbow_swing: extra elbow bend, and more of it as an arm swings forward;
    lean: forward lean; twist: shoulder turn."""

    def __init__(self, **kw):
        self.__dict__.update(kw)


def foot(g, p):
    """Ankle target (y, z), foot world pitch and whether planted, at leg phase p."""
    period = g.length / 60.0
    stance = g.v * g.duty * period
    zf = H0[1] + g.center - stance / 2
    zb = zf + stance
    toe = math.radians(g.toe)
    p %= 1.0
    if p < g.duty:
        f = p / g.duty
        ball = (B0[0], zf + stance * f)
        phi = -toe * smooth((f - (1 - g.roll)) / g.roll)
        return sub(ball, rot(F0, phi)), phi, True
    s = (p - g.duty) / (1 - g.duty)
    off = sub((B0[0], zb), rot(F0, -toe))
    land = sub((B0[0], zf), F0)
    e = smooth(s)
    y = off[0] + (land[0] - off[0]) * e + g.lift * math.sin(math.pi * s ** g.peak)
    z = off[1] + (land[1] - off[1]) * e
    phi = -toe * (1 - smooth(s / 0.7))
    return (y, z), phi, False


def hip_height(g, p):
    h = H0[0] + g.base - g.bob * math.cos(4 * math.pi * (p - g.duty / 2))
    for q in (p, p + 0.5):
        a, _, planted = foot(g, q)
        if planted:
            dz = a[1] - H0[1]
            r = LMAX * g.reach
            h = min(h, a[0] + math.sqrt(r * r - dz * dz))
    return h


def cross(a, b):
    return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])


def norm3(a):
    n = math.sqrt(sum(x * x for x in a))
    return tuple(x / n for x in a)


def axis_angle(ax, t):
    x, y, z = ax
    c, s = math.cos(t), math.sin(t)
    cc = 1 - c
    return [
        [c + x * x * cc, x * y * cc - z * s, x * z * cc + y * s],
        [y * x * cc + z * s, c + y * y * cc, y * z * cc - x * s],
        [z * x * cc - y * s, z * y * cc + x * s, c + z * z * cc],
    ]


def euler_yxz(m):
    """(yaw, pitch, roll) in degrees of a rotation matrix, in the SPEC 9.4 convention."""
    x = math.asin(max(-1.0, min(1.0, -m[1][2])))
    y = math.atan2(m[0][2], m[2][2])
    z = math.atan2(m[1][0], m[1][1])
    return (math.degrees(y), math.degrees(x), -math.degrees(z))


def elbow(side, flex):
    """A forearm key bending the elbow `flex` degrees about its own hinge."""
    up, lo = UP, LO
    if side == "r":
        up, lo = (-UP[0], UP[1], UP[2]), (-LO[0], LO[1], LO[2])
    return euler_yxz(axis_angle(norm3(cross(up, lo)), math.radians(flex)))


def num(x, d):
    s = f"{x:.{d}f}"
    return s.lstrip("-") if all(c in "0." for c in s.lstrip("-")) else s


def put(tracks, bone, pos, t, v):
    for tr in tracks:
        if tr[0] == bone and tr[1] == pos:
            tr[2].append((t, v))
            return
    tracks.append((bone, pos, [(t, v)]))


def write(name, comment, length, tracks):
    out = "".join(f"// {c}\n" for c in comment)
    out += f'Anim(\n    skeleton: "woman",\n    length: {length},\n    looped: true,\n    interp: Linear,\n    tracks: [\n'
    for bone, pos, keys in tracks:
        kind, d = ("pos", 4) if pos else ("rot", 2)
        out += f'        (bone: "{bone}", {kind}: [\n'
        for i in range(0, len(keys), 4):
            cells = [f"({t}, ({num(v[0], d)}, {num(v[1], d)}, {num(v[2], d)}))" for t, v in keys[i:i + 4]]
            out += "            " + ", ".join(cells) + ",\n"
        out += "        ]),\n"
    out += "    ],\n)\n"
    with open(OUT + name + ".ron", "w") as f:
        f.write(out)


def cycle(name, comment, g, step):
    tracks = []
    ticks = list(range(0, g.length + 1, step))
    if ticks[-1] != g.length:
        ticks.append(g.length)
    for t in ticks:
        p = (t % g.length) / g.length
        hy = hip_height(g, p)
        hip = (hy, H0[1])
        put(tracks, "pelvis", True, t, (0.0, hy - H0[0], 0.0))
        put(tracks, "spine_01", False, t, (0.0, -g.lean, 0.0))
        c = math.cos(2 * math.pi * p)
        put(tracks, "spine_03", False, t, (g.twist * c, 0.0, 0.0))
        put(tracks, "head", False, t, (-g.twist * c, g.lean * 0.6, 0.0))
        # The right foot lands at time 0.
        for side, ph in (("r", p), ("l", p + 0.5)):
            a, phi, _ = foot(g, ph)
            th, ca = ik(hip, a)
            put(tracks, f"thigh_{side}", False, t, (0.0, math.degrees(th), 0.0))
            put(tracks, f"calf_{side}", False, t, (0.0, math.degrees(ca - th), 0.0))
            put(tracks, f"foot_{side}", False, t, (0.0, math.degrees(phi - ca), 0.0))
        # Arms swing against the legs: the right arm is back when the right foot lands.
        for side, sgn in (("r", -1.0), ("l", 1.0)):
            swing = g.arm * sgn * c
            roll = g.lower if side == "r" else -g.lower
            put(tracks, f"upperarm_{side}", False, t, (0.0, swing, roll))
            flex = g.elbow + g.elbow_swing * max(swing, 0.0) / g.arm
            put(tracks, f"lowerarm_{side}", False, t, elbow(side, flex))
    write(name, comment, g.length, tracks)


def idle():
    length = 180
    tracks = []
    for t in range(0, length + 1, 15):
        ph = 2 * math.pi * t / length
        b = 0.5 - 0.5 * math.cos(ph)  # breath: 0 out, 1 in
        sway = math.sin(ph)
        put(tracks, "spine_02", False, t, (0.0, 1.2 * b, 0.0))
        put(tracks, "spine_03", False, t, (0.0, 0.8 * b, 0.0))
        put(tracks, "head", False, t, (1.0 * sway, -1.5 * b, 0.0))
        put(tracks, "clavicle_r", False, t, (0.0, 0.0, 1.5 * b))
        put(tracks, "clavicle_l", False, t, (0.0, 0.0, -1.5 * b))
        put(tracks, "upperarm_r", False, t, (0.0, 1.5 * sway, 33.0 - b))
        put(tracks, "lowerarm_r", False, t, elbow("r", -12.0 + 2.0 * b))
        put(tracks, "upperarm_l", False, t, (0.0, 1.5 * sway, -33.0 + b))
        put(tracks, "lowerarm_l", False, t, elbow("l", -12.0 + 2.0 * b))
    write("idle", [
        "Standing still: arms down at her sides and a slow breath (3 s) that lifts",
        "the chest and shoulders, with a slight sway of the arms and head. The",
        "hips and feet stay at rest. Written by games/demo/anims/gen_anims.py.",
    ], length, tracks)


WALK = Gait(length=48, v=1.6, duty=0.6, center=-0.06, roll=0.35, toe=28.0, lift=0.10, peak=1.0,
            base=-0.008, bob=0.0, reach=0.998, arm=14.0, lower=33.0, elbow=-8.0, elbow_swing=12.0,
            lean=2.0, twist=4.0)
RUN = Gait(length=40, v=3.5, duty=0.28, center=-0.07, roll=0.5, toe=35.0, lift=0.24, peak=0.7,
           base=-0.045, bob=0.02, reach=0.997, arm=32.0, lower=28.0, elbow=30.0, elbow_swing=15.0,
           lean=8.0, twist=6.0)
SPRINT = Gait(length=34, v=6.0, duty=0.21, center=-0.08, roll=0.55, toe=40.0, lift=0.34, peak=0.6,
              base=-0.055, bob=0.025, reach=0.997, arm=42.0, lower=24.0, elbow=50.0, elbow_swing=10.0,
              lean=15.0, twist=7.0)

if __name__ == "__main__":
    idle()
    cycle("walk", [
        "A walk cycle at 1.6 m/s: 48 ticks, two steps. The ball of a planted foot",
        "moves back at 1.6 m/s, so it holds still on the ground; the heel lifts",
        "before toe-off and the arms swing against the legs. Written by",
        "games/demo/anims/gen_anims.py.",
    ], WALK, 2)
    cycle("run", [
        "A run cycle at 3.5 m/s: 40 ticks, two strides with a flight phase between.",
        "The planted foot moves back at 3.5 m/s; elbows bent, arms swinging against",
        "the legs, a slight forward lean. Written by games/demo/anims/gen_anims.py.",
    ], RUN, 1)
    cycle("sprint", [
        "A sprint cycle at 6.0 m/s: 34 ticks, short ground contact, a high heel",
        "kick and a strong forward lean. The planted foot moves back at 6.0 m/s.",
        "Written by games/demo/anims/gen_anims.py.",
    ], SPRINT, 1)
