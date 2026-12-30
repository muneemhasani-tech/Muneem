import pytest
import json
import threading
import urllib.request

from property_finder import parse, scrape, store, web

CARDS = """<html><body>
<a href="/en/ad/flat-1"><img src="/i.jpg"><h2>3 Bed Apartment for sale in Gulshan 2</h2> 2,100 sqft 3 beds 3 baths ৳ 2.5 Crore by Owner 01711-223344</a>
<a href="/en/ad/flat-2">Spacious 1800 sq ft flat in Banani, 3 bedrooms, Tk 1,20,00,000 agent Rangs Properties</a>
<a href="/about">About us and many other words to pass the length check but no price anywhere here</a></body></html>"""
LD = """<script type="application/ld+json">{"@type":"ItemList","itemListElement":[{"name":"Plot in Purbachal","url":"/p/9","offers":{"price":"9500000"}}]}</script>"""


def test_card_extraction():
    rows = {r["url"]: r for r in parse.extract(CARDS, "https://x.bd/")}
    a = rows["https://x.bd/en/ad/flat-1"]
    assert a["price"] == 2.5e7 and a["size_sqft"] == 2100 and a["beds"] == 3 and a["is_owner"] == 1
    assert a["phone"] == "01711223344" and a["image"] == "https://x.bd/i.jpg"
    assert len(rows) == 2


def test_jsonld_extraction():
    r = parse.extract(LD, "https://x.bd/")[0]
    assert r["price"] == 9500000 and r["url"] == "https://x.bd/p/9"


def test_price_units():
    assert parse.parse_price("৳ 85 lakh") == 8.5e6
    assert parse.parse_price("Tk 45,000") == 45000


def test_url_building():
    b = scrape.build_url(scrape.SOURCES["bikroy"], "gulshan", "sale", "apartment")
    assert b == "https://bikroy.com/en/ads/dhaka/property?query=gulshan+apartment+sale"
    assert scrape.build_url(scrape.SOURCES["bikroy"], "gulshan", "rent", "apartment") is None
    assert len(scrape.SOURCES) >= 8


def test_store_dedupe_and_price_drop(tmp_path):
    con = store.connect(tmp_path / "t.db")
    base = dict(title="Flat", purpose="sale", ptype="apartment", area="gulshan", price=2e7, size_sqft=1500, beds=3)
    assert store.upsert(con, {**base, "source": "a", "url": "https://a/1"})
    assert store.upsert(con, {**base, "source": "b", "url": "https://b/9"})
    assert not store.upsert(con, {**base, "source": "a", "url": "https://a/1", "price": 1.8e7})
    rows = store.query(con, sort="drop")
    assert {r["sites"] for r in rows} <= {2, 1} and any(r["dropped"] for r in rows)


def test_web_roundtrip(tmp_path, monkeypatch):
    import http.cookiejar
    from property_finder import auth
    monkeypatch.setattr(store, "DB", tmp_path / "w.db")
    monkeypatch.setattr(store.connect, "__defaults__", (tmp_path / "w.db",))
    con = store.connect()
    auth.create_user(con, "a@mra.test", "Admin", "long enough pw", role="admin", status="approved", by="test")
    con.close()
    srv = web.serve(0, open_browser=False)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{srv.server_port}"
    with pytest.raises(urllib.error.HTTPError):  # signed out: no data
        urllib.request.urlopen(base + "/api/config")
    assert b"Request access" in urllib.request.urlopen(base + "/").read()
    op = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))
    op.open(urllib.request.Request(base + "/api/auth/login", json.dumps({"email": "a@mra.test", "password": "long enough pw"}).encode(),
                                   {"Content-Type": "application/json"}))
    assert json.load(op.open(base + "/api/config"))["areas"]["bashundhara"]
    assert json.load(op.open(base + "/api/listings"))["rows"] == []
    assert b"/static/logo-navy.png" in op.open(base + "/").read()
    assert urllib.request.urlopen(base + "/static/logo.png").read()[:4] == b"\x89PNG"
    assert json.load(op.open(base + "/api/assumptions"))["growth_pct"] == 6
    assert op.open(base + "/api/export.csv").read().decode("utf-8-sig").startswith("Name,Phone")
    srv.shutdown()


def test_robots_gate(monkeypatch):
    txt = "User-agent: *\nDisallow: /search\nCrawl-delay: 3\n"
    calls = []

    def fake_fetch(url, timeout=20):
        calls.append(url)
        return (200, txt) if url.endswith("/robots.txt") else (200, "<html></html>")

    monkeypatch.setattr(scrape, "fetch", fake_fetch)
    scrape._ROBOTS.clear()
    assert scrape.may_fetch("https://a.bd/search?q=x") == (False, "disallowed by robots.txt")
    assert scrape.may_fetch("https://a.bd/flats/gulshan")[0] is True
    assert scrape.crawl_delay("https://a.bd/x") == 3.0
    scrape._ROBOTS.clear()
    txt = "User-agent: *\nAllow: /\n\nUser-agent: ClaudeBot\nDisallow: /\n"
    monkeypatch.setenv("CLAUDECODE", "1")
    assert scrape.may_fetch("https://a.bd/flats")[0] is False  # an AI agent at the wheel obeys AI-bot bans
    monkeypatch.delenv("CLAUDECODE")
    scrape._ROBOTS.clear()
    assert scrape.may_fetch("https://a.bd/flats")[0] is True   # the user's own runs follow the * rules
    scrape._ROBOTS.clear()
    monkeypatch.setattr(scrape, "fetch", lambda u, t=20: (0, ""))
    assert scrape.may_fetch("https://b.bd/x")[0] is False  # unknown robots.txt means no crawl
    scrape._ROBOTS.clear()
    monkeypatch.setattr(scrape, "fetch", lambda u, t=20: (404, ""))
    assert scrape.may_fetch("https://c.bd/x")[0] is True


def test_probe_blocked_robots(monkeypatch, tmp_path):
    monkeypatch.delenv("SERPER_API_KEY", raising=False)
    monkeypatch.delenv("BRAVE_API_KEY", raising=False)
    monkeypatch.setattr(scrape, "fetch", lambda u, t=20: (200, "User-agent: *\nDisallow: /\n") if u.endswith("robots.txt") else (200, ""))
    monkeypatch.setattr(scrape.time, "sleep", lambda s: None)
    scrape._ROBOTS.clear()
    monkeypatch.setattr(store.connect, "__defaults__", (tmp_path / "p.db",))
    rows = scrape.probe()
    from property_finder import websearch
    assert len(rows) == len(scrape.SOURCES) + len(websearch.QUERIES)
    assert all(r["verdict"].startswith(("BLOCKED", "NEEDS A SEARCH API KEY")) for r in rows)


def test_roi_math_and_rent_hidden(tmp_path):
    from property_finder import roi
    con = store.connect(tmp_path / "r.db")
    store.upsert(con, dict(source="a", url="https://a/1", title="Flat", purpose="sale", ptype="apartment", area="gulshan",
                           price=32_000_000, size_sqft=1850, beds=3))
    store.upsert(con, dict(source="a", url="https://a/2", title="Plot", purpose="sale", ptype="land", area="purbachal",
                           price=14_500_000, size_sqft=3600))
    store.upsert(con, dict(source="a", url="https://a/9", title="Rent flat", purpose="rent", ptype="apartment", area="gulshan",
                           price=90000, size_sqft=1800))  # a rent ad must never appear as a listing
    con.commit()
    rows = {r["title"]: r for r in store.query(con)}
    assert "Rent flat" not in rows and len(rows) == 2
    f = rows["Flat"]                      # 1850 sqft x 55 = 101,750 a month
    assert f["rent_est"] == 101750 and f["gross"] == round(101750 * 12 / 32e6 * 100, 2)
    assert f["net"] < f["gross"] and f["total"] > f["net"] * 5 - 1
    assert rows["Plot"]["rent_est"] is None and rows["Plot"]["total"] == round((1.06 ** 5 - 1) * 100, 1)
    assert store.query(con, min_roi=999) == []
    for i in range(5):                    # enough rent ads: measured benchmark replaces the placeholder
        store.add_rent(con, dict(url=f"https://a/r{i}", source="a", area="gulshan", price=2000 * 100, size_sqft=2000))
    assert roi.benchmarks(con)["gulshan"][0] == 100
    assert {r["title"]: r for r in store.query(con)}["Flat"]["rent_est"] == 185000
    roi.save(con, {"growth_pct": 10})
    assert roi.load(con)["growth_pct"] == 10


FLIGHT = ('<script>self.__next_f.push([1,"20:T2e,<p>Lovely flat of 1,450 sqft, 3 beds.</p>\\n"])</script>'
          '<script>self.__next_f.push([1,"9:{\\"title\\":\\"Lake flat Gulshan 2\\",\\"slug\\":\\"lake-flat-1\\",\\"price\\":18500000,'
          '\\"status\\":\\"Sale\\",\\"hide_price\\":false,\\"description\\":\\"$20\\",\\"userName\\":\\"Sample Owner\\",'
          '\\"tags\\":\\"[\\\\\\"Apartment\\\\\\",\\\\\\"Gulshan\\\\\\"]\\",\\"detail\\":{\\"bathrooms\\":\\"3\\"}}\\n"])</script>')


