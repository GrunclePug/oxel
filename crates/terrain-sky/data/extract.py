"""Makes most of the CSV files beside this script from the raw files that were downloaded.

    uv run --with netCDF4 --with numpy python -I extract.py RAW_FOLDER [RAW_FOLDER ...]

Each raw file is found by name, in any folder below those given. SOURCES says
where it comes from. us76.csv and hills.csv are typed from scanned pages, so
this script does not make them, nor earth.csv, winter.csv, winter-seen.csv and
what is in bodies.
"""

import csv
import io
import json
import math
import statistics as st
import sys
import zipfile
from collections import Counter, defaultdict
from datetime import datetime, timedelta
from pathlib import Path

import netCDF4
import numpy as np

HERE = Path(__file__).resolve().parent
NMSU = "https://atmos.nmsu.edu"
NCEP = "https://downloads.psl.noaa.gov/Datasets/ncep.reanalysis.derived"
CRN = "https://www.ncei.noaa.gov/pub/data/uscrn/products"
SOURCES = {
    "vl1.txt": f"{NMSU}/data_and_services/atmospheres_data/MARS/viking/entry_profiles.html",
    "vl2.txt": f"{NMSU}/data_and_services/atmospheres_data/MARS/viking/entry_profiles.html",
    "PHXPROFILES.TAB": f"{NMSU}/PDS/data/PDS4/PHX/ase_bundle/",
    "las_low_atm_state.csv": f"{NMSU}/PDS/data/PDS4/pv_sed_bundle/data_atm_struct/",
    "sas_*_atm_state.csv": f"{NMSU}/PDS/data/PDS4/pv_sed_bundle/data_atm_struct/",
    "hasi_d.tab": f"{NMSU}/PDS/data/hphasi_0001/DATA/PROFILES/HASI_L4_ATMO_PROFILE_DESCEN.TAB",
    "hasi_e.tab": f"{NMSU}/PDS/data/hphasi_0001/DATA/PROFILES/HASI_L4_ATMO_PROFILE_ENTRY.TAB",
    "yuma.txt": f"{CRN}/hourly02/2022/CRNH0203-2022-AZ_Yuma_27_ENE.txt",
    "mercury.txt": f"{CRN}/hourly02/2022/CRNH0203-2022-NV_Mercury_3_SSW.txt",
    "bodega.txt": f"{CRN}/hourly02/2022/CRNH0203-2022-CA_Bodega_6_WSW.txt",
    "CRNS0101-05-2022-*.txt": f"{CRN}/subhourly01/2022/",
    "rems.json": "https://mars.nasa.gov/rss/api/?feed=weather&category=msl&feedtype=json",
    "fog.zip": "https://wgms.ch/downloads/DOI-WGMS-FoG-2026-02-10.zip",
    "air.nc": f"{NCEP}/pressure/air.mon.ltm.1991-2020.nc",
    "hgt.nc": f"{NCEP}/pressure/hgt.mon.ltm.1991-2020.nc",
    "rhum.nc": f"{NCEP}/pressure/rhum.mon.ltm.1991-2020.nc",
    "wspd.nc": f"{NCEP}/pressure/wspd.mon.ltm.1991-2020.nc",
    "hgtsfc.nc": f"{NCEP}/surface/hgt.sfc.nc",
    "gpcp.nc": "https://downloads.psl.noaa.gov/Datasets/gpcp/precip.mon.ltm.1991-2020.nc",
    "m2.csv": "https://midcdmz.nlr.gov/apps/data_api.pl?site=NWTC&begin=20190101&end=20190131",
    "leipzig_neutral.txt": "https://zenodo.org/records/4090378",
}


def find(name):
    for root in sys.argv[1:]:
        hits = sorted(Path(root).rglob(name))
        if hits:
            return hits[0]
    raise SystemExit(f"{name} is in none of the folders given. It comes from {SOURCES.get(name, '?')}")


def fmt(x, digits=5):
    if x is None or x == "":
        return ""
    if isinstance(x, str):
        return x
    if isinstance(x, (float, np.floating)):
        return "" if math.isnan(x) else f"{x:.{digits}g}"
    return str(x)


def write(name, comment, header, rows, digits=5):
    header = header.split(",")
    with open(HERE / name, "w", newline="") as f:
        f.write(f"# {comment}\n")
        w = csv.writer(f, lineterminator="\n")
        w.writerow(header)
        for r in rows:
            if isinstance(r, dict):
                unknown = set(r) - set(header)
                assert not unknown, unknown
                r = [r.get(h, "") for h in header]
            assert len(r) == len(header), r
            w.writerow([fmt(x, digits) for x in r])
    print(f"{name}: {len(rows)} rows, {(HERE / name).stat().st_size} bytes")


def numbers(line):
    try:
        return [float(x) for x in line.replace(";", " ").split()]
    except ValueError:
        return []


def nearest(rows, key, targets, reach):
    """The row nearest to each target, once, in the order of the targets."""
    out, seen = [], set()
    for t in targets:
        i = min(range(len(rows)), key=lambda k: abs(rows[k][key] - t))
        if abs(rows[i][key] - t) <= reach and i not in seen:
            seen.add(i)
            out.append(rows[i])
    return out


# Mars ---------------------------------------------------------------------

