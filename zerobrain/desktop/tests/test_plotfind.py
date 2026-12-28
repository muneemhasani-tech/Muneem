"""Stress tests for /plotfind (docs/LAND_STRESS_TESTS.md, part 2) on a fake DLRMS laid out like the 28 Dec
United City run: roads 109 and 113, deed dag 19066 (plot 34), a family block that is not the target on
19061, 19062, 19065 and 19066, Neptune on 19064 and 19068-19070, and no record on 19071. Owner names are made up;
"করিম" stands in for the family that isn't the target."""
import json
import os

import pytest

import landlookup as L
import plotfind as P

NEP = "নেপচুন ল্যান্ড ডেঃ"
UC = {
    # the row south of road 113 (plot 04's row, 28 Dec ground truth); made-up owners
    19044: ["২০২৫-১০০০০১ - পরীক্ষা বাবর"],
    19045: [f"৯০০১ - {NEP}"],
    19046: ["২০২৫-১০০০০২ - পরীক্ষা মিজান"],
    19047: [],
    19048: [f"৯০০২ - {NEP}", "২০২৫-১০০০০৩ - পরীক্ষা লিটন"],
    19049: ["২০২৫-১০০০০৪ - পরীক্ষা শফিক"],
    19050: [f"৯০০৩ - {NEP}"],
    19051: ["২০২৫-১০০০০৫ - পরীক্ষা রুবেল"],
    19052: ["২০২৫-১০০০০৬ - মোঃ আব্দুল করিম গং"],
    19053: ["২০২৫-১০০০০৭ - পরীক্ষা সাকিব"],
    19054: [f"৯০০৪ - {NEP}", "২০২৫-১০০০০৮ - পরীক্ষা মামুন"],
    19055: ["২০২৫-১০০০০৯ - পরীক্ষা হাসান"],
    19056: ["২০২৫-১০০১১০ - মোছাঃ রহিমা করিম"],
    19057: ["২০২৫-১০০০১০ - পরীক্ষা নাঈম"],
    19058: [f"৯০০৫ - {NEP}"],
    19059: [],
    19060: ["২০২৫-১০০১০১ - পরীক্ষা আলম"],
    19061: ["২০২৫-১০০১১১ - মোঃ আব্দুল করিম গং", "২০২৫-১০০১১২ - পরীক্ষা সুমন"],
    19062: ["২০২৫-১০০১১৩ - মোছাঃ রহিমা করিম"],
    19063: ["২০২৫-১০০১২১ - পরীক্ষা জামান", "২০২৬-১০০১২২ - পরীক্ষা হোসেন"],
    19064: [f"১১২২৩ - {NEP}", f"১৫৯৩৩ - {NEP}"],
    19065: ["২০২৫-১০১০৫০ - মোঃ আব্দুল করিম গং", "২০২৬-১০১০৫১ - মোছাঃ রহিমা করিম"],
    19066: ["২০২৫-১০১০৫০ - মোঃ আব্দুল করিম গং", f"১৬০০৩ - {NEP}"],
    19067: ["২০২৬-১০১০৬১ - পরীক্ষা রায়হান"],
    19068: [f"৮৬৭৫ - {NEP}", "২০২৬-১০১০৭১ - পরীক্ষা তানভীর"],
    19069: [f"১১২২৩ - {NEP}", f"১৫৯৩৩ - {NEP}", f"৬৯৭২ - {NEP}", "২০২৬-১০১০৮১ - পরীক্ষা নাসির"],
    19070: [f"৪৭৭৪ - {NEP}", "২০২৬-১০১০৯১ - পরীক্ষা ফারুক"],
    19071: [],
    19072: ["২০২৬-১০১১০১ - পরীক্ষা কামাল"],
}
MOUZAS = ["৬ - ডুমনী", "৭ - বড় কাঠালদিয়া", "১৫ - ভাটারা", "৯৯ - জোয়ার সাহারা"]  # 99 is a made-up JL number for the fake
CIRCLES = ["গুলশান রাজস্ব সার্কেল", "ক্যান্টনমেন্ট রাজস্ব সার্কেল", "কেরানীগঞ্জ"]


