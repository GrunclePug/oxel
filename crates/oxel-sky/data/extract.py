"""Makes most of the CSV files beside this script from the raw files that were downloaded.

    uv run --with netCDF4 --with numpy python -I extract.py RAW_FOLDER [RAW_FOLDER ...]

Each raw file is found by name, in any folder below those given. SOURCES says
where it comes from. us76.csv is typed from scanned pages, so this
script does not make it, nor earth.csv, winter.csv, winter-seen.csv and
what is in bodies.
"""

import csv
import io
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
    "las_low_atm_state.csv": f"{NMSU}/PDS/data/PDS4/pv_sed_bundle/data_atm_struct/",
    "sas_*_atm_state.csv": f"{NMSU}/PDS/data/PDS4/pv_sed_bundle/data_atm_struct/",
    "yuma.txt": f"{CRN}/hourly02/2022/CRNH0203-2022-AZ_Yuma_27_ENE.txt",
    "mercury.txt": f"{CRN}/hourly02/2022/CRNH0203-2022-NV_Mercury_3_SSW.txt",
    "bodega.txt": f"{CRN}/hourly02/2022/CRNH0203-2022-CA_Bodega_6_WSW.txt",
    "CRNS0101-05-2022-*.txt": f"{CRN}/subhourly01/2022/",
    "fog.zip": "https://wgms.ch/downloads/DOI-WGMS-FoG-2026-02-10.zip",
    "air.nc": f"{NCEP}/pressure/air.mon.ltm.1991-2020.nc",
    "hgt.nc": f"{NCEP}/pressure/hgt.mon.ltm.1991-2020.nc",
    "rhum.nc": f"{NCEP}/pressure/rhum.mon.ltm.1991-2020.nc",
    "wspd.nc": f"{NCEP}/pressure/wspd.mon.ltm.1991-2020.nc",
    "hgtsfc.nc": f"{NCEP}/surface/hgt.sfc.nc",
    "gpcp.nc": "https://downloads.psl.noaa.gov/Datasets/gpcp/precip.mon.ltm.1991-2020.nc",
    "m2.csv": "https://midcdmz.nlr.gov/apps/data_api.pl?site=NWTC&begin=20190101&end=20190131",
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


def nearest(rows, key, targets, reach):
    """The row nearest to each target, once, in the order of the targets."""
    out, seen = [], set()
    for t in targets:
        i = min(range(len(rows)), key=lambda k: abs(rows[k][key] - t))
        if abs(rows[i][key] - t) <= reach and i not in seen:
            seen.add(i)
            out.append(rows[i])
    return out


# Venus --------------------------------------------------------------------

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


if __name__ == "__main__":
    if len(sys.argv) < 2:
        raise SystemExit(__doc__)
    for make in (venus, day, glaciers, mast):
        make()
