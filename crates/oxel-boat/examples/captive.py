# /// script
# requires-python = ">=3.11"
# dependencies = ["matplotlib>=3.8"]
# ///
"""uv run captive.py DIRECTORY with the paired CSVs from the boat examples."""
import csv
import json
import math
import sys
from pathlib import Path

import matplotlib
matplotlib.use("Agg")
from matplotlib import pyplot as plt

root = Path(sys.argv[1])
old, new, ref, muted = "#c85b30", "#006c80", "#292e3f", "#8376a3"
plt.rcParams.update({
    "axes.spines.top": False, "axes.spines.right": False,
    "axes.edgecolor": "#a1a7aa", "axes.grid": True, "grid.alpha": .19,
    "axes.axisbelow": True, "text.color": ref, "lines.linewidth": 2,
})


def rows(name, **filters):
    def number(cell):
        try:
            return float(cell)
        except ValueError:
            return cell

    with (root / f"{name}.csv").open() as stream:
        data = [{k: number(v) for k, v in r.items()} for r in csv.DictReader(stream)]
    return [r for r in data if all(r[k] == v for k, v in filters.items())]


def sheet(n, m, title, note, height, width=11):
    fig, axes = plt.subplots(n, m, figsize=(width, height), squeeze=False)
    fig.subplots_adjust(top=1-1.1/height, left=.09, right=.97, bottom=.83/height,
                        wspace=.33, hspace=.34)
    fig.text(.09, 1-.4/height, title, fontsize=16, weight="bold")
    fig.text(.09, .17/height, note, fontsize=9)
    return fig, axes


def save(fig, ax, name):
    handles, labels = ax.get_legend_handles_labels()
    fig.legend(handles, labels, loc="upper left", ncol=len(labels), frameon=False,
               bbox_to_anchor=(.08, 1-.49/fig.get_figheight()), fontsize=9)
    fig.savefig(root / f"{name}.png", dpi=145)
    plt.close(fig)


def line(ax, data, x, y, label, color, style="-"):
    ax.plot([r[x] for r in data], [r[y] for r in data], style, label=label, c=color, ms=4)


metrics = [("cl", "Lift / qB²"), ("cp_b", "Pressure centre / B"),
           ("chine_b", "Wet chine / B"), ("keel_b", "Wet keel / B"), ("cd", "Drag / qB²")]
fig, grid = sheet(5, 3, "Captive tow    /    0.31 m at the transom, 2.8 m beam",
                  "No propulsion. Pressure centre measured forward from the transom. Savitsky (1964) uses a straight 13° prism and ITTC friction.", 12)
for col, trim in enumerate([2, 4, 6]):
    grid[0, col].set_title(f"{trim}° trim")
    for ax, (key, title) in zip(grid[:, col], metrics):
        for source, run, label, color, style in [
                ("after", "Savitsky", "Savitsky", ref, "--"),
                ("after", "prism", "13° prism", "#a6a994", ":"),
                ("after", "boat", "Launch, no waves", muted, "-"),
                ("before", "wake", "Own wake, before", old, ".-"),
                ("after", "wake", "Own wake, after", new, ".-")]:
            data = rows("captive-" + source, run=run, draft=.31, trim=trim)
            line(ax, data, "kmh", key, label, color, style)
        if col == 0:
            ax.set_ylabel(title)
        ax.set_xticks([40, 60, 80, 100, 110])
    grid[-1, col].set_xlabel("Tow speed (km/h)")
save(fig, grid[0, 0], "captive")

fig, grid = sheet(2, 2, "Where the lift comes from    /    4° trim, 0.31 m draught",
                  "λ is the mean wet keel and chine length in beams. The static term is the floating load in the solver and the low-speed increment in the fit.", 7.3)
