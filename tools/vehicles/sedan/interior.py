"""The cabin, its working joints and the attachment points for the driver."""

from math import cos, sin, tau

from shell import canopy, flank
from shop import (
    alloy,
    black,
    box,
    bright,
    cloth,
    dark,
    disc,
    finish,
    hide,
    joint,
    linen,
    oval,
    path,
    red,
    span,
    steel,
    stop,
    trim,
)

driver = 0.375
wheel = (driver, 0.391, 0.84)
hips = (driver, -0.097, 0.502)
aqua = finish("Dial light", (0.23, 0.54, 0.62), 0.15, 0.29)
ivory = finish("Ink", (0.64, 0.68, 0.62), 0.14, 0.44)


def seats():
    for row, s in enumerate([-0.095, -0.96]):
        bench = bool(row)
        for x in [-0.448, 0, 0.448] if bench else [-driver, driver]:
            w = 0.432 if bench else 0.488
            box("Cushion", hide, (x, s + 0.125, 0.377), (w, 0.506, 0.146), 0.061, -0.09)
            box(
                "Inset",
                cloth,
                (x, s + 0.151, 0.429),
                (w - 0.13, 0.413, 0.057),
                0.026,
                -0.09,
            )
            box("Squab", hide, (x, s - 0.148, 0.719), (w, 0.153, 0.586), 0.074, 0.209)
            box(
                "Facing",
                cloth,
                (x, s - 0.083, 0.727),
                (w - 0.14, 0.069, 0.499),
                0.032,
                0.209,
            )
            for k in [-1, 1]:
                box(
                    "Side bolster",
                    hide,
                    (x + k * (w * 0.5 - 0.058), s - 0.081, 0.705),
                    (0.109, 0.122, 0.51),
                    0.053,
                    0.209,
                )
                box(
                    "Thigh rest",
                    hide,
                    (x + k * (w * 0.5 - 0.054), s + 0.116, 0.416),
                    (0.106, 0.449, 0.113),
                    0.051,
                    -0.083,
                )
                path(
                    "Headrest post",
                    steel,
                    [
                        (x + 0.064 * k, s - 0.202, 0.957),
                        (x + 0.064 * k, s - 0.23, 1.114),
                    ],
                    0.006,
                )
                path(
                    "Piping",
                    dark,
                    [
                        (
                            x + k * (w * 0.5 - 0.092),
                            s - 0.02 - 0.1 * t,
                            0.498 + 0.452 * t,
                        )
                        for t in span(0, 1, 12)
                    ],
                    0.0028,
                )
            for z in [0.64, 0.731, 0.822]:
                path(
                    "Seam",
                    hide,
                    [
                        (x + k * (w / 2 - 0.078), s - 0.048 - (z - 0.727) * 0.212, z)
                        for k in [-1, 1]
                    ],
                    0.002,
                )
            box(
                "Head restraint",
                hide,
                (x, s - 0.217, 1.072 if bench else 1.129),
                (0.245, 0.144, 0.166 if bench else 0.211),
                0.063,
                0.099,
            )
            box(
                "Buckle",
                black,
                (x - 0.19, s + 0.069, 0.469),
                (0.052, 0.067, 0.1),
                0.012,
            )
            box(
                "Release",
                red,
                (x - 0.19, s + 0.067, 0.518),
                (0.036, 0.052, 0.01),
                0.004,
            )
    for k in [-1, 1]:
        for s in [0.268, -0.677]:
            box("Door card", dark, (0.798 * k, s, 0.55), (0.070, 0.947, 0.555), 0.033)
            box("Pad", hide, (0.766 * k, s, 0.644), (0.051, 0.786, 0.216), 0.025)
            box("Armrest", black, (0.731 * k, s, 0.552), (0.101, 0.56, 0.061), 0.028)
            box(
                "Latch",
                alloy,
                (0.733 * k, s + 0.158, 0.728),
                (0.027, 0.139, 0.021),
                0.009,
            )
            for j in range(2):
                box(
                    "Window lift",
                    trim,
                    (0.715 * k, s + 0.122 - 0.046 * j, 0.586),
                    (0.029, 0.039, 0.017),
                    0.005,
                )
        path(
            "Pillar trim",
            black,
            [flank(k, -0.306, t, -0.055) for t in span(0, 0.95, 12)],
            0.046,
        )
        path(
            "Belt",
            black,
            [(k * 0.705, -0.307, 1.173), (k * 0.628, -0.258, 0.384)],
            0.015,
        )
        path("Grab rail", linen, [(k * 0.6, s, 1.34) for s in [-0.88, -0.65]], 0.012)
        path(
            "Front pillar",
            dark,
            [canopy(s, 0.95 * k) for s in span(0.154, 0.939, 26)],
            0.028,
        )
        box(
            "Visor",
            linen,
            (k * 0.333, 0.145, 1.328),
            (0.44, 0.145, 0.042),
            0.017,
            -0.155,
        )
    box("Rear shelf", dark, (0, -1.496, 0.877), (1.39, 0.534, 0.054), 0.022)
    box("Stop housing", black, (0, -1.035, 1.335), (0.332, 0.183, 0.078), 0.019)
    box("High stop lens", stop, (0, -1.127, 1.326), (0.29, 0.009, 0.026), 0.004)
    box("Inside mirror", trim, (0, 0.438, 1.213), (0.266, 0.044, 0.081), 0.021)
    box("Looking glass", bright, (0, 0.415, 1.212), (0.241, 0.006, 0.063), 0.003)
    path("Mirror mount", black, [(0, 0.448, 1.211), (0, 0.48, 1.25)], 0.016)