def test_detail_record_from_flight_data():
    r = parse.detail_record(FLIGHT, "https://x.bd/property/lake-flat-1")
    assert r["title"] == "Lake flat Gulshan 2" and r["price"] == 18500000 and r["purpose"] == "sale"
    assert r["ptype"] == "apartment" and r["baths"] == 3 and r["size_sqft"] == 1450 and r["beds"] == 3
    assert "Gulshan" in r["tags"]


def test_sitemap_crawl(tmp_path, monkeypatch):
    monkeypatch.setattr(store.connect, "__defaults__", (tmp_path / "s.db",))
    xml = ("<urlset><url><loc>https://x.bd/property/lake-flat-gulshan-1</loc><lastmod>2026-10-01</lastmod></url>"
           "<url><loc>https://x.bd/property/other-uttara-9</loc><lastmod>2026-10-02</lastmod></url>"
           "<url><loc>https://x.bd/news/gulshan-guide</loc><lastmod>2026-10-02</lastmod></url></urlset>")
    pages = {"https://x.bd/robots.txt": "User-agent: *\nAllow: /\n", "https://x.bd/sitemap.xml": xml,
             "https://x.bd/property/lake-flat-gulshan-1": FLIGHT.replace("lake-flat-1", "lake-flat-gulshan-1")}
    monkeypatch.setattr(scrape, "fetch", lambda u, t=20: (200, pages[u]) if u in pages else (404, ""))
    monkeypatch.setattr(scrape.time, "sleep", lambda s: None)
    scrape._ROBOTS.clear(); scrape._SITEMAPS.clear()
    src = {"id": "x", "sitemap": "https://x.bd/sitemap.xml", "match": "/property/"}
    res = scrape.search_sitemap(src, "gulshan", 0)
    assert res["found"] == 1 and res["new"] == 1
    assert scrape.search_sitemap(src, "gulshan", 0)["found"] == 0  # unchanged pages are not fetched twice
    rows = store.query(store.connect())
    assert rows[0]["title"] == "Lake flat Gulshan 2" and rows[0]["area"] == "gulshan"


def test_web_search_results_become_listings(tmp_path, monkeypatch):
    from property_finder import websearch
    monkeypatch.setattr(store.connect, "__defaults__", (tmp_path / "w.db",))
    monkeypatch.setattr(scrape, "fetch", lambda u, t=20: (404, ""))
    monkeypatch.setattr(websearch.time, "sleep", lambda s: None)
    monkeypatch.setenv("SERPER_API_KEY", "test-key")
    hits = [
        {"title": "3 bed flat for sale in Gulshan 2 | Facebook", "url": "https://www.facebook.com/groups/1/posts/2",
         "snippet": "2850 sqft, south facing, price 3.2 crore. Call 01711-223344", "date": ""},
        {"title": "Need a flat in Gulshan", "url": "https://www.facebook.com/groups/1/posts/3", "snippet": "Looking for 3 bed, sale", "date": ""},
        {"title": "Flat for sale in Mirpur", "url": "https://www.facebook.com/groups/1/posts/4", "snippet": "1200 sqft", "date": ""},
    ]
    calls = []
    monkeypatch.setattr(websearch, "run_query", lambda p, k, q: (calls.append(q), (200, hits))[1])
    monkeypatch.setattr(websearch, "QUERIES", [{"id": "fb_groups", "name": "Facebook groups", "q": "site:facebook.com/groups \"{area}\" flat sale"}])
    res = websearch.search_web(["gulshan"])
    assert calls == ['site:facebook.com/groups "Gulshan" flat sale'] and res[0]["new"] == 1
    r = store.query(store.connect())[0]
    assert r["title"] == "3 bed flat for sale in Gulshan 2" and r["price"] == 3.2e7 and r["phone"] == "01711223344"
    assert r["found_via"].startswith("Google (Serper): site:facebook.com/groups") and "2850 sqft" in r["snippet"]
    assert websearch.search_web(["gulshan"])[0]["new"] == 0 and len(calls) == 1  # same query not repeated within 20h
    monkeypatch.delenv("SERPER_API_KEY")
    assert "API key" in websearch.search_web(["gulshan"])[0]["error"]


def test_bangla_and_fancy_text():
    assert parse.facts("𝟐𝟒𝟐𝟎 𝐒𝐅𝐓 দাম ২ কোটি ৫০ লাখ")["price"] == 2.5e7
    assert parse.facts("𝟐𝟒𝟐𝟎 𝐒𝐅𝐓")["size_sqft"] == 2420
    assert parse.facts("৳ ৩.৫ কোটি")["price"] == 3.5e7


def test_search_result_filter():
    from property_finder.websearch import is_listing
    assert is_listing("https://www.facebook.com/groups/1/posts/2/")
    assert is_listing("https://www.facebook.com/marketplace/item/123/")
    assert not is_listing("https://www.facebook.com/groups/1/")                       # a whole group
    assert is_listing("https://bikroy.com/en/ad/3-bed-flat-for-sale-gulshan-for-sale-dhaka")
    assert not is_listing("https://bikroy.com/bn/gulshan/houses-apartments-for-sale")  # category page
    assert not is_listing("https://www.zameen.com/Flats_Apartments/Karachi_Gulshan_e_Iqbal-1.html")
    assert not is_listing("https://www.assuregroupbd.com/property-for-sale")
    assert not is_listing("https://x.com/flats-in-gulshan-123", "18+ Flats for Sale in Gulshan")
    assert not is_listing("https://www.bproperty.com/property/x-1")                     # already crawled directly


def test_web_hit_filters():
    from property_finder import websearch as w
    fb = {"id": "fb_groups", "host": r"(^|\.)facebook\.com$", "engine_label": "x"}
    hit = {"title": "Flat for sale in Gulshan 2", "url": "https://www.facebook.com/groups/1/posts/2", "snippet": "3 bed 2856 sqft, price 3 crore"}
    assert w.to_listing(hit, fb, "q", "gulshan")["size_sqft"] == 2856
    assert w.to_listing({**hit, "url": "https://bikroy.com/x"}, fb, "q", "gulshan") is None  # wrong host
    assert w.to_listing({**hit, "title": "Flat for sale in Gulshan e Iqbal"}, fb, "q", "gulshan") is None
    dev = {"id": "dev_rangs", "host": r"rangsproperties\.com$", "engine_label": "x"}
    page = {"title": "Diorama in Gulshan", "snippet": "Project", "url": "https://rangsproperties.com/projects/Diorama"}
    assert w.to_listing(page, dev, "q", "gulshan")  # no "for sale" needed for a developer
    assert w.to_listing({**page, "url": "https://rangsproperties.com/about-us"}, dev, "q", "gulshan") is None


def test_absurd_values_are_kept_and_flagged(tmp_path):
    con = store.connect(tmp_path / "f.db")
    r = {"source": "s", "url": "https://x/1", "title": "t", "purpose": "sale", "ptype": "apartment", "area": "gulshan",
         "price": 1250.0, "size_sqft": 2.0}
    assert store.upsert(con, r)
    row = con.execute("SELECT price, size_sqft, data_flags FROM listings").fetchone()
    assert row["price"] == 1250 and row["size_sqft"] == 2  # shown as found
    assert "price 1,250 BDT looks absurd" in row["data_flags"] and "size 2 sqft looks absurd" in row["data_flags"]
    r2 = dict(r, url="https://x/2", price=None, size_sqft=None)
    store.upsert(con, r2)
    assert "price missing" in con.execute("SELECT data_flags FROM listings WHERE url='https://x/2'").fetchone()[0]


def test_job_survives_a_crashing_source(tmp_path, monkeypatch):
    monkeypatch.setattr(store.connect, "__defaults__", (tmp_path / "j.db",))
    monkeypatch.setattr(scrape.time, "sleep", lambda s: None)
    def boom(*a, **k):
        raise RuntimeError("database is locked")
    monkeypatch.setattr(scrape, "search_list", boom)
    job = scrape.Job()
    job.start(["gulshan"], ["apartment"], ["aabason"], web=False, benchmark=False)
    import time as _t
    end = _t.monotonic() + 10  # sleep is patched out, so wait on the clock
    while job.snapshot()["running"] and _t.monotonic() < end:
        pass
    s = job.snapshot()
    assert not s["running"] and "crashed: database is locked" in s["results"][0]["error"]