# The plot's own mouza across the line (28 Dec: Joar Sahara, its own dag series around 406xx). Made-up owners; one
# full name from plot 04's records ("পরীক্ষা সুমন") is on one record here, and a common one is on many.
JS = {n: [f"২০২৬-{n} - পরীক্ষা জেএস{n % 7}"] for n in range(40618, 40640)}
JS[40627] = ["৫৪৯৬৭ - পরীক্ষা সুমন ও অন্যান্য", "২৫-৭০৮৯১ - পরীক্ষা সরজুল"]
JS[40628] = ["২৩৬৬৯ - পরীক্ষা আহসান"]
for n in range(40100, 40120):
    JS[n] = [f"৬{n} - মোঃ আব্দুল করিম"]  # a common name: twenty records, so it can't point to one place
JS_PV = {"৫৪৯৬৭": {"খতিয়ান নং": "৫৪৯৬৭", "মালিকের নাম": "পরীক্ষা সুমন ও অন্যান্য", "দাগ নং": "৪০৬২৭,...", "জমির পরিমাণ": "0.0323 একর"}}

# BRS (survey) records, from the 28 Dec run 8: dag 19069 holds a government khatian and a big multi-dag holding
BRS = {19068: ["২৩৬০ - পরীক্ষা হোল্ডিং"], 19069: ["১ - বাংলাদেশ সরকার", "২৩৬৪ - পরীক্ষা হোল্ডিং"], 19070: ["২৩৬৪ - পরীক্ষা হোল্ডিং"]}
PV = {"২৩৬৪": {"খতিয়ান নং": "২৩৬৪", "মালিকের নাম": "পরীক্ষা হোল্ডিং", "দাগ নং": "১৯০৪০,...", "জমির পরিমাণ": "11.9534 একর"},
      "২৩৬০": {"খতিয়ান নং": "২৩৬০", "মালিকের নাম": "পরীক্ষা হোল্ডিং", "দাগ নং": "১৯০৬৮", "জমির পরিমাণ": "0.21 একর"}}


class Site:
    def __init__(self, data=UC, down=0):
        self.data, self.down, self.searched, self.opens, self.chosen = data, down, [], 0, {}
        self.tab_name, self.brs_searched, self.previews, self.tabs = None, [], [], []
        self.js_searched, self.owner_searched = [], []

    def open(self):
        self.opens += 1
        if self.opens <= self.down:
            raise TimeoutError("down")

    def tab(self, name):
        self.tab_name = name
        self.tabs.append(name)

    def items(self, label):
        return {L.DISTRICT: ["ঢাকা", "গাজীপুর"], L.UPAZILA: CIRCLES, L.MOUZA: MOUZAS, L.SURVEY: ["সি এস", "আর এস", "বি আর এস"]}[label]

    def choose(self, label, text):
        self.chosen[label] = text

    def search_dag(self, number):
        n = int(number.translate(L.EN_DIGITS))
        if self.tab_name == L.TABS["survey"]:
            self.brs_searched.append(n)
            return list(BRS.get(n, []))
        self.searched.append(n)
        if "জোয়ার" in self.chosen.get(L.MOUZA, ""):
            self.js_searched.append(n)
            return list(JS.get(n, []))
        return list(self.data.get(n, []))

    def search_owner(self, name):
        self.owner_searched.append(name)
        assert "জোয়ার" in self.chosen.get(L.MOUZA, ""), "owner names are only searched in the plot's own mouza"
        return sorted({r for rows in JS.values() for r in rows if name in r})

    def preview(self, row):
        self.previews.append(row)
        return dict(PV.get(row.split(" - ")[0], JS_PV.get(row.split(" - ")[0], {})))

    def close(self):
        pass


DATA = os.path.join(os.path.dirname(__file__), "data")


def fixture_signals(name):
    """Open Buildings answers saved from real runs on 28 Dec 2026 (no network in tests)."""
    def run(lat, lon, katha, box):
        return json.load(open(os.path.join(DATA, f"ob_{name}.json")))
    return run


