"""Build the bounded 3DEP product read by terrain-divide. No runtime downloads."""
import argparse
import hashlib
import heapq
import json
import math
from pathlib import Path
import sys
import urllib.request

HERE = Path(__file__).resolve().parent
PUBLIC = "https://prd-tnm.s3.amazonaws.com/StagedProducts/Elevation/"
LIDAR_DIR = PUBLIC + "1m/Projects/OR_McKenzieRiver_2021_B21/"
LIDAR = "USGS_1M_10_x57y491_OR_McKenzieRiver_2021_B21"
RAW = [
    (LIDAR_DIR + "TIFF/" + LIDAR + ".tif", "1283a2f5a5515d25b79cc7dbc5dad9a400e928173580e9fe1d6efb318a8e4714"),
    (LIDAR_DIR + "metadata/" + LIDAR + ".xml", "ea699b7eeec54b5304f375661f74baab4ac0c0a7a874bb5ffeeb8e3589f58dc3"),
]
for tile, checksum in [
    ("n44w122", "b2e0ab2c0b40cf24a193559b97021ba9ed059e2d7a631ed9e0cb2ad917ca83fe"),
    ("n44w123", "73d194e2392bee2567b76b20dfc0e887a91ab152d17e2873f117f89d38b72462"),
    ("n45w122", "36218c3232cd0c7526d794023ac64937f37458dbea350b02756d31d0efe36345"),
    ("n45w123", "fba6063e2b7a11a171e7000c6acc9b29d5e4d9f388331327dcb3e2d7d66a4f5c"),
]:
    RAW.append((f"{PUBLIC}1/TIFF/current/{tile}/USGS_1_{tile}.tif", checksum))

# (ground spacing m, side samples, metres per signed elevation code)
LEVELS = [(1, 769, 0.005), (4, 641, 0.0125), (16, 513, 0.05),
          (64, 513, 0.075), (256, 513, 0.125)]
EAST, NORTH, DATUM = 576885.5, 4902061.5, 636.25


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def sources(folder, download, inputs=RAW):
    folder.mkdir(parents=True, exist_ok=True)
    for url, sha in inputs:
        path = folder / url.rsplit("/", 1)[-1]
        if download and not path.exists():
            partial = path.with_suffix(path.suffix + ".part")
            print("Retrieving", url, flush=True)
            urllib.request.urlretrieve(url, partial)
            if digest(partial) != sha:
                raise ValueError(f"Unexpected USGS revision of {url}. See the manifest.")
            partial.replace(path)
        if digest(path) != sha:
            raise ValueError(f"Source checksum mismatch for {path}")


def flood(dem):
    """Priority-fill for routing. Preserve original elevations at all samples."""
    import numpy as np
    n, m = dem.shape
    assert n == m and np.isfinite(dem).all()
    z = dem.ravel().tolist()
    parent = [-1] * len(z)
    edges = []
    for k in range(n):
        edges.extend((k, n*(n-1)+k))
        if 0 < k < n-1:
            edges.extend((n*k, n*k+n-1))
    queue = [(z[i], i) for i in edges]
    for i in edges:
        parent[i] = i
    heapq.heapify(queue)
    order = []
    # In a square raster the diagonal span/distance is half the
    # cardinal ratio. The weights normalize independently at each cell.
    neighbors = ((-n, 1.), (-1, 1.), (1, 1.), (n, 1.),
                 (-n-1, .5), (-n+1, .5), (n-1, .5), (n+1, .5))
    while queue:
        h, i = heapq.heappop(queue)
        order.append(i)
        for lag, _ in neighbors:
            k = i + lag
            # All indices wrapping across rows in this stencil are
            # already-visited edge cells.
            if 0 <= k < len(z) and parent[k] < 0:
                z[k] = max(z[k], h)
                parent[k] = i
                heapq.heappush(queue, (z[k], k))
    assert len(order) == len(z)
    return z, parent, edges, order, neighbors


def wetness(dem, pitch):
    """Return a unitless, support-relative flow convergence index.

    Priority-Flood fills pits for routing only. Reverse visit order is
    downhill topological order. Split flow to all lower cells in proportion
    to gradient times contour width. Flats use their flood predecessor.
    """
    import numpy as np
    n = len(dem)
    z, parent, edges, order, neighbors = flood(dem)
    area = [1.] * len(z)
    for i in reversed(order):
        if parent[i] == i:
            continue
        receivers = [(i+d, (z[i] - z[i+d])*span)
                     for d, span in neighbors if z[i] > z[i+d]]
        if receivers:
            scale = area[i] / sum(w for _, w in receivers)
            for k, weight in receivers:
                area[k] += scale * weight
        else:
            area[parent[i]] += area[i]
    assert math.isclose(math.fsum(area[k] for k in edges), len(z), rel_tol=2e-13)
    # Divide contributing area per unit contour length by one raster
    # pitch so changing pyramid resolution has no built-in logarithmic bias.
    slopes = np.hypot(*np.gradient(dem.astype("float64"), pitch))
    index = np.log(np.asarray(area).reshape(n, n) / np.maximum(slopes, 0.01))
    return np.rint(np.clip(index / 16, 0, 1) * 255).astype("u1")