def number(x, h, value):
    # Seven-segment marks are legible from the seat without a font or a texture.
    segments = (
        "abcdef",
        "bc",
        "abged",
        "abgcd",
        "fgbc",
        "afgcd",
        "afgecd",
        "abc",
        "abcdefg",
        "abfgcd",
    )
    digits = str(value)
    for i, digit in enumerate(digits):
        a = x + (0.5 * (len(digits) - 1) - i) * 0.0055
        for letter, u, v in zip(
            "abcdefg", [0, -1, -1, 0, 1, 1, 0], [2, 1, -1, -2, -1, 1, 0]
        ):
            if letter in segments[int(digit)]:
                box(
                    "Numeral",
                    ivory,
                    (a + u * 0.0018, 0.468, h + v * 0.0018),
                    (0.0036, 0.0006, 0.0007) if not u else (0.0007, 0.0006, 0.0036),
                )


def needles():
    for name, i, full in [("tachometer", 1, 8000), ("speedometer", -1, 200)]:
        x = driver + i * 0.087
        pivot = (x, 0.461, 0.875)
        joint(name, pivot, scale_end=full, sweep=tau * 0.72)
        a = -0.11 * tau
        path(
            "Needle",
            red,
            [pivot, (x + 0.057 * cos(a), 0.461, 0.875 + 0.057 * sin(a))],
            0.0023,
        )


