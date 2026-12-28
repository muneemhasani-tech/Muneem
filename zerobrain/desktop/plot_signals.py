"""plot_signals.py - real-estate signals from Google Open Buildings 2.5D Temporal (free, read-only).

Reads only a small window (default 400 m box) per year from the public bucket
gs://open-buildings-temporal-data (HTTP range reads, no sign-in).

Signals (all for the box around a pin, plus a small circle at the pin):
  vacancy_by_year   - is the pin circle empty each year (built share < 5%)
  builtup_share     - % of box covered by buildings each year
  growth_pts_per_year - trend of built share (percentage points per year, line fit 2016-2023)
  change_2020_2023_pts - recent change; negative means sheds or buildings cleared
  buildings         - each 2023 building: footprint m2, height m, floors (h/3; 0 = shed under 2.5 m), first year seen
  far_estimate      - floor area ratio of the box: sum(footprint*floors)/box area
  plot_matches      - buildings whose footprint fits a plot of the given katha
                      (ground coverage 40-70% of plot area, a typical Dhaka range)
  error bars        - every share is given at presence thresholds 0.4 / 0.5 / 0.6;
                      a vacancy call that flips between thresholds is marked (unsure)
  row_spacing_m     - repeating spacing of building rows (20-150 m), a hint of block depth;
                      None when the area is too empty or irregular

Inputs: lat, lon (pin), optional katha, optional box metres.
Limits: about 4 m real detail; no plot lines, dags, or road names; heights not
validated in South Asia (MAE 1.5 m elsewhere); data ends mid-2023.

Run: python3 -I plot_signals.py LAT LON [KATHA] [BOX_M]
Needs: pip install rasterio s2sphere scipy numpy

Built by the plot-search run on 28 Dec 2026 (sandbox), brought into ZeroBrain for /plotfind. ZeroBrain calls
`safe_signals`, which checks the pin first, keeps the window small and turns every failure into a plain note.
"""
import json, math, os, sys, urllib.request

try:  # numpy is one of the helpers; without it the step says what to install instead of failing /plotfind
    import numpy as np
except ImportError:  # pragma: no cover
    np = None

BUCKET = "https://storage.googleapis.com/storage/v1/b/open-buildings-temporal-data/o"
RAW = "https://storage.googleapis.com/open-buildings-temporal-data/"
YEARS = list(range(2016, 2024))
KATHA_M2 = 66.89  # 1 katha = 720 sq ft
CACHE = os.path.expanduser("~/.zerobrain/open_buildings_tiles.json")


class OutsideCoverage(Exception):
    pass


# Bangladesh's box: a pin outside it is a typing slip, not a plot ZeroBrain looks for
BD = (20.5, 26.7, 88.0, 92.7)
BOX_DEFAULT, BOX_MIN, BOX_MAX = 400, 100, 600  # metres: small windows; the area kinds were set on 400 m boxes

LIMITS = ("No plot lines, dags or owners; data stops mid-2023; a road reads as empty; "
          "about 1 in 7 empty calls is unsure.")


def check_pin(lat, lon):
    """None if the pin is fine, else what's wrong, in plain words."""
    try:
        lat, lon = float(lat), float(lon)
    except (TypeError, ValueError):
        return "The pin should be two numbers, like 23.802784, 90.455269."
    if not (math.isfinite(lat) and math.isfinite(lon)):
        return "The pin should be two numbers, like 23.802784, 90.455269."
    if not (BD[0] <= lat <= BD[1] and BD[2] <= lon <= BD[3]):
        if BD[0] <= lon <= BD[1] and BD[2] <= lat <= BD[3]:
            return "The pin looks reversed: send latitude first (about 23.8), then longitude (about 90.4)."
        return "The pin is outside Bangladesh, so I can't read buildings there. Send it like 23.802784, 90.455269."
    return None


