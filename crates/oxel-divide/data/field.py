"""Reconstruct the ford's 1 m hillslope fields from the embedded bare-earth DEM."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import runpy
import sys

HERE = Path(__file__).resolve().parent
BASE = runpy.run_path(str(HERE / "build.py"))
RADIUS = 280
DIAMETER = RADIUS * 2 + 1
LATITUDE = 44.2677354
DECLINATION = -8.
CHANNEL_AREA = 1024
HORIZON = 100


def interior(dem, east=0, north=0):
    n = len(dem) // 2 - RADIUS
    j, i = n + north, n + east
    assert min(i, j) >= 0 and max(i, j) + DIAMETER <= len(dem)
    return dem[j:j+DIAMETER, i:i+DIAMETER]


def drainage(dem, area_threshold=CHANNEL_AREA):
    """Trace D8 routes to their own downstream channel. Return metres."""
    import numpy as np
    z, parent, edges, order, neighbors = BASE["flood"](dem)
    offsets = [(lag, math.sqrt(span)) for lag, span in neighbors]
    area = [1] * len(z)
    # Flood ties are deterministic by linear cell index. A lower neighbour
    # was visited first, as was the predecessor chosen to traverse a flat.
    for i in reversed(order):
        if parent[i] == i:
            continue
        slope = 0.
        for lag, inv_dist in offsets:
            fall = (z[i]-z[i+lag])*inv_dist
            if fall > slope:
                slope, parent[i] = fall, i+lag
        area[parent[i]] += area[i]
    assert sum(area[k] for k in edges) == len(z)
    base = [None] * len(z)
    for i in order:
        j = parent[i]
        if j == i or area[i] >= area_threshold:
            base[i] = z[i]
        else:
            assert area[j] > area[i] and base[j] <= z[i]
            base[i] = base[j]
    return (np.array(z) - np.array(base)).reshape(dem.shape), np.array(area).reshape(dem.shape)


def position(dem):
    """Three detrended heights, normalized over their common footprint."""
    import numpy as np
    center = interior(dem)
    # Work in integer elevation codes. Two integral-image subtractions
    # then give the exact sum before dividing by the box area.
    integral = np.pad(np.rint(dem*200).astype("int64"), ((1, 0), (1, 0))).cumsum(0).cumsum(1)
    position_index = np.zeros_like(center)
    scales = {}
    for radius, weight in [(3, .4), (12, .35), (48, .25)]:
        w = 2*radius + 1
        local = (integral[w:, w:] - integral[w:, :-w]
                 - integral[:-w, w:] + integral[:-w, :-w])
        diff = center - interior(local)/(200*w*w)
        rms = float(np.mean(diff*diff)**.5)
        scales[radius] = rms
        position_index += weight * diff / max(rms, 1e-12)
    return position_index, scales


def horizon(dem, x, z):
    """Maximum view angle, tangent, for a horizontal unit vector."""
    import numpy as np
    center = interior(dem)
    slope = np.full_like(center, -np.inf)
    last = None
    for length in range(1, HORIZON+1):
        i, j = round(length*x), round(length*z)
        if last != (i, j):
            dist = math.hypot(i, j)
            np.maximum(slope, (interior(dem, i, j)-center)/dist, out=slope)
            last = i, j
    return slope


def insolation(dem):
    """Direct beam exposure of a sloping square metre relative to a flat one."""
    import numpy as np
    lat, dec = map(math.radians, (LATITUDE, DECLINATION))
    n, e = map(interior, np.gradient(dem))
    norm = np.sqrt(1.+n*n+e*e)
    flat = 0.
    dose = np.zeros_like(norm)
    for hour in range(-5, 6):
        a = math.radians(hour*15.)
        x = -math.cos(dec)*math.sin(a)
        z = math.cos(lat)*math.sin(dec)-math.sin(lat)*math.cos(dec)*math.cos(a)
        y = math.sin(lat)*math.sin(dec)+math.cos(lat)*math.cos(dec)*math.cos(a)
        if y <= 0.:
            continue
        d = math.hypot(x, z)
        lit = d*horizon(dem, x/d, z/d) < y
        dose += lit*np.maximum(0., y-x*e-z*n)/norm
        flat += y
    return dose/flat


def exposure(dem):
    """Mean maximum upwind angle over the 60-degree sector, radians."""
    import numpy as np
    result = np.zeros_like(interior(dem))
    for bearing in range(235, 296, 5):
        a = math.radians(bearing)
        result += np.arctan(horizon(dem, math.sin(a), math.cos(a)))
    return result/13.


def encode(fields):
    import numpy as np
    out, report = [], {}
    for name, data, low, high in fields:
        assert data.shape == (DIAMETER, DIAMETER) and np.isfinite(data).all()
        b = np.rint(np.clip((data-low)/(high-low), 0., 1.)*255).astype("u1")
        err = b.astype("float64") * ((high-low)/255) + low - data
        report[name] = dict(lo=low, hi=high, clipped=int(np.sum((data < low) | (data > high))),
                            rmse=float(np.mean(err**2)**.5),
                            percentiles=np.percentile(data, [1, 10, 50, 90, 99]).tolist())
        out.append(b)
    return np.stack(out, axis=2).tobytes(), report


def create():
    import numpy as np
    pitch, n, step = BASE["LEVELS"][0]
    assert pitch == 1 and n//2 >= HORIZON + RADIUS
    dem = np.fromfile(HERE/"relief.bin", dtype="<i2", count=n*n).reshape(n, n)*step
    hand, area = drainage(dem)
    relief, rms = position(dem)
    # Square-root companding preserves height resolution near the drainage.
    data, stats = encode([
        ("sqrt_drainage_height_m", np.sqrt(interior(hand)), 0., 6.),
        ("relative_position", relief, -3., 3.),
        ("upwind_angle_rad", exposure(dem), -.60, .60),
        ("direct_solar_ratio", insolation(dem), 0., 2.)
    ])
    meta = dict(input_sha256=BASE["digest"](HERE/"relief.bin"),
                sha256=hashlib.sha256(data).hexdigest(), bytes=len(data),
                samples=DIAMETER, pitch_m=pitch, channel_area_m2=CHANNEL_AREA,
                channel_posts=int((interior(area) >= CHANNEL_AREA).sum()),
                position_rms_m=rms, horizon_m=HORIZON, latitude_deg=LATITUDE,
                solar_declination_deg=DECLINATION, fields=stats)
    return data, meta


def checks():
    import numpy as np
    z, x = np.mgrid[-16:17, -16:17]
    # A south-draining plane with the outermost row acting as the outlet.
    h, area = drainage(0.2*z+0.*x, 10_000)
    assert np.allclose(h[1:-1, 1:-1], .2*(z[1:-1, 1:-1]+16))
    assert area[0, 16] == 32
    # Depression filling is routing-only. The flooded depression gets
    # no negative HAND and the terrain is never overwritten.
    pit = np.zeros((33, 33))
    pit[16, 16] = -4.
    assert drainage(pit)[0].min() == 0. and pit[16, 16] == -4.
    flat = np.zeros((2*(RADIUS+HORIZON)+1,)*2)
    assert not np.any(position(flat)[0])
    assert not np.any(horizon(flat, 0., 1.))
    flat[len(flat)//2+8, :] = 2.
    assert horizon(flat, 0., 1.)[RADIUS, RADIUS] == .25


def check():
    BASE["check"]()
    spec = json.loads((HERE/"field.json").read_text())
    assert spec["input_sha256"] == BASE["digest"](HERE/"relief.bin")
    assert spec["bytes"] == (HERE/"field.bin").stat().st_size == DIAMETER**2*4
    assert spec["sha256"] == BASE["digest"](HERE/"field.bin")
    print(spec["bytes"], "bytes validated, SHA-256", spec["sha256"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--write", action="store_true")
    group.add_argument("--rebuild", action="store_true")
    args = parser.parse_args()
    if not __debug__:
        sys.exit("Run with Python assertions enabled")
    if args.write or args.rebuild:
        checks()
        blob, description = create()
        if args.write:
            (HERE/"field.bin").write_bytes(blob)
            (HERE/"field.json").write_text(json.dumps(description, indent=2)+"\n")
        elif blob != (HERE/"field.bin").read_bytes():
            sys.exit("Rebuild differs from field.bin")
    check()
