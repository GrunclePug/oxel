"""Summarize diagnostic CSV by route section, keeping the cold frame separate."""
import csv
from pathlib import Path
import statistics
import sys

STAGES = ("frame_ms", "tick_ms", "prepare_ms", "foliage_ms", "terrain_ms",
          "instances_ms", "shadows_ms", "world_ms", "composite_ms")


def section(tick):
    for end, name in [(1, "cold"), (10, "idle"), (480, "outbound-sprint"),
                      (510, "outbound-walk"), (570, "turn"), (1201, "return")]:
        if tick < end:
            return name
    raise ValueError(f"unexpected tick {tick}")


def summarize(rows):
    ticks = [int(r["tick"]) for r in rows]
    if ticks != list(range(len(rows))) or len(rows) not in (721, 1201):
        raise ValueError("expected a complete 721- or 1201-frame replay")
    groups = {"all": rows}
    for row in rows:
        name = section(int(row["tick"])) if len(rows) == 1201 else ("cold" if row["tick"] == "0" else "gallery")
        groups.setdefault(name, []).append(row)
    lines = ["section,frames,stage,mean_ms,p95_ms,max_ms"]
    parts = ("coverage_ms", "ground_ms", "models_ms", "bodies_ms", "water_ms")
    if "scene_copy_ms" in rows[0]:
        parts += ("scene_copy_ms", "water_pass_ms")
    stages = STAGES + (parts if any(float(r.get("ground_ms", 0)) > 0 for r in rows) else ())
    for name, group in groups.items():
        for stage in stages:
            values = sorted(float(r[stage]) for r in group)
            lines.append(f"{name},{len(group)},{stage},{statistics.mean(values):.6f},"
                         f"{values[(95 * len(values) - 1) // 100]:.6f},{values[-1]:.6f}")
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    for arg in sys.argv[1:]:
        path = Path(arg)
        with path.open() as source:
            report = summarize(list(csv.DictReader(source)))
        path.with_name("summary.csv").write_text(report)
        print(f"{path.parent}: wrote summary.csv")