def summary(sig, katha=None):
    """The few signals that help him decide, in plain words."""
    years = sorted(sig.get("vacancy_by_year", {}), key=int)
    calls = [sig["vacancy_by_year"][y] for y in years]
    unsure = sum("(unsure)" in c for c in calls)
    empty_years = [y for y, c in zip(years, calls) if c.startswith("empty")]
    if years and len(empty_years) == len(years):
        pin = f"no building at the pin in any year {years[0]}-{years[-1]}"
    elif years and not empty_years:
        pin = f"a building at the pin since {years[0]} or earlier"
    elif years:
        first_built = next(y for y, c in zip(years, calls) if not c.startswith("empty"))
        pin = f"no building at the pin until {first_built}; {calls[-1]} in {years[-1]}"
    else:
        pin = "no reading at the pin"
    share = sig.get("builtup_share", {})
    s0 = share.get(years[0], {}).get("pct") if years else None
    s1 = share.get(years[-1], {}).get("pct") if years else None
    trend = sig.get("growth_pts_per_year", 0) or 0
    far = sig.get("far_estimate", 0) or 0
    if s1 is not None and s1 < 4 and far < 0.15:
        kind = "an empty frontier area"
    elif s1 is not None and s1 >= 25 and far >= 1.5:
        kind = "a mature built-up area"
    elif trend >= 0.5:
        kind = "an area filling fast"
    else:
        kind = "a lightly built area"
    blds = sig.get("buildings", [])
    tall = max(blds, key=lambda b: b.get("floors", 0), default=None)
    out = {"pin": pin, "unsure_years": unsure, "share_from": s0, "share_to": s1, "years": [years[0], years[-1]] if years else [],
           "trend": trend, "buildings": sig.get("building_count", len(blds)), "far": far, "kind": kind, "limits": LIMITS}
    if tall and tall.get("floors", 0) > 0:
        out["tallest"] = {"floors": tall["floors"], "first_year": tall.get("first_year"), "offset_m": tall.get("offset_m")}
    if katha and "plot_matches" in sig:
        out["plot_matches"] = len(sig["plot_matches"])
    return out


def safe_signals(lat, lon, katha=None, box=BOX_DEFAULT, run=None):
    """Signals for /plotfind. Never raises: a problem comes back as {"ok": False, "note": ...}."""
    bad = check_pin(lat, lon)
    if bad:
        return {"ok": False, "note": bad}
    box = max(BOX_MIN, min(float(box or BOX_DEFAULT), BOX_MAX))
    try:
        sig = (run or signals)(float(lat), float(lon), katha, box)
    except ImportError:
        return {"ok": False, "note": "Building signals need four free helpers on the laptop: python3 -m pip install rasterio s2sphere scipy numpy"}
    except OutsideCoverage:
        return {"ok": False, "note": "Google's Open Buildings data doesn't cover this pin, so there are no building signals."}
    except Exception as e:  # network, a changed file layout, a timeout
        return {"ok": False, "note": f"Google's Open Buildings data didn't answer ({type(e).__name__}); the dag answer above stands without it."}
    return {"ok": True, "summary": summary(sig, katha), "box_m": box}


def _get(url):
    with urllib.request.urlopen(url, timeout=60) as r:
        return json.load(r)


def s2_token(lat, lon, level=7):
    import s2sphere as s
    return s.CellId.from_lat_lng(s.LatLng.from_degrees(lat, lon)).parent(level).to_token()


def list_tiles(token, year):
    pre = f"v1/geotiffs/{token}_{year}_06_30/"
    names, page = [], None
    while True:
        u = f"{BUCKET}?prefix={pre}&fields=items(name),nextPageToken&maxResults=1000"
        if page:
            u += "&pageToken=" + page
        d = _get(u)
        names += [i["name"] for i in d.get("items", []) if i["name"].endswith(".tif")]
        page = d.get("nextPageToken")
        if not page:
            return names


def find_tile(lat, lon):
    """Return (token, tile file name) holding the pin. Tile names repeat across years."""
    import rasterio
    from rasterio.warp import transform
    cache = json.load(open(CACHE)) if os.path.exists(CACHE) else {}
    key = f"{lat:.4f},{lon:.4f}"
    if key in cache:
        return cache[key]
    for level in (7, 6, 8):
        tok = s2_token(lat, lon, level)
        for name in list_tiles(tok, 2023):
            with rasterio.open("/vsicurl/" + RAW + name) as r:
                xs, ys = transform("EPSG:4326", r.crs, [lon], [lat])
                b = r.bounds
                if b.left <= xs[0] <= b.right and b.bottom <= ys[0] <= b.top:
                    res = [tok, name.rsplit("/", 1)[1]]
                    cache[key] = res
                    os.makedirs(os.path.dirname(CACHE), exist_ok=True)
                    json.dump(cache, open(CACHE, "w"))
                    return res
    raise OutsideCoverage("No Open Buildings tile covers this pin (outside coverage).")


def read_year(tok, tile, year, lat, lon, half):
    import rasterio
    from rasterio.warp import transform
    from rasterio.windows import from_bounds
    url = "/vsicurl/" + RAW + f"v1/geotiffs/{tok}_{year}_06_30/{tile}"
    with rasterio.open(url) as r:
        xs, ys = transform("EPSG:4326", r.crs, [lon], [lat])
        w = from_bounds(xs[0] - half, ys[0] - half, xs[0] + half, ys[0] + half, r.transform)
        fc, h, p = r.read([1, 2, 3], window=w, boundless=True, fill_value=0)
    return p, h, fc