def ask(**kw):
    a = {"district": "Dhaka", "upazila": "Gulshan", "mouza": "Boro Kathaldia", "dags": ["19066"], "size_katha": 10,
         "end": "far", "not_owners": ["Karim"], "_wait": 0, "_signals_run": fixture_signals("uc")}
    a.update(kw)
    return a


# P1. The United City case: 10-katha corner at the far end from the family block
def test_p01_united_city_far_end():
    s = Site()
    out = P.find(s, ask())
    assert s.tabs == [L.TABS["mutation"], L.TABS["survey"]] and s.chosen[L.MOUZA] == "৭ - বড় কাঠালদিয়া"
    assert out["run"][0] == "19060" and out["run"][-1] == "19070", "19059 and 19071 have no record"
    assert out["excluded"] == ["19061", "19062", "19065", "19066"]
    cands = [c["dag"] for c in out["candidates"]]
    assert set(cands) == {"19068", "19069", "19070"} and cands[0] == "19070", cands
    assert "19064" not in cands, "Neptune-only 19064 sits in the middle, not at the far end"
    assert any("19071 has no mutation record" in r for r in out["reasons"])
    assert out["confidence"] == "low-medium" and "Tk 120" in out["proof"]
    # the BRS check on the three candidates: 19069 is partly government land on the survey record (run 8)
    assert s.brs_searched == [19070, 19069, 19068] and s.chosen[L.SURVEY] == "বি আর এস"
    assert out["brs"]["19069"]["government"] and any("19069 is government land" in r for r in out["reasons"])
    assert out["brs"]["19069"]["area"] == "11.9534 একর", "the preview opens the holding, not the government row"
    assert not any(r.startswith("২") and "সরকার" in r for r in s.previews)


@pytest.mark.parametrize("name", ["Karim", "karim", "Kareem", "করিম", "KARIM"])
def test_p02_the_family_name_any_way_he_types_it(name):
    out = P.find(Site(), ask(not_owners=[name]))
    assert out["excluded"] == ["19061", "19062", "19065", "19066"], name


def test_p03_the_block_given_by_its_dags_instead_of_a_name():
    out = P.find(Site(), ask(not_owners=[], not_dags=["19061", "19062", "19065", "19066"]))
    assert {c["dag"] for c in out["candidates"]} == {"19068", "19069", "19070"}


def test_p03b_a_block_near_the_middle_is_not_guessed():
    out = P.find(Site(), ask(not_owners=[], not_dags=["19065", "19066"]))
    assert {c["dag"] for c in out["candidates"]} == {"19060", "19061", "19062", "19068", "19069", "19070"}
    assert any("can't tell which end is far" in r for r in out["reasons"])


def test_p04_a_family_at_the_high_end_points_to_the_low_end():
    data = {n: list(r) for n, r in UC.items()}
    data[19069] = ["২০২৬-১০১০৮১ - পরীক্ষা রহমান", "২০২৬-১০১০৮২ - মোঃ রফিক রহমান"]
    data[19070] = ["২০২৬-১০১০৯১ - মোঃ রফিক রহমান"]
    out = P.find(Site(data), ask(not_owners=["Rahman"]))
    assert out["excluded"] == ["19069", "19070"]
    assert {c["dag"] for c in out["candidates"]} <= {"19060", "19061", "19062"} and out["candidates"]


def test_p05_no_known_block_gives_both_ends():
    out = P.find(Site(), ask(end="any", not_owners=[]))
    assert {c["dag"] for c in out["candidates"]} == {"19060", "19061", "19062", "19068", "19069", "19070"}
    assert out["confidence"] == "low"


@pytest.mark.parametrize("drop,word", [("mouza", "mouza"), ("dags", "dag number"), ("size_katha", "katha"),
                                       ("not_owners", "known block")])