MARS_SPIN = 7.0882e-5  # rad/s
R_MARS_AIR = 191.18  # J/kg/K, Seiff and Kirk 1977
# K is cos(latitude) * sin(heading), constant along a great circle. Viking 1:
# heading 54.17 at 12.68 N. Viking 2: from the published speeds at 244 km, 4612.1
# against the stars and 4477 against the air. Heading from entry point to landing
# point gives 0.549.
VIKING = {
    "viking1": dict(file="vl1.txt", ground=-1.49, radius=3389.38, lat=17.5, k=0.791),
    "viking2": dict(file="vl2.txt", ground=-2.45, radius=3381.88, lat=44.0, k=0.560),
}
MARS_FACTS = [
    ("viking1", "entry_mass", 980.9, "kg", "viking-perf table V-13, from pounds; tp1793 uses 980.8"),
    ("viking2", "entry_mass", 980.4, "kg", "viking-perf table V-13, from pounds"),
    ("viking1", "diameter", 3.5, "m", "tp1793 figure 2 and edquist06; area 9.62 m2; cone of 70 deg"),
    ("viking2", "diameter", 3.5, "m", "the same shell"),
    ("viking1", "drag_coefficient", 1.6, "1", "tp1793, read off figures; 1.55 to 1.65 from 30 to 80 km"),
    ("viking1", "drag_coefficient_100km", 1.85, "1", "tp1793, read off a figure"),
    ("viking1", "drag_coefficient_free_molecular", 2.6, "1", "tp1793, read off a figure, 2.5 to 2.7 above 140 km; seiff77 used 2.0"),
    ("viking1", "lift_over_drag", 0.18, "1", "tp1793, at an angle of attack of -11.1 deg, lift upwards"),
    ("viking1", "entry_speed_stars", 4609.9, "m/s", "at 244 km, against the stars, 16.99 deg downwards; viking-perf"),
    ("viking1", "entry_speed_air", 4418, "m/s", "at 244 km, against the air; seiff77"),
    ("viking2", "entry_speed_stars", 4612.1, "m/s", "at 244 km, against the stars, 17.08 deg downwards; viking-perf"),
    ("viking2", "entry_speed_air", 4477, "m/s", "at 244 km, against the air; seiff77"),
    ("viking1", "parachute_height", 5874, "m", "viking-perf table V-5, radar height above ground; seiff77 gives 5800"),
    ("viking2", "parachute_height", 5860, "m", "viking-perf table V-5; seiff77 gives 5920"),
    ("viking1", "parachute_speed", 232.6, "m/s", "viking-perf table V-5, against the air, Mach 1.1"),
    ("viking2", "parachute_speed", 237.1, "m/s", "viking-perf table V-5, against the air, Mach 1.1"),
    ("viking1", "ground_height", -1490, "m", "seiff77, above the reference ellipsoid, +-240"),
    ("viking2", "ground_height", -2450, "m", "seiff77, above the reference ellipsoid, +-320"),
    ("viking1", "latitude", 22.46, "deg", "viking-perf figure 11-3; 1976-07-20, 16:13 local time"),
    ("viking2", "latitude", 47.96, "deg", "viking-perf figure 11-4; 1976-09-03, 09:49 local time"),
    ("phoenix", "entry_mass", 572.743, "kg", "phx-report"),
    ("phoenix", "diameter", 2.65, "m", "phx-report"),
    ("phoenix", "entry_speed_stars", 5600.34, "m/s", "phx-report table 2, at 145.9 km, 13.01 deg downwards"),
    ("phoenix", "entry_speed_air", 5516.7, "m/s", "first row of the set, at 145.9 km"),
    ("phoenix", "parachute_height", 13540, "m", "phx-report table 4, +-380"),
    ("phoenix", "parachute_speed", 390.9, "m/s", "phx-report table 4, against the air, +-1.5, Mach 1.703"),
    ("phoenix", "latitude", 68.24, "deg", "phx-report table 5; 2008-05-25, solar longitude 76"),
    ("all", "gas_constant", R_MARS_AIR, "J/kg/K", "seiff77; molar mass 43.49"),
]
# Seiff and Kirk 1977, table 3, Viking 2: height above the ground km, mb, K, kg/m3, extrapolated.
VIKING2_LOW = [
    (0.0, 7.820, 225.6, .01813, 1), (0.5, 7.48, 225.1, .01738, 1), (1.0, 7.16, 224.6, .01667, 1),
    (1.5, 6.853, 224.0, .01600, 0), (2.0, 6.564, 223.6, .01536, 0), (2.5, 6.282, 223.1, .01473, 0),
    (3.0, 6.015, 222.6, .01413, 0), (3.5, 5.747, 222.1, .01353, 0), (4.0, 5.483, 221.6, .01294, 0),
    (4.5, 5.222, 221.2, .01235, 1),
]


def air_speed(probe, v, z_km, sin_down):
    p = VIKING[probe]
    r = (p["radius"] + z_km - p["ground"]) * 1000
    u = MARS_SPIN * r * math.cos(math.radians(p["lat"]))
    level = math.sqrt(1 - sin_down**2)
    return math.sqrt(v * v + u * u - 2 * v * level * MARS_SPIN * r * p["k"])