for source, run, name, color, style in [
        ("after", "Savitsky", "Savitsky", ref, "--"),
        ("after", "boat", "Launch, no waves", muted, "-"),
        ("before", "wake", "Own wake, before", old, ".-"),
        ("after", "wake", "Own wake, after", new, ".-")]:
    data = rows("captive-" + source, run=run, draft=.31, trim=4)
    for row in data:
        row["mean"] = (row["keel_b"] + row["chine_b"]) / 2
        row["dynamic"] = (row["cl"] - row["static_cl"]) / row["mean"]
    for ax, (key, label) in zip(grid.flat, [("mean", "Wet length λ"), ("dynamic", "(Lift − static) / qB²λ"),
                                            ("static_cl", "Static / qB²"), ("cp_b", "Pressure centre / B")]):
        line(ax, data, "kmh", key, name, color, style)
        ax.set(xlabel="Tow speed (km/h)", ylabel=label)
save(fig, grid[0, 0], "lift")

fig, grid = sheet(2, 2, "Langley tank    /    18 captive tows, 20° deadrise",
                  "Chambliss & Boyd (1953), NACA TN 2876, table I. Draught inferred from measured wet keel. Grey diagonal marks agreement.", 8)
measured = rows("captive-after", run="NACA")
for ax, (key, label) in zip(grid.flat, metrics[:3] + metrics[-1:]):
    x = [r[key] for r in measured]
    ax.axline((0, 0), slope=1, color="#b4b4b4", lw=1)
    for state, run, name, color, marker in [
            ("before", "model", "Before", old, "x"), ("after", "model", "After", new, "o"),
            ("after", "fit", "Savitsky extrapolated", ref, "+")]:
        data = rows("captive-" + state, run=run)
        ax.scatter(x, [r[key] for r in data], color=color, marker=marker, label=name, s=24)
    ax.set(xlabel=f"Tank   ·   {label}", ylabel="Calculated", xlim=(0, max(x)*1.1), ylim=(0, max(x)*1.1))
save(fig, grid[0, 0], "naca")

fig, grid = sheet(3, 2, "Forced motion    /    4° trim, 0.31 m draught, 1 Hz",
                  "Heave 10 mm, pitch 0.1° about the loaded CG. Phase is the signed lag of upward force relative to the imposed displacement.", 9)
for col, (motion, load, inertia, damping) in enumerate([
        ("heave", "lift", "Added mass (kg)", "Damping (N s/m)"),
        ("pitch", "moment", "Added inertia (kg m²)", "Damping (N m s/rad)")]):
    grid[0, col].set_title(motion.title())
    for i, (key, label) in enumerate([("added_mass", inertia), ("damping", damping), ("lag_deg", "Lift lag (°)")]):
        ax = grid[i, col]
        for name, color in [("before", old), ("after", new)]:
            data = rows("response-" + name, motion=motion, load="lift" if i == 2 else load, hz=1)
            line(ax, data, "kmh", key, name.title(), color, "o-")
        ax.set_ylabel(label)
    grid[-1, col].set_xlabel("Tow speed (km/h)")
save(fig, grid[0, 0], "response")

fig, grid = sheet(2, 3, "Fridsma    /    pitch swing across the observed boundary",
                  "R-1275 (1969), upper trim limits. Labels give figure and CG (% length from stem). Vertical line marks the 2° simulation criterion.", 9.5)
for panels, suffix, window in zip(grid, ["", "-long"], ["6–8 s", "14–16 s"]):
    for ax, ratio in zip(panels, [.9, 1., 1.1]):
        for name, color, marker in [("before", old, "x"), ("after", new, "o")]:
            data = rows(f"limits{suffix}-{name}", speed_ratio=ratio)
            ax.scatter([r["swing_deg"] for r in data], range(len(data)), marker=marker, label=name.title(), color=color)
        labels = [f"{r['figure']:g}  /  {r['lcg']:g}" for r in data]
        ax.set_yticks(range(len(data)), labels)
        ax.invert_yaxis()
        ax.axvline(2, c=ref, ls="--", lw=1)
        ax.set(title=f"{ratio:.0%} of limit   ·   {window}", xlabel="Pitch swing (°)", xlim=(-.5, 13))