def test_scout_plan_dedupe_and_filters(tmp_path, monkeypatch):
    import datetime as dt
    from property_finder import scout, websearch as w
    a, b = scout.plan(dt.date(2026, 11, 18)), scout.plan(dt.date(2026, 11, 19))
    assert len(a) == 2 * len(scout.AREAS) + len(scout.CONF["portal_daily"]) + scout.CONF["extra_per_day"]
    assert not {x["q"] for x in a[16:]} & {x["q"] for x in b[16:]}          # a different rotating slice each day
    assert w.is_listing("https://www.bdhousing.com/details/245411/2390-sqft-used-apartment-banani", "2390 sqft", portals_ok=True)  # not "housing.com"
    assert w.is_listing("https://bikroy.com/gulshan/houses-apartments-for-sale/3bdrm-apartment-in-gulshan", portals_ok=True)
    assert not w.is_listing("https://bikroy.com/gulshan/houses-apartments-for-sale", portals_ok=True)
    hits = [{"title": "Flat sale in Gulshan 2", "url": "https://www.facebook.com/groups/1/posts/2/",
             "snippet": "Ready flat for sale at North Gulshan, 2650 sft, 4th floor, 3 bed, price 3.5 crore, call 01711000004 now please"},
            {"title": "Flat sale Gulshan North", "url": "https://www.facebook.com/groups/9/posts/8/",       # same ad, another group
             "snippet": "Ready flat for sale at North Gulshan, 2650 sft, 4th floor, 3 bed, price 3.5 crore, call 01711000004 now please"}]
    monkeypatch.setenv("SERPER_API_KEY", "k")
    monkeypatch.setattr(w, "run_query", lambda p, k, q, tbs="": (200, hits))
    r1 = scout.run(None, out=str(tmp_path / "d1"), extra=0, day=dt.date(2026, 11, 18))
    assert r1["new"] == 1 and r1["duplicates"] >= 1                          # the repost is caught
    r2 = scout.run(None, out=str(tmp_path / "d2"), extra=0, day=dt.date(2026, 11, 19), seen=r1["seen"])
    assert r2["new"] == 0                                                     # nothing repeats the next day


def test_scout_seen_file_calls_and_drafts(tmp_path):
    import datetime as dt
    from property_finder import scout
    day = dt.date(2026, 11, 20)
    p = tmp_path / "seen.tsv"
    p.write_text("aaaaaaaa\t2026-11-19\nbbbbbbbb\t2026-09-01\n", encoding="utf-8")
    _, keep = scout.read_seen(str(p), day)
    assert list(keep) == ["aaaaaaaa"]                                   # old hashes are forgotten, so the file stays small
    row = lambda **k: {"title": "Flat sale", "snippet": "", "area": "gulshan", "type": "apartment", "phone": "", "price_bdt": 3e7,
                       "size_sqft": 1800, "gross_yield_pct": "", **k}
    rows = [row(phone="017", snippet="owner direct"), row(phone="017"), row(phone="018"), row()]
    calls = scout.top_calls(rows)
    assert [r["phone"] for r in calls] == ["017", "018", ""] and calls[0]["snippet"] == "owner direct"   # one call per number
    en, bn = scout.drafts(calls[0])
    assert "MRA Real Estate" in en and "গুলশান" in bn and "Flat sale" in en
    assert scout.flag(row(price_bdt="", size_sqft="", title="Flat, Gulshan 2 Road 55")) == "price missing - ask seller; size missing - ask seller"


def test_scout_fresh_mode_asks_google_for_the_last_day(tmp_path, monkeypatch):
    import datetime as dt
    from property_finder import scout, websearch as w
    seen = []
    monkeypatch.setenv("SERPER_API_KEY", "k")
    monkeypatch.setattr(w, "run_query", lambda p, k, q, tbs="": (seen.append(tbs), (200, []))[1])
    scout.run(None, out=str(tmp_path), extra=4, day=dt.date(2026, 11, 18), fresh=True)
    assert "qdr:d" in seen and "" in seen  # Facebook searches ask for the last day; portal searches are not forced to
    assert seen.count("qdr:d") < len(seen)


def test_scout_rejects_foreign_and_non_property_results():
    from property_finder import websearch as w
    spec = {"id": "Facebook groups", "engine_label": "Google", "portals_ok": True}
    bad = [("Flat Available For Sale Gulshan-e-Maymar Sector X-4", "flat sale karachi"),
           ("2 BHK Semi-Furnished Flat for Sale in Purbachal, Rajarhat", "flat sale"),
           ("Price Not Fixt Basey Pore Ache Ami New Monitor Kinsi", "monitor Gulshan sale")]
    for t, sn in bad:
        assert w.to_listing({"title": t, "url": "https://www.facebook.com/groups/1/posts/2/", "snippet": sn}, spec, "q", "gulshan") is None
    ok = w.to_listing({"title": "Flat sale in Gulshan 2", "url": "https://www.facebook.com/groups/1/posts/3/",
                       "snippet": "Ready flat for sale at Gulshan, 2650 sft, price 3.5 crore"}, spec, "q", "gulshan")
    assert ok and ok["price"] == 35_000_000


def test_scout_seen_file_holds_no_phone_derived_hash(tmp_path, monkeypatch):
    import datetime as dt
    from property_finder import scout, websearch as w
    hit = {"title": "Flat sale in Gulshan 2", "url": "https://www.facebook.com/groups/1/posts/2/",
           "snippet": "Ready flat for sale at Gulshan, 2650 sft, price 3.5 crore, call 01711000004 now please"}
    monkeypatch.setenv("SERPER_API_KEY", "k")
    monkeypatch.setattr(w, "run_query", lambda p, k, q, tbs="": (200, [hit]))
    r = scout.run(None, out=str(tmp_path), extra=0, day=dt.date(2026, 11, 18), seen=None)
    keys = {k for line in open(r["seen"]).read().splitlines() for k in line.split()[1:]}
    assert scout._h("u" + hit["url"]) in keys and len(keys) >= 2
    phone_fp = scout._h("p:01711000004:gulshan:2650")
    assert phone_fp not in keys


def test_scout_every_portal_is_searched_every_day():
    import datetime as dt
    from property_finder import scout
    for n in range(14):
        labels = {x["label"] for x in scout.plan(dt.date(2026, 11, 1) + dt.timedelta(days=n))}
        assert {"Bproperty", "Bikroy", "bdHousing", "Bdstall"} <= labels, n
    assert len(scout.plan(dt.date(2026, 11, 20))) == 2 * len(scout.AREAS) + 4 + scout.CONF["extra_per_day"] == 26


def test_scout_writes_a_small_stats_file_for_the_manager(tmp_path, monkeypatch):
    import datetime as dt
    import json as _j
    from property_finder import scout, websearch as w
    hit = {"title": "Flat sale in Gulshan 2", "url": "https://www.facebook.com/groups/1/posts/2/",
           "snippet": "Ready flat for sale at Gulshan, 2650 sft, price 3.5 crore, call 01711000004 now please"}
    monkeypatch.setenv("SERPER_API_KEY", "k")
    monkeypatch.setattr(w, "run_query", lambda p, k, q, tbs="": (200, [hit]) if "Gulshan" in q else (200, []))
    r = scout.run(None, out=str(tmp_path), extra=0, day=dt.date(2026, 11, 18), enrich_top=0)
    st = _j.loads(open(r["stats"]).read())
    assert st["new"] == 1 and st["with_phone"] == 1 and st["with_price"] == 1 and st["memory_used"] is False
    assert st["zero_result_searches"] and not st["errored_searches"] and len(open(r["stats"]).read()) < 4000


def test_scout_absurd_price_does_not_win_a_call_slot():
    from property_finder import scout
    row = lambda **k: {"title": "Flat sale", "snippet": "", "area": "gulshan", "type": "apartment", "phone": "", "price_bdt": "",
                       "size_sqft": 1800, "gross_yield_pct": "", **k}
    calls = scout.top_calls([row(phone="011", price_bdt=5000), row(phone="012", price_bdt=25_000_000)], n=1)
    assert calls[0]["phone"] == "012"


def test_price_word_formats():
    from property_finder import parse
    assert parse.parse_price("Total Price- 2.00.00.000/-") == 2e7
    assert parse.parse_price(parse.norm("দাম 1,20,00,000 টাকা")) == 1.2e7
    assert parse.parse_price("asking price 2.5 crore") == 2.5e7
    assert parse.parse_price("Price: 01711000004") is None  # a phone, not a price


def test_title_price_beats_snippet():
    from property_finder import websearch
    hit = {"title": "3 Katha Plot Sale Purbachal Sector-2 | 26000000", "url": "https://www.bproperty.com/property/3-katha-plot-sale-purbachal",
           "snippet": "Purbachal; 3 Katha Plot Sale Purbachal Sector-2. Residential Sale. Flat with in Baridhara Diplomatic. BDT 10,000."}
    r = websearch.to_listing(hit, {"id": "Bproperty", "engine_label": "Google", "portals_ok": True}, "q", "purbachal")
    assert r and r["price"] == 26_000_000


def test_crore_typos_and_per_katha():
    from property_finder import parse, websearch
    assert parse.parse_price("Price:- 1 Core 60 Lakh") == 1.6e7
    assert parse.parse_price(parse.norm("1কটি 25লক্ষ টাকায়")) == 1.25e7
    hit = {"title": "North facing 10 katha sale at Rajuk Purbachal sector 5", "url": "https://www.bproperty.com/property/north-facing-10-katha",
           "snippet": "Sector #05, Rajuk Purbachal, Dhaka. BDT 90,00,000 per katha."}
    r = websearch.to_listing(hit, {"id": "Bproperty", "engine_label": "Google", "portals_ok": True}, "q", "purbachal")
    assert r and r["price"] == 9e7


