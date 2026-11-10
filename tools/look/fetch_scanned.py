#!/usr/bin/env python3
"""Fetch the look prototype's scanned CC0 materials (docs/look.md).

Downloads every candidate below at 1K into target/look-src/<source>/<id>/,
and records each file's URL, licence and SHA-256 in
prototypes/look/materials/scanned/SOURCES.txt. When that file already lists
a URL, the download must match its SHA-256, so a rerun fetches exactly the
same bytes or fails. Which candidate each surface uses, and the size a tile
spans, is chosen in prototypes/look/scanned.ron; `oxel look-maps` turns the
downloads into the committed maps.

Both sources publish everything as CC0 1.0: Poly Haven
(https://polyhaven.com/license) and ambientCG (https://ambientcg.com/license).

Usage: python3 tools/look/fetch_scanned.py [repository root] [record file]

The record file defaults to the prototype's SOURCES.txt. The demo's own
SOURCES.txt (games/demo/assets/material) lists only the sources it uses,
copied from a record file, and is checked here too: a URL either file
records must hash the same.
"""

import hashlib
import io
import json
import os
import sys
import urllib.error
import urllib.request
import zipfile

# Candidates per surface, best first: (source, asset id).
CANDIDATES = {
    "stone": [
        ("polyhaven", "medieval_blocks_02"),
        ("polyhaven", "castle_brick_07"),
        ("polyhaven", "stone_brick_wall_001"),
    ],
    "floor": [
        ("ambientcg", "PavingStones070"),
        ("ambientcg", "PavingStones115"),
        ("polyhaven", "cobblestone_floor_001"),
    ],
    "wood": [
        ("polyhaven", "brown_planks_03"),
        ("polyhaven", "old_planks_02"),
        ("ambientcg", "Wood066"),
    ],
    "metal": [
        ("polyhaven", "rusty_metal_02"),
        ("polyhaven", "rust_coarse_01"),
        ("ambientcg", "Metal032"),
    ],
}

LICENCE = "CC0-1.0"
AGENT = "oxel-fetch/1"
# Poly Haven map names (API keys, lower case) for each map the prototype uses.
POLYHAVEN_MAPS = {
    "diffuse": ["diffuse", "diff", "albedo", "color"],
    "normal": ["nor_gl"],
    "rough": ["rough", "roughness"],
    "ao": ["ao"],
    "metal": ["metal", "metallic", "metalness"],
    "arm": ["arm"],
    # Height (displacement): white is high. The depth a material gives it
    # is set in its RON file (SPEC 9.3).
    "disp": ["disp", "displacement", "height"],
}
# ambientCG file name endings for the same maps.
AMBIENTCG_MAPS = {
    "diffuse": "_Color.png",
    "normal": "_NormalGL.png",
    "rough": "_Roughness.png",
    "ao": "_AmbientOcclusion.png",
    "metal": "_Metalness.png",
    "disp": "_Displacement.png",
}


def get(url):
    req = urllib.request.Request(url, headers={"User-Agent": AGENT})
    with urllib.request.urlopen(req, timeout=120) as r:
        return r.read()


def load_lock(path):
    lock = {}
    if os.path.exists(path):
        with open(path, encoding="utf-8") as f:
            for line in f:
                if line.startswith("#") or not line.strip():
                    continue
                fields = line.split()
                url = fields[4]
                sha = fields[5].removeprefix("sha256=")
                lock[url] = sha
    return lock


def check(lock, url, data):
    sha = hashlib.sha256(data).hexdigest()
    want = lock.get(url)
    if want is not None and want != sha:
        sys.exit(f"{url}: SHA-256 {sha} differs from the recorded {want}")
    return sha


def polyhaven(asset, out, lock, records, surface):
    page = f"https://polyhaven.com/a/{asset}"
    api = f"https://api.polyhaven.com/files/{asset}"
    files = {k.lower(): v for k, v in json.loads(get(api)).items()}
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


def ambientcg(asset, out, lock, records, surface):
    page = f"https://ambientcg.com/view?id={asset}"
    url = f"https://ambientcg.com/get?file={asset}_1K-PNG.zip"
    data = get(url)
    sha = check(lock, url, data)
    records.append((surface, f"ambientcg/{asset}", page, url, sha))
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        for name, ending in AMBIENTCG_MAPS.items():
            member = next((m for m in z.namelist() if m.endswith(ending)), None)
            if member is not None:
                with open(os.path.join(out, f"{name}.png"), "wb") as f:
                    f.write(z.read(member))


def main():
    root = sys.argv[1] if len(sys.argv) > 1 else "."
    prototype = os.path.join(root, "prototypes/look/materials/scanned/SOURCES.txt")
    demo = os.path.join(root, "games/demo/assets/material/SOURCES.txt")
    lock_path = sys.argv[2] if len(sys.argv) > 2 else prototype
    # Every URL either list records must still hash the same.
    lock = {}
    for path in (prototype, demo, lock_path):
        lock.update(load_lock(path))
    records = []
    failed = []
    for surface, candidates in CANDIDATES.items():
        for source, asset in candidates:
            out = os.path.join(root, "target/look-src", source, asset)
            os.makedirs(out, exist_ok=True)
            try:
                if source == "polyhaven":
                    polyhaven(asset, out, lock, records, surface)
                else:
                    ambientcg(asset, out, lock, records, surface)
                print(f"{surface}: {source}/{asset}")
            except (urllib.error.URLError, KeyError, zipfile.BadZipFile, ValueError) as e:
                failed.append(f"{source}/{asset}")
                print(f"{surface}: {source}/{asset} failed: {e}", file=sys.stderr)
    os.makedirs(os.path.dirname(lock_path), exist_ok=True)
    with open(lock_path, "w", encoding="utf-8") as f:
        f.write("# Scanned materials fetched by tools/look/fetch_scanned.py.\n")
        f.write("# surface source licence page url sha256\n")
        for surface, source, page, url, sha in records:
            f.write(f"{surface} {source} {LICENCE} {page} {url} sha256={sha}\n")
    if failed:
        print("not fetched: " + ", ".join(failed), file=sys.stderr)


if __name__ == "__main__":
    main()