save(fig, grid[0, 0], "limits")

fig, grid = sheet(2, 2, "Free launch    /    same 2.2 MW load at three speeds",
                  "Last 6 s of a 24 s run. Only the throttle regulates speed. Savitsky assumes a straight prism and a thrust line through the CG.", 7)
for ax, (key, label) in zip(grid.flat, [("draught_m","Draught (m)"), ("trim_deg","Trim (°)"),
                                        ("keel_m","Wet keel (m)"), ("trim_span_deg","Pitch swing (°)")]):
    for source, run, name, color, style in [
            ("after", "Savitsky", "Savitsky", ref, "--"),
            ("before", "powered", "Before", old, "o-"),
            ("after", "powered", "After", new, "o-")]:
        if key != "trim_span_deg" or run != "Savitsky":
            line(ax, rows("planing-" + source, run=run), "target_kmh", key, name, color, style)
    ax.set(ylabel=label, xticks=[40, 60, 85], xlabel="Speed (km/h)")
save(fig, grid[0, 0], "planing")

# Optional raw lab traces for either power. The loaded CG is printed by launch.
for name, trace, power in zip(["lake-after", "double"], sys.argv[2:], [2.2, 4.4]):
    [centre] = rows("centres", mw=power)
    cy, cz = centre["cg_y"], centre["cg_z"]
    with Path(trace).open() as stream, (root / f"{name}.csv").open("w") as target:
        table = csv.writer(target, lineterminator="\n")
        table.writerow(["tick", "time_s", "kmh", "trim_deg", "draught_below_still_water_m"])
        for line_text in stream:
            frame = json.loads(line_text)
            if not 0 < frame["tick"] < 425:
                continue
            boat = next(c for c in frame["crafts"] if c["key"] == "boat")
            x, y, z, w = boat["orientation"]
            vx, _, vz = boat["velocity"]
            rise = 2 * (y*z - w*x)
            draft = cy*(1-2*(x*x+z*z)) + cz*rise - boat["position"][1]
            table.writerow([frame["tick"], frame["time"], 3.6*math.hypot(vx, vz),
                            math.degrees(math.asin(rise)), draft])

fig, grid = sheet(3, 1, "Lake launch    /    full throttle from tick 5",
                  "Lake, slip. Straight section ends before the wheel goes over. Draught is measured at the transom keel below still water.", 8)
for ax, (key, label) in zip(grid.flat, [("kmh", "Speed (km/h)"), ("trim_deg", "Trim (°)"),
                                        ("draught_below_still_water_m", "Draught (m)")]):
    for source, name, color in [("lake-before","2.2 MW before", old), ("lake-after","2.2 MW after", new),
                                ("double","4.4 MW after", muted)]:
        line(ax, rows(source), "tick", key, name, color)
    ax.set(ylabel=label, xlim=(1,424))
grid[2, 0].axhline(0, c=ref, ls="--", lw=1)
grid[2, 0].set_xlabel("Lab tick at 60 Hz")
save(fig, grid[0, 0], "launch")

fig, grid = sheet(3, 1, "Flight and re-entry    /    4.4 MW at full throttle",
                  "At 5 s an impulse of mass × 6 m/s acts at the CG. Acceleration excludes the imposed shove. Flat 12 m lake, own waves active.", 8)
for ax, (key, label) in zip(grid.flat, [("length", "Wet keel (m)"), ("vertical_ms", "Vertical speed (m/s)"),
                                        ("vertical_g", "Acceleration (g)")]):
    for hz, color in [(30, muted), (60, new), (120, old)]:
        points = rows("slam", mw=4.4, hz=hz)
        if key == "vertical_g":
            points = [r for r in points if not 5 * hz <= r["tick"] < 5 * hz + hz // 30]
        line(ax, points, "t", key, f"{hz} Hz", color)
    ax.set(ylabel=label, xlim=(4.75, 8.5))
grid[2, 0].set_xlabel("Elapsed time (s)")
save(fig, grid[0, 0], "slam")