def test_absurd_price_per_sqft_is_flagged_and_loses_call_slot():
    from property_finder import scout
    bad = {"price_bdt": 1731600000, "size_sqft": 1332, "phone": "01778617330", "title": "Used Flat for Sale at Bashundhara R/A",
           "snippet": "", "gross_yield_pct": "", "type": "apartment"}
    good = {**bad, "price_bdt": 17316000, "phone": "01711111111", "title": "Flat sale"}
    assert not scout.plausible_price(bad) and scout.plausible_price(good)
    assert scout.top_calls([bad, good], 1)[0] is good
    assert "per sqft" in scout.flag(bad)


def test_size_restated_as_per_sqft_is_not_a_rate():
    from property_finder import parse
    f = parse.facts("SOUTH/EAST CORNER PLOT 3380 SQFT APARTMENT FOR SALE IN BASHUNDHARA RA Building G+9 Double Unit 3380/SQFT 15 Katha Land")
    assert f["size_sqft"] == 3380 and f["price"] is None
    assert parse.facts("1500 sqft flat, 12,000 per sqft")["price"] == 18_000_000


def test_crore_then_bare_lakh_figure():
    from property_finder import parse
    assert parse.parse_price("Flat Sell Gulshan-1 Nearby lake 3 cr 80 ...") == 3.8e7
    assert parse.parse_price("price 1.20 cr 2 car parking") == 1.2e7
    assert parse.parse_price("3 cr 5 katha plot") == 3e7


def test_weekly_summary_builds(tmp_path):
    import csv
    from property_finder import weekly, scout
    rows = [{"date": f"2026-11-2{i % 3}", "area": a, "type": t, "title": f"{t} in {a} sector 4", "price_bdt": 20_000_000 if i % 2 else "",
             "size_sqft": 1500, "price_per_sqft": "", "gross_yield_pct": "", "phone": "01711111111" if i % 3 == 0 else "",
             "site": "Facebook groups", "url": f"https://x/{i}", "snippet": "", "query": "", "fingerprints": ""}
            for i, (a, t) in enumerate([("gulshan", "apartment"), ("uttara", "land"), ("banani", "house"), ("gulshan", "land")])]
    p = tmp_path / "leads.csv"
    with open(p, "w", encoding="utf-8-sig", newline="") as f:
        w = csv.DictWriter(f, fieldnames=scout.COLS, extrasaction="ignore")
        w.writeheader()
        w.writerows(rows)
    out = tmp_path / "w.html"
    assert weekly.write([str(p)], str(out))["rows"] == 4
    h = out.read_text(encoding="utf-8")
    assert "new properties" in h and "<script" not in h and "<style" not in h
    page = weekly.onepager_html(weekly.load([str(p)]), {})
    assert "<svg" in page and "How a lead reaches you" in page and "01711111111" not in page  # aggregates only, safe to forward
    assert "cid:att0" in weekly.email_html(weekly.load([str(p)]), "cid:att0")
    empty = tmp_path / "empty.csv"
    empty.write_text(",".join(scout.COLS) + "\n", encoding="utf-8")
    assert weekly.make([str(empty)], [], str(tmp_path / "e"))["rows"] == 0


def test_google_wrapped_bikroy_ads_are_listings_but_category_pages_are_not():
    from property_finder import websearch as w
    g = "https://www.google.com/goto?url=CAESpAEBxCJF1"
    assert w.is_listing(g, "3 Katha Near 300 Feet Jalshari Plot Sale Rajuk Purbachal", False, True)
    assert w.is_listing(g, "4 Bedroom Apartment in Gulshan 2 Estate for sale", False, True)
    assert not w.is_listing(g, "4 Bedrooms Flat for sale in basundhara - Dhaka", False, True)
    assert not w.is_listing(g, "Property in Gulshan for rent & sale ...", False, True)
    assert not w.is_listing(g, "3 Katha Plot Sale Purbachal", False, False)  # only for portal searches


def test_site_directory_promotes_after_two_good_weeks_and_scout_uses_only_active(tmp_path, monkeypatch):
    import datetime as dt, json
    from property_finder import sites, websearch, scout
    assert sites.clean("www.PBazaar.com") == "pbazaar.com"
    assert sites.clean("bikroy.com") is None and sites.clean('evil.com" OR site:x') is None
    hit = lambda i: {"title": f"3 Katha Plot Sale Gulshan {i}", "url": f"https://pbazaar.com/listing/plot-sale-gulshan-{i:04d}",
                     "snippet": "3 katha plot for sale in Gulshan, price 5 crore"}
    monkeypatch.setenv("SERPER_API_KEY", "k")
    monkeypatch.setattr(websearch, "run_query", lambda prov, key, q, tbs="": (200, [hit(i) for i in range(4)] if "site:" in q else []))
    reg = tmp_path / "r.json"
    reg.write_text(json.dumps(sites.update(None, [], ["pbazaar.com"], dt.date(2026, 11, 27))), encoding="utf-8")
    assert sites.active(str(reg)) == []  # one good week is not enough
    reg.write_text(json.dumps(sites.update(str(reg), [], [], dt.date(2026, 12, 4))), encoding="utf-8")
    assert sites.active(str(reg)) == ["pbazaar.com"]
    p = scout.plan(dt.date(2026, 12, 5), sites=sites.active(str(reg)) + ['bad" OR site:x'])
    assert len(p) == 26 and sum(x["label"].startswith("Directory:") for x in p) == 1
    assert all("bad" not in x["q"] for x in p)


def test_foreign_and_discussion_posts_are_dropped_but_urgent_sellers_kept():
    from property_finder import websearch as w
    bad = ["1350 sqft 3bhk flat sale near andal airport", "Luxury Duplex 110 gaz only 78 lakh near kanker Khera",
           "PAC তেহ জমির দাম এত বেশি হবার কারন কী?", "বসুন্ধরায় ফ্ল্যাট বিক্রি করার জন্য কিছু কমিশন ভিত্তিক মিডিয়া দরকার।"]
    assert all(w.FOREIGN.search(t) or w.WANTED.search(t) for t in bad)
    assert not w.WANTED.search("জরুরি ভিত্তিতে টাকার দরকার পূর্বাচলে 3 কাঠা প্লট বিক্রি করা হবে।")


def test_associate_emails_route_by_area_and_type(tmp_path):
    import csv, json
    from property_finder import mailer, scout
    rows = [{"date": "2026-11-25", "area": a, "type": t, "title": f"{t} sale {a} {i}", "price_bdt": 15_000_000, "size_sqft": 1500,
             "price_per_sqft": "", "gross_yield_pct": "", "phone": "01711111111" if i == 0 else "", "site": "Facebook groups",
             "url": f"https://x/{i}", "snippet": "", "query": "", "fingerprints": ""}
            for i, (a, t) in enumerate([("bashundhara", "apartment"), ("bashundhara", "house"), ("gulshan", "land"), ("dhanmondi", "house")])]
    p = tmp_path / "leads.csv"
    with open(p, "w", encoding="utf-8-sig", newline="") as f:
        w = csv.DictWriter(f, fieldnames=scout.COLS, extrasaction="ignore")
        w.writeheader()
        w.writerows(rows)
    routes = tmp_path / "r.json"
    routes.write_text(json.dumps({"associates": [
        {"name": "Owner", "email": "o@example.com", "all": True, "focus": {"areas": ["gulshan"], "types": ["land"]}},
        {"name": "A", "email": "a@example.com", "areas": ["bashundhara"], "types": ["apartment", "land"]},
        {"name": "B", "email": "b@example.com", "areas": ["dhanmondi"], "types": []},
        {"name": "Bad", "email": "not-an-email", "areas": []}]}), encoding="utf-8")
    m = {x["name"]: x for x in mailer.make(str(routes), [str(p)], str(tmp_path / "out"), "25 Nov 2026")}
    assert set(m) == {"Owner", "A", "B"} and (m["Owner"]["count"], m["A"]["count"], m["B"]["count"]) == (4, 2, 1)  # A's land includes land with building
    h = (tmp_path / "out" / m["A"]["html"]).read_text(encoding="utf-8")
    assert "wa.me/8801711111111?text=" in h and "<script" not in h and "Land with building" in h
    assert mailer._note("price missing - ask seller; size missing - ask seller") == "Ask the seller for: price, size"


def test_property_type_reads_title_first_and_bangla():
    from property_finder import parse
    assert parse.ptype_of("জমি বিক্রয় | বসুন্ধরা আবাসিক এলাকা") == "land"
    assert parse.ptype_of("ফ্ল্যাট বিক্রয়") == "apartment"
    assert parse.ptype_of("বাড়ি বিক্রি হবে") == "house"
    assert parse.ptype_of("Flat with 3 katha land") == "apartment"
    assert parse.ptype_of("Ready flat sale", "Land: 3 katha, G+6") == "apartment"
    assert parse.ptype_of("Urgent sale Purbachal", "3 katha plot, sector 18") == "land"


