#!/usr/bin/env python3
"""Fetch MakeHuman's CC0 system assets for the body exports (SPEC 9.6).

Downloads the "makehuman system assets" pack (skins, eyes, eyebrows,
eyelashes, hair and clothes as .mhclo proxies with their textures), checks it
against the SHA-256 pinned below, and unpacks it into
target/makehuman-src/ (never into Blender's own config). The body scripts
(games/*/bodies/*.py, `make bodies`) load the .mhclo and .mhmat files from
there directly, and record each file they use, with its licence and
SHA-256, in SOURCES-<name>.txt beside the exported .glb.

MakeHuman publishes this pack under CC0 1.0
(https://static.makehumancommunity.org/assets/assetpacks.html); every asset
file also carries its own licence line, which the body scripts check.

A rerun with the pack already unpacked does nothing; a download whose
SHA-256 differs from the pinned one fails.

Usage: python3 tools/bodies/fetch_makehuman.py [repository root]
"""

import hashlib
import os
import sys
import urllib.request
import zipfile

URL = (
    "https://files.makehumancommunity.org/asset_packs/"
    "makehuman_system_assets/makehuman_system_assets_cc0.zip"
)
PAGE = "https://static.makehumancommunity.org/assets/assetpacks.html"
LICENCE = "CC0-1.0"
SHA256 = "b542127a8e25547c7c29c19f2d1d2adb9a664c80396ecd694095dbc8028a0107"
AGENT = "oxel-fetch/1"


def main():
    root = sys.argv[1] if len(sys.argv) > 1 else "."
    out = os.path.abspath(os.path.join(root, "target", "makehuman-src"))
    done = os.path.join(out, ".unpacked")
    if os.path.exists(done):
        with open(done, encoding="utf-8") as f:
            if f.read().strip() == SHA256:
                print(f"fetch_makehuman: {out} is up to date")
                return
    os.makedirs(out, exist_ok=True)
    archive = os.path.join(out, "pack.zip")
    if not os.path.exists(archive):
        print(f"fetch_makehuman: downloading {URL}")
        req = urllib.request.Request(URL, headers={"User-Agent": AGENT})
        part = archive + ".part"
        with urllib.request.urlopen(req, timeout=600) as r, open(part, "wb") as f:
            while chunk := r.read(1 << 20):
                f.write(chunk)
        os.replace(part, archive)
    h = hashlib.sha256()
    with open(archive, "rb") as f:
        while chunk := f.read(1 << 20):
            h.update(chunk)
    sha = h.hexdigest()
    if sha != SHA256:
        os.remove(archive)
        sys.exit(f"fetch_makehuman: {URL}: SHA-256 {sha} differs from the pinned {SHA256}")
    with zipfile.ZipFile(archive) as z:
        for name in z.namelist():
            # Never write outside the cache.
            path = os.path.normpath(os.path.join(out, name))
            if not path.startswith(out + os.sep):
                sys.exit(f"fetch_makehuman: {name}: path leaves the cache")
        z.extractall(out)
    os.remove(archive)
    with open(done, "w", encoding="utf-8") as f:
        f.write(SHA256 + "\n")
    print(f"fetch_makehuman: {URL} ({LICENCE}, sha256={sha}) unpacked into {out}")


main()