def test_p06_missing_facts_are_asked_for_all_at_once_and_nothing_is_searched(drop, word):
    s = Site()
    a = ask()
    a[drop] = [] if drop in ("dags", "not_owners") else ""
    with pytest.raises(L.Stop) as e:
        P.find(s, a)
    assert word in str(e.value) and s.searched == [] and s.opens == 0


def test_p07_searches_are_capped():
    s = Site()
    P.find(s, ask(dags=["19000", "19200"], reach=50))
    assert len(s.searched) + len(s.brs_searched) <= P.MAX_SEARCHES and len(s.searched) == P.MAX_SEARCHES


def test_p08_the_site_down():
    with pytest.raises(L.Stop) as e:
        P.find(Site(down=9), ask())
    assert "down or very slow" in str(e.value)


def test_p09_family_clusters_ignore_titles_like_md():
    out = P.find(Site(), ask())
    words = {c["name_word"] for c in out["clusters"]}
    assert L.squash(L.romanize("করিম")) in words or L.squash(L.romanize("করিম", True)) in words
    assert not words & P.GENERIC


def test_p10_free_map_links_from_the_pin():
    out = P.find(Site(), ask(pin=[23.802784, 90.455269]))
    urls = [m["url"] for m in out["maps"]]
    assert any("livingatlas.arcgis.com/wayback" in u and "90.455269%2C23.802784" in u for u in urls)
    assert any("google.com/maps/@23.802784,90.455269" in u for u in urls)


def test_p11_government_land_drops_to_the_bottom():
    data = {n: list(r) for n, r in UC.items()}
    data[19070] = ["৫ - বাংলাদেশ সরকার পক্ষে জেলা প্রশাসক, ঢাকা"]
    out = P.find(Site(data), ask())
    assert out["candidates"][-1]["dag"] == "19070" and out["candidates"][-1]["government"]


def test_p12_the_dag_fit_reproduces_the_plot_threads_run_4():
    here = os.path.join(os.path.dirname(__file__), "data")
    r6 = P.dag_fit(json.load(open(os.path.join(here, "s6_10k_unknown.json"))))
    assert 0.80 <= r6["touches"]["19066"][0] <= 0.93
    assert r6["main"].get("19064", [0])[0] <= 0.12
    east = P.dag_fit(json.load(open(os.path.join(here, "s7_10k_rise_east.json"))))
    west = P.dag_fit(json.load(open(os.path.join(here, "s8_10k_rise_west.json"))))
    assert east["touches"].get("19065", [0])[0] > 0.8 and west["touches"].get("19067", [0])[0] > 0.8


def test_p13_whole_program_on_the_fake_site():
    import io, contextlib
    buf = io.StringIO()
    with contextlib.redirect_stdout(buf):
        a = ask()
        a.pop("_signals_run")
        P.main(["--json", json.dumps(a)], make_browser=lambda profile, shot: Site())
    out = json.loads(buf.getvalue())
    assert out["ok"] and out["candidates"][0]["dag"] == "19070"
    buf = io.StringIO()
    with contextlib.redirect_stdout(buf):
        a = ask(mouza="")
        a.pop("_signals_run")
        P.main(["--json", json.dumps(a)], make_browser=lambda profile, shot: Site())
    assert json.loads(buf.getvalue())["need"]


@pytest.mark.parametrize("owner,typed,want", [("মোছাঃ রহিমা করিম", "Rahman", False), ("পরীক্ষা রায়হান", "Rahman", False),
                                              ("মোঃ রফিক রহমান", "Rahman", True), ("মোঃ রফিক রহমান", "Rafiq Rahman", True),
                                              ("মোঃ আব্দুল করিম গং", "Abdul Karim", True), ("মোঃ আব্দুল করিম গং", "Rahim", False),
                                              ("মোছাঃ রহিমা করিম", "Rahim", False), ("মোঃ আব্দুল করিম গং", "Md", False)])
def test_p14_names_match_spelling_slips_but_never_a_different_name(owner, typed, want):
    assert P.mentions(owner, typed) is want, (owner, typed)



# P16-P22. Building signals at the pin (Google Open Buildings 2.5D Temporal), from saved real answers
import plot_signals as OB  # noqa: E402


