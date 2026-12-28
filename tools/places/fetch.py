"""Fetch models, textures and skies of Poly Haven (CC0) into a folder outside the repository.

    python3 fetch.py FOLDER RESOLUTION NAME...

Models and textures come as a glTF with its pictures, skies as one HDR. Files that are there already stay.
"""

import concurrent.futures as pool
import hashlib
import json
import pathlib
import sys
import urllib.request

AGENT = {"User-Agent": "asset-fetch/1.0"}


def read(url):
    with urllib.request.urlopen(urllib.request.Request(url, headers=AGENT), timeout=60) as answer:
        return answer.read()


def fetch(job):
    path, url, md5 = job
    if path.exists() and hashlib.md5(path.read_bytes()).hexdigest() == md5:
        return
    data = read(url)
    if hashlib.md5(data).hexdigest() != md5:
        raise SystemExit(f"{url} is not what the site says it is")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)


def files(folder, size, name):
    found = json.loads(read(f"https://api.polyhaven.com/files/{name}"))
    home = folder / name
    if "hdri" in found:
        parts = {f"{name}.hdr": found["hdri"][size]["hdr"]}
    else:
        scene = found["gltf"][size]["gltf"]
        parts = {f"{name}.gltf": scene, **scene["include"]}
    for place, part in parts.items():
        path = (home / place).resolve()
        if not path.is_relative_to(home.resolve()):
            raise SystemExit(f"{name} names a file outside its folder: {place}")
        yield path, part["url"], part["md5"]


def main():
    folder, size, *names = sys.argv[1:]
    with pool.ThreadPoolExecutor(8) as workers:
        jobs = [job for name in names for job in files(pathlib.Path(folder), size, name)]
        list(workers.map(fetch, jobs))
    print(len(jobs), "files")


main()
