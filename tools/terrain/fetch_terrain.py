#!/usr/bin/env python3
"""Fetch the terrain's scanned CC0 materials (docs/terrain.md).

For each terrain surface not yet recorded, tries the candidates below in
order and keeps the first that downloads, at 1K, into
.scratch/terrain-src/<source>/<id>/. Each file's URL, licence and SHA-256 go
into games/demo/assets/material/SOURCES-terrain.txt. A surface that file
already records fetches only its recorded source, and each download must
match its recorded SHA-256, so a rerun fetches exactly the same bytes or
fails, leaving the record unchanged. `make terrain-materials` turns the
downloads into the committed maps, taking for each surface the source
SOURCES-terrain.txt records.

Both sources publish everything as CC0 1.0: Poly Haven
(https://polyhaven.com/license) and ambientCG (https://ambientcg.com/license).

Usage: python3 tools/terrain/fetch_terrain.py [repository root]
"""

import hashlib
import io
import json
import os
import sys
import urllib.error
import urllib.request
import zipfile

# Candidates per terrain surface, best first: (source, asset id).
CANDIDATES = {
    "grass": [
        ("ambientcg", "Grass004"),
        ("ambientcg", "Grass001"),
        ("polyhaven", "aerial_grass_rock"),
    ],
    "forest": [
        ("polyhaven", "forrest_ground_01"),
        ("polyhaven", "forest_leaves_02"),
        ("ambientcg", "Ground037"),
    ],
    "dirt": [
        ("polyhaven", "brown_mud_02"),
        ("polyhaven", "dirt"),
        ("ambientcg", "Ground048"),
        ("ambientcg", "Ground054"),
    ],
    "rock": [
        ("polyhaven", "rock_face"),
        ("polyhaven", "rock_wall_08"),
        ("ambientcg", "Rock030"),
        ("ambientcg", "Rock035"),
    ],
    "scree": [
        ("polyhaven", "aerial_rocks_02"),
        ("polyhaven", "gravel_floor_02"),
        ("ambientcg", "Gravel022"),
        ("ambientcg", "Rocks011"),
    ],
    "sand": [
        ("polyhaven", "coast_sand_01"),
        ("polyhaven", "aerial_beach_01"),
        ("ambientcg", "Ground055"),
    ],
    "snow": [
        ("polyhaven", "snow_02"),
        ("polyhaven", "snow_field_aerial"),
        ("ambientcg", "Snow006"),
    ],
    "road": [
        ("polyhaven", "cobblestone_floor_001"),
        ("polyhaven", "cobblestone_05"),
        ("ambientcg", "PavingStones115"),
    ],
    "ash": [
        ("polyhaven", "aerial_ground_rock"),
        ("polyhaven", "burned_ground_01"),
        ("ambientcg", "Ground033"),
    ],
    "lava": [
        ("polyhaven", "rock_boulder_dry"),
        ("ambientcg", "Lava004"),
        ("ambientcg", "Lava001"),
        ("ambientcg", "Rock023"),
    ],
}

LICENCE = "CC0-1.0"
AGENT = "oxel-fetch/1"
# Poly Haven map names (API keys, lower case) for each map the terrain uses.
POLYHAVEN_MAPS = {
    "diffuse": ["diffuse", "diff", "albedo", "color"],
    "normal": ["nor_gl"],
    "rough": ["rough", "roughness"],
    "ao": ["ao"],
    "arm": ["arm"],
    "disp": ["disp", "displacement", "height"],
}
# ambientCG file name endings for the same maps.
AMBIENTCG_MAPS = {
    "diffuse": "_Color.png",
    "normal": "_NormalGL.png",
    "rough": "_Roughness.png",
    "ao": "_AmbientOcclusion.png",
    "disp": "_Displacement.png",
}


def get(url):
    req = urllib.request.Request(url, headers={"User-Agent": AGENT})
    with urllib.request.urlopen(req, timeout=120) as r:
        return r.read()


