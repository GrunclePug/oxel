"""Downloads the scans that the forest floor is made of, all of them CC0.

floor_fetch.py DIR puts each scan into a folder of its own below DIR, as glTF with pictures of
2048 texels (Poly Haven) or as pictures (ambientCG). What is there already stays.
"""
import concurrent.futures as cf
import json
import pathlib
import sys
import urllib.request
import zipfile

MODELS = """fern_02 grass_medium_01 grass_medium_02 grass_bermuda_01 moss_01 celandine_01
dandelion_01 nettle_plant shrub_01 shrub_02 shrub_03 shrub_04 dry_branches_medium_01
bark_debris_01 tree_stump_01 tree_stump_02 dead_tree_trunk dead_tree_trunk_02
rock_moss_set_01 rock_moss_set_02 boulder_01 fir_sapling""".split()
SETS = {
    "Foliage001": "1K-JPG", "Foliage002": "1K-JPG", "Foliage003": "1K-JPG",
    "Foliage004": "1K-JPG", "Foliage005": "1K-JPG", "Foliage006": "1K-JPG",
    "Foliage007": "1K-JPG", "Foliage008": "1K-JPG", "LeafSet012": "1K-JPG",
    "LeafSet014": "1K-JPG", "LeafSet016": "1K-JPG", "LeafSet019": "1K-JPG",
    "LeafSet009": "1K-JPG", "StickSet001": "1K-JPG", "ScatteredLeaves001": "1K-JPG",
    "ScatteredLeaves002": "1K-JPG", "ScatteredLeaves005": "1K-JPG",
    "Moss001": "1K-JPG", "Moss002": "1K-JPG", "Moss003": "1K-JPG",
}
AGENT = {"User-Agent": "asset-fetch/1.0"}


def get(url, to):
    if to.exists():
        return
    to.parent.mkdir(parents=True, exist_ok=True)
    part = to.with_name(to.name + ".part")
    with urllib.request.urlopen(urllib.request.Request(url, headers=AGENT), timeout=60) as r:
        part.write_bytes(r.read())
    part.rename(to)


def model(name, root):
    listing = root / name / "files.json"
    get(f"https://api.polyhaven.com/files/{name}", listing)
    files = json.loads(listing.read_text())
    whole = files["gltf"]["2k" if name != "fir_sapling" else "1k"]["gltf"]
    get(whole["url"], root / name / f"{name}.gltf")
    for path, part in whole["include"].items():
        get(part["url"], root / name / path)
    # Its glTF does not say where a leaf ends.
    for kind, cover in files.items():
        if kind.lower().endswith("alpha"):
            get(cover["2k"]["jpg"]["url"], root / name / "textures" / f"{kind.lower()}.jpg")


def pictures(name, kind, root):
    pack = root / name / f"{name}_{kind}.zip"
    get(f"https://ambientcg.com/get?file={name}_{kind}.zip", pack)
    with zipfile.ZipFile(pack) as z:
        for member in z.namelist():
            if member.endswith((".jpg", ".png")) and "/" not in member:
                to = root / name / member
                if not to.exists():
                    to.write_bytes(z.read(member))


def main():
    root = pathlib.Path(sys.argv[1])
    with cf.ThreadPoolExecutor(8) as pool:
        jobs = {pool.submit(model, m, root / "ph"): m for m in MODELS}
        jobs |= {pool.submit(pictures, n, k, root / "acg"): n for n, k in SETS.items()}
        for job in cf.as_completed(jobs):
            error = job.exception()
            print(jobs[job], "failed: " + str(error) if error else "is there", flush=True)


if __name__ == "__main__":
    main()