def viking(probe):
    p = VIKING[probe]
    text = find(p["file"]).read_text(errors="replace")
    # Two numbers of the Viking 2 file are mistyped.
    lines = text.replace(" ,464815E-05", " .464815E-05").replace(".158953W-04", ".158953E-04").splitlines()
    data = [(numbers(x), x) for x in lines]
    fast = [v for v, _ in data if len(v) >= 6 and v[1] > 1100]
    out = []
    for i, v in enumerate(fast):
        a, b = fast[max(0, i - 4)], fast[min(len(fast) - 1, i + 4)]
        # Rows are 0.5 s apart; the times of Viking 1 are rounded to whole seconds.
        steps = min(len(fast) - 1, i + 4) - max(0, i - 4)
        down = (a[2] - b[2]) * 1000 / (steps * 0.5) / v[1]
        out.append(dict(part="profile", probe=probe, phase="entry", z_ref_km=v[2], t_s=v[0], t_K=v[5], p_Pa=v[4] * 100,
                        rho_kg_m3=v[3], speed_listed_m_s=v[1], speed_air_m_s=air_speed(probe, v[1], v[2], down), down_m_s=down * v[1]))
    rows = nearest(out, "z_ref_km", [120 - 1.5 * k for k in range(63)], 0.8)
    if probe == "viking1":
        phase = "slowing down"
        for v, text in data:
            if "EXTRAPOLATION" in text:
                phase = "extrapolated"
            elif "PARACHUTE" in text:
                phase = "parachute"
            elif "RETRO" in text:
                break
            if phase == "slowing down" and len(v) >= 6 and 100 < v[1] <= 1100:
                rows.append(dict(part="profile", probe=probe, phase=phase, z_ref_km=v[2], t_s=v[0], t_K=v[5], p_Pa=v[4] * 100,
                                 rho_kg_m3=v[3], speed_listed_m_s=v[1], speed_air_m_s=v[1]))
            elif phase == "extrapolated" and len(v) == 4 and v[0] < 10:
                # The file calls all of these extrapolated. In table 3 of the paper only the ends are.
                inner = 1.4 < v[0] - p["ground"] < 4.1
                rows.append(dict(part="profile", probe=probe, phase="parachute" if inner else phase, z_ref_km=v[0], t_K=v[3], p_Pa=v[2] * 100, rho_kg_m3=v[1], note="seiff77 table 3"))
            elif phase == "parachute" and len(v) >= 5 and v[0] > 1e4:
                rows.append(dict(part="profile", probe=probe, phase=phase, z_ref_km=v[1], t_s=v[0], t_K=v[4], p_Pa=v[3] * 100, rho_kg_m3=v[2]))
    else:
        for z, mb, t, rho, guess in reversed(VIKING2_LOW):
            rows.append(dict(part="profile", probe=probe, phase="extrapolated" if guess else "parachute",
                             z_ref_km=z + p["ground"], t_K=t, p_Pa=mb * 100, rho_kg_m3=rho, note="seiff77 table 3"))
    for r in rows:
        r["z_km"] = round(r["z_ref_km"] - p["ground"], 3)
    return rows


def phoenix():
    rows = []
    cut = lambda s, a, b: float(s[a - 1:b])
    with open(find("PHXPROFILES.TAB")) as f:
        for s in f:
            rho, p, t = cut(s, 517, 528), cut(s, 541, 552), cut(s, 565, 576)
            if min(rho, p, t) <= 0:
                continue
            z = cut(s, 19, 30) / 1000 - 3376.3
            rows.append(dict(part="profile", probe="phoenix", phase="entry", z_km=round(z, 3), t_s=cut(s, 1, 9), t_K=t, p_Pa=p, rho_kg_m3=rho,
                             speed_air_m_s=cut(s, 319, 330), axial_coefficient=cut(s, 433, 441)))
    return nearest(rows, "z_km", [122 - 2 * k for k in range(55)], 0.3)


def mars():
    rows = [dict(part="fact", probe=a, name=b, value=c, unit=d, note=e) for a, b, c, d, e in MARS_FACTS]
    rows += viking("viking1") + viking("viking2") + phoenix()
    write("mars.csv", f"Viking 1 and 2 entry profiles, {SOURCES['vl1.txt']}, 1976, with table 3 of Seiff and Kirk 1977 (seiff77, doi:10.1029/JS082i028p04364) near the ground; "
          f"Phoenix, {SOURCES['PHXPROFILES.TAB']}, 2008, heights in steps of 0.1 km. z_km is above the landing site; z_ref_km above the reference ellipsoid. speed_listed is against the stars above 26 km "
          "and against the air below; speed_air is calculated here for Viking, +-15 m/s; down is the part of it towards the ground. Sources of facts: viking-perf NASA CR-145148, tp1793 NASA TP-1793, edquist06, phx-report REPORT.PDF of the Phoenix set",
          "part,probe,phase,z_km,z_ref_km,t_s,t_K,p_Pa,rho_kg_m3,speed_listed_m_s,speed_air_m_s,down_m_s,axial_coefficient,name,value,unit,note", rows, 6)


# Venus and Titan ----------------------------------------------------------

def venus():
    rows = []
    facts = [("gravity_at_ground", 8.8694, "m/s2"), ("radius", 6052000, "m"), ("molar_mass", 43.44, "kg/kmol")]
    rows += [dict(part="fact", name=a, value=b, unit=c) for a, b, c in facts]
    for probe, name, ground in (("sounder", "las", 0.0), ("day", "sas_day", -0.1), ("night", "sas_night", -0.65), ("north", "sas_north", 0.98)):
        read = lambda kind: [[x.strip() for x in r] for r in csv.reader(open(find(f"{name}_{kind}_atm_state.csv")))]
        found = []
        if probe == "night":
            for r in read("high"):
                z, rho, p, t = map(float, r[:4])
                found.append(dict(phase="high", z_km=z, t_K=t, p_Pa=p * 100, rho_kg_m3=rho))
        if probe != "sounder":
            for r in read("mid"):
                found.append(dict(phase="entry", z_km=float(r[2]), t_K=float(r[7]), p_Pa=float(r[6]) * 100, rho_kg_m3=float(r[5]), speed_m_s=float(r[3]) * 1000))
        low = [dict(phase="descent", z_km=float(r[2]), t_K=float(r[4]), p_Pa=float(r[3]) * 1e5, rho_kg_m3=float(r[5]), zeta=float(r[6])) for r in read("low")]
        for r in low:
            r["t_from"] = "sensor" if r["z_km"] > 13.1 else "calculated"
        rest = [r for r in found if r["phase"] != "high"]
        picked = [r for r in found if r["phase"] == "high"]
        if rest:
            picked += nearest(rest, "z_km", [138 - 2 * k for k in range(37)], 1.0)
        picked += nearest(low, "z_km", [68 - 2 * k for k in range(34)] + [ground], 0.6)
        rows += [dict(part="profile", probe=probe, **r) for r in picked]
    write("venus.csv", f"Pioneer Venus probes of 9 December 1978, Seiff and others 1980, {SOURCES['las_low_atm_state.csv']} doi:10.17189/m5zf-6f12, 1980. "
          "z_km is above the landing site of the sounder. The temperature sensors of all four failed near 13 km: below, the temperature is calculated by the authors. "
          "Stated errors of the descent: 0.5 % in pressure and density, 1 K. zeta = p/(rho R T)",
          "part,probe,phase,z_km,t_K,p_Pa,rho_kg_m3,zeta,speed_m_s,t_from,name,value,unit", rows)


