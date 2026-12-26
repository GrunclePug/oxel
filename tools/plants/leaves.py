"""Cuts single leaves out of the scans: `python leaves.py DOWNLOADS OUT [name...]`.

Each species gets one picture of colour with alpha and one of normals, a row of
cells of 640 by 768 with the foot of the leaf at the bottom and its tip at the top.
"""

import glob
import sys

import cv2
import numpy as np

W, H = 640, 768
FROM, OUT = sys.argv[1:3]


def load(name):
    c = cv2.imread(glob.glob(f"{FROM}/acg/{name}/*Color.jpg")[0])[..., ::-1].astype(np.float32) / 255
    n = cv2.imread(glob.glob(f"{FROM}/acg/{name}/*NormalGL.jpg")[0])[..., ::-1].astype(np.float32) / 127.5 - 1
    a = cv2.imread(glob.glob(f"{FROM}/acg/{name}/*Opacity.jpg")[0], 0)
    return c, n, (a > 127).astype(np.uint8)


def bleed(colour, mask):
    """Every pixel outside takes the colour of the nearest one inside."""
    _, near = cv2.distanceTransformWithLabels(1 - mask, cv2.DIST_L2, 5, labelType=cv2.DIST_LABEL_PIXEL)
    ys, xs = np.nonzero(mask)
    table = np.zeros(near.max() + 1, np.int64)
    table[near[ys, xs]] = np.arange(len(ys))
    k = table[near]
    return colour[ys[k], xs[k]]


