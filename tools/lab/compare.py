"""Play the recorded drives on two builds of the lab and compare them tick by tick.

    python3 tools/lab/compare.py OLD_LAB NEW_LAB [--pictures] [--only field,boat]

Traces and pictures go to target/compare/. Needs no graphics card without --pictures.
Neither build finds a planet that the game has saved, so both fly over the same rough one.
"""

import argparse
import json
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[2]
REPLAYS = ROOT / "games/lab/replays"
OUT = ROOT / "target/compare"
# Script, map and sites. Whatever is not named here drives the route of the valley.
PLACES = {
    "column": ("divide", ["quarry"]),
    "sedan": ("grounds", ["gravel"]),
    "sedan-lamps": ("grounds", ["gravel"]),
    "sand-light": ("grounds", ["sand"]),
    "boat": ("lake", ["slip"]),
    "rocket": ("lake", ["pad"]),
    "snow": ("snow", ["powder", "wet"]),
    **{name: ("divide", ["rollover"]) for name in ("rollover", "shoulder", "wet-landing")},
    **{f"ramp-{degrees}": ("divide", ["rollover"]) for degrees in ("091", "104", "117", "121", "146")},
}
# A second after the last input. The one input of `round` sends the pickup on a long way.
REST = 60
SHORTEST = 360
LONGER = {"round": 1200}


def drives():
    for script in sorted(REPLAYS.glob("*.json")):
        last = max(change["tick"] for change in json.loads(script.read_text()))
        frames = LONGER.get(script.stem, max(last + REST, SHORTEST)) + 1
        world, sites = PLACES.get(script.stem, ("divide", ["route"]))
        for site in sites:
            yield (f"{script.stem}-{site}" if len(sites) > 1 else script.stem, script, world, site, frames)


def play(lab, side, drive, pictures):
    name, script, world, site, frames = drive
    base = OUT / f"{name}-{side}"
    command = [lab, "--headless", "--no-hud", "--map", world, "--site", site, "--script", script]
    command += ["--frames", str(frames), "--trace", base.with_suffix(".jsonl")]
    if pictures:
        command += ["--capture", base, "--sparse", "--every", "120", "--width", "960", "--height", "540"]
    else:
        command += ["--blind"]
    with TemporaryDirectory() as empty:
        run = subprocess.run(command, check=False, capture_output=True, text=True, env=os.environ | {"XDG_CACHE_HOME": empty})
    if run.returncode:
        sys.exit(f"{name} failed on {lab}: {run.stderr.strip()[-400:]}")
    return base.with_suffix(".jsonl").read_text().splitlines(), sorted(base.glob("*.png")) if pictures else []


def compare(old, new):
    """What to say about two runs, and whether they are the same."""
    (ticks, shots), (ticks_new, shots_new) = old, new
    pairs = enumerate(zip(ticks, ticks_new))
    first = next((i for i, (a, b) in pairs if a != b), None)
    if first is None and len(ticks) == len(ticks_new):
        same, say = True, f"{len(ticks)} ticks equal"
    elif first is None:
        same, say = False, f"{len(ticks)} ticks against {len(ticks_new)}"
    else:
        a, b = json.loads(ticks[first]), json.loads(ticks_new[first])
        ends = (json.loads(t[-1])["position"] for t in (ticks, ticks_new))
        apart = max(abs(p - q) for p, q in zip(*ends))
        fields = ", ".join(k for k in a if a[k] != b.get(k))
        same, say = False, f"differs from tick {first} in {fields[:120]}, ends {apart:.3g} m apart"
    if shots:
        equal = sum(p.read_bytes() == q.read_bytes() for p, q in zip(shots, shots_new))
        same = same and equal == len(shots) == len(shots_new)
        say += f", {equal} of {len(shots)} pictures equal"
    return same, say


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("old", type=Path)
    parser.add_argument("new", type=Path)
    parser.add_argument("--pictures", action="store_true")
    parser.add_argument("--only", help="names of drives, with commas")
    parser.add_argument("--jobs", type=int, default=4)
    args = parser.parse_args()
    chosen = [d for d in drives() if not args.only or d[0] in args.only.split(",")]
    OUT.mkdir(parents=True, exist_ok=True)
    differ = 0
    with ThreadPoolExecutor(args.jobs) as pool:
        runs = [[pool.submit(play, lab.resolve(), side, d, args.pictures) for side, lab in (("old", args.old), ("new", args.new))] for d in chosen]
        for drive, (old, new) in zip(chosen, runs):
            same, say = compare(old.result(), new.result())
            differ += not same
            print(f"{drive[0]}: {say}", flush=True)
    sys.exit(f"{differ} of {len(chosen)} drives differ" if differ else None)


if __name__ == "__main__":
    main()
