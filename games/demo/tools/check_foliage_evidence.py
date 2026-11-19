"""Validate preserved acceptance evidence without rendering or modifying it."""
import datetime
import hashlib
import json
import math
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
    print("Recorded 32-CPU host with owner background present; unadjusted means, no pooling or deductions.")
    print("40 ms remains the island goal; WP-0119 profiles the remaining gap.")


def load_record(path):
    document = path.read_text(encoding="utf-8")
    return json.loads(document.split("<!-- WP-0061 acceptance record -->\n```json\n", 1)[1].split("\n```", 1)[0])


def validate_record(record):
    """Check a dated archive, independently of build output or current sources."""
    identity = record["identity"]
    if (record["date"] != "2026-11-17" or not record["owner_background_present"]
            or identity["mode"] != "acceptance" or identity["order"] != ORDER
            or identity["run_count"] != 8 or identity["world_parts"]
            or "cpu_sampler" in identity):
        raise ValueError("expected dated eight-replay standard acceptance record")
    if set(identity["executables"]) != {"cli", "bare", "diagnostic"} or not identity["inputs"]:
        raise ValueError("missing archived identities")
    hashes = [info["sha256"] for info in identity["executables"].values()]
    hashes.extend(identity["inputs"].values())
    expected_names = [f"pair-{pair}-{index}-{variant}"
                      for pair, variants in enumerate(ORDER, 1)
                      for index, variant in enumerate(variants, 1)]
    if [run["name"] for run in record["runs"]] != expected_names:
        raise ValueError("missing or reordered replay")
    means = []
    for run in record["runs"]:
        gallery = run["name"].endswith("gallery")
        ticks = 720 if gallery else 1200
        settings = run["settings"]
        if (settings != {"ticks": ticks, "resolution": "384x216", "adapter": "llvmpipe",
                         "stabilize": "on", "seed": 0, "subframes": 1}):
            raise ValueError("incorrect archived settings")
        # Validate the original dated policy and background evidence, never today's host.
        validate_preflight_text(run["preflight"], identity["policy"])
        if run["dump_sha256"] != run["golden_sha256"]:
            raise ValueError("archived exact final dump mismatch")
        hashes.extend([run["dump_sha256"], run["golden_sha256"]])
        for stage in ("cpu frame", "gpu shadows", "gpu world", "gpu composite"):
            samples, mean = run["stages"][stage]
            if samples != ticks + 1 or not math.isfinite(mean) or mean <= 0:
                raise ValueError("invalid archived stage samples or mean")
        means.append(run["stages"]["cpu frame"][1])
    if any(re.fullmatch(r"[0-9a-f]{64}", value) is None for value in hashes):
        raise ValueError("invalid archived SHA-256")
    for index in (0, 2):
        for gallery in means[4 + index:6 + index]:
            check(means[index + 1], means[index], gallery)
    print("PASS: dated 2026-11-17 record; eight complete replays with passing preflights and exact dump hashes.")
    print("Owner background present on 32 CPUs; no pooling or deductions. This does not certify the current renderer.")


if __name__ == "__main__":
    try:
        validate_record(load_record(Path(sys.argv[1])))
    except (ValueError, OSError, KeyError, IndexError) as error:
        raise SystemExit(str(error)) from error
