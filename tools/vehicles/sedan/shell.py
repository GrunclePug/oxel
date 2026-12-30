"""Outer skins. All adjacent panels meet on the same sampled edges."""

import itertools
from math import cos, exp, pi, sin, sqrt

from shop import (
    alloy,
    amber,
    black,
    box,
    bright,
    curve,
    dark,
    glass,
    joint,
    lamp,
    oval,
    paint,
    path,
    red,
    sheet,
    span,
    steel,
    stop,
    trim,
)

rear, front = -2.05, 1.93
left, right = -1.78, 1.03
belt = [
    (-2.05, 0.927),
    (-1.78, 0.934),
    (-1.25, 0.922),
    (-0.42, 0.887),
    (0.48, 0.856),
    (1.03, 0.849),
    (1.35, 0.837),
    (1.72, 0.784),
    (1.93, 0.73),
]
top = [
    (left, 0.934),
    (-1.54, 1.079),
    (-1.13, 1.322),
    (-0.92, 1.378),
    (-0.57, 1.411),
    (-0.24, 1.413),
    (0.045, 1.381),
    (0.21, 1.323),
    (0.68, 1.059),
    (right, 0.849),
]


def waist(s):
    return curve(belt, s)


def base(s):
    return 0.178 + 0.046 * max(0, abs(s) - 0.95) + 0.034 * max(0, -s - 1.65)


def width(s, h):
    b = waist(s)
    # The highlight below the belt continues through both doors. The sill
    # rolls inward behind the hem. Both wheel openings carry a small flare.
    z = (h - base(s)) / (b - base(s))
    side = curve(
        [
            (0, 0.818),
            (0.049, 0.858),
            (0.15, 0.866),
            (0.24, 0.861),
            (0.46, 0.872),
            (0.72, 0.887),
            (0.84, 0.884),
            (0.875, 0.889),
            (0.93, 0.876),
            (1, 0.824),
        ],
        z,
    )
    d = ((abs(s) - 1.35) ** 2 + (h - 0.323) ** 2) ** 0.5
    return (
        side
        + (
            0.016 * exp(-(((z - 0.215 + s * 0.042) / 0.035) ** 2))
            - 0.018 * exp(-(((z - 0.30 + s * 0.042) / 0.105) ** 2))
        )
        * max(0, 1 - (s / 1.05) ** 8)
        + 0.015 * exp(-(((d - 0.408) / 0.07) ** 2))
        - 0.042 * max(0, abs(s) - 1.53) ** 1.5
    )


def side(k, s, h, extra=0):
    return k * (width(s, h) + extra), s, h


def moulding(k, start, end):
    # Lay a constant-height strip on the door. Return the rolled edge
    # into the skin, even where the sill curves in under the crease.
    def raised(s, h, lift):
        d = 0.0005
        along = (width(s + d, h) - width(s - d, h)) / (2 * d)
        up = (width(s, h + d) - width(s, h - d)) / (2 * d)
        step = lift / sqrt(1 + along**2 + up**2)
        return k * (width(s, h) + step), s - along * step, h - up * step

    rows = []
    shoulder = [0, 0.002, 0.005, 0.01, 0.016]
    stations = (
        [start + d for d in shoulder]
        + span(start + 0.023, end - 0.023, 32)
        + [end - d for d in reversed(shoulder)]
    )
    for s in stations:
        edge = min(s - start, end - s)
        radius = 0.017
        half = 0.039 - radius + sqrt(radius**2 - max(0, radius - edge) ** 2)
        row = []
        for t in [
            -1,
            -0.96,
            -0.89,
            -0.78,
            -0.55,
            -0.3,
            0,
            0.3,
            0.55,
            0.78,
            0.89,
            0.96,
            1,
        ]:
            bevel = min(1, edge / 0.009, (1 - abs(t)) * half / 0.009)
            lift = 0.011 - 0.014 * (1 - bevel) ** 3
            row.append(raised(s, 0.408 + half * t, lift))
        rows.append(row)
    sheet("Door moulding", dark, rows, (k, 0, 0))