def signals(lat, lon, katha=None, box=400, pin_r=15):
    if np is None:
        raise ImportError("numpy")
    from scipy import ndimage
    os.environ.setdefault("GDAL_DISABLE_READDIR_ON_OPEN", "EMPTY_DIR")
    tok, tile = find_tile(lat, lon)
    half = box / 2
    px = 0.5  # metres per pixel
    data = {y: read_year(tok, tile, y, lat, lon, half) for y in YEARS}
    n = data[2023][0].shape[0]
    c = n // 2
    yy, xx = np.ogrid[:n, :n]
    pin = (yy - c) ** 2 + (xx - c) ** 2 <= (pin_r / px) ** 2
    out = {"pin": [lat, lon], "tile": f"{tok}/{tile}", "box_m": box,
           "builtup_share": {}, "vacancy_by_year": {}}
    for y in YEARS:
        p = data[y][0]
        shares = [round(float((p > t).mean()) * 100, 1) for t in (0.4, 0.5, 0.6)]
        pin_share = float((p[pin] > 0.5).mean())
        out["builtup_share"][y] = {"pct": shares[1], "range": [min(shares), max(shares)]}
        calls = {float((p[pin] > t).mean()) < 0.05 for t in (0.4, 0.5, 0.6)}
        tag = "empty" if pin_share < 0.05 else f"built {pin_share*100:.0f}%"
        out["vacancy_by_year"][y] = tag + ("" if len(calls) == 1 else " (unsure)")
    ys_ = np.array(YEARS, float)
    vs_ = np.array([out["builtup_share"][y]["pct"] for y in YEARS])
    slope = float(np.polyfit(ys_, vs_, 1)[0])  # percentage points per year, all years
    out["growth_pts_per_year"] = round(slope, 2)
    out["change_2020_2023_pts"] = round(float(vs_[-1] - vs_[YEARS.index(2020)]), 1)
    # buildings in 2023, with first year seen
    p23, h23, _ = data[2023]
    lab, k = ndimage.label(p23 > 0.5)
    blds = []
    for i in range(1, k + 1):
        m = lab == i
        area = float(m.sum()) * px * px
        if area < 20:  # below ~4 m detail, noise
            continue
        hgt = float(np.median(h23[m]))
        first = next((y for y in YEARS if (data[y][0][m] > 0.5).mean() > 0.5), 2023)
        cy, cx = ndimage.center_of_mass(m)
        blds.append({"footprint_m2": round(area), "height_m": round(hgt, 1),
                     "floors": 0 if hgt < 2.5 else max(1, round(hgt / 3)), "first_year": first,
                     "offset_m": [round((cx - c) * px), round((c - cy) * px)]})  # east, north
    blds.sort(key=lambda b: -b["footprint_m2"])
    out["buildings"] = blds[:25]
    out["building_count"] = len(blds)
    floor_area = sum(b["footprint_m2"] * b["floors"] for b in blds)
    out["far_estimate"] = round(floor_area / (box * box), 3)
    # street rhythm: repeating gaps between building rows (autocorrelation of row/column profiles)
    def period(profile):
        x = profile - profile.mean()
        if not x.any():
            return None
        ac = np.correlate(x, x, "full")[len(x) - 1:]
        ac = ac / ac[0]
        lo, hi = int(20 / px), int(150 / px)  # look for 20-150 m spacing
        seg = ac[lo:hi]
        if len(seg) == 0 or seg.max() < 0.2:
            return None
        return round((lo + int(seg.argmax())) * px)
    b23 = (p23 > 0.5).astype(float)
    out["row_spacing_m"] = {"north_south": period(b23.mean(axis=1)), "east_west": period(b23.mean(axis=0))}
    if katha:
        plot_m2 = katha * KATHA_M2
        lo, hi = 0.4 * plot_m2, 0.7 * plot_m2
        out["plot_m2"] = round(plot_m2)
        out["plot_matches"] = [b for b in blds if lo <= b["footprint_m2"] <= hi][:10]
    return out


if __name__ == "__main__":
    if len(sys.argv) < 3:
        raise SystemExit(__doc__)
    try:
        lat, lon = float(sys.argv[1]), float(sys.argv[2])
        katha = float(sys.argv[3]) if len(sys.argv) > 3 else None
        box = float(sys.argv[4]) if len(sys.argv) > 4 else 400
    except ValueError:
        raise SystemExit("Use numbers: LAT LON [KATHA] [BOX_M], e.g. 23.8027 90.4553 10 300")
    bad = check_pin(lat, lon)
    if bad or not (BOX_MIN <= box <= BOX_MAX):
        raise SystemExit(bad or f"The box should be {BOX_MIN} to {BOX_MAX} m.")
    print(json.dumps(signals(lat, lon, katha, box), indent=1))
