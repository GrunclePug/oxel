# /// script
# requires-python = ">=3.11"
# dependencies = ["matplotlib>=3.8"]
# ///
"""Plot the contact line and discharges from the same world ticks as whitewater."""

import csv
import subprocess
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt

out = Path("target/captures/boat-5")
out.mkdir(parents=True, exist_ok=True)
data = subprocess.check_output(["target/play/examples/strips"], text=True)
(out / "strips.csv").write_text(data)
rows = [{k: float(v) for k, v in r.items()} for r in csv.DictReader(data.splitlines())]
fig, axes = plt.subplots(2, 3, figsize=(12, 6.5), layout="constrained", height_ratios=[1.5, 1])
fig.suptitle("Where the accelerating hull meets the water   /   2.2 MW", weight="bold", fontsize=16)
for col, target in enumerate([40, 60, 85]):
    run = [r for r in rows if r["target"] == target]
    top, profile = axes[:, col]
    rate = sum(r["litres_s"] for r in run)
    top.set_title(f"{run[0]['kmh']:.1f} km/h    ·    {run[0]['keel']:.1f} m wet    ·    {rate:.0f} L/s", fontsize=11)
    for side, colour in [(1, "#016c76"), (-1, "#844526")]:
        part = [r for r in run if r["side"] == side]
        x = [r["root_z"] for r in part]
        y = [r["root_x"] for r in part]
        top.fill_between(x, [r["inner_x"] for r in part], y, color="#cde4e7")
        top.plot(x, y, color=colour, lw=2)
        for r in part:
            if r["litres_s"] < 0.01:
                continue
            top.annotate("", xy=(r["chine_z"] + r["vz"] * 0.1, r["chine_x"] + r["vx"] * 0.1),
                         xytext=(r["chine_z"], r["chine_x"]),
                         arrowprops={"color": colour, "arrowstyle": "->", "lw": 1.2})
            top.plot([r["root_z"],r["chine_z"]],[r["root_x"],r["chine_x"]], lw=0.8, color=colour, alpha=0.5)
        profile.bar([z - side * 0.09 for z in x], [r["litres_s"] for r in part], 0.18, color=colour,
                    label="Port" if side == 1 else "Starboard")
    top.set(aspect="equal", xlim=(-0.25, 10), ylim=(-3.3, 3.3))
    top.axhline(0, color="#617279", lw=0.6)
    profile.set(xlim=(-0.25, 10), ylim=(0, 1.12*max(r["litres_s"] for r in rows)), xlabel="From transom (m)")
    for ax in (top, profile):
        ax.grid(alpha=0.18)
        ax.set_axisbelow(True)
        ax.spines[["right","top"]].set_visible(False)
axes[0,0].set_ylabel("Across the keel (m)")
axes[1,0].set_ylabel("Sheet flow per strip (L/s)")
axes[1,2].legend(frameon=False, fontsize=9)
fig.supxlabel("Arrows show 0.1 s of outlet velocity in hull axes. Flow is measured before adhesion.", fontsize=10)
fig.savefig(out / "strips.png", dpi=150)