def edge(s):
    d = abs(abs(s) - 1.35)
    if d >= 0.376:
        return base(s)
    return 0.323 + sqrt(max(0, 0.376**2 - d * d))


def panels(k):
    cuts = [
        rear,
        -1.78,
        -1.35 - 0.376,
        -1.35 + 0.376,
        -0.27,
        0.83,
        1.35 - 0.376,
        1.35 + 0.376,
        front,
    ]
    for a, b in itertools.pairwise(cuts):
        arch = abs(b - a - 0.752) < 1e-5
        lines = [a, b] if b - a < 0.08 else span(a, b, round((b - a) * 16))
        if arch:
            lines = [(a + b) / 2 - 0.376 * cos(t) for t in span(0, pi, 48)]
        rows = []
        for s in lines:
            lo = (
                0.323
                if arch and s in (lines[0], lines[-1])
                else edge(s)
                if arch
                else base(s)
            )
            heights = [
                base(s) + (waist(s) - base(s)) * z
                for z in [
                    0,
                    0.022,
                    0.049,
                    0.105,
                    0.15,
                    0.18,
                    0.20,
                    0.22,
                    0.24,
                    0.26,
                    0.28,
                    0.31,
                    0.36,
                    0.46,
                    0.6,
                    0.72,
                    0.81,
                    0.84,
                    0.875,
                    0.896,
                    0.93,
                    0.966,
                    0.988,
                    1,
                ]
            ]
            if arch:
                # Gather the rows smoothly round the lip without collapsing quads.
                end = waist(s)
                heights = [
                    h + (lo - base(s)) * ((end - h) / (end - base(s))) for h in heights
                ]
            rows.append([side(k, s, h) for h in heights])
        sheet("Flank", paint, rows, (k, 0, 0))
        if arch:
            opening = (
                [(a, base(a))]
                + [
                    (s, 0.323 + sqrt(max(0, 0.376**2 - (s - (a + b) / 2) ** 2)))
                    for s in lines
                ]
                + [(b, base(b))]
            )
            lip = [side(k, s, h) for s, h in opening]
            path("Rolled wheel lip", paint, lip, 0.009)
            sheet(
                "Wheel tub",
                black,
                [[p, (k * 0.615, p[1], p[2])] for p in lip],
                (0, 0, -1),
            )
            sheet(
                "Arch liner",
                black,
                [[(k * 0.614, s, h), (k * 0.614, s, 0.18)] for s, h in opening],
                (k, 0, 0),
            )
    for foot, head in [(-1.00, -1.235), (-0.24, -0.297), (0.856, 0.855)]:
        pts = []
        for z in span(0, 1, 46):
            s = foot + (head - foot) * z
            if head < -1:
                s = -0.957 - 0.278 * z**3
            h = base(s) + z * (waist(s) - base(s))
            if h >= edge(s) - 0.002:
                pts.append(side(k, s, h, 0.001))
        path("Shut line", black, pts, 0.0026)
    for s in [-0.873, -0.112]:
        h = waist(s) - 0.119
        oval("Handle pocket", trim, side(k, s, h), (0.009, 0.093, 0.021))
        path(
            "Pull",
            paint,
            [
                side(k, s + t, h - 0.04 * t, 0.008 + 0.02 * (1 - (t / 0.086) ** 2))
                for t in span(-0.086, 0.086, 14)
            ],
            0.013,
        )
        path(
            "Pull edge",
            bright,
            [
                side(
                    k,
                    s + t,
                    h + 0.006 - 0.04 * t,
                    0.021 + 0.018 * (1 - (t / 0.086) ** 2),
                )
                for t in span(-0.067, 0.067, 8)
            ],
            0.0026,
        )
    if k < 0:
        path(
            "Filler door",
            black,
            [
                side(k, -1.536 + 0.089 * cos(t), 0.777 + 0.077 * sin(t), 0.002)
                for t in span(0, 2 * pi, 36)
            ],
            0.0022,
            True,
        )
    moulding(k, -0.918, -0.268)
    moulding(k, -0.245, 0.816)
    for h in [0.217, 0.248]:
        path(
            "Rocker return",
            dark if h < 0.23 else paint,
            [side(k, s, h, 0.002) for s in span(-0.963, 0.963, 36)],
            0.005,
        )