def test_p16_united_city_pin_reads_empty_frontier():
    out = P.find(Site(), ask(pin=[23.802784, 90.455269]))
    b = out["buildings"]
    assert b["ok"] and b["box_m"] == OB.BOX_DEFAULT
    s = b["summary"]
    assert s["pin"] == "no building at the pin in any year 2016-2023" and s["kind"] == "an empty frontier area"
    assert s["buildings"] == 23 and s["tallest"]["floors"] == 12 and s["tallest"]["first_year"] == 2022
    assert "mid-2023" in s["limits"] and "road reads as empty" in s["limits"]
    assert out["candidates"][0]["dag"] == "19070", "the signals never change the dag answer"


@pytest.mark.parametrize("name,kind", [("area_bash_old", "a mature built-up area"), ("area_dhanmondi", "a mature built-up area"),
                                       ("area_purbachal", "an empty frontier area"), ("area_bash_new", "an area filling fast")])
def test_p17_area_kinds(name, kind):
    s = OB.summary(json.load(open(os.path.join(DATA, f"ob_{name}.json"))), 5)
    assert s["kind"] == kind, (name, s)


def test_p18_a_built_pin_and_an_unsure_year():
    old = OB.summary(json.load(open(os.path.join(DATA, "ob_area_bash_old.json"))))
    assert old["pin"].startswith("a building at the pin since 2016")
    aft = OB.summary(json.load(open(os.path.join(DATA, "ob_area_aftab.json"))))
    assert aft["unsure_years"] >= 1


@pytest.mark.parametrize("lat,lon,word", [(90.455269, 23.802784, "reversed"), (51.5, -0.12, "outside Bangladesh"),
                                          ("abc", 90.4, "two numbers"), (float("nan"), 90.4, "two numbers")])
def test_p19_bad_pins_are_explained_and_nothing_is_read(lat, lon, word):
    called = []
    r = OB.safe_signals(lat, lon, 10, run=lambda *a: called.append(a))
    assert not r["ok"] and word in r["note"] and called == []


@pytest.mark.parametrize("err,word", [(ImportError("rasterio"), "pip install rasterio"), (OB.OutsideCoverage("x"), "doesn't cover"),
                                      (TimeoutError("slow"), "didn't answer (TimeoutError)")])
def test_p20_failures_become_a_note_and_the_dags_still_come(err, word):
    def boom(*a):
        raise err
    out = P.find(Site(), ask(pin=[23.802784, 90.455269], _signals_run=boom))
    assert not out["buildings"]["ok"] and word in out["buildings"]["note"]
    assert out["candidates"][0]["dag"] == "19070"


def test_p21_windows_stay_small():
    seen = []
    OB.safe_signals(23.8, 90.45, 10, box=5000, run=lambda lat, lon, k, box: seen.append(box) or json.load(open(os.path.join(DATA, "ob_uc.json"))))
    OB.safe_signals(23.8, 90.45, 10, box=10, run=lambda lat, lon, k, box: seen.append(box) or json.load(open(os.path.join(DATA, "ob_uc.json"))))
    assert seen == [OB.BOX_MAX, OB.BOX_MIN]


def test_p22_no_pin_no_signals_and_switch_off():
    assert "buildings" not in P.find(Site(), ask())
    assert "buildings" not in P.find(Site(), ask(pin=[23.8, 90.45], signals=False))



# P23-P30. A plot number counted from a known deed plot (28 Dec ground truth: plot 12, road 113, north and east corner)
def pask(**kw):
    a = ask(dags=[], not_owners=["Karim"], end="any", plot="12", road="113", faces=["north", "east"], rise="east",
            known=[{"plot": "04", "dags": ["19056", "19061", "19062"], "road": "113", "face": "north"},
                   {"plot": "34", "dags": ["19066"], "road": "113", "face": "south"}])
    a.update(kw)
    return a


