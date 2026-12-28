# /// script
# requires-python = ">=3.11"
# dependencies = ["matplotlib>=3.8"]
# ///
"""Plot full wheel from rest or after seven seconds ahead, in the boat's own waves."""

import csv
import subprocess
from pathlib import Path
from statistics import fmean

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt

OUT = Path("target/captures/boat")
TRIAL = Path("target/play/examples/trial")


def draw(test: str) -> None:
    title = {
        "lever": "2.2 MW installed, varying lever travel",
        "power": "Full throttle, 100% = 2.2 MW installed",
        "launch": "Full throttle from rest, 100% = 2.2 MW installed",
    }[test]
    start = 0 if test == "launch" else 7
    fig, axes = plt.subplots(2, 1, sharex=True, figsize=(11, 6), layout="constrained")
    fig.suptitle(
        f"Full wheel  /  {title}",
        fontsize=16, weight="bold",
    )
    axes[0].axhspan(10, 25, color="#e0f2e9")
    axes[0].text(0.4 - start, 22, "Planing target", color="#26674e", fontsize=10)
    for share, colour in zip((25, 50, 100), ("#116e86", "#ad4e16", "#56349f"), strict=True):
        power = 2200000 if test == "lever" else 22000 * share
        lever = share / 100 if test == "lever" else 1
        data = subprocess.check_output(
            [TRIAL, "trace=20", f"straight={start}", f"engine/total power={power}", f"lever={lever}"], text=True
        )
        (OUT / f"{test}-{share}.csv").write_text(data)
        rows = list(csv.DictReader(data.splitlines()))
        times = [float(r["time"]) for r in rows]
        for ax, key in zip(axes, ("inward", "rate"), strict=True):
            values = [float(r[key]) for r in rows]
            mean = fmean(y for t, y in zip(times, values, strict=True) if t > 15)
            ax.plot(times, values, color=colour, lw=1.5, label=f"{share}%   {mean:.1f}")
    for ax, label in zip(axes, ("Inward lean (°)", "Turn rate (°/s)"), strict=True):
        ax.set_ylabel(label)
        ax.axvline(0, color="#364652", lw=1, ls="--")
        ax.grid(axis="y", alpha=0.22)
        ax.spines[["right", "top"]].set_visible(False)
        ax.legend(title="Last 5 s mean", loc="center left", bbox_to_anchor=(1, 0.5), frameon=False)
    axes[1].set(xlim=(-start, 20), xlabel="Seconds from wheel order")
    fig.savefig(OUT / f"{test}.png", dpi=135)
    plt.close(fig)


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    for test in ("power", "lever", "launch"):
        draw(test)