def end(k, u, h):
    s = front if k > 0 else rear
    z = (h - base(s)) / (waist(s) - base(s))
    radius = 0.30 * (1 - 0.28 * u * u - 0.72 * abs(u) ** 7)
    roll = curve(
        [
            (0, -0.083),
            (0.08, -0.034),
            (0.25, -0.009),
            (0.38, 0),
            (0.53, -0.021),
            (0.66, -0.032),
            (0.81, -0.026),
            (0.94, -0.039),
            (1, -0.066),
        ],
        z,
    )
    return (
        width(s, h) * u * (1 + 0.10 * (1 - u**10)),
        s + k * (radius + roll * (1 - u * u)),
        h,
    )


def crown(s, u):
    return 0.044 * (1 - u * u) + 0.012 * exp(-(((abs(u) - 0.736) / 0.085) ** 2)) * min(
        1, max(0, s - 1) * 2
    )


def deck(s, u):
    h = waist(s)
    flare = max(0, 1 - min(abs(s - front), abs(s - rear)) / 0.19)
    return width(s, h) * u * (1 + 0.10 * (1 - u**10) * flare), s, h + crown(s, u)


def caps(k):
    s = front if k > 0 else rear
    h = waist(s)
    us = span(-1, 1, 72)
    rows = []
    for t in span(0, 1, 34):
        rows.append(
            [
                end(k, u, base(s) + (h - base(s)) * t + 0.036 * t**5 * (1 - u * u))
                for u in us
            ]
        )
    sheet("Valance", paint, rows, (0, k, 0))
    for t in [0.14, 0.32, 0.55, 0.8, 1.0]:
        rows.append(
            [
                tuple(x + (y - x) * t for x, y in zip(a, deck(s, u)))
                for a, u in zip(rows[34], us)
            ]
        )
        for j, p in enumerate(rows[-1]):
            x, y, z = p
            rows[-1][j] = (x, y, z + 0.027 * sin(t * pi) * (1 - us[j] ** 2))
    sheet("Rolled edge", paint, rows[34:], (0, 0, 1))
    lines = span(s, right if k > 0 else left, 24)
    sheet(
        "Hood" if k > 0 else "Boot",
        paint,
        [[deck(y, u) for u in us] for y in lines],
        (0, 0, 1),
    )
    for sign in [-1, 1]:
        path(
            "Opening",
            black,
            [deck(y, sign * (0.83 + 0.11 * i / 24)) for i, y in enumerate(lines)],
            0.0027,
        )

    def face(u, z, off=0.004):
        x, y, h = end(k, u, z)
        return (x, y + k * off, h)

    def panel(name, mat, lo, hi, bottom, height, off=0.004):
        sheet(
            name,
            mat,
            [
                [face(u, bottom(u) + height(u) * t, off) for u in span(lo, hi, 32)]
                for t in span(0, 1, 6)
            ],
            (0, k, 0),
        )

    if k > 0:
        # Shadow below the folded edge of the bonnet.
        def reveal(u):
            return 0.645 + 0.021 * (u / 0.406) ** 2

        panel(
            "Hood reveal",
            trim,
            -0.413,
            0.413,
            reveal,
            lambda u: 0.035 - 0.014 * (u / 0.413) ** 2,
            0.005,
        )
        path(
            "Hood hem",
            bright,
            [face(u, reveal(u) + 0.004, 0.011) for u in span(-0.419, 0.419, 38)],
            0.0048,
        )
        path(
            "Lower lip",
            dark,
            [
                face(u, 0.261 + 0.038 * (u / 0.64) ** 6, 0.009)
                for u in span(-0.65, 0.65, 42)
            ],
            0.009,
        )

        def low(u):
            return 0.281 + 0.034 * (u / 0.654) ** 6

        def deep(u):
            return 0.148 - 0.097 * (u / 0.654) ** 8

        panel("Air inlet", black, -0.654, 0.654, low, deep)
        for h in [0.302, 0.331, 0.36, 0.389, 0.417]:
            far = 0.58 if h < 0.38 else 0.48
            path(
                "Air guide",
                steel,
                [face(u, h, 0.01) for u in span(-far, far, 28)],
                0.0045,
            )
        for j in [-1, 1]:
            panel(
                "Corner duct",
                trim,
                j * 0.72,
                j * 0.93,
                lambda u: 0.286 + 0.036 * ((abs(u) - 0.799) / 0.132) ** 2,
                lambda u: 0.128 - 0.062 * ((abs(u) - 0.799) / 0.132) ** 2,
                0.006,
            )
            path(
                "Duct brow",
                paint,
                [
                    face(j * u, 0.42 - 0.025 * ((u - 0.799) / 0.132) ** 2, 0.017)
                    for u in span(0.71, 0.94, 20)
                ],
                0.012,
            )
            path(
                "Fog blade",
                lamp,
                [
                    face(j * u, 0.36 + 0.076 * (u - 0.72), 0.013)
                    for u in span(0.758, 0.91, 13)
                ],
                0.012,
            )
    else:
        panel(
            "Lower skirt",
            dark,
            -0.94,
            0.94,
            lambda u: base(s),
            lambda u: 0.105 - 0.062 * u * u,
        )
        path(
            "Deck reveal",
            black,
            [face(u, 0.578 + 0.028 * u * u, 0.003) for u in span(-0.591, 0.591, 44)],
            0.0035,
        )
        path(
            "Boot trim",
            bright,
            [face(u, 0.774 + 0.02 * u * u, 0.012) for u in span(-0.51, 0.51, 32)],
            0.009,
        )
        box(
            "Registration recess",
            trim,
            (0, -2.333, 0.667),
            (0.534, 0.035, 0.136),
            0.014,
        )
        box("Plate", alloy, (0, -2.353, 0.667), (0.49, 0.009, 0.106), 0.005)
    for j in [-1, 1]:
        # Sleeved projectors and a continuous light guide curve round the corner.
        def height(u):
            return (
                0.544 + 0.114 * max(0, abs(u) - 0.42) ** 1.7
                if k > 0
                else 0.681 + 0.061 * (abs(u) - 0.4)
            )

        def depth(u):
            return (
                0.072 + 0.08 * sin(pi * (max(0, abs(u) - 0.39) / 0.61) ** 0.77) ** 0.64
                if k > 0
                else 0.134 - 0.041 * ((abs(u) - 0.668) * 3.1) ** 4
            )

        panel(
            "Lens housing",
            trim if k > 0 else red,
            j * 0.39,
            j * 1.0,
            height,
            depth,
            0.009,
        )

        def tip(t, v, j=j):
            y = s - k * (0.22 if k > 0 else 0.257) * t
            z = (
                height(1.0)
                + (0.067 if k > 0 else 0.041) * t
                + depth(1.0) * (1 - 0.68 * t**1.7) * v
            )
            # Match the housing at the corner, then curve into the wing.
            return side(j, y + k * 0.009 * (1 - t), z, 0.008 * min(1, 8 * t))

        sheet(
            "Wing lens",
            trim if k > 0 else red,
            [[tip(t, v) for v in span(0, 1, 6)] for t in span(0, 1, 18)],
            (j, 0, 0),
        )
        path(
            "Side marker",
            amber if k > 0 else stop,
            [tip(t, 0.34) for t in span(0, 0.76, 14)],
            0.006,
        )
        if k < 0:
            path(
                "Boot seam",
                black,
                [
                    face(j * (0.591 + 0.083 * t), 0.588 + 0.315 * t, 0.008)
                    for t in span(0, 1, 20)
                ],
                0.003,
            )

        for t in [0.12, 0.86]:
            line = [
                face(j * u, height(u) + depth(u) * t, 0.014)
                for u in span(0.426, 1.0, 38)
            ]
            path(
                "Light guide",
                (lamp if t < 0.5 else bright) if k > 0 else stop,
                line,
                0.008 if k > 0 else 0.012,
            )
        if k > 0:
            for u, r in [(0.568, 0.043), (0.707, 0.038)]:
                x, y, z = face(j * u, height(u) + depth(u) * 0.51, 0.024)
                oval("Projector", steel, (x, y, z), (r, 0.024, r))
                oval("Optic", lamp, (x, y + 0.014, z), (r * 0.68, 0.016, r * 0.68))
                path(
                    "Bezel",
                    bright,
                    [
                        (
                            x + r * cos(t),
                            y + 0.009 - j * 0.32 * r * cos(t),
                            z + r * sin(t),
                        )
                        for t in span(0, 2 * pi, 30)
                    ],
                    0.004,
                    True,
                )
            path(
                "Indicator",
                amber,
                [face(j * u, height(u) + 0.043, 0.023) for u in span(0.838, 0.942, 15)],
                0.011,
            )
        else:
            path(
                "Reverse lens",
                alloy,
                [face(j * u, height(u) + 0.062, 0.016) for u in span(0.439, 0.595, 12)],
                0.014,
            )
            path(
                "Reflector",
                red,
                [face(j * u, 0.405 + 0.035 * u, 0.007) for u in span(0.727, 0.931, 14)],
                0.013,
            )


