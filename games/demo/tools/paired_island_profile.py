"""Serial ABAB replays with immutable evidence and an explicit host policy.

Build first. This driver never invokes Cargo or selects a passing subset of runs.
"""
import argparse
import csv
import datetime
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess

from quiet_profile import POLICIES, RESERVATIONS, ISLAND_PROFILE_POLICY, preflight
from summarize_island_profile import summarize
from check_foliage_budget import check, mean_frame

ROOT = Path(__file__).resolve().parents[3]
DEMO = ROOT / "games/demo"
COMPONENTS = ["no-fine-terrain", "no-far-terrain", "no-foliage-meshes",
              "no-impostors", "no-water"]


def plan(mode, island_only=False):
    if mode == "water":
        return [("full", "no-water")]
    if mode == "bodies":
        return [("full", "no-bodies")]
    if mode == "components":
        return [("full", component) for component in COMPONENTS]
    if mode == "optimization":
        return [("full", "full")] + ([] if island_only else [("gallery", "gallery")])
    return [("bare", "full"), ("gallery", "gallery")]


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def executable(name):
    manifests = {"island_profile": "island-profile-build.json",
                 "foliage": "foliage-profile-build.json", "terrain": "terrain-profile-build.json"}
    manifest = ROOT / "target" / manifests[name]
    if not manifest.exists():
        raise SystemExit("run make -C games/demo island-profile-build first")
    artifacts = [json.loads(line) for line in manifest.read_text().splitlines()]
    paths = [Path(a["executable"]) for a in artifacts
             if a.get("reason") == "compiler-artifact" and a.get("target", {}).get("name") == name
             and a.get("executable")]
    if len(paths) != 1:
        raise SystemExit(f"build first; expected one {name} executable, found {paths}")
    return paths[0]


def snapshot_inputs(out):
    inputs = {}
    for source in sorted([*(DEMO / "tests/scripts").glob("*.ron"),
                          *(DEMO / "tools").glob("*.py"),
                          *(ROOT / "crates/oxel-render/src").rglob("*.rs"),
                          *(ROOT / "crates/oxel-render/src").rglob("*.wgsl"),
                          *(DEMO / "tests").glob("*.rs")]):
        inputs[str(source.relative_to(ROOT))] = digest(source)
        snapshot = out / "inputs" / source.relative_to(ROOT)
        snapshot.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, snapshot)
    return inputs


