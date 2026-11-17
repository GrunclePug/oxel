"""Run the full terrain and forest rotation correctness checks, without builds.

Reported GPU fixture means do not establish complete-tour budget compliance.
"""
import argparse
import datetime
import json
import os
from pathlib import Path
import shutil
import subprocess

from paired_island_profile import ROOT, digest, executable, snapshot_inputs
from quiet_profile import preflight, WINDOW_END


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--policy", required=True, choices=["quiet", "reserved-2026-11-17"])
    parser.add_argument("--reservation", required=True, choices=["reserved"])
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    cases = [("terrain", "walk_report"), ("foliage", "forest_full_rotation_and_budget")]
    binaries = {}
    for name, _ in cases:
        dest = out / (name + ".bin")
        shutil.copy2(executable(name), dest)
        binaries[name] = str(dest)
    (out / "identity.json").write_text(json.dumps({
        "purpose": "full rotation correctness; no tour performance comparison",
        "order": cases, "policy": args.policy,
        "executables": {name: digest(Path(path)) for name, path in binaries.items()},
        "tools": {p.name: digest(p) for p in Path(__file__).parent.glob("*.py")},
        "inputs": snapshot_inputs(out),
    }, indent=2) + "\n")
    (out / "source.diff").write_bytes(subprocess.check_output(["git", "diff"], cwd=ROOT))
    print(f"Declared two full rotation correctness checks: {cases}", flush=True)
    for name, test in cases:
        run = out / name
        run.mkdir()
        env = os.environ.copy()
        env.pop("LP_NUM_THREADS", None)
        env["OXEL_ROTATION_OUT"] = str(run)
        command = [binaries[name], "--ignored", "--exact", test, "--nocapture"]
        (run / "command.json").write_text(json.dumps(command) + "\n")
        preflight(run / "preflight.txt", args.policy)
        with (run / "stdout.txt").open("w") as log:
            subprocess.run(command, cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, check=True)
        if args.policy == "reserved-2026-11-17" and datetime.datetime.now(datetime.timezone.utc) >= WINDOW_END:
            raise SystemExit("reservation ended; report retained but invalid")
        print((run / "report.txt").read_text(), flush=True)


if __name__ == "__main__":
    main()