def titan():
    m, gas = 28.0, 8314.46
    entry = [numbers(x) for x in open(find("hasi_e.tab"))]
    down = [numbers(x) for x in open(find("hasi_d.tab"))]
    e = [dict(phase="entry", z_km=v[1] / 1000, t_K=v[3], p_Pa=v[2], rho_kg_m3=v[2] * m / gas / v[3], rho_from="calculated") for v in entry if len(v) == 4]
    d = [dict(phase="descent", z_km=v[1] / 1000, t_K=v[3], p_Pa=v[2], rho_kg_m3=v[4], rho_from="table") for v in down if len(v) == 5]
    rows = nearest(e, "z_km", list(range(1375, 500, -25)) + list(range(500, 155, -10)), 3) + nearest(d, "z_km", [146 - 2 * k for k in range(73)] + [1, 0.5, 0], 0.5)
    write("titan.csv", f"Huygens HASI, 14 January 2005, {SOURCES['hasi_d.tab']} and ..._ENTRY.TAB (HP-SSA-HASI-2-3-4-MISSION-V1.1), 2006. The label of the entry table promises a density but the table has none: "
          "it is p M/(R T) here with M = 28.0. No data from 147 to 157 km", "phase,z_km,t_K,p_Pa,rho_kg_m3,rho_from", rows)


# A day on the Earth -------------------------------------------------------

STATIONS = [
    ("yuma", "CRNS0101-05-2022-AZ_Yuma_27_ENE.txt", -7, 189, "desert pavement, by the name of the site: Yuma Proving Ground, Redbluff Pavement"),
    ("mercury", "CRNS0101-05-2022-NV_Mercury_3_SSW.txt", -8, 1001, "desert basin, Nevada Test Site, Desert Rock laboratory; ground not described in a source read"),
    ("bodega", "CRNS0101-05-2022-CA_Bodega_6_WSW.txt", -8, 19, "coast, Bodega Marine Laboratory; ground not described in a source read"),
]
HOURLY = ("WBANNO UTC_DATE UTC_TIME LST_DATE LST_TIME CRX_VN LONGITUDE LATITUDE T_CALC T_HR_AVG T_MAX T_MIN P_CALC SOLARAD SOLARAD_FLAG SOLARAD_MAX "
          "SOLARAD_MAX_FLAG SOLARAD_MIN SOLARAD_MIN_FLAG SUR_TEMP_TYPE SUR_TEMP SUR_TEMP_FLAG SUR_TEMP_MAX SUR_TEMP_MAX_FLAG SUR_TEMP_MIN SUR_TEMP_MIN_FLAG "
          "RH_HR_AVG RH_HR_AVG_FLAG SOIL_MOISTURE_5 SOIL_MOISTURE_10 SOIL_MOISTURE_20 SOIL_MOISTURE_50 SOIL_MOISTURE_100 SOIL_TEMP_5 SOIL_TEMP_10 SOIL_TEMP_20 "
          "SOIL_TEMP_50 SOIL_TEMP_100").split()
CLEAR = 0.92


def sun_top(day_of_year, lat):
    """Mean sunlight on level ground above the air over one day, W/m2, and the equation of time in hours (Spencer 1971)."""
    g = 2 * math.pi * (day_of_year - 1) / 365
    dec = (0.006918 - 0.399912 * math.cos(g) + 0.070257 * math.sin(g) - 0.006758 * math.cos(2 * g) + 0.000907 * math.sin(2 * g)
           - 0.002697 * math.cos(3 * g) + 0.00148 * math.sin(3 * g))
    near = 1.00011 + 0.034221 * math.cos(g) + 0.00128 * math.sin(g) + 0.000719 * math.cos(2 * g) + 0.000077 * math.sin(2 * g)
    phi = math.radians(lat)
    h = math.acos(max(-1, min(1, -math.tan(phi) * math.tan(dec))))
    top = 1361 * near / math.pi * (h * math.sin(phi) * math.sin(dec) + math.cos(phi) * math.cos(dec) * math.sin(h))
    eq = 229.18 * (0.000075 + 0.001868 * math.cos(g) - 0.032077 * math.sin(g) - 0.014615 * math.cos(2 * g) - 0.040849 * math.sin(2 * g)) / 60
    return top, eq