def load_lock(path):
    """The recorded SHA-256 by URL, and the recorded source by surface."""
    lock = {}
    chosen = {}
    if os.path.exists(path):
        with open(path, encoding="utf-8") as f:
            for line in f:
                if line.startswith("#") or not line.strip():
                    continue
                fields = line.split()
                lock[fields[4]] = fields[5].removeprefix("sha256=")
                source, asset = fields[1].split("/", 1)
                chosen[fields[0]] = (source, asset)
    return lock, chosen


def check(lock, url, data):
    sha = hashlib.sha256(data).hexdigest()
    want = lock.get(url)
    if want is not None and want != sha:
        sys.exit(f"{url}: SHA-256 {sha} differs from the recorded {want}")
    return sha


def polyhaven(asset, out, lock, surface):
    page = f"https://polyhaven.com/a/{asset}"
    api = f"https://api.polyhaven.com/files/{asset}"
    files = {k.lower(): v for k, v in json.loads(get(api)).items()}
    records = []
    if not any(k in files for k in POLYHAVEN_MAPS["diffuse"]):
        raise ValueError("no diffuse map")
    for name, keys in POLYHAVEN_MAPS.items():
        entry = next((files[k] for k in keys if k in files), None)
        if entry is None:
            continue
        url = entry["1k"]["png"]["url"]
        data = get(url)
        sha = check(lock, url, data)
        with open(os.path.join(out, f"{name}.png"), "wb") as f:
            f.write(data)
        records.append((surface, f"polyhaven/{asset}", page, url, sha))
    return records


def ambientcg(asset, out, lock, surface):
    page = f"https://ambientcg.com/view?id={asset}"
    url = f"https://ambientcg.com/get?file={asset}_1K-PNG.zip"
    data = get(url)
    sha = check(lock, url, data)
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        names = z.namelist()
        if not any(m.endswith("_Color.png") for m in names):
            raise ValueError("no colour map")
        for name, ending in AMBIENTCG_MAPS.items():
            member = next((m for m in names if m.endswith(ending)), None)
            if member is not None:
                with open(os.path.join(out, f"{name}.png"), "wb") as f:
                    f.write(z.read(member))
    return [(surface, f"ambientcg/{asset}", page, url, sha)]


def main():
    root = sys.argv[1] if len(sys.argv) > 1 else "."
    lock_path = os.path.join(root, "games/demo/assets/material/SOURCES-terrain.txt")
    lock, chosen = load_lock(lock_path)
    records = []
    missing = []
    for surface, candidates in CANDIDATES.items():
        # A recorded surface fetches only its recorded source: no fallback,
        # so a failed download never swaps the source under the committed maps.
        if surface in chosen:
            candidates = [chosen[surface]]
        for source, asset in candidates:
            out = os.path.join(root, ".scratch/terrain-src", source, asset)
            os.makedirs(out, exist_ok=True)
            try:
                fetch = polyhaven if source == "polyhaven" else ambientcg
                records += fetch(asset, out, lock, surface)
                print(f"{surface}: {source}/{asset}")
                break
            except (urllib.error.URLError, KeyError, zipfile.BadZipFile, ValueError) as e:
                print(f"{surface}: {source}/{asset} failed: {e}", file=sys.stderr)
        else:
            missing.append(surface)
    # Leave the record alone when anything failed.
    if missing:
        sys.exit("no candidate fetched for: " + ", ".join(missing))
    os.makedirs(os.path.dirname(lock_path), exist_ok=True)
    with open(lock_path, "w", encoding="utf-8") as f:
        f.write("# The terrain's scanned map sets: each terrain_<surface>.base.png and\n")
        f.write("# terrain_<surface>.surface.png is `oxel terrain-materials` of the\n")
        f.write("# source fetched by tools/terrain/fetch_terrain.py; every source is CC0 1.0.\n")
        f.write("# surface source licence page url sha256\n")
        for surface, source, page, url, sha in records:
            f.write(f"{surface} {source} {LICENCE} {page} {url} sha256={sha}\n")


if __name__ == "__main__":
    main()
