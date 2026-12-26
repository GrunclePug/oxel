"""How the kinds of the forest floor end where the year gets warm.

uv run --with numpy --with pillow --with mapbox-vector-tile floor_warmth.py WORLDCLIM

Prints the share of Europe's squares of 0.09 degrees, some 10 km, with records of plants that hold
a species, by the mean temperature of the year. The records are the map tiles of GBIF, and
WORLDCLIM is wc2.1_10m_bio_1.tif of WorldClim 2 (Fick and Hijmans 2017). `Warmth` in
crates/oxel-plants/src/floor.rs follows these curves.
"""
import sys
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor

import mapbox_vector_tile
import numpy as np
from PIL import Image

ZOOM = 4
WIDE = 180 / 2**ZOOM  # Degrees along a tile.
WEST, SOUTH, EAST, NORTH = -11, 34, 42, 71.5
RECORDS = ("HUMAN_OBSERVATION", "PRESERVED_SPECIMEN", "OBSERVATION", "OCCURRENCE")
# Their numbers at GBIF. Mosses count against squares where somebody looked at mosses.
PLANTS, MOSSES = 7707728, 35
KINDS = {
    "bilberry": 2882833, "heather": 2882482, "sorrel": 8211958, "Hylocomium": 2679696, "Pleurozium": 2679715,
    "celandine": 9094061, "bracken": 5275012, "lady fern": 5275044, "hair grass": 4149465, "nettle": 7960979,
    "marram": 4126489, "lyme grass": 2706368,
}
BINS = np.arange(-4, 22, 2)


def tile(taxon, x, y):
    """The middles of its squares, and how many records each has."""
    url = (f"https://api.gbif.org/v2/map/occurrence/density/{ZOOM}/{x}/{y}.mvt?srs=EPSG:4326&taxonKey={taxon}"
           "&bin=square&squareSize=32" + "".join(f"&basisOfRecord={r}" for r in RECORDS))
    try:
        ask = urllib.request.Request(url, headers={"User-Agent": "asset-fetch/1.0"})
        data = urllib.request.urlopen(ask, timeout=40).read()
    except urllib.error.HTTPError as error:
        if error.code in (204, 404):
            return []
        raise
    out = []
    for layer in mapbox_vector_tile.decode(data, default_options={"y_coord_down": True}).values() if data else ():
        for feature in layer["features"]:
            ring = feature["geometry"]["coordinates"]
            while isinstance(ring[0][0], list):
                ring = ring[0]
            u, v = (sum(p[k] for p in ring[:4]) / 4 / layer["extent"] for k in (0, 1))
            if 0 <= u < 1 and 0 <= v < 1:
                at = round((x + u) * WIDE - 180, 3), round(90 - (y + v) * WIDE, 3)
                out.append((at, feature["properties"].get("total", 1)))
    return out


def squares(taxon):
    places = [(x, y) for x in range(int((WEST + 180) / WIDE), int((EAST + 180) / WIDE) + 1)
              for y in range(int((90 - NORTH) / WIDE), int((90 - SOUTH) / WIDE) + 1)]
    with ThreadPoolExecutor(6) as pool:
        tiles = pool.map(lambda at: tile(taxon, *at), places)
        return {at: count for one in tiles for at, count in one if WEST <= at[0] <= EAST and SOUTH <= at[1] <= NORTH}


def main():
    Image.MAX_IMAGE_PIXELS = None
    warm = np.asarray(Image.open(sys.argv[1]), float)
    looked = {taxon: {at for at, count in squares(taxon).items() if count >= least}
              for taxon, least in ((PLANTS, 300), (MOSSES, 30))}
    print(" " * 12, *(f"{b:>4}" for b in BINS[:-1]))
    for name, taxon in KINDS.items():
        have = squares(taxon)
        there, all_of = np.zeros(len(BINS) - 1), np.zeros(len(BINS) - 1)
        for lon, lat in looked[MOSSES if name in ("Hylocomium", "Pleurozium") else PLANTS]:
            # Six pixels to a degree, and below -100 where the sea is.
            value = warm[min(int((90 - lat) * 6), 1079), min(int((lon + 180) * 6), 2159)]
            i = int((value - BINS[0]) // 2)
            if 0 <= i < len(there):
                all_of[i] += 1
                there[i] += (lon, lat) in have
        print(name.ljust(12), *(f"{100 * a / b:4.0f}" if b >= 8 else "   -" for a, b in zip(there, all_of)))


main()