def day():
    rows = []
    for name, wind_file, zone, height, ground in STATIONS:
        hours = {}
        for line in open(find(f"{name}.txt")):
            r = dict(zip(HOURLY, line.split()))
            # Times are the end of the hour, so 0000 closes the day before.
            start = datetime.strptime(r["LST_DATE"] + r["LST_TIME"], "%Y%m%d%H%M") - timedelta(hours=1)
            value = lambda k: float(r[k]) if float(r[k]) > -99 and r.get(k + "_FLAG", "0") != "3" else math.nan
            kelvin = lambda k: value(k) + 273.15
            hours[start] = dict(air=kelvin("T_HR_AVG"), amax=kelvin("T_MAX"), amin=kelvin("T_MIN"), sun=value("SOLARAD"), ground=kelvin("SUR_TEMP"),
                                gmax=kelvin("SUR_TEMP_MAX"), gmin=kelvin("SUR_TEMP_MIN"), rh=value("RH_HR_AVG") / 100, rain=value("P_CALC"),
                                **{f"s{d}": kelvin(f"SOIL_TEMP_{d}") for d in (5, 10, 20, 50, 100)})
            lat, lon = float(r["LATITUDE"]), float(r["LONGITUDE"])
        wind = defaultdict(list)
        for line in open(find(wind_file)):
            v = line.split()
            if float(v[21]) >= 0 and v[22] != "3":
                t = datetime.strptime(v[3] + v[4], "%Y%m%d%H%M") - timedelta(minutes=5)
                wind[t.replace(minute=0)].append(float(v[21]))
        for t, h in hours.items():
            h["wind"] = st.mean(wind[t]) if len(wind[t]) >= 6 else math.nan
        fact = lambda n, v, u, month="", sample="", days="": rows.append(dict(part="fact", station=name, month=month, sample=sample, days=days, name=n, value=v, unit=u))
        fact("latitude", lat, "deg"), fact("longitude", lon, "deg"), fact("height", height, "m"), fact("ground", ground, "")
        for month in (1, 4, 7, 10):
            days = defaultdict(dict)
            for t, h in hours.items():
                if t.year == 2022 and t.month == month:
                    days[t.date()][t.hour] = h
            clear = {}
            for d, hs in days.items():
                sun = [h["sun"] for h in hs.values()]
                if len(sun) == 24 and not any(map(math.isnan, sun)):
                    clear[d] = st.mean(sun) / sun_top(d.timetuple().tm_yday, lat)[0]
            best = max(clear.values())
            middle = datetime(2022, month, 15).timetuple().tm_yday
            fact("solar_noon", 12 + zone - lon / 15 - sun_top(middle, lat)[1], "h", month)
            fact("sun_above_air", sun_top(middle, lat)[0], "W/m2", month)
            for sample, chosen in (("all", list(days)), ("clear", [d for d, c in clear.items() if c >= CLEAR * best])):
                def daily(hi, lo):
                    o = []
                    for d in chosen:
                        a, b = [h[hi] for h in days[d].values()], [h[lo] for h in days[d].values()]
                        if len(a) == 24 and not any(map(math.isnan, a + b)):
                            o.append((max(a), min(b)))
                    return o
                for label, hi, lo in (("air", "amax", "amin"), ("ground", "gmax", "gmin")):
                    o = daily(hi, lo)
                    if o:
                        fact(f"{label}_daily_range", st.mean(a - b for a, b in o), "K", month, sample, len(o))
                        fact(f"{label}_daily_range_sd", st.pstdev([a - b for a, b in o]), "K", month, sample, len(o))
                        fact(f"{label}_daily_max", st.mean(a for a, _ in o), "K", month, sample, len(o))
                        fact(f"{label}_daily_min", st.mean(b for _, b in o), "K", month, sample, len(o))
                cl = [clear[d] for d in chosen if d in clear]
                fact("sun_through_air", st.mean(cl), "1", month, sample, len(cl))
                rain = [h["rain"] for d in chosen for h in days[d].values() if not math.isnan(h["rain"])]
                fact("rain", sum(rain), "mm", month, sample, len(chosen))
                for hour in range(24):
                    out = dict(part="hour", station=name, month=month, sample=sample, hour_mid=hour + 0.5, days=len(chosen))
                    for col, key in (("t_air_K", "air"), ("sun_W_m2", "sun"), ("t_ground_K", "ground"), ("rh", "rh"), ("t_soil5_K", "s5"), ("t_soil10_K", "s10"),
                                     ("t_soil20_K", "s20"), ("t_soil50_K", "s50"), ("t_soil100_K", "s100"), ("wind_1p5m_m_s", "wind")):
                        v = [days[d][hour][key] for d in chosen if hour in days[d] and not math.isnan(days[d][hour][key])]
                        # A mean over other days than the rest would bend the curve.
                        if len(v) >= max(3, 0.8 * len(chosen)):
                            out[col] = st.mean(v)
                    rows.append(out)
    write("day.csv", f"U.S. Climate Reference Network, {CRN}/hourly02/2022/ and subhourly01/2022/ (wind), 2022. hour_mid is local standard time, the middle of the hour. Air at 1.5 m, ground by infrared, soil in cm. "
          f"Values the network flagged as wrong are left out. A clear day has at least {CLEAR} of the largest share of sunlight that came through the air on one day of that month; days counts the days used",
          "part,station,month,sample,days,hour_mid,t_air_K,sun_W_m2,t_ground_K,rh,t_soil5_K,t_soil10_K,t_soil20_K,t_soil50_K,t_soil100_K,wind_1p5m_m_s,name,value,unit", rows)


# A day on Mars and on the Moon ---------------------------------------------