def leaves(name, turn=0, thin=3):
    """The leaves of a set, each upright and filling a cell."""
    c, n, mask = load(name)
    if turn:
        c, mask = np.rot90(c, turn).copy(), np.rot90(mask, turn).copy()
        n = np.rot90(n, turn).copy()
        for _ in range(turn % 4):
            n[..., 0], n[..., 1] = -n[..., 1].copy(), n[..., 0].copy()
    count, label, stats, _ = cv2.connectedComponentsWithStats(mask)
    big = [k for k in range(1, count) if stats[k][4] > 0.35 * stats[1:, 4].max()]
    for k in sorted(big, key=lambda k: (stats[k][1] // 400, stats[k][0])):
        x, y, w, h = stats[k][:4]
        m = np.pad((label[y : y + h, x : x + w] == k).astype(np.uint8), 12)
        m = cv2.erode(m, np.ones((3, 3), np.uint8), iterations=thin)
        at = (slice(max(y - 12, 0), y + h + 12), slice(max(x - 12, 0), x + w + 12))
        cc, nn = c[at], n[at]
        m = m[: cc.shape[0], : cc.shape[1]]
        cc, nn = bleed(cc, m), bleed(nn, m)
        rows = np.nonzero(m.any(1))[0]
        tip = np.array([np.nonzero(m[rows[0]])[0].mean(), rows[0]])
        foot = np.array([np.nonzero(m[rows[-1]])[0].mean(), rows[-1]])
        yield cc, nn, m, foot, tip


def upright(cc, nn, m, foot, tip):
    """Turns and scales a leaf so that it stands in its cell, foot and tip at the edges."""
    along = tip - foot
    size = (H - 16) / np.linalg.norm(along)
    a = np.arctan2(along[0], -along[1])
    turn = size * np.array([[np.cos(a), np.sin(a)], [-np.sin(a), np.cos(a)]])
    shift = np.array([W / 2, H - 8]) - turn @ foot
    move = np.hstack([turn, shift[:, None]]).astype(np.float32)
    put = lambda x, b: cv2.warpAffine(x, move, (W, H), flags=cv2.INTER_AREA if size < 1 else cv2.INTER_LINEAR, borderMode=b)
    n = put(nn, cv2.BORDER_REPLICATE)
    n[..., 0], n[..., 1] = np.cos(a) * n[..., 0] - np.sin(a) * n[..., 1], np.sin(a) * n[..., 0] + np.cos(a) * n[..., 1]
    return put(cc, cv2.BORDER_REPLICATE), n, put(m.astype(np.float32), cv2.BORDER_CONSTANT)


def birch(cc, nn, m, foot, tip, seed):
    """A leaf of silver birch out of one of hornbeam, which has the same straight ribs.

    Triangle to diamond, widest at a third from the stalk, with a long point and
    teeth on its teeth. Each row of the scan is stretched to the breadth it has there."""
    rng = np.random.default_rng(seed)
    cc, nn, m = upright(cc, nn, m, foot, tip)
    wide = m.sum(1)
    rows = np.nonzero(wide > 0.12 * wide.max())[0]
    top, low = rows[0], rows[-1]
    fat = rng.uniform(0.9, 1.1)
    at = [0, 0.03, 0.08, 0.16, 0.27, 0.38, 0.52, 0.66, 0.78, 0.88, 0.95, 1]
    half = np.array([0.0, 0.10, 0.225, 0.325, 0.375, 0.35, 0.262, 0.165, 0.09, 0.042, 0.018, 0]) * fat
    v = np.arange(H, dtype=np.float32)
    u = np.clip((H - 8 - v) / (H - 16), 0, 1)
    sides = []
    for _ in range(2):
        teeth = rng.uniform(9, 11)
        phase = rng.uniform()
        big = (u**0.9 * teeth + phase) % 1
        little = (u**0.9 * teeth * 3 + phase) % 1
        on = np.clip((u - 0.10) / 0.06, 0, 1) * np.clip((1 - u) / 0.15, 0, 1)
        sides.append((np.interp(u, at, half) + on * (0.030 * (big - 0.5) + 0.012 * (little - 0.5))) * H)
    sides = np.maximum(np.array(sides), 0)
    src = np.clip(low + (top - low) * u, 0, H - 1)
    first = np.array([np.nonzero(r)[0][0] if r.any() else W / 2 for r in m > 0.5], np.float32)
    last = np.array([np.nonzero(r)[0][-1] if r.any() else W / 2 for r in m > 0.5], np.float32)
    x = np.arange(W, dtype=np.float32) - W / 2
    mid = np.full(H, W / 2, np.float32)
    left = mid - first[src.astype(int)]
    right = last[src.astype(int)] - mid
    k = np.where(x[None] < 0, np.maximum(left, 4)[:, None] / np.maximum(sides[0], 6)[:, None], np.maximum(right, 4)[:, None] / np.maximum(sides[1], 6)[:, None])
    mx = (mid[:, None] + x[None] * k * 0.93).astype(np.float32)
    my = np.repeat(src[:, None].astype(np.float32), W, 1)
    out = lambda a: cv2.remap(a, mx, my, cv2.INTER_LINEAR, borderMode=cv2.BORDER_REPLICATE)
    edge = np.where(x[None] < 0, sides[0][:, None], sides[1][:, None])
    alpha = np.clip(edge - np.abs(x)[None] + 0.5, 0, 1)
    return out(cc), out(nn), alpha.astype(np.float32)


def tone(c, a, to, keep=1.0):
    """Moves the mean of a leaf to a colour of the species, and keeps its own marks."""
    to = np.array(to, np.float32) / 255
    mean = (c * a[..., None]).sum((0, 1)) / a.sum()
    g = c / mean
    # Ribs are finer than a pixel of the page, so they are drawn stronger than they are.
    fine = g - cv2.GaussianBlur(g, (0, 0), 14)
    return np.clip(to * (1 + (g - 1) * keep + 1.6 * keep * fine), 0, 1)


def write(name, cells):
    colour = np.hstack([np.dstack([c, a]) for c, _, a in cells])
    normal = np.hstack([n / np.maximum(np.linalg.norm(n, axis=2, keepdims=True), 1e-3) * 0.5 + 0.5 for _, n, _ in cells])
    cv2.imwrite(f"{OUT}/leaf-{name}.png", (colour[..., [2, 1, 0, 3]] * 255 + 0.5).astype(np.uint8))
    cv2.imwrite(f"{OUT}/leaf-{name}-normal.png", (normal[..., ::-1] * 255 + 0.5).clip(0, 255).astype(np.uint8))
    print(name, len(cells), [round(float((a > 0.5).any(0).sum() / H), 2) for _, _, a in cells], flush=True)


if __name__ == "__main__":
    kinds = {
        "birch": lambda: [(birch(*l, i), (92, 117, 48)) for i, l in enumerate(leaves("LeafSet014"))],
        "oak": lambda: [(upright(*l), (84, 107, 45)) for l in leaves("LeafSet016")],
        "hazel": lambda: [(upright(*l), (88, 112, 48)) for l in leaves("LeafSet009")],
        "oak-dead": lambda: [(upright(*l), (128, 92, 58)) for l in leaves("LeafSet012", 3)],
        "palm": lambda: [(upright(*l), (92, 115, 46)) for l in list(leaves("Foliage001"))[:8]],
    }
    for name in sys.argv[3:] or kinds:
        write(name, [(tone(c, a, to, 0.35 if name == "palm" else 1.0), n, a) for (c, n, a), to in kinds[name]()])