def roof(s):
    return curve(top, s)


def flank(k, s, t, off=0):
    h = waist(s)
    rise = roof(s) - h
    return k * (width(s, h) - rise * t * (0.30 + 0.061 * t) + off), s, h + t * rise


def canopy(s, u):
    x, _, h = flank(1, s, 1)
    return u * x, s, h + crown(s, u)


def cabin():
    # Front and rear screens, cant rails and centre roof panel.
    for a, b, mat in [
        (left, -1.672, paint),
        (-1.672, -0.982, glass),
        (-0.982, 0.156, paint),
        (0.156, 0.944, glass),
        (0.944, right, paint),
    ]:
        for u, v in [(-1, -0.913), (-0.913, 0.913), (0.913, 1)]:
            sheet(
                "Greenhouse",
                mat if v == 0.913 else paint,
                [
                    [canopy(s, t) for t in span(u, v, 24 if v == 0.913 else 3)]
                    for s in span(a, b, max(3, round(21 * (b - a))))
                ],
                (0, 0, 1),
            )
        if mat == glass:
            for s in (a, b):
                path(
                    "Screen seal",
                    black,
                    [canopy(s, t) for t in span(-0.913, 0.913, 40)],
                    0.011,
                )
            for u in [-0.913, 0.913]:
                path(
                    "Screen seal",
                    black,
                    [canopy(s, u) for s in span(a, b, max(3, round(21 * (b - a))))],
                    0.01,
                )
    for k in [-1, 1]:
        for a, b, mat in [
            (left, -1.421, paint),
            (-1.421, -1.14, glass),
            (-1.14, -1.104, black),
            (-1.104, -0.363, glass),
            (-0.363, -0.246, black),
            (-0.246, 0.81, glass),
            (0.81, right, paint),
        ]:

            def limits(s):
                f = max(0, (-s - 1.13) / 0.291) ** 2
                g = max(0, (s - 0.64) / 0.17) ** 2
                return 0.033 + 0.17 * f + 0.025 * g, 0.92 - 0.39 * f - 0.20 * g

            lines = span(a, b, max(2, round((b - a) * 25)))
            for i in range(3):

                def sample(s, t, mat=mat, k=k, i=i):
                    lo, hi = limits(s) if mat != paint else (0.033, 0.92)
                    cuts = [0, lo, hi, 1]
                    return flank(k, s, cuts[i] + (cuts[i + 1] - cuts[i]) * t)

                sheet(
                    "Window" if i == 1 else "Cant rail",
                    mat if i == 1 else paint,
                    [
                        [sample(s, t) for t in span(0, 1, 5 if i == 1 else 2)]
                        for s in lines
                    ],
                    (k, 0, 0),
                )
            if mat != paint:
                for row in [0, 1]:
                    edge_pts = [flank(k, s, limits(s)[row]) for s in lines]
                    path("Weatherstrip", black, edge_pts, 0.012)
                    path(
                        "Surround",
                        bright,
                        [flank(k, s, limits(s)[row], 0.01) for s in lines],
                        0.0048,
                    )
                for s in [a, b]:
                    path(
                        "Pillar edge",
                        black,
                        [flank(k, s, t) for t in span(*limits(s), 10)],
                        0.009,
                    )
        path(
            "Division",
            black,
            [flank(k, -0.297, t, 0.003) for t in span(0, 1, 15)],
            0.003,
        )
        path(
            "Roof drainage",
            trim,
            [canopy(s, 0.963 * k) for s in span(-1.01, 0.23, 32)],
            0.006,
        )
        path(
            "Mirror stalk",
            trim,
            [flank(k, 0.695, 0.165), (0.923 * k, 0.634, 0.936)],
            0.03,
        )
        oval("Mirror", paint, (0.954 * k, 0.62, 0.952), (0.119, 0.082, 0.064))
        oval("Mirror surround", trim, (0.958 * k, 0.571, 0.948), (0.112, 0.041, 0.056))
        oval("Mirror face", bright, (0.961 * k, 0.549, 0.951), (0.091, 0.027, 0.046))
        path(
            "Repeater",
            lamp,
            [
                (k * (0.937 + 0.117 * t), 0.699 - 0.043 * t * t, 0.947)
                for t in span(0, 1, 10)
            ],
            0.005,
        )
    for i in range(2):
        path(
            "Wiper",
            black,
            [
                canopy(0.867 - 0.055 * t, t * 0.83 - 0.856 + 0.88 * i)
                for t in span(0, 1, 24)
            ],
            0.007,
        )
    for s in span(-1.57, -1.07, 10):
        path(
            "Demister",
            steel,
            [canopy(s, t) for t in span(-0.84, 0.84, 18)],
            0.0008,
            False,
            4,
        )