def test_baridhara_area_and_multi_rule_routes(tmp_path):
    import json
    from property_finder import scrape, mailer
    assert scrape._area_in("3 katha plot sale Baridhara Diplomatic Zone", None) == "baridhara"
    assert scrape._area_in("Flat sale Baridhara J Block", None) != "baridhara"
    assert scrape._area_in("5 katha plot sale Baridhara DOHS", None) != "baridhara"
    assert scrape._area_in("ঢাকা বারিধারা ডিওএইচএস প্লট বিক্রি", None) != "baridhara"
    assert scrape._area_in("Plot in Baridhara Diplomatic Zone, near DOHS", None) == "baridhara"
    assert any('"Baridhara Diplomatic"' in x["q"] for x in __import__("property_finder.scout", fromlist=["plan"]).plan(__import__("datetime").date(2026, 11, 26)))
    r = tmp_path / "r.json"
    r.write_text(json.dumps({"associates": [{"name": "S", "email": "s@example.com", "rules": [
        {"areas": ["gulshan"], "types": ["apartment"]}, {"areas": ["uttara"], "types": ["apartment", "land"]}]}]}), encoding="utf-8")
    a = mailer.load_routes(str(r))[0]
    rows = [{"area": "gulshan", "type": "apartment"}, {"area": "gulshan", "type": "land"}, {"area": "uttara", "type": "house"}]
    assert mailer.mine(rows, a) == [rows[0], rows[2]]


def test_sendmail_posts_each_email_and_skips_empty(tmp_path, monkeypatch):
    import json
    from property_finder import sendmail
    (tmp_path / "a.html").write_text("<p>a</p>", encoding="utf-8")
    (tmp_path / "a.txt").write_text("a", encoding="utf-8")
    (tmp_path / "manifest.json").write_text(json.dumps([
        {"to": "a@example.com", "subject": "MRA fresh leads x", "html": "a.html", "text": "a.txt", "count": 3, "all": False},
        {"to": "b@example.com", "subject": "MRA fresh leads y", "html": "a.html", "text": "a.txt", "count": 0, "all": False}]), encoding="utf-8")
    sent = []
    monkeypatch.setattr(sendmail, "post", lambda url, p, timeout=60: sent.append(p) or {"ok": True, "sent": True})
    res = sendmail.send_manifest(str(tmp_path / "manifest.json"), url="https://script.google.com/macros/s/x/exec", pause=0)
    assert [p["to"] for p in sent] == ["a@example.com"] and res[1]["skipped"]
    monkeypatch.delenv("MRA_MAILER_URL", raising=False)
    assert not sendmail.send_manifest(str(tmp_path / "manifest.json"), url="")[0]["ok"]


def test_area_rules_rajuk_purbachal_badda_and_near():
    from property_finder.scrape import area_of
    assert area_of("I Ext South Lake Face 3 Katha Plot Sale Tk. 98 lac", "near Purbachal 300 feet") == "bashundhara"
    assert area_of("বাড়ি বিক্রি হবে** লোকেশন: গুলশান গুুদারাঘাট বাড্ডা লিংক") is None
    assert area_of("3 Katha Plot Sale Purbachal Sector-2") == "purbachal"
    assert area_of("রাজউক পূর্বাচলে 3 কাঠা প্লট বিক্রি করা হবে") == "purbachal"
    assert area_of("Purbachal American City Plot") is None and area_of("পূর্বাচল বানিজ্য মেলার পাশেই তিন কাঠার প্লট") is None
    assert area_of("Flat for sale", "Gulshan 2 road 59, near Banani") == "gulshan"
    assert area_of("Plot sale", "Rajuk Purbachal sector 18, 10 minutes from Bashundhara") == "purbachal"


def test_facebook_group_name_is_not_the_area():
    from property_finder.scrape import area_of
    assert area_of("3 +3 = 6 কাঠার প্লট বিক্রি করা হবে।",
                   "Gulshan 1/ 2 Flat, Land Buy & Sale (গুলশানে ফ্ল্যাট/ জমি ক্রয়-বিক্রয়) ... দাম -কোটি 17 লাখ টাকা।") is None
    assert area_of("3 +3 = 6 কাঠার প্লট বিক্রি করা হবে।", "লোকেশন : উত্তরা সেক্টর 17, ব্লক - বি") == "uttara"


def test_owner_reported_bugs_27_nov():
    from property_finder import websearch as w, mailer
    # 1. a Google-redirect preview that mixes in another post must not lend its phone/size/price
    assert not w.same_post("BASHUNDHARA G BLOCK South Facing Single Unit", "1945 SFT Brand New Apartment for Sale at block- M, Bashundhara R/A!")
    assert not w.same_post("3200 sqft er Flat Sell Gulshan-1 er Nearby lake 3 cr 80", "Gulshan 1 Flat for SALE 2,015 sft Price - 2.5 crores 01791492116")
    assert w.same_post("Urgent Apartment Sale bashundhara Semi Furnished", "Urgent Apartment Sale bashundhara Semi Furnished Full interior. 01711111111")
    hit = {"title": "BASHUNDHARA G BLOCK South Facing Single Unit flat sale", "url": "https://www.google.com/goto?url=CAES",
           "snippet": "1945 SFT Brand New Apartment for Sale at block- M, Bashundhara R/A! Call 01711111111"}
    r = w.to_listing(hit, {"id": "Facebook groups", "engine_label": "G", "portals_ok": True}, "q", "bashundhara")
    assert r and not r.get("phone") and not r.get("size_sqft")
    # 2. redirect links become a search for that exact post
    href, label = mailer.post_link({"url": "https://www.google.com/goto?url=X", "site": "Facebook groups", "title": "🏡 Flat sale at Gulshan 2 road 59"})
    assert label == "Find post →" and href.startswith("https://www.google.com/search?q=") and "facebook.com" in href
    # 3. buyers' posts are not listings
    assert w.WANTED.search("গুলশানে একটি ফ্ল্যাট কিনতে চাই") and w.WANTED.search("Looking to buy a flat in Banani")
    # 4. fancy letters and emoji become plain readable text
    assert mailer.clean_title("3200 𝘀𝗾𝗳𝘁 𝗲𝗿 Flat Sell 🏡 ...") == "3200 sqft er Flat Sell"


def test_karachi_gulshan_e_mehran_is_foreign():
    from property_finder import websearch
    assert websearch.FOREIGN.search("direct deal gulshan e mehran plot available for sale 600 yards corner near bilawal house")
    assert not websearch.FOREIGN.search("Gulshan e 3400 sqft er Lake View Flat sell, land 8 katha")


def test_scout_balances_facebook_with_portals_and_next_pages(tmp_path, monkeypatch):
    import datetime as dt
    import json as _j
    from property_finder import scout, websearch as w
    calls = []

    def fake(p, k, q, tbs="", page=1):
        calls.append((q, page))
        if q.startswith("site:facebook.com"):  # Facebook gives 6 new listings
            return 200, [{"title": f"Gulshan {3000 + i} sqft flat sale", "url": f"https://www.facebook.com/groups/1/posts/{i}{len(calls)}/",
                          "snippet": f"Ready flat for sale at Gulshan 2, {3000 + i} sft"} for i in range(3)] if "Gulshan" in q else []
        if q.startswith("site:bdhousing.com"):  # bdHousing: 10 results a page, 2 of them new sales, different on every page
            return 200, [{"title": f"{1200 + page * 10 + i} sqft Ready Flat for {'sale' if i < 2 else 'rent'} at Bashundhara R/A",
                          "url": f"https://www.bdhousing.com/details/{page}{i}/flat-sale-bashundhara",
                          "snippet": "Ready flat at Bashundhara R/A" + (" for rent, monthly" if i >= 2 else " for sale")} for i in range(10)]
        return 200, []
    monkeypatch.setenv("SERPER_API_KEY", "k")
    monkeypatch.setattr(w, "run_query", fake)
    monkeypatch.setattr(scout, "fill_from_page", lambda r: None)  # no page fetches in a test
    from property_finder import contacts
    monkeypatch.setattr(contacts, "read", lambda r: {})
    r = scout.run(None, out=str(tmp_path), extra=0, day=dt.date(2026, 11, 18), enrich_top=0)
    st = _j.loads(open(r["stats"]).read())
    assert st["facebook"] > 0 and st["other"] >= st["facebook"] and st["balanced"] and 0 < st["balance_searches"] <= 30
    assert scout.CONF["balance"]["max_page"] >= 3
    # a search that came back short is not asked for its next page
    assert not any(p > 1 and q.startswith("site:bikroy.com") for q, p in calls)