def test_p23_plot_12_is_counted_from_plot_04_on_the_same_side():
    s = Site()
    out = P.find(s, pask())
    pl = out["placed"]
    assert pl["known_plot"] == "04" and pl["steps"] == 4 and pl["way"] == "east" and pl["corner"]
    # the developer legend size for 10 katha is 72 x 100 ft, so a plot is 22 m wide and 4 plots are about 88 m
    assert 86 <= pl["distance_m"] <= 90 and 21.5 <= pl["frontage_m"] <= 22.2
    assert "legend size 72 x 100 ft" in pl["text"]
    assert pl["text"].startswith("Plot 12 is in plot 04's row (road 113 on their north side), 4 plots east of plot 04")
    cands = [int(c["dag"]) for c in out["candidates"]]
    assert cands and all(19044 <= d <= 19062 for d in cands), cands
    assert not {19068, 19069, 19070} & set(cands), "the north side of road 113 is never the answer"
    assert not {19056, 19061, 19062} & set(cands), "plot 04's own dags are not plot 12"
    assert not set(range(19063, 19071)) & set(s.searched), "dags across the road are not even searched"
    assert len(s.searched) <= P.MAX_SEARCHES


def test_p24_the_family_block_is_left_out_on_this_side_too():
    out = P.find(Site(), pask())
    assert "19052" not in [c["dag"] for c in out["candidates"]] and "19052" in out["excluded"]


def test_p25_without_the_direction_it_says_so():
    out = P.find(Site(), pask(rise=""))
    assert "along the row from plot 04" in out["placed"]["text"] and out["placed"]["way"] is None


def test_p26_a_lower_number_goes_the_other_way():
    out = P.find(Site(), pask(plot="02", faces=["north", "west"]))
    assert out["placed"]["steps"] == 1 and out["placed"]["way"] == "west"


def test_p27_only_a_plot_across_the_road_is_not_enough():
    with pytest.raises(L.Stop) as e:
        P.find(Site(), pask(known=[{"plot": "34", "dags": ["19066"], "road": "113", "face": "south"}]))
    assert "across the road" in str(e.value)


@pytest.mark.parametrize("drop,word", [("road", "road the plot faces"), ("faces", "which side faces"), ("known", "one deed plot")])
def test_p28_missing_plot_facts_are_asked_for_and_nothing_is_searched(drop, word):
    s = Site()
    with pytest.raises(L.Stop) as e:
        P.find(s, pask(**{drop: [] if drop in ("faces", "known") else ""}))
    assert word in str(e.value) and s.searched == [] and s.opens == 0


def test_p29_odd_and_even_mixed_is_flagged():
    out = P.find(Site(), pask(plot="11"))
    assert any("parity" in n for n in out["placed"]["notes"])


def test_p30_the_far_end_mode_still_works_without_a_plot_number():
    out = P.find(Site(), ask())
    assert out["candidates"][0]["dag"] == "19070" and out["placed"] is None



# P32-P35. Layout plans and legend sizes (Bashundhara layout plan, 28 Dec)
@pytest.mark.parametrize("katha,ft", [(10, 72), (5, 50), (4, 45), (3, 36)])
def test_p32_legend_sizes_are_fixed_inputs(katha, ft):
    pl = P.place_plot(pask(size_katha=katha, plot="06"))
    assert abs(pl["frontage_m"] - ft * 0.3048) < 0.06 and f"{ft} x" in pl["text"]
    assert (ft * {10: 100, 5: 72, 4: 64, 3: 60}[katha]) == katha * 720, "each legend size is exactly its katha"


def test_p33_a_size_with_no_legend_or_a_typed_depth_uses_the_depth():
    assert "deep" in P.place_plot(pask(size_katha=7, plot="06"))["text"]
    assert "about 40 m deep" in P.place_plot(pask(depth=40, plot="06"))["text"]


def test_p34_dags_read_off_the_plan_skip_every_estimate():
    s = Site()
    out = P.find(s, ask(dags=[], plan_dags=["19055", "19057"], size_katha="", end="any", not_owners=[]))
    assert s.searched == [19055, 19057] and [c["dag"] for c in out["candidates"]] == ["19055", "19057"]
    assert out["confidence"].startswith("high") and out["placed"] is None
    assert "read from the layout plan" in out["reasons"][0] and "not its summary text" in out["reasons"][0]


