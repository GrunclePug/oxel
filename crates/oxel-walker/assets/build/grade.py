"""The colours of the clothes: Einar's, washed, and a little warmer."""
import numpy as np


def even(c):
    c = np.clip(c, 0, 1)
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def shown(c):
    c = np.clip(c, 0, 1)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - 0.055)


def hexed(code):
    return even(np.array([int(code[i:i + 2], 16) for i in (1, 3, 5)]) / 255)


# For each cloth the colour of its middle tone, how much of its own hue it keeps, and
# how much of the stains: 1 is as in the film.
WASH = [
    ("jacket_collar", "#9c7f55", 0.30, 0.60),
    ("jacket_belts", "#6b4327", 0.45, 0.60),
    ("jacket", "#7f5a38", 0.40, 0.55),
    ("pants_belt", "#4b3323", 0.50, 0.70),
    ("pants", "#5f5f4b", 0.10, 0.60),
    ("sweater", "#566277", 0.75, 0.85),
    ("hat", "#74382a", 0.15, 0.65),
    ("glove", "#5c5b55", 0.50, 0.60),
    ("boot_main", "#5e4230", 0.40, 0.65),
    ("boot_sole", "#2c2927", 0.60, 0.80),
]
LUMA = np.array([0.2126, 0.7152, 0.0722])


def grade(image, where):
    """`image` in sRGB. `where` has the texels of each part."""
    out = even(image)
    for name, own in where.items():
        wash = next((w for w in WASH if name.startswith(w[0])), None)
        if wash is None or not own.any():
            continue
        _, code, hue, stains = wash
        c = out[own]
        light = np.maximum(c @ LUMA, 1e-4)
        middle = np.exp(np.log(light).mean())
        want = hexed(code)
        tone = (light / middle) ** stains
        own_hue = c / light[:, None]
        new_hue = want / (want @ LUMA)
        mix = own_hue / np.maximum(own_hue.mean(0), 1e-4) * new_hue * hue + new_hue * (1 - hue)
        out[own] = mix * (want @ LUMA) * tone[:, None]
    return shown(out)