def test_balance_plan_reads_next_pages_and_open_web():
    import datetime as dt
    from property_finder import scout
    steps = list(scout.balance_plan(dt.date(2026, 11, 27), ["example-homes.com"]))
    assert {p for _, p in steps} == set(range(1, scout.CONF["balance"]["max_page"] + 1))
    labels = {s["label"] for s, _ in steps}
    assert {"Open web", "Open web (Bangla)", "Directory: example-homes.com", "bdHousing"} <= labels
    assert all("-site:facebook.com" in s["q"] for s, _ in steps if s["label"].startswith("Open web"))
    assert not any("DOHS" in s["q"] for s, _ in steps)


def test_redirect_links_keep_the_real_site_for_balance_and_discovery():
    from property_finder import scout, websearch, sites
    assert websearch.via_host("https://credencere.com › property › flat") == "credencere.com"
    assert websearch.via_host("7 likes") == "" and websearch.via_host("") == "" and websearch.via_host("20.3k followers") == ""
    assert websearch.via_host("https://www.estateagency.com.bd › flat") == "estateagency.com.bd"
    goto = "https://www.google.com/goto?url=CAES"
    assert scout.is_facebook({"site": "Open web", "url": goto, "via": ""})  # hidden social post: not counted as non-Facebook
    assert not scout.is_facebook({"site": "Open web", "url": goto, "via": "credencere.com"})
    assert scout.is_facebook({"site": "Open web", "url": goto, "via": "facebook.com"})
    assert sites.clean("credencere.com") == "credencere.com"



BDH_PAGE = ('<script type="application/ld+json">{"@type":"Organization","contactPoint":[{"@type":"ContactPoint","telephone":"+8801730000000"}]}</script>'
            '<a class="mobile_diealer" href="tel:+8801730000000">hotline</a>'
            '<p style="text-align:center;" class="user_info_view"> <a href="/Asian-Duplex"> <span class="pop-up-info-area">Asian Duplex Ltd. </span> </a> </p>'
            '<p class="pop-up-info-area"><i class="glyphicon glyphicon-user"></i> Yousuf Imran </p>'
            '<p class="pop-up-info-mobile"> <a class="mobile_diealer" href="tel:\'+8801833300000\'"> +8801833300000 </a></p>')


def test_contact_tool_reads_the_bdhousing_seller_card_not_the_hotline():
    from property_finder import contacts
    got = contacts.bdhousing(BDH_PAGE)
    assert got["phone"] == "01833300000" and "Yousuf Imran" in got["contact_name"] and "Asian Duplex" in got["contact_name"]
    assert contacts.generic('<a href="https://wa.me/8801911222333">WhatsApp</a>')["phone"] == "01911222333"
    assert contacts.generic(BDH_PAGE.split("</script>")[0] + "</script>") == {}


def test_contact_tool_never_opens_blocked_sites_and_says_what_to_tap(monkeypatch):
    from property_finder import contacts, scrape
    opened = []
    monkeypatch.setattr(scrape, "may_fetch", lambda u: (opened.append(u), (True, ""))[1])
    monkeypatch.setattr(scrape, "fetch", lambda u, t=20: (200, BDH_PAGE))
    monkeypatch.setattr(scrape, "crawl_delay", lambda u: 0)
    monkeypatch.setattr(contacts.time, "sleep", lambda s: None)
    rows = [{"url": "https://bikroy.com/gulshan/houses/flat-sale-abc.html", "site": "Bikroy", "phone": ""},
            {"url": "https://www.bproperty.com/property/flat-1", "site": "Bproperty", "phone": ""},
            {"url": "https://www.google.com/goto?url=x", "site": "Bikroy", "phone": "", "via": "bikroy.com"},
            {"url": "https://www.facebook.com/groups/1/posts/2/", "site": "Facebook groups", "phone": ""},
            {"url": "https://www.bdhousing.com/details/1/flat", "site": "bdHousing", "phone": "", "price_bdt": "", "size_sqft": ""}]
    st = contacts.enrich(rows, cap=5)
    assert opened == ["https://www.bdhousing.com/details/1/flat"] and st["phones_found"] == 1
    assert rows[4]["phone"] == "01833300000" and not rows[4].get("contact_how")
    assert "Show phone number" in rows[0]["contact_how"] and "Show phone number" in rows[2]["contact_how"]
    assert "agent card" in rows[1]["contact_how"] and "Messenger" in rows[3]["contact_how"]


def test_contact_tool_respects_robots_and_the_page_cap(monkeypatch):
    from property_finder import contacts, scrape
    monkeypatch.setattr(scrape, "may_fetch", lambda u: (False, "disallowed by robots.txt"))
    monkeypatch.setattr(scrape, "fetch", lambda u, t=20: (_ for _ in ()).throw(AssertionError("fetched a disallowed page")))
    rows = [{"url": f"https://agency{i}.com.bd/listing/flat-for-sale-{i}", "site": "Open web", "phone": ""} for i in range(4)]
    st = contacts.enrich(rows, cap=2)
    assert st["pages_read"] == 2 and all(r["contact_how"] for r in rows)


def test_every_emailed_lead_names_its_source():
    from property_finder import mailer
    L = mailer.source_label
    assert L({"url": "https://www.facebook.com/groups/1/posts/2/", "site": "Facebook groups"}) == "Facebook group"
    assert L({"url": "https://www.facebook.com/somepage/posts/2/", "site": "Facebook pages"}) == "Facebook page"
    assert L({"url": "https://www.google.com/goto?url=x", "site": "Facebook groups", "via": ""}) == "Facebook group"
    assert L({"url": "https://www.google.com/goto?url=x", "site": "Bdstall", "via": "bdstall.com"}) == "Bdstall"
    assert L({"url": "https://www.google.com/goto?url=x", "site": "Bikroy", "via": ""}) == "Bikroy"
    assert L({"url": "https://www.google.com/goto?url=x", "site": "Open web", "via": "salebari.com"}) == "salebari.com (website)"
    assert L({"url": "https://www.bdhousing.com/details/1/x", "site": "Open web: plots"}) == "bdHousing"
    row = {"url": "https://bikroy.com/ad/flat-sale-gulshan-abc", "site": "Bikroy", "title": "Flat sale Gulshan", "area": "gulshan",
           "type": "apartment", "phone": "", "price_bdt": "", "size_sqft": "", "snippet": ""}
    assert "SOURCE: BIKROY" in mailer._row(row) and "Source: Bikroy" in mailer._text_line(row)


def test_spaced_decimal_crore_is_one_number():
    from property_finder import parse, websearch
    assert websearch.price_of(parse.norm("1. 85 cr Size: 1865 sqft Bedrooms: 3"), "") == 18_500_000
    assert websearch.price_of(parse.norm("Price 2. 5 crore"), "") == 25_000_000


def test_desk_queue_holds_only_leads_without_a_number(tmp_path):
    import csv, json
    from property_finder import desk, scout
    rows = [{"date": "2026-11-27", "area": "gulshan", "type": "land", "title": "5 katha plot for sale in Gulshan 2", "price_bdt": "",
             "size_sqft": "3600", "phone": "", "site": "Bikroy", "url": "https://bikroy.com/ad/5-katha-plot-gulshan-2-abc", "snippet": "5 katha plot sale Gulshan 2"},
            {"date": "2026-11-27", "area": "bashundhara", "type": "apartment", "title": "Ready flat sale Bashundhara 1500 sqft", "price_bdt": "",
             "size_sqft": "1500", "phone": "01711000000", "site": "bdHousing", "url": "https://www.bdhousing.com/details/1/flat", "snippet": "Ready flat"}]
    f = tmp_path / "leads-2026-11-27.csv"
    with open(f, "w", encoding="utf-8-sig", newline="") as h:
        w = csv.DictWriter(h, fieldnames=scout.COLS, extrasaction="ignore"); w.writeheader(); w.writerows(rows)
    routes = tmp_path / "a.json"
    routes.write_text(json.dumps({"associates": [{"name": "Muneem", "email": "o@example.com", "all": True},
                                                 {"name": "Sohan", "email": "s@example.com", "rules": [{"areas": ["gulshan"], "types": ["land"]}]}]}))
    info = desk.write([str(f)], str(routes), str(tmp_path / "d.json"))
    items = json.loads((tmp_path / "d.json").read_text())["items"]
    assert info["items"] == 1 and items[0]["src"] == "Bikroy" and items[0]["who"] == ["Muneem", "Sohan"]
    assert "Show phone number" in items[0]["how"]


def test_redirect_results_are_read_through_the_address_google_shows():
    from property_finder import contacts, websearch
    via = "https://www.bdhousing.com › details › 247897 › used-flat-sale-gulshan"
    assert websearch.via_url(via) == "https://www.bdhousing.com/details/247897/used-flat-sale-gulshan"
    assert websearch.via_url("https://www.bdhousing.com › details › 2479...") == "https://www.bdhousing.com/details"
    assert websearch.via_url("7 likes") == ""
    goto = {"url": "https://www.google.com/goto?url=x", "via": "bdhousing.com", "via_url": websearch.via_url(via), "phone": ""}
    assert contacts.page_url(goto).endswith("/details/247897/used-flat-sale-gulshan") and contacts.readable(goto)
    cut = {**goto, "via_url": "https://www.bdhousing.com/details"}
    assert not contacts.readable(cut)  # a cut-short address is never guessed
    assert not contacts.readable({"url": "https://www.google.com/goto?url=x", "via": "bikroy.com", "via_url": "https://bikroy.com/ad/x"})
    assert contacts.FETCH_TIMEOUT >= 120