def taper(valid, steps):
    """Eight-neighbour clearance in pixels from any hole in this tile."""
    import numpy as np
    f = valid.astype("float64")
    for _ in range(steps):
        if valid.all() or not valid.any():
            break
        safe = np.pad(valid, 1, mode="edge")
        valid = np.logical_and.reduce([safe[i:i+f.shape[0], j:j+f.shape[1]]
                                      for i in range(3) for j in range(3)])
        f += valid
    t = np.where(valid, 1., f/(steps+1))
    return t*t*(3-2*t)


def product(folder, *, inputs=RAW, east=EAST, north=NORTH, datum=DATUM, epsg=26910, grids=LEVELS):
    import numpy as np
    import rasterio as rio
    from rasterio.merge import merge
    from rasterio.warp import reproject, Resampling

    info = {"east_m": east, "north_m": north, "datum_m": datum,
            "sources": dict(inputs), "horizontal_epsg": epsg, "levels": []}
    content = bytearray()
    mosaic, grid = merge([folder / url.rsplit("/", 1)[-1] for url, _ in inputs[2:]],
                         dtype="float32", method="first")
    with rio.open(folder / inputs[0][0].rsplit("/", 1)[-1]) as lidar:
        assert lidar.crs.to_epsg() == epsg
        for pitch, n, dz in grids:
            box = n * pitch * 0.5
            transform = rio.Affine(pitch, 0, east-box, 0, -pitch, north+box)
            regional = np.full((n, n), -999999., dtype="float32")
            reproject(mosaic[0], regional, src_crs=4269, src_transform=grid,
                      src_nodata=-999999., dst_crs=epsg, dst_transform=transform,
                      dst_nodata=-999999., resampling=Resampling.average if pitch >= 64
                      else Resampling.bilinear, num_threads=1)
            assert np.all(regional > -100.), "a regional pixel is missing"
            if pitch <= 16:
                precise = np.full_like(regional, -999999.)
                reproject(rio.band(lidar, 1), precise, dst_crs=epsg,
                          dst_transform=transform, dst_nodata=-999999.,
                          resampling=Resampling.nearest if pitch == 1 else Resampling.average,
                          num_threads=1)
                w = taper(precise > -100., 96 // pitch)
                dem = w*precise + (1-w)*regional
            else:
                dem = regional.astype("float64")
            # Rows go south to north. X increases fastest.
            h = np.ascontiguousarray(dem[::-1] - datum)
            z = np.rint(h/dz)
            assert np.max(abs(z)) <= 32767, (pitch, h.min(), h.max())
            routes = wetness(h, pitch)
            diff = h - dz*z
            chunk = z.astype("<i2").tobytes() + routes.tobytes()
            level = dict(pitch_m=pitch, samples=n, step_m=dz, start=len(content),
                         elevation_range_m=[float(h.min()), float(h.max())],
                         rmse_quantization_m=float(np.sqrt((diff*diff).mean())),
                         max_abs_quantization_m=float(abs(diff).max()),
                         routing_quantiles=np.percentile(routes, [5, 25, 50, 75, 95]).tolist(),
                         sha256=hashlib.sha256(chunk).hexdigest())
            print(level, flush=True)
            info["levels"].append(level)
            content.extend(chunk)
    info["sha256"] = hashlib.sha256(content).hexdigest()
    return content, info


def check(*, metadata=HERE/"manifest.json", binary=HERE/"relief.bin", inputs=RAW, east=EAST, north=NORTH, datum=DATUM, epsg=26910, grids=LEVELS):
    meta = json.loads(metadata.read_text())
    data = binary.read_bytes()
    assert meta["sha256"] == hashlib.sha256(data).hexdigest()
    assert meta["horizontal_epsg"] == epsg
    assert meta["sources"] == dict(inputs)
    assert (meta["east_m"], meta["north_m"], meta["datum_m"]) == (east, north, datum)
    offset = 0
    for (pitch, n, dz), item in zip(grids, meta["levels"], strict=True):
        assert (pitch, n, dz, offset) == (item["pitch_m"], item["samples"],
                                         item["step_m"], item["start"])
        assert item["max_abs_quantization_m"] <= dz/2+1e-12
        end = offset+3*n*n
        assert item["sha256"] == hashlib.sha256(data[offset:end]).hexdigest()
        offset = end
    assert len(data) == offset
    print(len(data), "bytes validated, SHA-256", meta["sha256"])


if __name__ == "__main__":
    opt = argparse.ArgumentParser(description=__doc__)
    opt.add_argument("--sources", type=Path, help="Local raw DEM cache")
    opt.add_argument("--download", action="store_true", help="Retrieve absent USGS files")
    opt.add_argument("--write", action="store_true", help="Regenerate embedded data")
    args = opt.parse_args()
    if not __debug__:
        sys.exit("Run with Python assertions enabled")
    if args.sources:
        sources(args.sources, args.download)
        raw, metadata = product(args.sources)
        if args.write:
            (HERE/"relief.bin").write_bytes(raw)
            (HERE/"manifest.json").write_text(json.dumps(metadata, indent=2) + "\n")
        elif raw != (HERE/"relief.bin").read_bytes():
            sys.exit("Source rebuild differs from embedded data")
    elif args.write or args.download:
        opt.error("--write and --download require --sources")
    check()
