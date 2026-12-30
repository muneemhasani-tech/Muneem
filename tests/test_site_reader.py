"""MRA's own site reader feeds the daily scout with no search engine (28 Dec 2026)."""
import csv
import json

from property_finder import direct, scout, scrape, store, websearch


def fake_readers(monkeypatch, calls):
    def sitemap(src, area, details):
        calls.append((src["id"], area, src.get("per_run")))
        con = store.connect()
        if area == "gulshan":
            store.upsert(con, {"source": src["id"], "url": f"https://www.{src['id']}.com/p/gulshan-{src['id']}-1", "title": f"{len(src['id'])} bed flat for sale Gulshan {src['id']}",
                               "purpose": "sale", "ptype": "apartment", "area": "gulshan", "price": 6e7 + len(src["id"]) * 1e6 + ord(src["id"][1]) * 1e4,
                               "size_sqft": 2600 + 10 * len(src["id"]) + ord(src["id"][0]), "phone": ""})
            store.add_rent(con, {"source": src["id"], "url": "https://r", "area": "gulshan", "price": 2e5, "size_sqft": 3000})
        con.commit(); con.close()
        return {"found": 1, "new": 1, "error": "", "status": 200}

    def lst(src, details):
        calls.append((src["id"], "list", src.get("max_pages")))
        con = store.connect()
        store.upsert(con, {"source": src["id"], "url": f"https://www.{src['id']}.com/details/{len(src['id'])}", "title": f"{len(src['id'])} katha plot sale Bashundhara",
                           "purpose": "sale", "ptype": "land", "area": "bashundhara", "price": 1e8 + len(src["id"]) * 3e6,
                           "size_sqft": 720 * len(src["id"]), "phone": "017110000" + str(len(src["id"])).zfill(2)})
        con.commit(); con.close()
        return {"found": 1, "new": 1, "error": ""}

    def source(src, area, purpose, ptype, q, details):
        calls.append((src["id"], area, ptype))
        return {"found": 0, "new": 0, "error": "anti-bot wall (Cloudflare/captcha)", "status": 403}
    monkeypatch.setattr(scrape, "search_sitemap", sitemap)
    monkeypatch.setattr(scrape, "search_list", lst)
    monkeypatch.setattr(scrape, "search_source", source)


def test_read_keeps_sale_listings_and_leaves_the_dashboard_db_alone(monkeypatch):
    calls = []
    fake_readers(monkeypatch, calls)
    before = store.connect
    rows, rep = direct.read("laptop", per_run=5, pages=1)
    assert store.connect is before
    assert {r["source"] for r in rows} == {"bproperty", "propertyfinderbd", "concordcps", "bdhousing", "aabason", "homefairbd"}
    assert all(r["area"] in scrape.AREAS for r in rows) and not any(r["url"] == "https://r" for r in rows)  # rent stays out
    assert ("bproperty", "gulshan", 5) in calls and ("bdhousing", "list", 1) in calls
    assert sum(1 for c in calls if c[0] == "bikroy") == 1 and "Cloudflare" in rep["bikroy"]["error"]  # stops at the first wall


def test_cloud_run_never_asks_bikroy(monkeypatch):
    calls = []
    fake_readers(monkeypatch, calls)
    direct.read("cloud")
    assert not any(c[0] in ("bikroy", "bdstall") for c in calls)


def test_scout_runs_on_the_site_reader_alone_and_remembers(monkeypatch, tmp_path):
    calls = []
    fake_readers(monkeypatch, calls)
    for k in ("SERPER_API_KEY", "BRIGHTDATA_API_KEY", "BRAVE_API_KEY", "SEARCH_HITS_FILE"):
        monkeypatch.delenv(k, raising=False)
    monkeypatch.setattr(scrape, "fetch", lambda u, t=20: (404, ""))
    laptop = tmp_path / "leads-direct.csv"
    direct.write(str(laptop), [{"url": "https://bikroy.com/en/ad/3-bed-flat-for-sale-uttara-sector-7-abcdefghij", "title": "3 bed flat for sale Uttara sector 7",
                                "ptype": "apartment", "area": "uttara", "price": "15000000", "size_sqft": "1650", "phone": "", "source": "bikroy"}])
    info = scout.run(None, out=str(tmp_path / "o1"), fresh=True, direct="cloud", merge=[str(laptop)])
    assert info["new"] == 7  # Gulshan flats from the 3 sitemap sites, plots from the 3 list sites' items, the laptop's Bikroy ad
    rows = list(csv.DictReader(open(info["leads"], encoding="utf-8")))
    assert any(r["site"] == "Site reader (laptop): Bikroy" for r in rows)
    assert any(r["site"].startswith("Site reader: bdHousing") and r["phone"] for r in rows)
    st = json.load(open(next((tmp_path / "o1").glob("stats-*.json"))))
    assert st["site_reader"]["new_by_site"] and st["searches"] == 1
    again = scout.run(None, out=str(tmp_path / "o2"), seen=info["seen"], direct="cloud", merge=[str(laptop)])
    assert again["new"] == 0 and again["duplicates"] == 7  # tomorrow the same pages are repeats


def test_no_key_and_no_site_reader_still_stops_clearly(monkeypatch, tmp_path):
    import pytest
    for k in ("SERPER_API_KEY", "BRIGHTDATA_API_KEY", "BRAVE_API_KEY", "SEARCH_HITS_FILE"):
        monkeypatch.delenv(k, raising=False)
    with pytest.raises(SystemExit):
        scout.run(None, out=str(tmp_path), fresh=True)
