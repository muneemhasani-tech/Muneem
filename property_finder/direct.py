"""MRA's own site reader: read the listing sites themselves. No search engine, no key, no credit to run out.

It reuses the dashboard's readers in scrape.py, which open only pages that robots.txt allows (AI-crawler bans
included) and pause between requests. Facebook is never read this way: its rules forbid it, so Facebook posts
still need a search engine (Serper or Bright Data).
"""
from __future__ import annotations

import csv
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from . import scrape, store

# From a cloud server (the daily scout): sites that answered cloud servers when last checked (README, Oct 2026).
CLOUD = ("bproperty", "bdhousing", "aabason", "homefairbd", "propertyfinderbd", "concordcps")
# From his own laptop (ZeroBrain): Bikroy refuses cloud servers but answers a home connection.
LAPTOP = CLOUD + ("bikroy",)
FIELDS = ["url", "title", "ptype", "area", "price", "size_sqft", "phone", "source"]
_patch = threading.Lock()
_rows = threading.Lock()


def read(where: str = "cloud", per_run: int = 12, pages: int = 2, areas: list[str] | None = None,
         sources: tuple[str, ...] | None = None) -> tuple[list[dict], dict]:
    """(sale listings, report per site). per_run: newest sitemap pages per area; pages: list pages per site."""
    ids = sources or (LAPTOP if where == "laptop" else CLOUD)
    areas = areas or list(scrape.AREAS)
    report: dict[str, dict] = {}
    rows: list[dict] = []
    with _patch, tempfile.TemporaryDirectory() as tmp:
        orig, local = store.connect, threading.local()
        # each site writes to its own scratch database (never the dashboard's), so parallel sites never lock each other
        store.connect = lambda path=None: orig(path or getattr(local, "db", Path(tmp) / "main.db"))
        try:
            def one(sid: str) -> None:
                local.db = Path(tmp) / f"{sid}.db"
                src = scrape.SOURCES.get(sid)
                if not src:
                    report[sid] = {"found": 0, "new": 0, "error": "unknown site"}
                    return
                rep = {"found": 0, "new": 0, "error": ""}
                t0 = time.time()
                try:
                    if src["mode"] == "sitemap":
                        s = {**src, "per_run": per_run, "rent_per_run": 0}
                        for a in areas:
                            r = scrape.search_sitemap(s, a, 0)
                            rep["found"] += r["found"]; rep["new"] += r["new"]; rep["error"] = rep["error"] or r["error"]
                            if r["error"] and not r["found"]:
                                break  # the sitemap itself failed: the other areas would fail the same way
                    elif src["mode"] == "list":
                        s = {**src, "max_pages": pages, "list": [u for u in src["list"] if "/rent" not in u.lower()]}
                        r = scrape.search_list(s, 0)
                        rep.update(found=r["found"], new=r["new"], error=r["error"])
                    else:  # a site search page per area and type (Bikroy)
                        for a in areas:
                            for t in ("apartment", "land"):
                                r = scrape.search_source(src, a, "sale", t, "", 0)
                                rep["found"] += r["found"]; rep["new"] += r["new"]; rep["error"] = rep["error"] or r["error"]
                                if r["status"] in (0, 403, 429, 503) or r["error"].startswith("skipped"):
                                    raise StopIteration
                except StopIteration:
                    pass
                except Exception as exc:  # noqa: BLE001  one broken site must not stop the others
                    rep["error"] = f"crashed: {exc}"[:160]
                rep["seconds"] = round(time.time() - t0)
                con = store.connect()
                got = [dict(zip(FIELDS, x)) for x in con.execute(
                    "SELECT url, title, ptype, area, price, size_sqft, phone, source FROM listings WHERE purpose='sale'")]
                con.close()
                with _rows:
                    rows.extend(got)
                report[sid] = rep

            with ThreadPoolExecutor(max_workers=len(ids) or 1) as ex:  # sites in parallel, each site one request at a time
                list(ex.map(one, ids))
        finally:
            store.connect = orig
    return [r for r in rows if r["area"] in scrape.AREAS and r["url"]], report


def as_listing(r: dict) -> dict:
    """A site-reader row in the shape the scout's memory and lead file expect."""
    num = lambda v: float(v) if str(v or "").replace(".", "", 1).isdigit() else None
    return {"url": r["url"], "title": r.get("title", ""), "ptype": r.get("ptype") or "apartment", "area": r["area"], "purpose": "sale",
            "price": num(r.get("price")), "size_sqft": num(r.get("size_sqft")), "phone": r.get("phone") or "", "snippet": "",
            "source": r.get("source", "")}


def write(path: str, rows: list[dict]) -> None:
    with open(path, "w", newline="", encoding="utf-8") as f:
        w = csv.DictWriter(f, fieldnames=FIELDS, extrasaction="ignore")
        w.writeheader()
        w.writerows(rows)


def load(path: str) -> list[dict]:
    try:
        return [r for r in csv.DictReader(open(path, encoding="utf-8-sig")) if r.get("url", "").startswith("http") and r.get("area") in scrape.AREAS]
    except OSError:
        return []
