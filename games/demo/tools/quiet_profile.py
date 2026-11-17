"""Record load and a fresh one-second CPU sample; reject a busy timing window."""
import os
from pathlib import Path
import sys
import time


def cpu():
    values = [int(v) for v in Path("/proc/stat").read_text().splitlines()[0].split()[1:9]]
    return sum(values), values[3] + values[4]


def main():
    before, idle_before = cpu()
    time.sleep(1)
    after, idle_after = cpu()
    busy = 100 * (1 - (idle_after - idle_before) / max(1, after - before))
    load = os.getloadavg()
    report = f"load (1/5/15): {load}; fresh CPU busy: {busy:.2f}%; CPUs: {os.cpu_count()}\n"
    print(report, end="")
    out = Path(sys.argv[1])
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(report)
    if busy > 5 or load[0] > os.cpu_count() / 4:
        raise SystemExit("busy host: coordinator must reserve a quiet window; no render started")


if __name__ == "__main__":
    main()