def mars_day():
    sols = []
    for r in json.load(open(find("rems.json")))["soles"]:
        num = lambda k: math.nan if r[k] in ("--", "", None) else float(r[k])
        sols.append(dict(sol=int(r["sol"]), ls=num("ls"), amin=num("min_temp"), amax=num("max_temp"), gmin=num("min_gts_temp"), gmax=num("max_gts_temp"), p=num("pressure")))
    sols.sort(key=lambda s: s["sol"])
    year, last = 31, None
    for s in sols:
        if not math.isnan(s["ls"]):
            if last is not None and s["ls"] < last - 180:
                year += 1
            last = s["ls"]
        s["year"] = year
    storm = lambda s: s["year"] == 34 and 180 <= s["ls"] < 270
    rows = []
    for label, keep in (("all but storm", lambda s: not storm(s)), ("year 32", lambda s: s["year"] == 32), ("storm of year 34", storm)):
        for ls in range(0, 360, 30):
            part = [s for s in sols if ls <= s["ls"] < ls + 30 and keep(s)]
            if len(part) < 10:
                continue
            out = dict(body="mars", set=label, ls_from=ls, ls_to=ls + 30)
            n = 0
            for col, key, shift in (("t_air_min_K", "amin", 273.15), ("t_air_max_K", "amax", 273.15), ("t_ground_min_K", "gmin", 273.15), ("t_ground_max_K", "gmax", 273.15), ("p_Pa", "p", 0)):
                v = [s[key] + shift for s in part if not math.isnan(s[key])]
                n = max(n, len(v))
                out[col] = st.median(v)
                if key in ("gmin", "gmax"):
                    q = st.quantiles(v, n=4)
                    out[col.replace("_K", "_half_K")] = (q[2] - q[0]) / 2
            out["sols"] = n
            rows.append(out)
    moon = [("noon", 385, "hayne17, equator, albedo 0.12"), ("midnight", 101, "hayne17, equator"), ("before sunrise", 95, "hayne17, equator")]
    rows += [dict(body="moon", set=a, t_ground_K=b, note=c) for a, b, c in moon]
    rows += [dict(body="moon", set="mean over the day", t_ground_K=216, note="hayne17, 20 N, at the surface, +-5"),
             dict(body="moon", set="mean over the day", t_ground_K=256, note="hayne17, 20 N, 1.3 m deep")]
    write("mars-day.csv", f"Curiosity REMS at Gale crater, 4.6 S, {SOURCES['rems.json']}, 2012 to 2026, medians over sols (a feed for the public, not the archive; ground min and max with half the distance between the quartiles); "
          "moon: Hayne and others 2017 (hayne17), https://arxiv.org/abs/1711.00977, from Diviner. ls = solar longitude in degrees, 90 = winter in the south",
          "body,set,ls_from,ls_to,sols,t_air_min_K,t_air_max_K,t_ground_min_K,t_ground_min_half_K,t_ground_max_K,t_ground_max_half_K,p_Pa,t_ground_K,note", rows)


# Glaciers and the air around them ------------------------------------------

GLACIERS = [
    ("0", "White"), ("1456", "Kongsvegen"), ("332", "Storglaciaren"), ("90", "Gulkana"), ("317", "Alfotbreen"), ("299", "Grasubreen"), ("205", "South Cascade"),
    ("408", "Silvretta"), ("726", "Djankuat"), ("853", "Urumqi No. 1"), ("3996", "Mera"), ("1624", "Antizana 15a"), ("26615", "Zongo"), ("1597", "Brewster"),
    ("2000", "Martial Este"), ("3367", "Hurd"),
]
LEVELS = (1000, 925, 850, 700, 600, 500)


def at(field, lats, lons, lat, lon):
    """Linear between the four grid points around the place, on the last two axes."""
    lon %= 360
    j = np.searchsorted(-lats, -lat) if lats[0] > lats[-1] else np.searchsorted(lats, lat)
    j = int(np.clip(j, 1, len(lats) - 1))
    fy = (lat - lats[j - 1]) / (lats[j] - lats[j - 1])
    step = lons[1] - lons[0]
    x = (lon - lons[0]) / step
    i = math.floor(x)
    fx, i0, i1 = x - i, i % len(lons), (i + 1) % len(lons)
    a = field[..., j - 1, i0] * (1 - fx) + field[..., j - 1, i1] * fx
    b = field[..., j, i0] * (1 - fx) + field[..., j, i1] * fx
    return a * (1 - fy) + b * fy


