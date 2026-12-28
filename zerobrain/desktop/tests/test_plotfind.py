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
MOUZAS = ["৬ - ডুমনী", "৭ - বড় কাঠালদিয়া", "১৫ - ভাটারা"]
CIRCLES = ["গুলশান রাজস্ব সার্কেল", "ক্যান্টনমেন্ট রাজস্ব সার্কেল", "কেরানীগঞ্জ"]


# BRS (survey) records, from the 28 Dec run 8: dag 19069 holds a government khatian and a big multi-dag holding
BRS = {19068: ["২৩৬০ - পরীক্ষা হোল্ডিং"], 19069: ["১ - বাংলাদেশ সরকার", "২৩৬৪ - পরীক্ষা হোল্ডিং"], 19070: ["২৩৬৪ - পরীক্ষা হোল্ডিং"]}
PV = {"২৩৬৪": {"খতিয়ান নং": "২৩৬৪", "মালিকের নাম": "পরীক্ষা হোল্ডিং", "দাগ নং": "১৯০৪০,...", "জমির পরিমাণ": "11.9534 একর"},
      "২৩৬০": {"খতিয়ান নং": "২৩৬০", "মালিকের নাম": "পরীক্ষা হোল্ডিং", "দাগ নং": "১৯০৬৮", "জমির পরিমাণ": "0.21 একর"}}


class Site:
    def __init__(self, data=UC, down=0):
        self.data, self.down, self.searched, self.opens, self.chosen = data, down, [], 0, {}
        self.tab_name, self.brs_searched, self.previews, self.tabs = None, [], [], []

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
        return list(self.data.get(n, []))

    def preview(self, row):
        self.previews.append(row)
        return dict(PV.get(row.split(" - ")[0], {}))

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
