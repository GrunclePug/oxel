"""Check moving pickup coating time from live oxel-lab --session-log files.

Use High (quality 2), 5120 by 1440, seed 42 and a fresh store per drive.
Hold the accelerator straight ahead after the detailed picture appears.
Record 13 seconds on divide/route and 10 seconds on lake/ford. The logs
identify the vehicle and course but do not record resolution or quality.
"""

import argparse
import json
import math
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", type=Path, nargs="+")
    # A picture can contain zero, one or several simulation steps.
    courses = {("divide", "route"): [], ("lake", "ford"): []}
    for path in parser.parse_args().logs:
        with path.open() as stream:
            for row in map(json.loads, stream):
                if row["paused"] or row["speed"] <= 2 or row["craft"] != "pickup":
                    continue
                times = courses.get((row["map"], row["site"]))
                if times is not None:
                    times.extend(step["coats"] for step in row["systems_ms"])

    passed = True
    for (world, site), times in courses.items():
        if not times:
            parser.error(f"no moving pickup steps at {world}/{site}")
        total = math.fsum(times)
        mean = total / len(times)
        print(f"{world}/{site}  {total:.3f} ms / {len(times)} steps = {mean:.4f} ms/step")
        passed &= 0 < mean < 1.5
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