def glaciers():
    grid = {}
    for k in ("air", "hgt", "rhum", "wspd"):
        d = netCDF4.Dataset(find(k + ".nc"))
        grid[k] = (np.ma.filled(d[k][:].astype(float), np.nan), [int(x) for x in d["level"][:]])
        lats, lons = np.array(d["lat"][:], float), np.array(d["lon"][:], float)
    model_ground = np.ma.filled(netCDF4.Dataset(find("hgtsfc.nc"))["hgt"][0].astype(float), np.nan)
    g = netCDF4.Dataset(find("gpcp.nc"))
    rain, rlat, rlon = np.ma.filled(g["precip"][:].astype(float), np.nan), np.array(g["lat"][:], float), np.array(g["lon"][:], float)

    z = zipfile.ZipFile(find("fog.zip"))
    table = lambda n: csv.DictReader(io.TextIOWrapper(z.open(f"data/{n}.csv"), encoding="utf-8"))
    wanted = dict(GLACIERS)
    place = {r["id"]: r for r in table("glacier") if r["id"] in wanted}
    years, bands = defaultdict(list), defaultdict(list)
    for r in table("mass_balance"):
        if r["glacier_id"] in wanted and 1991 <= int(r["year"]) <= 2020:
            years[r["glacier_id"]].append(r)
    for r in table("mass_balance_band"):
        if r["glacier_id"] in wanted and 1991 <= int(r["year"]) <= 2020 and r["winter_balance"]:
            bands[r["glacier_id"], r["year"]].append((float(r["lower_elevation"]), float(r["upper_elevation"]), float(r["winter_balance"])))

    rows, climate = [], []
    for gid, name in GLACIERS:
        p, rs = place[gid], years[gid]
        lat, lon = float(p["latitude"]), float(p["longitude"])
        ela = [float(r["ela"]) for r in rs if r["ela"]]
        num = lambda k: [float(r[k]) for r in rs if r[k]]
        near = []
        for r in rs:
            if r["ela"] and r["ela_position"] != "above":
                near += [w for lo, hi, w in bands[gid, r["year"]] if lo <= float(r["ela"]) < hi][:1]
        t = at(grid["air"][0], lats, lons, lat, lon) + 273.15
        h = at(grid["hgt"][0], lats, lons, lat, lon)
        ground = float(at(model_ground, lats, lons, lat, lon))
        wet = at(rain, rlat, rlon, lat, lon)
        # Free air at the height of the line, month by month, between the two pressure levels around it.
        line = st.mean(ela)
        air = [float(np.interp(line, h[m, :11], t[m, :11])) for m in range(12)]
        warm = sorted(air)[-3:]
        rows.append(dict(glacier=name, fog_id=gid, country=p["country"], lat=lat, lon=lon, ela_years=len(ela), ela_m=line, ela_sd_m=st.stdev(ela),
                         ela_above_top=Counter(r["ela_position"] for r in rs if r["ela"])["above"], winter_years=len(num("winter_balance")),
                         winter_m_we=st.mean(num("winter_balance")) if num("winter_balance") else "", winter_at_ela_years=len(near),
                         winter_at_ela_m_we=st.mean(near) if len(near) >= 5 else "", annual_years=len(num("annual_balance")), annual_m_we=st.mean(num("annual_balance")),
                         t_free_year_K=st.mean(air), t_free_warmest3_K=st.mean(warm), precip_grid_m_year=float(np.mean(wet)) * 365.25 / 1000))
        for m in range(12):
            out = dict(site=name, lat=lat, lon=lon, month=m + 1, precip_mm_day=float(wet[m]), model_ground_m=ground)
            for lev in LEVELS:
                k = grid["air"][1].index(lev)
                out[f"z{lev}_m"], out[f"t{lev}_K"] = float(h[m, k]), float(t[m, k])
            for lev in (850, 700, 600, 500):
                f, levs = grid["rhum"]
                out[f"rh{lev}"] = float(at(f, lats, lons, lat, lon)[m, levs.index(lev)]) / 100
                f, levs = grid["wspd"]
                out[f"wind{lev}_m_s"] = float(at(f, lats, lons, lat, lon)[m, levs.index(lev)])
            climate.append(out)
    for lat in (0, 30, 60):
        for m in (0, 6):
            j = int(np.argmin(abs(lats - lat)))
            out = dict(site=f"all around {lat} N", lat=lat, month=m + 1)
            for lev in LEVELS:
                k = grid["air"][1].index(lev)
                out[f"z{lev}_m"], out[f"t{lev}_K"] = float(grid["hgt"][0][m, k, j].mean()), float(grid["air"][0][m, k, j].mean()) + 273.15
            out["lapse_K_km"] = (out["t850_K"] - out["t500_K"]) / (out["z500_m"] - out["z850_m"]) * 1000
            climate.append(out)
    write("glaciers.csv", f"World Glacier Monitoring Service, Fluctuations of Glaciers, {SOURCES['fog.zip']} doi:10.5904/wgms-fog-2026-02-10, 2026, balance years 1991 to 2020. "
          "ela = height of the snow line at the end of the melt season, metres above sea; ela_above_top counts the years in which it lay above the glacier, where the listed height is only a lower limit; balances in m of water; "
          "winter_at_ela from the height band around the line. t_free = NCEP free air at that height, mean of the year and of the 3 warmest months; precip_grid = GPCP, both 1991 to 2020 at 2.5 degrees",
          "glacier,fog_id,country,lat,lon,ela_years,ela_m,ela_sd_m,ela_above_top,winter_years,winter_m_we,winter_at_ela_years,winter_at_ela_m_we,annual_years,annual_m_we,t_free_year_K,t_free_warmest3_K,precip_grid_m_year",
          rows)
    cols = [f"{a}{lev}{b}" for lev in LEVELS for a, b in (("z", "_m"), ("t", "_K"))] + [f"rh{lev}" for lev in (850, 700, 600, 500)] + [f"wind{lev}_m_s" for lev in (850, 700, 600, 500)]
    write("glacier-climate.csv", f"NCEP/NCAR reanalysis monthly means 1991 to 2020, {NCEP}/pressure/, and GPCP v2.3 precipitation, {SOURCES['gpcp.nc']}, linear between grid points 2.5 degrees apart. "
          "z = height of the pressure level (hPa) in metres above sea; model_ground_m = height of the ground in the reanalysis, a level below it is extrapolated; lapse_K_km between 850 and 500 hPa, mean around the latitude",
          "site,lat,lon,month,precip_mm_day,model_ground_m," + ",".join(cols) + ",lapse_K_km", climate)


# Wind at a mast ------------------------------------------------------------

HEIGHTS = (2, 5, 10, 20, 50, 80)


