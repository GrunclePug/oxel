# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["cea==3.3.4", "cantera==3.2.0", "numpy>=2"]
# ///
"""Writes cea.tsv and cantera.tsv, the numbers that the crate is compared
with, and species.tsv, the gas data it uses. NASA CEA is
Apache-2.0, Cantera BSD-3-Clause. Run: uv run reference.py"""

import pathlib
import time
import urllib.request

import cantera as ct
import cea
import numpy as np

HERE = pathlib.Path(__file__).parent
THERMO = "https://raw.githubusercontent.com/nasa/cea/v3.3.4/data/thermo.inp"
GASES = "H H2 H2O O O2 OH HO2 H2O2 CO CO2 CH4 CH3 HCO N N2 NO NO2 NH3 HCN Ar".split()
PAIRS = {"CH4/O2": ("CH4(L)", 111.643), "H2/O2": ("H2(L)", 20.27)}


def rocket(pair, mr, pc, areas):
    fuel, t = PAIRS[pair]
    names = [fuel, "O2(L)"]
    reac = cea.Mixture(names)
    solver = cea.RocketSolver(cea.Mixture(names, products_from_reactants=True), reactants=reac)
    out = cea.RocketSolution(solver)
    w = reac.of_ratio_to_weights(np.array([0.0, 1.0]), np.array([1.0, 0.0]), mr)
    h = reac.calc_property(cea.ENTHALPY, w, np.array([t, 90.17])) / cea.R
    solver.solve(out, w, pc / 1e5, [10.0], supar=list(areas), hc=h, iac=True)
    return out


def rows():
    named = [
        ("CH4/O2", mr, pc, a)
        for mr in (2.0, 2.5, 3.0, 3.4, 3.8, 4.5)
        for pc in (1e6, 1e7, 3e7)
        for a in (10.0, 40.0, 129.0)
    ] + [("H2/O2", mr, pc, a) for mr in (4.0, 5.5, 6.0, 7.0) for pc in (4e6, 2e7) for a in (10.0, 61.0)]
    rng = np.random.default_rng(10)
    drawn = [
        ("CH4/O2", rng.uniform(1.2, 8), 10 ** rng.uniform(4.5, 7.5), 10 ** rng.uniform(0.5, 2.3)) for _ in range(150)
    ] + [("H2/O2", rng.uniform(2, 16), 10 ** rng.uniform(4.5, 7.4), 10 ** rng.uniform(0.5, 2.3)) for _ in range(100)]
    for kind, points in (("named", named), ("drawn", drawn)):
        for pair, mr, pc, area in points:
            s = rocket(pair, mr, pc, [area])
            x = {k: float(v[0]) for k, v in s.mole_fractions.items()}
            yield [kind, pair, mr, pc, area, s.T[0], s.M[0], s.gamma_s[0], s.c_star[-1], s.Isp_vacuum[-1], s.Isp[-1],
                   s.P[-1] * 1e5, s.T[-1], s.Mach[-1]] + [x.get(k, 0.0) for k in ("H2O", "CO2", "CO", "H2", "OH", "O2")]


def species():
    """NASA nine-constant fits, 200 to 6000 K, from NASA's repository."""
    text = urllib.request.urlopen(THERMO).read().decode().splitlines()
    for name in GASES:
        i = next(i for i, line in enumerate(text) if line.startswith(name + " "))
        head = text[i + 1]
        atoms = {head[j : j + 2].strip(): float(head[j + 2 : j + 8]) for j in range(10, 50, 8)}
        numbers = []
        for first in (i + 3, i + 6):
            lines = "".join(line[:80].ljust(80) for line in text[first : first + 2]).replace("D", "e")
            words = [lines[j : j + 16] for j in range(0, 160, 16)]
            numbers += [float(words[j]) for j in (0, 1, 2, 3, 4, 5, 6, 8, 9)]
        yield [name, float(head[52:65]), float(head[65:80])] + [atoms.get(e, 0.0) for e in ("C", "H", "O", "N", "AR")] + numbers


def cantera():
    """The same chamber with Cantera, as a second opinion on CEA."""
    gas = ct.Solution(thermo="ideal-gas", species=[s for s in ct.Species.list_from_file("nasa_gas.yaml") if s.name in GASES])
    for mr, pc in ((2.5, 1e6), (3.4, 1e7), (3.8, 3e7)):
        s = rocket("CH4/O2", mr, pc, [40.0])
        h = float(s.enthalpy[0]) * 1e3
        start = time.perf_counter()
        for _ in range(100):
            gas.TPY = 3000, pc, {"CH4": 1, "O2": mr}
            gas.equilibrate("TP")
            gas.HP = h, pc
            gas.equilibrate("HP")
        yield ["CH4/O2", mr, pc, s.T[0], gas.T, s.M[0], gas.mean_molecular_weight, (time.perf_counter() - start) / 100 * 1e6]


def write(name, head, lines):
    body = "\n".join("\t".join(x if isinstance(x, str) else f"{x:.9g}" for x in line) for line in lines)
    (HERE / name).write_text("# " + "\t".join(head) + "\n" + body + "\n")


if __name__ == "__main__":
    write("species.tsv", ["name", "g_per_mol", "J_per_mol_298", "C", "H", "O", "N", "Ar", "a1..a7,b1,b2 to 1000 K", "the same to 6000 K"], species())
    write("cea.tsv", "kind pair mr pc_Pa area Tc_K M_g_mol gamma_s cstar isp_vac_m_s isp_m_s pe_Pa Te_K Me H2O CO2 CO H2 OH O2".split(), rows())
    write("cantera.tsv", "pair mr pc_Pa Tc_cea Tc_cantera M_cea M_cantera us_per_solve".split(), cantera())
