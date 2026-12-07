"""Price benchmark per area and a lead-quality grade, built from our own leads (20 Nov – 7 Dec 2026, 1,369 leads, 387 priced).

How the bands were made (docs/PRICE_BENCHMARK.md has the numbers behind each one):
- Flats: price per sqft of priced leads after removing duplicates, index pages ("Flat Price in Dhaka 2026"),
  snippets quoting several prices and prices under ৳5 lakh. low/high = the middle half (25th–75th percentile).
- Land: price per KATHA (how Dhaka sells land), read listing by listing, because about a third of land prices
  in our data were per-katha rates that had been stored as the total.
A band is (floor, low, high, ceiling):
- below floor: not a real price for that area. Either a token number, a per-katha or per-sqft rate, a land share,
  or a post from a cheaper place (Nadda/Shahjadpur sold as "Gulshan", Turag as "Uttara", a private project as "Purbachal");
- low..high: the usual market; under low is a good price, over high is premium;
- above ceiling: probably a wrong size or a doubled per-katha price.
"""
from __future__ import annotations

import re

KATHA = 720  # sqft

# flats: taka per sqft
FLAT = {"gulshan": (10_000, 11_500, 22_000, 45_000), "banani": (9_000, 12_300, 17_500, 35_000),
        "baridhara": (11_000, 14_200, 21_500, 40_000), "dhanmondi": (6_500, 10_000, 14_000, 30_000),
        "bashundhara": (5_000, 7_000, 11_000, 18_000), "uttara": (4_000, 5_800, 8_300, 15_000),
        "purbachal": (2_500, 4_000, 7_000, 12_000)}  # Purbachal flats: only 3 priced leads, low confidence
# land: lakh taka per katha
LAND = {"gulshan": (250, 450, 870, 1_500), "banani": (250, 330, 550, 1_000), "baridhara": (400, 650, 900, 1_500),
        "dhanmondi": (250, 350, 550, 1_000), "bashundhara": (25, 90, 125, 250), "uttara": (100, 140, 180, 400),
        "purbachal": (55, 70, 110, 200)}
# below these, the price points to a known cheaper place that borrows the area's name
CHEAPER = {"gulshan": "Niketon, Shahjadpur or Nadda", "banani": "Banani DOHS edge or Mohakhali",
           "baridhara": "Baridhara J Block or Notun Bazar", "dhanmondi": "West Dhanmondi, Rayer Bazar or Jigatola",
           "bashundhara": "a Bashundhara extension block or Riverview", "uttara": "Turag, Diabari or Uttarkhan",
           "purbachal": "a private project beside Purbachal (Navana, Regent, Highland)"}

PER_KATHA = re.compile(r"per\s*k[a-z]{0,2}tha|/\s*k[a-z]{0,2}tha|প্রতি\s*কাঠা|কাঠা\s*প্রতি|করে\s*কাঠা|কাঠা\s*করে|কাঠা\s*মূল্য", re.I)
PER_SQFT = re.compile(r"per\s*(?:sq|sft|square)|/\s*(?:sq\.?\s*ft|sqft|sft)|প্রতি\s*(?:স্কয়ার|স্কয়ার|বর্গ)|স্কয়ার\s*ফুট\s*প্রতি", re.I)
ON_CALL = re.compile(r"call\s*for\s*price|price\s*on\s*(?:call|request)|price\s*negotiable\s*$|আলোচনা\s*সাপেক্ষে|দাম\s*আলোচনা", re.I)
GOVT_PLOT = re.compile(r"rajuk|allot|সরকারি|govt|government|sector\s*-?\s*\d|সেক্টর|road\s*-?\s*\d|রোড", re.I)
PRIVATE_PROJECT = re.compile(r"navana|regent|highland|patharquary|purbachal\s*(?:american|probashi|city|green)|basundhara\s*riverview|"
                             r"installment|কিস্তি|by\s+\w+\s+(?:real\s*estate|properties|housing)\b", re.I)