def exterior():
    for k in [-1, 1]:
        panels(k)
        caps(k)
    cabin()
    box("Floor pan", black, (0, -0.03, 0.192), (1.27, 4.09, 0.071), 0.035)
    box("Foot well", dark, (0, -0.02, 0.231), (1.66, 1.99, 0.089), 0.032)
    box("Power unit", black, (0, 1.45, 0.399), (1.25, 1.24, 0.42), 0.067)
    box("Luggage well", dark, (0, -1.693, 0.499), (1.24, 1.12, 0.514), 0.05)
    box("Silencer", steel, (-0.433, -2.012, 0.235), (0.26, 0.353, 0.138), 0.062)
    path(
        "Hanger",
        steel,
        [(-0.531, -2.143, 0.23), (-0.572, -2.194, 0.237), (-0.572, -2.194, 0.294)],
        0.011,
    )
    box("Isolator", black, (-0.572, -2.194, 0.289), (0.052, 0.045, 0.091), 0.013)
    path(
        "Tailpipe",
        steel,
        [
            (-0.23, -1.58, 0.175),
            (-0.46, -1.95, 0.219),
            (-0.46, -2.165, 0.254),
            (-0.46, -2.336, 0.26),
        ],
        0.039,
        sides=24,
    )
    oval("Outlet", black, (-0.46, -2.342, 0.26), (0.034, 0.007, 0.034))


def lights():
    for k, name in [(-1, "right"), (1, "left")]:
        for end_sign, u, h, kind in [
            (1, 0.568, 0.615, "head"),
            (-1, 0.71, 0.755, "brake"),
        ]:
            x, s, z = end(end_sign, k * u, h)
            joint(f"{kind}_{name}", (x, s + 0.065 * end_sign, z), source=kind)