def run_timed_replay(run, policy, command, env):
    preflight(run / "preflight.txt", policy)
    reservation = RESERVATIONS.get(policy)
    timeout = None
    if policy == ISLAND_PROFILE_POLICY:
        timeout = (reservation[1] - datetime.datetime.now(datetime.timezone.utc)).total_seconds()
        if timeout <= 0:
            raise SystemExit("reservation ended before replay launch")
    with (run / "stdout.txt").open("w") as log:
        try:
            subprocess.run(command, cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT,
                           check=True, timeout=timeout)
        except subprocess.TimeoutExpired as error:
            raise SystemExit("reservation ended; incomplete replay retained; timing stopped") from error
    if reservation and datetime.datetime.now(datetime.timezone.utc) >= reservation[1]:
        raise SystemExit("reservation ended; replay retained but invalid; timing stopped")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("mode", choices=["routes", "components", "bodies", "water", "acceptance", "optimization"])
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--island-only", action="store_true")
    parser.add_argument("--world-parts", action="store_true")
    parser.add_argument("--cpu-samples", action="store_true")
    parser.add_argument("--policy", required=True, choices=POLICIES)
    parser.add_argument("--reservation", required=True, choices=["reserved"])
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    if args.world_parts and args.mode not in ("bodies", "components", "routes", "water"):
        parser.error("--world-parts is diagnostic only")
    if args.cpu_samples and args.mode != "optimization":
        parser.error("--cpu-samples is diagnostic optimization attribution only")
    if args.island_only and args.mode != "optimization":
        parser.error("--island-only applies only to optimization, never acceptance")
    if args.mode == "optimization" and args.baseline is None:
        parser.error("optimization requires --baseline with a preserved diagnostic executable")
    world_parts = args.world_parts or args.mode == "water"
    sampler = shutil.which("gprofng") if args.cpu_samples else None
    if args.cpu_samples and sampler is None:
        parser.error("--cpu-samples requires gprofng on PATH")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    # Preserve all executables before sampling or rendering. Do not overwrite old evidence.
    sources = {"diagnostic": executable("island_profile")}
    if args.mode == "optimization":
        sources["baseline"] = args.baseline.resolve()
    if args.mode == "acceptance":
        sources.update(cli=ROOT / "target/release/oxel-demo", bare=executable("foliage"))
    binaries = {}
    identities = {}
    for name, source in sources.items():
        dest = out / (name + ".bin")
        shutil.copy2(source, dest)
        binaries[name] = str(dest)
        identities[name] = {"source": str(source.relative_to(ROOT)), "sha256": digest(dest)}
    inputs = snapshot_inputs(out)
    order = [(a, b, a, b) for a, b in plan(args.mode, args.island_only)]
    metadata = {"mode": args.mode, "world_parts": world_parts, "policy": args.policy, "order": order,
                "run_count": 4 * len(order), "executables": identities, "inputs": inputs,
                "head": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()}
    if sampler:
        metadata["cpu_sampler"] = {"path": sampler, "sha256": digest(Path(sampler)),
            "version": subprocess.check_output([sampler, "--version"], text=True).strip(),
            "purpose": "clock sampling attribution only; not acceptance timings"}
    (out / "identity.json").write_text(json.dumps(metadata, indent=2) + "\n")
    (out / "source.diff").write_bytes(subprocess.check_output(["git", "diff"], cwd=ROOT))
    print(f"Declared {metadata['run_count']} replays: {order}; identities: {out / 'identity.json'}", flush=True)
    env = os.environ.copy()
    env.pop("LP_NUM_THREADS", None)
    env.pop("OXEL_PROFILE_WORLD", None)
    if world_parts:
        env["OXEL_PROFILE_WORLD"] = "1"
    failures = []
    for pair_index, variants in enumerate(order):
        reports = []
        for index, variant in enumerate(variants):
            run = out / f"pair-{pair_index + 1}-{index + 1}-{variant}"
            run.mkdir()
            env["OXEL_PROFILE_OUT"] = str(run)
            env["OXEL_PROFILE_COMPONENT"] = variant
            if args.mode == "acceptance":
                if variant == "bare":
                    command = [binaries["bare"], "--ignored", "--exact",
                               "island_without_foliage_profile", "--nocapture"]
                else:
                    script = "island" if variant == "full" else "tour"
                    command = [binaries["cli"], "headless", "--adapter", "software",
                               "--dumps", "1200" if variant == "full" else "720",
                               "--profile", "--script", str(DEMO / f"tests/scripts/{script}.input.ron"),
                               "--out", str(run)]
                    if variant == "full":
                        command.append("--island")
            else:
                test = {"full": "island_profile", "bare": "island_profile_bare",
                        "gallery": "island_profile_gallery"}.get(variant, "island_profile_components")
                binary = diagnostic_binary(binaries, args.mode, index)
                command = [binary, "--ignored", "--exact", test, "--nocapture"]
                if sampler:
                    command = [sampler, "collect", "app", "-p", "10", "-F", "off",
                               "-a", "usedldobjects", "-o", str(run / "cpu.er"), *command]
            (run / "command.json").write_text(json.dumps(command) + "\n")
            (run / "variant.json").write_text(json.dumps({
                "variant": variant, "world_parts": world_parts,
            }) + "\n")
            run_timed_replay(run, args.policy, command, env)
            if args.mode != "acceptance":
                with (run / "frames.csv").open() as source:
                    report = summarize(list(csv.DictReader(source)))
                (run / "summary.csv").write_text(report)
                print(f"{run.name}: {report.splitlines()[1]}", flush=True)
            else:
                ticks = 720 if variant == "gallery" else 1200
                golden = "tour" if variant == "gallery" else "island"
                if (run / f"state-{ticks:06}.ron").read_bytes() != (DEMO / f"tests/golden/{golden}-{ticks}.ron").read_bytes():
                    raise SystemExit(f"{run}: exact final dump mismatch")
                reports.append(mean_frame(run / "profile.txt", 721 if variant == "gallery" else 1201))
        if args.mode == "acceptance":
            if pair_index == 0:
                island_reports = reports
            else:
                for i in (0, 2):
                    try:
                        check(island_reports[i + 1], island_reports[i], reports[i + 1])
                        check(island_reports[i + 1], island_reports[i], reports[i])
                    except ValueError as error:
                        failures.append(str(error))
    if failures:
        raise SystemExit("; ".join(failures))


def diagnostic_binary(binaries, mode, index):
    """Optimization always alternates preserved baseline A and current candidate B."""
    return binaries["baseline" if mode == "optimization" and index % 2 == 0 else "diagnostic"]


if __name__ == "__main__":
    main()
