"""Validate preserved acceptance evidence without rendering or modifying it."""
import datetime
import hashlib
import json
from pathlib import Path
import re
import sys

from check_foliage_budget import check, mean_frame
from quiet_profile import permitted

ROOT = Path(__file__).resolve().parents[3]
ORDER = [["bare", "full", "bare", "full"], ["gallery"] * 4]


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def validate_preflight(path, policy):
    report = path.read_text(encoding="utf-8")
    validate_preflight_text(report, policy)


def validate_preflight_text(report, policy):
    # Earlier cooldown polls may fail. Validate the final fresh sample.
    final = report.rsplit("poll: ", 1)[-1]
    header = re.search(r"time: ([^;]+); policy: ([^;]+); passed: True\n", final)
    sample = re.search(r"load \(1/5/15\): \(([^)]+)\); fresh CPU busy: ([\d.]+)%; CPUs: (\d+)", final)
    if header is None or sample is None or "Background processes" not in final or "COMMAND" not in final:
        raise ValueError("missing passing preflight/process evidence")
    load = tuple(float(value) for value in sample[1].split(","))
    if len(load) != 3 or header[2] != policy or not permitted(
        policy, load, float(sample[2]), int(sample[3]), datetime.datetime.fromisoformat(header[1])
    ):
        raise ValueError("invalid saved host policy sample")


def validate_replay(run, policy, variant, root):
    validate_preflight(run / "preflight.txt", policy)
    ticks = 720 if variant == "gallery" else 1200
    golden = "tour" if variant == "gallery" else "island"
    if (run / f"state-{ticks:06}.ron").read_bytes() != (root / f"games/demo/tests/golden/{golden}-{ticks}.ron").read_bytes():
        raise ValueError(f"{run}: exact final dump mismatch")
    metadata = (run / "run.txt").read_text()
    if (f"ticks: {ticks}\n" not in metadata or "resolution: 384x216\n" not in metadata
            or "adapter: llvmpipe" not in metadata or "stabilize: on\n" not in metadata):
        raise ValueError(f"{run}: incorrect replay settings")
    return mean_frame(run / "profile.txt", ticks + 1)


def validate(out, root=ROOT):
    identity = json.loads((out / "identity.json").read_text())
    if (identity["mode"] != "acceptance" or identity["order"] != ORDER
            or identity["run_count"] != 8 or identity["world_parts"]
            or "cpu_sampler" in identity):
        raise ValueError("expected eight standard acceptance replays in declared order")
    for name, info in identity["executables"].items():
        if digest(out / (name + ".bin")) != info["sha256"]:
            raise ValueError(f"{name}: preserved executable hash mismatch")
    if set(identity["executables"]) != {"cli", "bare", "diagnostic"}:
        raise ValueError("missing preserved executable identity")
    for name, expected in identity["inputs"].items():
        if digest(out / "inputs" / name) != expected:
            raise ValueError(f"{name}: preserved input hash mismatch")
    reports = []
    for pair, variants in enumerate(ORDER, 1):
        means = []
        for index, variant in enumerate(variants, 1):
            run = out / f"pair-{pair}-{index}-{variant}"
            means.append(validate_replay(run, identity["policy"], variant, root))
        reports.append(means)
    # Check each full replay separately, both matched overheads, and all four galleries.
    for index in (0, 2):
        for gallery in reports[1][index:index + 2]:
            check(reports[0][index + 1], reports[0][index], gallery)
    print("PASS: eight complete replays; saved preflights, identities and exact dumps verified.")


if __name__ == "__main__":
    try:
        validate(Path(sys.argv[1]))
    except (ValueError, OSError, KeyError, IndexError) as error:
        raise SystemExit(str(error)) from error