def test_p35_plan_dags_still_need_the_mouza():
    with pytest.raises(L.Stop):
        P.find(Site(), ask(mouza="", plan_dags=["19055"]))


# P36-P42. The plot's own mouza (28 Dec: plot 12 is in Joar Shahara, though plots 04 and 34 next to it are in
# Boro Kathaldia). Each mouza numbers its dags on its own, so a neighbour's mouza and dags never carry over.
def bk(k):
    return dict(k, mouza="Boro Kathaldia")


def jask(**kw):
    a = pask(mouza="Joar Shahara")
    a["known"] = [bk(k) for k in a["known"]]
    a.update(kw)
    return a


def test_p36_plot_12_in_joar_sahara_is_found_across_the_mouza_line_by_a_rare_owner_name():
    s = Site()
    out = P.find(s, jask())
    pl = out["placed"]
    assert pl["text"].startswith("Plot 12 is in plot 04's row (road 113 on their north side), 4 plots east of plot 04")
    assert "জোয়ার" in out["mouza"] and out["confidence"].startswith("very low")
    assert s.chosen[L.UPAZILA].startswith("ক্যান্টনমেন্ট"), "Joar Sahara is listed under Cantonment, not Gulshan"
    assert "পরীক্ষা সুমন" in s.owner_searched and len(s.owner_searched) <= P.NAME_TRIES
    assert not any(" " not in n for n in s.owner_searched), "only full names are searched, never one word"
    cands = [int(c["dag"]) for c in out["candidates"]]
    assert cands[0] == 40627 and all(40621 <= d <= 40633 for d in cands), cands
    assert not set(range(19044, 19071)) & set(s.js_searched), "Boro Kathaldia dag numbers are never searched in Joar Sahara"
    assert any("each mouza numbers its dags on its own" in r for r in out["reasons"])
    assert any("name match only" in r for r in out["reasons"])
    assert "mouza_note" not in out, "the reasons already say it once"
    assert s.searched.__len__() + len(s.owner_searched) <= P.MAX_SEARCHES + 3


def test_p37_a_deed_from_the_plots_own_mouza_is_used_and_the_neighbours_are_left_out():
    s = Site()
    a = jask()
    a["known"].append({"plot": "06", "dags": ["19056"], "road": "113", "face": "north", "mouza": "Joar Shahara"})
    out = P.find(s, a)
    assert out["placed"]["known_plot"] == "06" and out["placed"]["steps"] == 3
    assert "own mouza is Joar Shahara" in out["mouza_note"] and "Boro Kathaldia" in out["mouza_note"]
    assert s.chosen[L.MOUZA] != "" and "also" not in out


def test_p38_mouza_unknown_searches_both_mouzas_and_says_so():
    s = Site()
    a = pask(mouza="", mouzas=["Boro Kathaldia", "Joar Sahara"])
    a["known"] = [bk(k) for k in a["known"]]
    out = P.find(s, a)
    assert "don't know plot 12's own mouza" in out["mouza_note"] and "Boro Kathaldia and Joar Sahara" in out["mouza_note"]
    assert "In Joar Sahara I searched by an owner name" in out["mouza_note"]
    assert any("right only if plot 12 is in Boro Kathaldia" in r for r in out["reasons"])
    cands = [int(c["dag"]) for c in out["candidates"]]
    assert cands and not {19056, 19061, 19062} & set(cands)
    also = out["also"][0]
    assert "জোয়ার" in also["mouza"] and also["candidates"][0]["dag"] == "40627"
    assert out["searched"] <= P.MAX_SEARCHES + 6, "both mouzas share one search budget"