def mast():
    f = csv.reader(open(find("m2.csv")))
    head = next(f)
    ix = {n: i for i, n in enumerate(head)}
    rows_in = []
    for r in f:
        try:
            get = lambda n: float(r[ix[n]])
            rows_in.append(dict(day=int(r[2]), minute=int(r[3]) // 100 * 60 + int(r[3]) % 100,
                                u=[get(f"Avg Wind Speed @ {z}m [m/s]") for z in HEIGHTS], s=[get(f"Avg Wind Speed (std dev) @ {z}m [m/s]") for z in HEIGHTS],
                                pk=[get(f"Peak Wind Speed @ {z}m [m/s]") for z in HEIGHTS], dir=get("Avg Wind Direction @ 50m [deg]"),
                                dt=get("Temperature @ 80m [deg C]") - get("Temperature @ 2m [deg C]")))
        except (ValueError, IndexError):
            continue
        if abs(rows_in[-1]["dt"]) > 50:  # one reading of -7999
            rows_in.pop()
    blocks = defaultdict(list)
    for r in rows_in:
        blocks[r["day"], r["minute"] // 10].append(r)
    out = []
    for label, lo, hi in (("neutral, any direction", 0, 360), ("neutral, 230 to 320 deg", 230, 320)):
        acc = []
        for b in blocks.values():
            if len(b) < 10:
                continue
            n = len(b)
            u = [sum(x["u"][i] for x in b) / n for i in range(6)]
            dt = sum(x["dt"] for x in b) / n + 0.0098 * 78
            if u[2] < 7 or abs(9.81 / 275 * dt * 78 / max((u[5] - u[0]) ** 2, 0.1)) > 0.02 or not lo <= b[5]["dir"] < hi:
                continue
            sd = [math.sqrt(sum(x["s"][i] ** 2 + (x["u"][i] - u[i]) ** 2 for x in b) / n) for i in range(6)]
            acc.append((u, sd, [max(x["pk"][i] for x in b) for i in range(6)]))
        for i, z in enumerate(HEIGHTS):
            ratio = [a[0][i] / a[0][2] for a in acc]
            out.append(dict(part=label, z_m=z, averages=len(acc), wind_m_s=st.mean(a[0][i] for a in acc), over_10m=st.mean(ratio), over_10m_sd=st.stdev(ratio),
                            swing=st.mean(a[1][i] / a[0][i] for a in acc), peak_over_mean=st.mean(a[2][i] / a[0][i] for a in acc)))
    by_day = defaultdict(list)
    for r in rows_in:
        by_day[r["day"]].append(r)
    calm = {d for d, v in by_day.items() if st.mean(x["u"][2] for x in v) < 4}
    for label, keep in (("all days", set(by_day)), ("days under 4 m/s", calm)):
        for hour in range(24):
            v = [r for r in rows_in if r["day"] in keep and r["minute"] // 60 == hour]
            for i, z in enumerate(HEIGHTS):
                per_day = [st.mean(x["u"][i] for x in v if x["day"] == d) for d in keep if any(x["day"] == d for x in v)]
                out.append(dict(part=label, hour_mid=hour + 0.5, z_m=z, averages=len(per_day), wind_m_s=st.mean(x["u"][i] for x in v), wind_sd_m_s=st.stdev(per_day),
                                t80_minus_t2_K=st.mean(x["dt"] for x in v)))
    write("mast.csv", f"NREL M2 mast, Colorado, 39.91 N 105.24 W, 1855 m, one-minute data of January 2019, {SOURCES['m2.csv']} doi:10.5439/1052222, 2019. Neutral = averages of 10 min with at least 7 m/s at 10 m and a bulk Richardson number "
          "from 2 to 80 m within 0.02; over_10m = mean of the ratios to the wind at 10 m; swing = standard deviation over mean; peak = largest sample. hour_mid is Mountain Standard Time; wind_sd between days. "
          "The cup at 10 m stalls in light wind and then reads less than the one at 5 m",
          "part,hour_mid,z_m,averages,wind_m_s,wind_sd_m_s,over_10m,over_10m_sd,swing,peak_over_mean,t80_minus_t2_K", out, 4)


LEIPZIG_FACTS = [
    ("geostrophic_wind", 17.51, "m/s", "lettau50"),
    ("ground_stress", 0.531, "Pa", "lettau50, 5.31 dyn/cm2"),
    ("friction_speed", 0.652, "m/s", "from that stress with 1.25 kg/m3"),
    ("turning_at_ground", 26.1, "deg", "lettau50, between the wind at the ground and the wind above"),
    ("coriolis", 1.14e-4, "1/s", "from rho f = 1.425e-7 g/cm3/s in lettau50; its text prints 0.000140"),
    ("roughness", 0.3, "m", "not in lettau50: from the WEMEP benchmark page"),
    ("warming_with_height", 3.5, "K/km", "lettau50, potential temperature: the air was slightly stable"),
    ("ascents", 28, "1", "lettau50, balloons on 20 October 1931, 09:15 to 16:15"),
]


def leipzig():
    rows = [dict(part="fact", name=a, value=b, unit=c, note=d) for a, b, c, d in LEIPZIG_FACTS]
    for r in csv.DictReader(open(find("leipzig_neutral.txt"))):
        z, u, v, k = (float(r[n]) for n in ("Z(m)", "U(m/s)", "V(m/s)", "nu_t(m2/s)"))
        rows.append(dict(part="profile", z_m=z, u_m_s=u, v_m_s=v, speed_m_s=math.hypot(u, v), turned_deg=math.degrees(math.atan2(v, u)), mixing_m2_s=k))
    write("leipzig.csv", f"Lettau 1950 (lettau50), A re-examination of the Leipzig wind profile, https://tellusjournal.org/articles/10.3402/tellusa.v2i2.8534, checked against {SOURCES['leipzig_neutral.txt']} (CC BY 4.0). "
          "u along the wind far above the ground, v across it towards low pressure; turned_deg from the wind above", "part,z_m,u_m_s,v_m_s,speed_m_s,turned_deg,mixing_m2_s,name,value,unit,note", rows)


if __name__ == "__main__":
    if len(sys.argv) < 2:
        raise SystemExit(__doc__)
    for make in (mars, venus, titan, day, mars_day, glaciers, mast, leipzig):
        make()