def _katha(text: str, size: float | None) -> float | None:
    m = re.search(r"(\d+(?:\.\d+)?)\s*(?:\+\s*(\d+(?:\.\d+)?)\s*)?(?:=\s*\d+(?:\.\d+)?\s*)?(?:katha|kata|kotha|কাঠা)", text, re.I)
    if m:
        return float(m.group(1)) + float(m.group(2) or 0)
    return size / KATHA if size else None


def token(price: float, size: float | None, text: str) -> bool:
    """A number put in only so the site accepts the post; the real price is given on the phone."""
    p = int(price)
    if p < 500_000:
        return True  # ৳5,000 / ৳10,000 / ৳35,000: no Dhaka property sells for this
    if size and abs(p - size) < 1:
        return True  # the size typed into the price box
    digits = str(p).rstrip("0")
    if len(set(str(p))) == 1 or digits in ("12345", "123456", "1234567", "123456789") or re.fullmatch(r"(\d)\1{4,}", str(p)):
        return True  # 1111111, 9999999, 12345678
    return False


def assess(price: float | None, size: float | None, ptype: str, area: str, text: str = "") -> dict:
    """Read the price against our benchmark. Returns {price, unit, status, note}:
    price: the total price to use (a per-katha or per-sqft rate is turned into a total) or None;
    status: market / good / premium / below / above / token / on_call / none."""
    out = {"price": price, "status": "none", "note": "", "unit": None}
    if not price:
        if ON_CALL.search(text or ""):
            out.update(status="on_call", note="price given on call")
        return out
    land = ptype == "land"
    flatlike = bool(re.search(r"\bflat|apartment|ফ্ল্যাট|\d\s*bed", text[:200], re.I))  # "flat on 3 katha land" is not a plot
    katha = _katha(text, size) if land or ptype == "house" else None
    band = LAND.get(area) if land or ptype == "house" else FLAT.get(area) if ptype == "apartment" else None
    if land and katha and band and not flatlike and price / katha / 1e5 < band[0]:
        per_katha = PER_KATHA.search(text)
        lo, hi = (band[0] * 0.25, band[3]) if per_katha else (band[1], band[2])
        rate = price / katha / 1e5
        already_total = re.search(rf"(?<![\d.]){rate:.0f}(?:\.0+)?\s*(?:lac|lakh|লাখ)", text, re.I) and abs(rate - round(rate)) < 0.05
        if lo <= price / 1e5 <= hi and not already_total and not (PRIVATE_PROJECT.search(text) and not per_katha):
            price = price * katha  # "1.20 crore per katha" (or "20 katha, 5.5 crore") stored as the total
            out["note"] = "per-katha price × size"
    elif size and ptype == "apartment" and PER_SQFT.search(text) and 2_000 <= price <= 80_000:
        price = price * size  # "6,967 tk per sqft"
        out["note"] = "per-sqft price × size"
    out["price"] = price
    if token(price, size, text):
        out.update(price=None, status="token", note="token price in the ad: the real price is given on call")
        return out
    if ptype == "apartment" and size and 300 <= size <= 15_000 and price / size > 150_000:
        out.update(status="above", unit=f"৳{price / size:,.0f} per sqft",
                   note=f"price works out to ৳{price / size:,.0f} per sqft, which cannot be right: ask the seller for the real total price")
        return out
    if band and katha and not flatlike:
        unit = price / katha / 1e5  # lakh per katha (a house: land and building together)
        out["unit"] = f"{unit:.0f} lakh/katha"
        if ptype == "house":
            band = (band[0], band[1], band[2] * 2, band[3] * 3)  # the building adds to the land price
    elif ptype == "apartment" and band and size and 300 <= size <= 15_000:
        unit = price / size
        out["unit"] = f"৳{unit:,.0f} per sqft"
    else:
        out["status"] = "market"  # no band or no size: nothing to compare with
        return out
    floor, low, high, ceil = band
    if unit < floor * 0.25:
        out.update(price=None, status="token", note="far below any real price here: a token number, the real price is given on call")
    elif unit < floor:
        why = "private project, not a RAJUK plot" if area == "purbachal" and land and (PRIVATE_PROJECT.search(text) or not GOVT_PLOT.search(text)) else f"often {CHEAPER.get(area, 'a cheaper place')}, a land share or a typo"
        out.update(status="below", note=f"below market for {area} ({out['unit']}): {why}; check before calling it a deal")
    elif unit < low:
        out.update(status="good", note=f"below the usual {area} price ({out['unit']}): a good price if the address checks out")
    elif unit <= high:
        out["status"] = "market"
    elif unit <= ceil:
        out["status"] = "premium"
    else:
        out.update(status="above", note=f"above any {area} price we have seen ({out['unit']}): check the size")
    return out


