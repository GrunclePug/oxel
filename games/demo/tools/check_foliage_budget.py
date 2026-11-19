"""Check island and gallery frame budgets and matched foliage overhead."""
import math
import re
import sys
from pathlib import Path

ISLAND_LIMIT_MS = 52.0

def mean_frame(path, frames):
    report = Path(path).read_text(encoding="utf-8")
    match = re.search(r"^cpu frame\s+(\d+)\s+(\S+)", report, re.MULTILINE)
    if match is None or int(match[1]) != frames:
        raise ValueError(f"{path}: expected {frames} CPU frame samples")
    mean = float(match[2])
    if not math.isfinite(mean) or mean <= 0:
        raise ValueError(f"{path}: invalid CPU frame mean")
    return mean


def check(forest, bare, gallery):
    overhead = forest - bare
    print(f"island: {forest:.3f} ms (limit {ISLAND_LIMIT_MS:.1f} ms, SPEC 2 moving-island exception); bare: {bare:.3f} ms; foliage: {overhead:.3f} ms (limit 15 ms)")
    print(f"gallery: {gallery:.3f} ms (limit 40 ms)")
    if forest > ISLAND_LIMIT_MS:
        raise ValueError(f"island exceeds the {ISLAND_LIMIT_MS:.1f} ms frame budget")
    if overhead > 15:
        raise ValueError("foliage exceeds the 15 ms island overhead budget")
    if gallery > 40:
        raise ValueError("gallery exceeds the 40 ms frame budget")


if __name__ == "__main__":
    if len(sys.argv) != 4:
        raise SystemExit("usage: check_foliage_budget.py FOREST BARE GALLERY")
    try:
        check(mean_frame(sys.argv[1], 1201), mean_frame(sys.argv[2], 1201), mean_frame(sys.argv[3], 721))
    except ValueError as error:
        raise SystemExit(str(error)) from error