def fascia():
    box("Dash pad", dark, (0, 0.793, 0.776), (1.609, 0.477, 0.221), 0.094)
    box("Glove box", hide, (-0.418, 0.724, 0.592), (0.644, 0.275, 0.256), 0.054)
    box("Glove latch", steel, (-0.404, 0.58, 0.652), (0.117, 0.016, 0.027), 0.007)
    box("Knee bolster", dark, (0.418, 0.752, 0.605), (0.571, 0.28, 0.217), 0.044)
    for height, width, mat in [(0.731, 0.035, trim), (0.747, 0.008, alloy)]:
        box("Dash strip", mat, (0, 0.556, height), (1.494, 0.018, width), 0.006)
    for x in [-0.662, 0.665, -0.081, 0.081]:
        box("Vent surround", steel, (x, 0.562, 0.803), (0.142, 0.049, 0.079), 0.017)
        box("Vent", black, (x, 0.539, 0.803), (0.124, 0.017, 0.066), 0.008)
        for i in [-2, -1, 0, 1, 2]:
            box(
                "Louvre",
                dark,
                (x, 0.529, 0.803 + i * 0.012),
                (0.119, 0.012, 0.005),
                0.002,
            )
        box("Tab", alloy, (x, 0.521, 0.805), (0.034, 0.012, 0.01), 0.004)
    box("Cluster hood", black, (driver, 0.631, 0.883), (0.431, 0.246, 0.185), 0.085)
    for i in [-1, 1]:
        x = driver + i * 0.087
        disc("Clock", steel, (x, 0.506, 0.875), (0, -1, 0), 0.079, 0.054)
        disc("Face", black, (x, 0.476, 0.875), (0, -1, 0), 0.072, 0.008)
        divisions = 8 if i == 1 else 10
        for j in range(divisions * 4 + 1):
            a = tau * (-0.11 + 0.72 * j / (divisions * 4))
            r = 0.055 if j % 4 == 0 else 0.061
            path(
                "Tick",
                red if i == 1 and j > 26 else ivory,
                [(x + d * cos(a), 0.469, 0.875 + d * sin(a)) for d in (r, 0.067)],
                0.0012,
                False,
                4,
            )
            if j % 4 == 0:
                number(
                    x + 0.047 * cos(a),
                    0.875 + 0.047 * sin(a),
                    j // 4 if i == 1 else j * 5,
                )
        disc("Pin", alloy, (x, 0.456, 0.875), (0, -1, 0), 0.007, 0.008, 16)
    box("Central display", trim, (0, 0.59, 0.947), (0.283, 0.045, 0.154), 0.018, -0.09)
    box("Display glass", black, (0, 0.567, 0.947), (0.256, 0.009, 0.134), 0.004, -0.09)
    for i in range(7):
        box(
            "Audio meter",
            aqua,
            (0.096 - 0.019 * i, 0.558, 0.912),
            (0.01, 0.004, 0.009 + 0.004 * (i * 11 % 7)),
        )
    box("Display bar", steel, (0, 0.563, 0.984), (0.222, 0.003, 0.006))
    box("Centre stack", dark, (0, 0.592, 0.598), (0.315, 0.174, 0.275), 0.042, 0.16)
    for i in [-1, 0, 1]:
        disc(
            "Climate bezel", alloy, (0.092 * i, 0.495, 0.658), (0, -1, 0), 0.033, 0.026
        )
        disc("Dial", trim, (0.092 * i, 0.479, 0.658), (0, -1, 0), 0.029, 0.022)
        box("Mark", ivory, (0.092 * i, 0.467, 0.679), (0.003, 0.004, 0.01))
    for i in range(6):
        box(
            "Key", trim, (0.043 * (i - 2.5), 0.489, 0.592), (0.039, 0.025, 0.027), 0.005
        )
    box("Tunnel", dark, (0, 0.069, 0.381), (0.212, 1.052, 0.25), 0.044)
    box("Armrest", hide, (0, -0.217, 0.533), (0.193, 0.35, 0.104), 0.039)
    box("Gate", steel, (0, 0.304, 0.508), (0.147, 0.266, 0.018), 0.009)
    box("Slot", black, (0, 0.304, 0.518), (0.042, 0.193, 0.012), 0.006)
    path("Selector", alloy, [(0, 0.327, 0.512), (0, 0.307, 0.635)], 0.014)
    oval("Gear knob", hide, (0, 0.303, 0.627), (0.037, 0.051, 0.041))
    for k in [-1, 1]:
        disc("Cup", black, (0.046 * k, 0.049, 0.502), (0, 0, 1), 0.041, 0.014, 24)
        path(
            "Stalk",
            black,
            [(driver, 0.49, 0.8), (driver + 0.217 * k, 0.45, 0.892)],
            0.012,
        )
    path("Column", dark, [wheel, (driver, 0.64, 0.779)], 0.054)
    for k, p in enumerate(
        [(driver + 0.122, 0.707, 0.318), (driver - 0.109, 0.749, 0.312)]
    ):
        box("Pedal", black, p, (0.091 if k == 0 else 0.05, 0.028, 0.098), 0.012, -0.36)


def steering():
    x, s, h = wheel
    joint("steering_wheel", wheel, helm=[0, 0.342, -0.93969], lock_turns=2.57)

    def rim(t, r=0.177):
        return x + r * cos(t), s + 0.342 * r * sin(t), h + 0.93969 * r * sin(t)

    path("Steering rim", hide, [rim(t) for t in span(0, tau, 68)], 0.018, True, 10)
    disc("Airbag", dark, wheel, (0, -0.93969, 0.342), 0.081, 0.086)
    disc(
        "Horn pad", hide, (x, s - 0.035, h + 0.013), (0, -0.93969, 0.342), 0.073, 0.032
    )
    for k in [-1, 1]:
        box(
            "Spoke",
            trim,
            (x + 0.115 * k, s - 0.013, h - 0.018),
            (0.117, 0.045, 0.067),
            0.021,
            0.14 * k,
            "Y",
        )
        path(
            "Inlay",
            alloy,
            [
                (x + k * 0.159, s - 0.031, h - 0.053),
                (x + k * 0.067, s - 0.035, h - 0.036),
                (x + k * 0.027, s - 0.075, h - 0.155),
            ],
            0.007,
        )
        for i in range(3):
            box(
                "Thumb switch",
                dark,
                (x + k * (0.096 + 0.021 * i), s - 0.036, h - 0.009),
                (0.019, 0.011, 0.026),
                0.004,
            )
    box(
        "Lower spoke",
        trim,
        (x, s - 0.039, h - 0.11),
        (0.07, 0.039, 0.109),
        0.018,
        -0.35,
    )
    joint("seat_driver", hips)
    joint("grip_left", rim(0), on="steering_wheel")
    joint("grip_right", rim(tau / 2), on="steering_wheel")
    joint("pedal_left", (driver + 0.122, 0.707, 0.318))
    joint("pedal_right", (driver - 0.109, 0.749, 0.312))


def inside():
    seats()
    fascia()
    steering()
    needles()