def grade(r: dict) -> tuple[str, int, dict]:
    """Lead quality A/B/C from a leads row: a number to call, owner wording, a believable price, a size, and for a plot
    the RAJUK/sector/road details that mark a government allotment. A token price counts as 'price on call', not a fault."""
    text = f"{r.get('title', '')} {r.get('snippet', '')}"
    a = assess(float(r.get("price_bdt") or 0) or None, float(r.get("size_sqft") or 0) or None, r.get("type", ""), r.get("area", ""), text)
    pts = 3 * bool(r.get("phone")) + bool(r.get("size_sqft"))
    pts += {"good": 3, "market": 2, "premium": 1, "token": 0, "on_call": 0, "none": 0, "below": -2, "above": -1}[a["status"]]
    if re.search(r"\bowner\b|মালিক|no\s*broker|ব্রোকার\s*নয়|ব্রোকার\s*ছাড়া", text, re.I):
        pts += 2
    if r.get("type") == "land" and GOVT_PLOT.search(text):
        pts += 1
    from .scout import uttara_sector_missing
    if uttara_sector_missing(r):
        pts -= 2  # not yet qualified: the RAJUK sector is not stated
    return ("A" if pts >= 6 else "B" if pts >= 3 else "C"), pts, a


def plausible(r: dict) -> bool:
    """A price worth printing: it reads as a real price for the area (good, market or premium; below/above is shown with a warning elsewhere)."""
    text = f"{r.get('title', '')} {r.get('snippet', '')}"
    a = assess(float(r.get("price_bdt") or 0) or None, float(r.get("size_sqft") or 0) or None, r.get("type", ""), r.get("area", ""), text)
    return a["status"] in ("good", "market", "premium") and a["price"] == float(r.get("price_bdt") or 0)


def report(paths: list[str]) -> str:
    """Check the bands against newer leads (the weekly manager runs this): per area and type, how many priced leads,
    their middle half, and what share fell below the floor. Counts and rates only, never a lead."""
    from .weekly import load
    seen, units = set(), {}
    for r in load(paths):
        text = f"{r.get('title', '')} {r.get('snippet', '')}"
        a = assess(float(r.get("price_bdt") or 0) or None, float(r.get("size_sqft") or 0) or None, r.get("type", ""), r.get("area", ""), text)
        key = re.sub(r"\W", "", r.get("title", "").lower())[:40]
        if not a["unit"] or key in seen or a["status"] in ("token", "above"):
            continue
        seen.add(key)
        units.setdefault((r["area"], r["type"]), []).append((float(re.sub(r"[^\d.]", "", a["unit"])), a["status"]))
    lines = ["area type: leads, middle half (now) vs band low-high, share below floor"]
    for (area, ptype), v in sorted(units.items()):
        xs = sorted(u for u, _ in v)
        band = (LAND if ptype in ("land", "house") else FLAT).get(area, (0, 0, 0, 0))
        unit = "lakh/katha" if ptype in ("land", "house") else "per sqft"
        lines.append(f"{area} {ptype}: {len(xs)}, {xs[len(xs) // 4]:,.0f}-{xs[3 * len(xs) // 4]:,.0f} vs {band[1]:,}-{band[2]:,} {unit}, "
                     f"{sum(s == 'below' for _, s in v) * 100 // len(v)}% below floor")
    return "\n".join(lines)
