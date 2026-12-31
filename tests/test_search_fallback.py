"""The scout keeps searching when one engine runs out of credit (Serper ran dry on 27 Dec 2026)."""
from property_finder import websearch as w

SERPER_OK = {"organic": [{"title": "Flat for sale Gulshan", "link": "https://x.com/1", "snippet": "s", "displayedLink": "x.com"}]}
BD_OK = {"organic": [{"title": "Plot for sale Purbachal", "link": "https://y.com/2", "description": "d", "display_link": "y.com"}]}
BRAVE_OK = {"web": {"results": [{"title": "Brave hit", "url": "https://z.com/3", "description": "<b>z</b>"}]}}


def setup(monkeypatch, replies, keys=("SERPER_API_KEY", "BRIGHTDATA_API_KEY", "BRAVE_API_KEY")):
    for k in ("SERPER_API_KEY", "BRIGHTDATA_API_KEY", "BRIGHTDATA_ZONE", "BRAVE_API_KEY", "SEARCH_ORDER"):
        monkeypatch.delenv(k, raising=False)
    for k in keys:
        monkeypatch.setenv(k, "k")
    if "BRIGHTDATA_API_KEY" in keys:
        monkeypatch.setenv("BRIGHTDATA_ZONE", "serp_api1")
    calls = []

    def fake(url, data, headers):
        host = "serper" if "serper" in url else "brightdata" if "brightdata" in url else "brave"
        calls.append(host)
        return replies[host]() if callable(replies[host]) else replies[host]
    monkeypatch.setattr(w, "_http", fake)
    w.reset_chain()
    return calls


def test_serper_out_of_credit_falls_back_to_bright_data(monkeypatch):
    calls = setup(monkeypatch, {"serper": (400, {"message": "Not enough credits"}), "brightdata": (200, BD_OK), "brave": (200, BRAVE_OK)})
    prov, _ = w.provider_from_env()
    assert prov == "auto"
    code, hits = w.run_query(prov, "", "q1")
    assert code == 200 and hits[0]["url"] == "https://y.com/2" and hits[0]["via"] == "y.com"
    w.run_query(prov, "", "q2")
    assert calls == ["serper", "brightdata", "brightdata"]  # Serper is asked once, then skipped for the rest of the run
    r = w.search_report()
    assert r["used"] == {"serper": 1, "brightdata": 2} and "credits" in r["dropped"]["serper"]


def test_a_bad_query_does_not_spend_another_engine(monkeypatch):
    calls = setup(monkeypatch, {"serper": (400, {"message": "Query not allowed"}), "brightdata": (200, BD_OK), "brave": (200, BRAVE_OK)})
    assert w.run_query("auto", "", "bad")[0] == 400 and calls == ["serper"]


def test_daily_cap_moves_on_to_brave_then_stops(monkeypatch):
    calls = setup(monkeypatch, {"serper": (200, SERPER_OK), "brightdata": (200, BD_OK), "brave": (200, BRAVE_OK)},
                  keys=("BRIGHTDATA_API_KEY", "BRAVE_API_KEY"))
    monkeypatch.setenv("SEARCH_DAILY_CAP_BRIGHTDATA", "2")
    monkeypatch.setenv("SEARCH_DAILY_CAP_BRAVE", "1")
    got = [w.run_query("auto", "", f"q{i}") for i in range(4)]
    assert calls == ["brightdata", "brightdata", "brave"]
    assert [c for c, _ in got] == [200, 200, 200, 402] and got[2][1][0]["snippet"] == "z"  # brave tags stripped


def test_all_engines_dry_gives_an_error_not_a_crash(monkeypatch):
    setup(monkeypatch, {"serper": (400, {"message": "Not enough credits"}), "brightdata": (402, {}), "brave": (429, {})})
    assert w.run_query("auto", "", "q") == (429, [])
    assert set(w.search_report()["dropped"]) == {"serper", "brightdata", "brave"}


def test_search_order_and_missing_zone(monkeypatch):
    setup(monkeypatch, {"serper": (200, SERPER_OK), "brightdata": (200, BD_OK), "brave": (200, BRAVE_OK)})
    monkeypatch.delenv("BRIGHTDATA_ZONE")
    monkeypatch.setenv("SEARCH_ORDER", "brave,serper")
    assert w.provider_from_env() == ("auto", "brave,serper")  # Bright Data needs its zone name too


def test_http_keeps_the_error_body(monkeypatch):
    import io, urllib.error
    def boom(req, timeout=25):
        raise urllib.error.HTTPError(req.full_url, 400, "Bad", {}, io.BytesIO(b'{"message":"Not enough credits","statusCode":400}'))
    monkeypatch.setattr(w.urllib.request, "urlopen", boom)
    code, body = w._http("https://google.serper.dev/search", b"{}", {})
    assert code == 400 and w.out_of_credit(code, body)


def test_claude_web_search_file_is_the_last_resort(monkeypatch, tmp_path):
    import json
    f = tmp_path / "hits.json"
    f.write_text(json.dumps({"q1": [{"title": "10 katha plot sale Bashundhara", "url": "https://bikroy.com/a.html"},
                                    {"title": "bad", "url": "javascript:x"}]}))
    calls = setup(monkeypatch, {"serper": (400, {"message": "Not enough credits"}), "brightdata": (200, BD_OK), "brave": (200, BRAVE_OK)},
                  keys=("SERPER_API_KEY",))
    monkeypatch.setenv("SEARCH_HITS_FILE", str(f))
    assert w.provider_from_env() == ("auto", "serper,claude")
    code, hits = w.run_query("auto", "", "q1")
    assert code == 200 and [h["url"] for h in hits] == ["https://bikroy.com/a.html"] and calls == ["serper"]
    assert w.run_query("auto", "", "not in file") == (200, [])


def test_bangla_bikroy_ad_counts_but_category_does_not():
    ad = "https://bikroy.com/bn/gulshan/houses-apartments-for-sale/4100-sft-exvlusive-4-bed-shanta-built-flat-sale-gulshan-2-ko3cHaJWTzcuxU9RBjl6BHaf.html"
    assert w.is_listing(ad, "4100 sft 4 bed flat sale gulshan 2", False, True)
    for cat in ("https://bikroy.com/bn/gulshan/43-flats-for-sale", "https://bikroy.com/bn/gulshan/43-flats-for-sale/3-bedrooms"):
        assert not w.is_listing(cat, "flats", False, True)


def test_web_search_form_moves_site_to_the_domain_filter():
    d = w.for_web_search('site:facebook.com/groups "Gulshan" flat sale (price OR crore)')
    assert d == {"q": 'site:facebook.com/groups "Gulshan" flat sale (price OR crore)', "search": "Gulshan flat sale", "domain": "facebook.com"}
    assert w.for_web_search("Bashundhara plot sale")["domain"] == ""


def test_facebook_page_videos_count_as_posts():
    v = "https://www.facebook.com/RedBricksProperty/videos/3-katha-south-face-plot-for-sale-l-block-3200-serial-bashundhara-ra/652910011999582/"
    assert w.is_listing(v, "3 Katha South Face Plot for Sale @L-Block, Bashundhara R/A")
    assert not w.is_listing("https://www.facebook.com/RedBricksProperty/videos/", "videos")


def test_all_dropped_flag(monkeypatch):
    setup(monkeypatch, {"serper": (400, {"message": "Not enough credits"}), "brightdata": (200, BD_OK), "brave": (200, BRAVE_OK)},
          keys=("SERPER_API_KEY",))
    w.run_query("auto", "", "q")
    assert w.search_report()["all_dropped"] is True
