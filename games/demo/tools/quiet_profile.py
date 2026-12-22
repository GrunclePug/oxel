"""Record load and a fresh one-second CPU sample; reject a busy timing window."""
import os
from pathlib import Path
import time
import argparse
import datetime
import subprocess

WINDOW_START = datetime.datetime.fromisoformat("2026-11-17T01:28:00-07:00")
# The original reservation was extended to cover the complete replay.
WINDOW_END = datetime.datetime.fromisoformat("2026-11-17T08:00:00-07:00")
ISLAND_PROFILE_POLICY = "reserved-2026-11-19"
RESERVATIONS = {
    "reserved-2026-11-17": (WINDOW_START, WINDOW_END),
    ISLAND_PROFILE_POLICY: (
        datetime.datetime.fromisoformat("2026-11-19T03:45:00-07:00"),
        datetime.datetime.fromisoformat("2026-11-19T07:30:00-07:00"),
    ),
}
POLICIES = ("quiet", *RESERVATIONS)


def permitted(policy, load, busy, cpus, now):
    if policy in RESERVATIONS:
        start, end = RESERVATIONS[policy]
        return start <= now < end and load[0] <= 8 and busy <= 10
    return load[0] <= cpus / 4 and busy <= 5


def sample_host():
    before, idle_before = cpu()
    time.sleep(1)
    after, idle_after = cpu()
    busy = 100 * (1 - (idle_after - idle_before) / max(1, after - before))
    load = os.getloadavg()
    now = datetime.datetime.now(datetime.timezone.utc)
    processes = subprocess.check_output(
        ["ps", "-eo", "pid,comm,pcpu", "--sort=-pcpu"], text=True
    ).splitlines()[:16]
    return now, load, busy, os.cpu_count(), processes


def preflight(out, policy):
    started = time.monotonic()
    reports = []
    while True:
        now, load, busy, cpus, processes = sample_host()
        passed = permitted(policy, load, busy, cpus, now)
        report = (f"poll: {len(reports) + 1}; time: {now.isoformat()}; policy: {policy}; passed: {passed}\n"
              f"load (1/5/15): {load}; fresh CPU busy: {busy:.2f}%; CPUs: {cpus}\n"
              "Background processes (ps lifetime CPU percentage):\n" + "\n".join(processes) + "\n")
        print(report, end="", flush=True)
        reports.append(report)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text("\n".join(reports))
        if passed:
            return
        if policy not in RESERVATIONS:
            raise SystemExit("host policy rejected; no render started")
        start, end = RESERVATIONS[policy]
        if not start <= now < end:
            raise SystemExit("reservation expired or not started; no render started")
        elapsed = time.monotonic() - started
        if load[0] <= 8 or elapsed >= 300:
            if busy > 10:
                raise SystemExit("fresh CPU contention; no render started")
            raise SystemExit("load cooldown elapsed with quiet CPU; replay deferred, no contention claim")
        # Every poll, including failed ones, stays in preflight.txt. Stop at
        # expiry even when the last host sample was quiet with lagging load.
        time.sleep(min(30, 300 - elapsed, (end - now).total_seconds()))


def cpu():
    values = [int(v) for v in Path("/proc/stat").read_text().splitlines()[0].split()[1:9]]
    return sum(values), values[3] + values[4]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("out", type=Path)
    parser.add_argument("--policy", choices=POLICIES, default="quiet")
    args = parser.parse_args()
    preflight(args.out, args.policy)


if __name__ == "__main__":
    main()
