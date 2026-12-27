# /// script
# requires-python = ">=3.11"
# dependencies = ["matplotlib>=3.8"]
# ///
"""Plot the approach trace and repeated headless Lake drives."""
import csv
import sys
from pathlib import Path
from statistics import median

import matplotlib
matplotlib.use("Agg")
from matplotlib import pyplot as plt

root = Path(sys.argv[1])
sea, land, ink = "#00787c", "#b74e23", "#23374c"
plt.rcParams.update({
    "axes.spines.top": False, "axes.spines.right": False,
    "axes.edgecolor": "#a1a7aa", "axes.grid": True, "grid.alpha": .18,
    "axes.axisbelow": True, "text.color": ink, "lines.linewidth": 2,
})


def rows(name):
    with (root / f"{name}.csv").open() as stream:
        return list(csv.DictReader(stream))


def approach():
    data = rows("approach")
    at = next(i for i, row in enumerate(data) if row["far"] == "0")
    time = [float(row["time_s"]) - float(data[at]["time_s"]) for row in data]
    fig, axes = plt.subplots(2, 2, figsize=(11, 6.4), sharex=True)
    labels = [("z_m", "Position along course · m"), ("speed_m_s", "Speed · m/s"),
              ("trim_deg", "Bow trim · °"), ("draught_m", "Indicated draught · cm")]
    for ax, (key, title) in zip(axes.flat, labels, strict=True):
        values = [float(row[key]) * (100 if key == "draught_m" else 1) for row in data]
        start = next(i for i, t in enumerate(time) if t >= -1.5)
        ax.plot(time[start:at], values[start:at], color=sea, label="Table")
        ax.plot(time[at-1:], values[at-1:], color=land, label="Full hull")
        ax.axvline(0., ls="--", color=ink, lw=1)
        ax.set_title(title, loc="left", fontsize=11, fontweight="bold")
        ax.set_xlim(-1.5, 3.)
        ax.ticklabel_format(useOffset=False)
    fig.suptitle("Approaching a player at full throttle", x=.07, ha="left", fontsize=17, fontweight="bold")
    fig.legend(*axes[0, 0].get_legend_handles_labels(), loc="upper right", ncol=2, frameon=False)
    fig.supxlabel("Seconds from the first full hull tick     ·     162 m return radius     ·     60 Hz", fontsize=11)
    fig.tight_layout(pad=1.7)
    fig.savefig(root / "approach.png", dpi=150)


def costs():
    data = rows("measure")
    fig, axes = plt.subplots(1, 2, figsize=(10.4, 4.3))
    for ax, mode, color, title in zip(axes, ["near", "far"], [land, sea],
                                       ["Near · hull and wash", "Far · table"], strict=True):
        for y, count in enumerate(["8", "1"]):
            group = [float(r["ms"]) for r in data if (r["mode"], r["count"]) == (mode, count)]
            assert len(group) == 5
            mid = median(group)
            print(count, mode, mid, min(group), max(group))
            ax.barh(y, mid, .38, color=color, alpha=.85)
            ax.plot(group, [y] * len(group), "o", color=ink, markeredgecolor="white", ms=5)
            ax.annotate(f"{mid:.3f} ms", (mid, y + .30), ha="center", fontsize=10)
        ax.set_xlim(0., ax.get_xlim()[1] * 1.2)
        ax.set_ylim(-.4, 1.55)
        ax.set_yticks([0, 1], ["8 boats", "1 boat"])
        ax.set_title(title, loc="left", fontsize=12, fontweight="bold")
    fig.suptitle("Lake simulation time per tick", x=.095, ha="left", fontsize=17, fontweight="bold")
    fig.supxlabel("Separate scales in ms     ·     Median and five runs of 120 ticks     ·     No rendering", fontsize=10)
    fig.tight_layout(pad=1.6)
    fig.savefig(root / "cost.png", dpi=150)


def replay():
    data = rows("return")
    t = [(int(r["frame"]) - 460) / 60 for r in data]
    z = [float(r["z"]) for r in data]
    speed = [float(r["vz"]) for r in data]
    force = [60 * (b - a) for a, b in zip(speed, speed[1:])]
    # A move away leaves the previous spray and wave exchange to finish.
    # Detect the first constant load held for an entire 10 Hz interval.
    first = next(i for i in range(400, 455)
                 if max(force[i-1:i+5]) - min(force[i-1:i+5]) < 1e-5)
    fig, axes = plt.subplots(3, 1, figsize=(10, 7), sharex=True)
    for ax, values, text in zip(axes, [z, speed, [0.] + force],
                                ["Track Z · m", "Speed along Z · m/s", "Acceleration · m/s²"],
                                strict=True):
        ax.axvspan(t[first], 0, alpha=.10, color=sea)
        ax.axvline(t[first], color=sea, ls="--", lw=1)
        ax.axvline(0, color=land, ls="--", lw=1)
        ax.plot(t[370:], values[370:], color=ink, lw=1.7)
        ax.set_title(text, loc="left", fontsize=11, fontweight="bold")
    axes[2].set_xlim(-1.4, .9)
    fig.suptitle("Lake replay · leave the helm, then take it back", x=.08, ha="left",
                 fontsize=16, fontweight="bold")
    fig.supxlabel("Seconds from return to the helm     ·     Shaded interval uses the towing table", fontsize=10)
    fig.tight_layout(pad=1.6)
    fig.savefig(root / "return.png", dpi=150)


approach()
if (root / "return.csv").exists():
    replay()
if (root / "measure.csv").exists():
    costs()
