# /// script
# requires-python = ">=3.11"
# dependencies = ["matplotlib>=3.8"]
# ///
"""Plot the CSV from the planing example. Run with uv run planing.py path/to/trial.csv."""

import csv
from pathlib import Path
from sys import argv

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt


def plot(path: Path) -> None:
    with path.open() as stream:
        rows = list(csv.DictReader(stream))
    fig, axes = plt.subplots(1, 4, figsize=(13, 4.4))
    fig.subplots_adjust(left=0.05, right=0.98, wspace=0.28, top=0.73, bottom=0.22)
    title = "2.2 MW landing craft, own waves disabled" if path.stem == "flat" else "2.2 MW landing craft in still water"
    fig.suptitle(title, weight="bold", x=0.05, ha="left")
    for axis, (value, label) in zip(
        axes,
        [
            ("draught_m", "Transom draught (m)"),
            ("trim_deg", "Bow-up trim (°)"),
            ("keel_m", "Wetted keel length (m)"),
            ("trim_span_deg", "Peak-to-peak trim (°)"),
        ],
        strict=True,
    ):
        for run, title, colour, style in [
            ("Savitsky", "Savitsky (1964), Table 2", "#555c65", "o--"),
            ("tow", "Tow at centre of mass", "#247a9a", "s-"),
            ("powered", "Self-propelled", "#b4541c", "^-"),
        ]:
            if run == "Savitsky" and value == "trim_span_deg":
                continue
            data = sorted(
                (float(r["kmh"]), float(r[value])) for r in rows if r["run"] == run
            )
            speed, reading = zip(*data, strict=True)
            axis.plot(speed, reading, style, color=colour, lw=1.5, label=title)
        axis.set(xlabel="Speed (km/h)", xticks=[40, 60, 85])
        if value != "trim_span_deg":
            axis.set_ylim(bottom=0)
        axis.set_title(label, loc="left", fontsize=11)
        axis.grid(axis="y", alpha=0.2)
        axis.spines[["top", "right"]].set_visible(False)
    fig.legend(
        *axes[0].get_legend_handles_labels(),
        loc="upper left",
        bbox_to_anchor=(0.04, 0.92),
        ncols=3,
        frameon=False,
    )
    fig.text(
        0.05, 0.035,
        "Means and trim ranges over the last 6 s of each 24 s run. "
        "The reference assumes a straight keel and 13° deadrise.",
        fontsize=9,
    )
    fig.savefig(path.with_suffix(".png"), dpi=145)
    plt.close(fig)


if __name__ == "__main__":
    for source in argv[1:]:
        plot(Path(source))