def test_p39_mouza_unknown_with_deeds_in_both_searches_both():
    s = Site()
    a = pask(mouza="", mouzas=["Boro Kathaldia", "Joar Shahara"])
    a["known"] = [bk(a["known"][0]), {"plot": "06", "dags": ["19057"], "road": "113", "face": "north", "mouza": "Joar Shahara"}]
    out = P.find(s, a)
    assert out["also"] and out["also"][0]["mouza"]
    assert out["searched"] <= P.MAX_SEARCHES + 6, "two mouzas share the search budget"


def test_p40_no_mouza_at_all_is_asked_for_first():
    with pytest.raises(L.Stop) as e:
        P.find(Site(), pask(mouza=""))
    assert "own mouza" in str(e.value) and "not a neighbour's" in str(e.value)
    assert any("own mouza" in n for n in P.check(dict(pask(mouza=""), plot=None)))


def test_p41_a_deed_with_no_mouza_named_is_taken_as_the_plots_own():
    out = P.find(Site(), pask())  # mouza Boro Kathaldia, deeds without a mouza: the old behaviour
    assert out["placed"]["known_plot"] == "04" and "mouza_note" not in out


@pytest.mark.parametrize("a,b,same", [("Boro Kathaldia", "boro  kathaldia", True), ("Joar Shahara", "Boro Kathaldia", False),
                                      ("", "Boro Kathaldia", False)])
def test_p42_mouza_names_compare_loosely_but_never_across_mouzas(a, b, same):
    assert P._same_mouza(a, b) is same


# P43-P47. Rule 0b: a rare full owner name from the neighbouring deeds, searched in the plot's own mouza
def test_p43_full_names_drop_titles_and_others_and_skip_single_words_and_companies():
    assert P.full_name("মোঃ আব্দুল করিম গং") == "আব্দুল করিম"
    assert P.full_name("পরীক্ষা সুমন ও অন্যান্য") == "পরীক্ষা সুমন"
    assert P.full_name("মান্নান") == "" and P.full_name(NEP) == "" and P.full_name("বাংলাদেশ সরকার") == ""


def test_p44_the_rarest_name_comes_first():
    rows = {1: ["১ - মোছাঃ রহিমা করিম", "২ - পরীক্ষা সুমন"], 2: ["৩ - মোছাঃ রহিমা করিম"], 3: [f"৪ - {NEP}"]}
    assert P.rare_names(rows) == ["পরীক্ষা সুমন", "রহিমা করিম"]


def test_p45_a_common_name_is_skipped_for_the_next_one(monkeypatch):
    monkeypatch.setattr(P, "rare_names", lambda rows: ["আব্দুল করিম", "পরীক্ষা সুমন"])
    s = Site()
    out = P.find(s, jask())
    assert s.owner_searched == ["আব্দুল করিম", "পরীক্ষা সুমন"] and out["candidates"][0]["dag"] == "40627"


def test_p46_no_name_hit_says_what_to_send_and_lists_no_dags(monkeypatch):
    monkeypatch.setattr(P, "rare_names", lambda rows: ["পরীক্ষা অচেনা নাম"])
    s = Site()
    with pytest.raises(L.Stop) as e:
        P.find(s, jask())
    msg = str(e.value)
    assert "numbers its dags on its own" in msg and "rare owner name" in msg and "found none I could use" in msg
    assert "in Joar Shahara" in msg and s.js_searched == []


def test_p47_no_owner_search_on_a_site_without_it_falls_back_to_asking(monkeypatch):
    monkeypatch.delattr(Site, "search_owner")
    with pytest.raises(L.Stop) as e:
        P.find(Site(), jask())
    assert "numbers its dags on its own" in str(e.value)


@pytest.mark.parametrize("m,circle", [("Joar Sahara", "Cantonment"), ("Joar Shahara", "Cantonment"), ("জোয়ার সাহারা", "Cantonment"),
                                      ("৩ - জোয়ার সাহারা", "Cantonment"), ("Boro Kathaldia", "Gulshan"), ("Vatara", "Gulshan")])
def test_p48_each_mouza_is_picked_under_its_own_revenue_circle(m, circle):
    assert P.circle_for({"upazila": "Gulshan"}, m) == circle
