"""Check Grounds on Linux with a discrete GPU and a warm shader cache.

    python3 tools/lab/memory.py target/play/oxel-lab

Run once after compiling shaders. Software Vulkan keeps GPU resources in the
same process, so the discrete-card budget does not apply to it.
"""

import argparse
import json
from pathlib import Path
import os
import select
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import monotonic

LIMIT = 1_500_000_000  # Peak resident bytes, including startup, on Grounds mud.
OWNER = "oxel-lab Grounds (oxel-walker coats and oxel-ground-render scans)"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("lab", type=Path)
    args = parser.parse_args()
    if not sys.platform.startswith("linux"):
        parser.error("the resident memory measurement requires Linux")

    with TemporaryDirectory() as directory:
        start = monotonic()
        command = [
            args.lab.resolve(), "--headless", "--map", "grounds", "--site", "mud",
            "--width", "1280", "--height", "720", "--sparse", "--frames", "121",
            "--from", "60", "--every", "60", "--capture", directory,
        ]
        # RUSAGE_CHILDREN can include runs from the shell that exec'd us.
        # Wait for just this PID and collect its own peak in KiB. Use a file
        # so even verbose output cannot fill a pipe while we wait.
        with (Path(directory) / "metrics").open("w+b") as output, subprocess.Popen(
            command, stdout=output
        ) as child:
            fd = os.pidfd_open(child.pid)
            try:
                if not select.select([fd], [], [], 29)[0]:
                    child.kill()
                    sys.exit(f"{OWNER} timed out after 29 s. Check shader compilation and machine load.")
            finally:
                os.close(fd)
            _, status, usage = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
            if child.returncode:
                sys.exit(f"{OWNER} exited with {child.returncode}")
            peak = usage.ru_maxrss * 1024
            seconds = monotonic() - start
            output.seek(0)
            metrics = json.load(output)
        if metrics["tick"] != 120 or not (Path(directory) / "frame-000120.png").is_file():
            sys.exit(f"{OWNER} did not draw the last picture")
        result = f"{OWNER} used {peak:,} resident bytes in {seconds:.2f} s (limit {LIMIT:,})"
        if not 0 < peak <= LIMIT:
            sys.exit(result)
        print(result)


if __name__ == "__main__":
    main()