def test_phone_formats_split_and_international():
    from property_finder import parse
    assert parse.clean_phone(parse.norm("call 01300 00 0001")) == "01300000001"
    assert parse.clean_phone("+880 1800-000002") == "01800000002"
    assert parse.clean_phone("+8801700000003") == "01700000003"
    assert parse.clean_phone(parse.norm("০১৭১১-০০০০০৪")) == "01711000004"
    assert parse.clean_phone("plot 12 road 403") == ""


def test_playbook_learns_benches_and_guards():
    from property_finder import learn
    pb = learn.load(None)
    for d in range(3):
        log = [("Good", "q", 200, 10, 5), ("Good (page 2)", "q", 200, 10, 5), ("Bad", "q", 200, 10, 0), ("Bad", "q2", 200, 10, 0)]
        new = [{"site": "Good", "phone": "017" if i < 2 else ""} for i in range(8)]
        learn.update(pb, log, new, f"2026-12-0{d + 1}")
    assert "Bad" in learn.benched(pb) and "Good" not in learn.benched(pb)
    assert learn.order(["Bad", "Good", "New"], pb)[:2] == ["New", "Good"]  # untried first, benched last
    assert not learn.apply_lesson(pb, "contact_sellers", True, "x", "y", "2026-12-04")  # hard rules are not settings
    assert len(learn.summary(pb).splitlines()) <= 10
    n = next(i for i, l in enumerate(pb["lessons"], 1) if l["setting"] == "bench")
    assert learn.drop(pb, n) and "Bad" not in learn.benched(pb)


def test_seen_file_compact_and_reads_old_format(tmp_path):
    import datetime as dt
    from property_finder import scout
    old = tmp_path / "old.tsv"
    old.write_text("aaaa1111\t2026-12-01\nbbbb2222\t2026-11-01\n", encoding="utf-8")
    hs, keep = scout.read_seen(str(old), dt.date(2026, 12, 6))
    assert hs == {"aaaa1111"}  # the 1 Nov entry is older than 14 days
    keep.update({"cccc3333": "2026-12-06", "dddd4444": "2026-12-06"})
    new = tmp_path / "new.tsv"
    scout.write_seen(new, keep)
    assert new.read_text().splitlines() == ["@2026-12-01 aaaa1111", "@2026-12-06 cccc3333 dddd4444"]
    assert scout.read_seen(str(new), dt.date(2026, 12, 6))[0] == {"aaaa1111", "cccc3333", "dddd4444"}


def test_post_link_uses_real_post_address_when_complete():
    from property_finder import mailer
    base = {"url": "https://www.google.com/goto?url=x", "site": "Facebook groups", "title": "Flat sale Gulshan"}
    assert mailer.post_link({**base, "via_url": "https://www.facebook.com/groups/12345/posts/67890"})[0].startswith("https://www.facebook.com/groups/12345/posts/")
    assert "google.com/search" in mailer.post_link({**base, "via_url": "https://www.facebook.com/groups"})[0]
    assert "google.com/search" in mailer.post_link(base)[0]


def test_owner_note_6_dec_wrong_area_share_and_small_gulshan():
    """Owner note 6 Dec: a Purbachal plot under Dhanmondi, a Mirpur flat under Gulshan, Gulshan flats under 2500 sqft,
    and 'share' plots/flats must never reach a digest."""
    from property_finder import websearch
    spec = {"id": "Facebook groups", "engine_label": "Google", "portals_ok": True}
    go = lambda t, s: websearch.to_listing({"title": t, "snippet": s, "url": "https://www.facebook.com/groups/1/posts/2/"}, spec, "q", "x")
    # another place mixed into the post
    assert go("গুলশানে প্লট বিক্রয় 12 নং রোডে", "1300 SFT Brand New Flat বিক্রয়! লোকেশন: 60 ফিট, মিরপুর, ঢাকা") is None
    assert go("5 katha plot sale, 35 crore", "Dhanmondi group ... Rajuk Purbachal sector 4 plot, 35 crore, call 01700000000") is None
    assert go("1663 SFT Used Flat Sale at Aftabnagar Main Road", "North Gulshan, Dhaka. View Details") is None
    assert go("1525 Sq Ft Apartment for Sale in Lalmatia, Mohammadpur", "Ready Apartment ... Dhanmondi, Dhaka-1209") is None
    # a price-index page whose area menu lists every area
    assert go("Flat Price in Dhaka 2026", "Used Flat for Sale at Block A, Bashundhara R/A ... Banani Banasree Basundhara Cantonment") is None
    # share
    assert go("Land share for sale at Uttara sector 17", "Land share, price 32 lakh") is None
    assert go("Flat share sale in Bashundhara", "শেয়ারে ফ্ল্যাট বিক্রি") is None
    # small Gulshan flat dropped; a big one kept
    assert go("2250 Sqft Ready Flat Sale at Gulshan, Dhaka", "Gulshan 2, BDT 3,50,00,000") is None
    assert go("3100 sqft flat sale at Gulshan 2", "Gulshan 2, Road 66, price 6 crore")["area"] == "gulshan"
    # 3 katha for 10.5 lakh cannot be in Dhanmondi; the area came from a mixed-in snippet
    assert go("মাত্র সাড়ে দশ লাখ টাকায় 3 কাঠা প্লট বিক্রি করা হবে", "LUXURY RESIDENCE FOR SALE | DHANMONDI, DHAKA") is None


def test_place_check_keeps_real_listings():
    from property_finder import websearch
    spec = {"id": "Facebook groups", "engine_label": "Google", "portals_ok": True}
    go = lambda t, s: websearch.to_listing({"title": t, "snippet": s, "url": "https://www.facebook.com/groups/1/posts/2/"}, spec, "q", "x")
    # a road, an agency office or a neighbouring area named in passing is not where the property is
    assert go("6 katha, Ready Residential Plot for sale at Dhanmondi", "Sobhanbagh, Dhanmondi, close to New Market-Mirpur main road, 40 crore")["area"] == "dhanmondi"
    assert go("10 Katha Plot for Sale in Bashundhara C block", "next to Purbachal 300 feet road, 10 crore")["area"] == "bashundhara"
    assert go("20 Katha Land SALE with Duplex House in Gulshan", "Office: House 20, Sector 12, Uttara, Dhaka")["area"] == "gulshan"
    assert go("5000 Sq Ft Office Space For Sale On Gulshan Avenue", "near Baridhara Diplomatic Zone, 20 crore")["area"] == "gulshan"
    # 'Land Share - 1.02 katha' is a normal flat's spec line, not a share sale
    assert go("2580 sqft Flat Sell Gulshan 1", "Selling Floor 3rd North Facing Land Share - 1.02 katha, 3 cr 30 lakh")["area"] == "gulshan"
    # Facebook's own 'Like · Share' buttons don't count
    assert go("Sector 15 Rajuk Purbachal 3 Katha Plot Sell", "ResidentialSale. Like. Share On. 2 crore")["area"] == "purbachal"
    # a group name in the title is not the area: the post itself is in Uttara
    assert go("2 Flat, Land Buy & Sale (গুলশানে ফ্ল্যাট/ জমি ক্রয়-বিক্রয়)", "লোকেশন : সেক্টর -10 , উত্তরা, ঢাকা। 5 কাঠা")["area"] == "uttara"
    # a misread low price on a sure area is blanked, not dropped
    r = go("Ready Flat Sale @ Dhanmondi 32 (1575sft)", "Dhanmondi 32, 1 corer 55 lac taka total price")
    assert r["area"] == "dhanmondi"


def test_phone_pass_searches_readable_sites_after_balance(tmp_path, monkeypatch):
    """Balance is met by Facebook + Bikroy alone, but almost none of those leads can get a number; the phone pass then
    searches bdHousing (whose pages the contact tool may read) until enough leads can get one, within its budget."""
    import datetime as dt
    import json as _j
    from property_finder import scout, websearch as w, contacts
    calls = []

    def fake(p, k, q, tbs="", page=1):
        calls.append((q, page))
        if q.startswith("site:facebook.com") and "Gulshan" in q:
            return 200, [{"title": f"Gulshan {3000 + i} sqft flat sale", "url": f"https://www.facebook.com/groups/1/posts/{i}{len(calls)}/",
                          "snippet": f"Ready flat for sale at Gulshan 2, {3000 + i} sft"} for i in range(5)]
        if q.startswith("site:bikroy.com"):
            return 200, [{"title": f"{3100 + page * 10 + i} sqft flat for sale in Gulshan 2", "url": f"https://bikroy.com/en/ad/x-{len(calls)}-{i}",
                          "snippet": "Flat for sale, Gulshan 2"} for i in range(10)]
        if q.startswith("site:bdhousing.com"):
            kind = "rent" if page == 1 else "sale"  # page 1 holds only rentals, so only the next pages add readable leads
            return 200, [{"title": f"{3200 + page * 10 + i} sqft Ready Flat for {kind} at Banani", "url": f"https://www.bdhousing.com/details/{len(calls)}{i}/flat-{kind}-banani",
                          "snippet": f"Ready flat at Banani for {kind}"} for i in range(10)]
        return 200, []
    monkeypatch.setenv("SERPER_API_KEY", "k")
    monkeypatch.setattr(w, "run_query", fake)
    monkeypatch.setattr(scout, "fill_from_page", lambda r: None)
    monkeypatch.setattr(contacts, "read", lambda r: {})
    r = scout.run(None, out=str(tmp_path), extra=0, day=dt.date(2026, 11, 18), enrich_top=0)
    st = _j.loads(open(r["stats"]).read())
    assert 0 < st["phone_searches"] <= scout.CONF["balance"]["phone_searches"]
    assert sum(q.startswith("site:bdhousing.com") for q, _ in calls) >= 3  # the daily one plus phone-pass searches


