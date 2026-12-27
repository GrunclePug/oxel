"""A section turned about the hub. The tread and rotor move with the wheel."""

from math import cos, sin, tau

from shop import (
    alloy,
    black,
    box,
    bright,
    dark,
    disc,
    joint,
    lathe,
    path,
    rubber,
    span,
    steel,
)


def wheels():
    for i in range(4):
        side = -1 if i % 2 == 0 else 1
        x = side * (0.777 if i < 2 else 0.78)
        s = 1.35 if i < 2 else -1.35
        hub = x, s, 0.3262
        axis = side, 0, 0

        def polar(depth, r, a, x=x, s=s, side=side):
            return (x + side * depth, s + r * cos(a), 0.3262 + r * sin(a))

        joint(f"rim{i}", hub, on=f"wheel{i}")
        profile = [
            (0, 0.3262),
            (0.036, 0.326),
            (0.04, 0.321),
            (0.045, 0.321),
            (0.048, 0.325),
            (0.074, 0.322),
            (0.088, 0.313),
            (0.096, 0.302),
            (0.1025, 0.278),
            (0.102, 0.249),
            (0.095, 0.221),
            (0.092, 0.205),
            (0.083, 0.198),
        ]
        lathe(
            "Carcass",
            rubber,
            hub,
            axis,
            [(-a, r) for a, r in profile[:0:-1]] + profile,
            80,
        )
        for r in [0.226, 0.282, 0.292]:
            lathe(
                "Sidewall bead",
                black,
                hub,
                axis,
                [(0.098, r - 0.002), (0.103, r), (0.098, r + 0.002)],
                72,
            )
        for a in span(0, tau, 54)[:-1]:
            for k in [-1, 1]:
                path(
                    "Sipe",
                    black,
                    [
                        polar(k * d, r, a + t)
                        for d, r, t in [
                            (0.047, 0.325, 0),
                            (0.079, 0.322, 0.023),
                            (0.093, 0.309, 0.03),
                        ]
                    ],
                    0.002,
                    False,
                    4,
                )
        lathe(
            "Rim",
            alloy,
            hub,
            axis,
            [
                (-0.09, 0.206),
                (0.095, 0.206),
                (0.102, 0.211),
                (0.105, 0.206),
                (0.103, 0.196),
                (0.093, 0.19),
                (-0.09, 0.19),
            ],
            72,
        )
        disc("Rotor", steel, (x + side * 0.032, s, 0.3262), axis, 0.154, 0.021, 56)
        disc("Hub", dark, (x + side * 0.056, s, 0.3262), axis, 0.078, 0.044)
        disc("Boss", alloy, (x + side * 0.082, s, 0.3262), axis, 0.061, 0.025)
        disc("Cap", steel, (x + side * 0.095, s, 0.3262), axis, 0.029, 0.006)
        for a in span(0, tau, 5)[:-1]:
            disc("Nut", black, polar(0.094, 0.044, a), axis, 0.011, 0.009, 12)
            disc("Bolt", bright, polar(0.099, 0.044, a), axis, 0.006, 0.01, 6)
            for k in [-1, 1]:
                b = a + tau / 10 + k * 0.128
                box(
                    "Paired spoke",
                    alloy,
                    polar(0.084, 0.121, b),
                    (0.027, 0.167, 0.029),
                    0.007,
                    b + k * 0.117,
                )
        joint(f"upright{i}", hub, on=f"hub{i}")
        box(
            "Caliper",
            steel,
            (x + side * 0.038, s - 0.131, 0.3262),
            (0.068, 0.059, 0.147),
            0.019,
        )
        path("Strut", black, [hub, (x - side * 0.116, s, 0.572)], 0.037)