def test_owner_note_6_dec_second_note():
    """Second 6 Dec note: Purvanchal is India; a Savar group's post is not Banani; Bashundhara Riverview is Keraniganj;
    a price far below the area's benchmark means the post is from somewhere cheaper; i extension = Bashundhara."""
    from property_finder import websearch
    spec = {"id": "Facebook groups", "engine_label": "Google", "portals_ok": True}
    go = lambda t, s: websearch.to_listing({"title": t, "snippet": s, "url": "https://www.facebook.com/groups/1/posts/2/"}, spec, "q", "x")
    assert go("Plot sale at Purvanchal Expressway, Lucknow", "Rajuk Purbachal style plot sale, 5 katha") is None
    assert go("সাভারের জমি-জমা ক্রয়-বিক্রয়।", "বনানী ফ্ল্যাট বিক্রয়। WhatsApp: 01700000000") is None
    assert go("Affordable 850 SQFT Flat for Sale in Bashundhara Riverview", "Bashundhara Riverview | Keraniganj | 53 Lakh") is None
    # 1200 sqft for 40 lakh = 3,333 per sqft: not a Gulshan flat when only the snippet says Gulshan
    assert go("Ready flat sale, 3 bed", "Gulshan 1 ... 3000 sqft flat, price 40 lakh") is None
    # the title names Gulshan, so the area is sure and the impossible price is blanked instead
    r = go("3000 sqft flat for sale at Gulshan 2", "Gulshan 2, price 40 lakh")
    assert r["area"] == "gulshan" and not r["price"]
    assert go("Purbachal Plot Buy & Sale", "I Ext South Lake Face 3 Katha Plot Sale, 98 lac per katha")["area"] == "bashundhara"


def test_price_benchmark_token_prices_and_per_katha():
    """Owner note 7 Dec: benchmarks from our own prices; a number typed in only to post the ad is 'price on call'."""
    from property_finder import benchmark as b
    assert b.assess(5000, 3600, "land", "uttara", "5 katha plot")["status"] == "token"
    assert b.assess(1550, 1550, "apartment", "bashundhara", "1550 sqft flat")["status"] == "token"  # size typed as price
    assert b.assess(1e7, 1590, "apartment", "uttara", "1590 sqft ready flat")["status"] == "market"  # a round 1 crore is real
    r = b.assess(1.2e7, 4320, "land", "bashundhara", "6 কাঠা প্লট 1.20 কোটি টাকা করে কাঠা")
    assert r["price"] == 7.2e7 and r["status"] == "market"  # per katha × 6
    r = b.assess(2.43e7, 6480, "land", "uttara", "9 katha plot · 27.00 Lac / katha")
    assert r["price"] == 2.43e7 and r["status"] == "below"  # already the total; 27 lakh a katha is Turag, not Uttara
    assert "private project" in b.assess(3.05e7, 7200, "land", "purbachal", "10 katha plot by Navana, 30.50 lakh per katha")["note"]
    assert "Nadda" in b.assess(6.8e6, 1310, "apartment", "gulshan", "1310 sqft flat")["note"]
    assert b.assess(6.5e8, 7200, "land", "gulshan", "10 katha corner plot")["status"] == "market"
    assert b.assess(None, None, "land", "gulshan", "5 katha plot, call for price")["status"] == "on_call"


def test_lead_grade_prefers_number_and_believable_price():
    from property_finder import benchmark as b
    base = {"area": "bashundhara", "type": "land", "title": "5 katha plot, N block, owner", "snippet": "", "size_sqft": "3600"}
    a = b.grade({**base, "phone": "01700000000", "price_bdt": "45000000"})
    c = b.grade({**base, "phone": "", "price_bdt": "5000"})
    assert a[0] == "A" and a[1] > c[1] and c[2]["status"] == "token"


def test_owner_note_7_dec_only_rajuk_purbachal_and_uttara():
    """Owner note 7 Dec: private towns that borrow the name Purbachal or Uttara are not our leads; only RAJUK sectors."""
    from property_finder import websearch
    spec = {"id": "Facebook groups", "engine_label": "Google", "portals_ok": True}
    go = lambda t, s: websearch.to_listing({"title": t, "snippet": s, "url": "https://www.facebook.com/groups/1/posts/2/"}, spec, "q", "x")
    assert go("Purbachal Regent Town Plot Sale (B Block) 4 Katha", "Plot 15, Road AV-3, Block B, Sector 1") is None
    assert go("3 Katha Plot Sale at Purbachal by Navana", "Navana Highland, beside Sector 29-30, 30 lakh per katha") is None
    assert go("Army Jolshiri Abashon Sector-2, 5 Katha Plot Sale", "South face, 1.35 crore per katha") is None
    assert go("5 katha plot for sale", "Only 10 minutes from RAJUK Purbachal New Town sector 30") is None
    assert go("Rajuk Purbachal Sector-26, South Facing 3 Katha Plot Sell", "Road 312, allotted plot")["area"] == "purbachal"
    assert go("3 Katha plot for sale in Sector 9, next to 300 feet road", "Rajuk Purbachal Sector 9, 3 katha")["area"] == "purbachal"
    assert go("5 Katha Ready plot for sale at Priyanka City, Uttara", "Uttara, Dhaka") is None
    assert go("Flat for sale in Rupayan City Uttara, 3 bed", "1600 sqft") is None
    assert go("1100 sft flat sale at Faydabad, Uttara", "7th floor") is None
    from property_finder import scout
    r = go("3 katha plot for sale at Uttara", "owner sale, 3 katha")  # no sector, no other town: kept with a warning
    assert r and scout.uttara_sector_missing({"area": "uttara", "title": r["title"], "snippet": r["snippet"]})
    assert "(1-18) not stated in the Facebook post" in scout.flag({"area": "uttara", "title": r["title"], "snippet": r["snippet"],
                                                                    "site": "Facebook groups", "url": r["url"], "type": "land",
                                                                    "price_bdt": "", "size_sqft": ""})
    assert not scout.uttara_sector_missing({"area": "uttara", "title": "Flat at Uttara Sector 10", "snippet": ""})
    assert go("3 Katha Plot Sale at Sector 14, Uttara", "Road 16")["area"] == "uttara"
    assert go("1383 sqft 3 bed flat for sale in Uttara", "ready flat, lift, parking")["area"] == "uttara"  # a flat with no clue stays


def test_owner_note_7_dec_rajuk_areas_need_road_block_or_plot():
    from property_finder import scout
    row = lambda a, t: {"area": a, "title": t, "snippet": "", "site": "Facebook groups", "url": "", "type": "land", "price_bdt": "", "size_sqft": ""}
    assert scout.location_missing(row("gulshan", "5 katha land sale in Gulshan"))
    assert "land-share" in scout.flag(row("gulshan", "5 katha land sale in Gulshan"))
    for a, t in [("gulshan", "Gulshan 2, Road 71, 5 katha"), ("banani", "Banani Block L plot"), ("dhanmondi", "Dhanmondi Road 9/A flat"),
                 ("baridhara", "Park Road, Baridhara DZ"), ("gulshan", "গুলশান ২ রোড নং ৫৫ প্লট")]:
        assert not scout.location_missing(row(a, t)), t
    assert not scout.location_missing(row("bashundhara", "5 katha plot"))  # Bashundhara is private, not RAJUK
    assert not scout.location_missing({**row("banani", "3000 sqft flat in Banani"), "type": "apartment"})  # flats: no warning
    assert scout.location_missing({**row("uttara", "1500 sqft flat in Uttara"), "type": "apartment"})  # Uttara: sector for all


def test_leads_csv_link_never_a_google_goto():
    from property_finder import mailer, scout
    assert scout.COLS[-1] == "link"
    r = {"url": "https://www.google.com/goto?url=CAES_x", "site": "Bikroy", "via": "bikroy.com", "via_url": "",
         "title": "South-East Corner 10 Katha Land Sale at Gulshan"}
    link = mailer.post_link(r)[0]
    assert "goto" not in link and link.startswith("https://www.google.com/search?q=") and "bikroy.com" in link
