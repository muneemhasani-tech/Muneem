"""The plot-search stress syllabus (docs/LAND_STRESS_TESTS.md), run against a fake DLRMS.

The lists are copied from the real site on 28 Dec 2026: Dhaka district's revenue circles, the Gulshan circle's
mouzas, and the mutation (namjari) dag search for dag 19064 in mouza 7 Boro Kathaldia (United City), which
the real site answered with khatians 11223 and 15933, both in Neptune Land Development's name. Private owners
in these tests have made-up names: real owner names are never kept in the repo."""
import pytest

import landlookup as L

DHAKA_CIRCLES = ["মিরপুর রাজস্ব সার্কেল", "কোতয়ালী রাজস্ব সার্কেল", "ক্যান্টনমেন্ট রাজস্ব সার্কেল", "গুলশান রাজস্ব সার্কেল",
                 "ডেমরা রাজস্ব সার্কেল", "তেজগাঁও রাজস্ব সার্কেল", "ধানমন্ডি রাজস্ব সার্কেল", "মতিঝিল রাজস্ব সার্কেল",
                 "মোহাম্মদপুর রাজস্ব সার্কেল", "রমনা রাজস্ব সার্কেল", "লালবাগ রাজস্ব সার্কেল", "আমিন বাজার রাজস্ব সার্কেল",
                 "আশুলিয়া রাজস্ব সার্কেল", "কেরানীগঞ্জ দক্ষিন রাজস্ব সার্কেল", "ধামরাই", "দোহার", "কেরানীগঞ্জ", "নবাবগঞ্জ", "সাভার"]
GULSHAN_MOUZAS = ["২ - তালনা", "৩ - ঢেলনা", "৪ - মস্তুল", "৫ - পাতিরা", "৬ - ডুমনী", "৭ - বড় কাঠালদিয়া", "১৫ - ভাটারা",
                  "১৬ - সামাইর", "১৭ - গুলশান আ/এ", "১৮ - করাইল", "২০ - বনানী আ/এ", "২১ - উজানপুর", "২২ - নয়াখোলা",
                  "২৩ - নির্ন্নী", "২৪ - নির্ন্নীচক", "২৫ - গোবিন্দপুর", "২৬ - চামুরখান", "২৭ - আমাইয়া", "২৯ - পলাশিয়া",
                  "৩০ - ছোট পলাশিয়া", "৩১ - স্নানঘাটা", "৩২ - ভাটুরিয়া", "৩৩ - বাওথার"]
DHAKA_DISTRICTS = ["টাঙ্গাইল", "শরীয়তপুর", "রাজবাড়ী", "নরসিংদী", "নারায়ণগঞ্জ", "মুন্সিগঞ্জ", "মানিকগঞ্জ", "মাদারীপুর", "কিশোরগঞ্জ",
                   "গোপালগঞ্জ", "গাজীপুর", "ফরিদপুর", "ঢাকা"]
SURVEYS = ["সি এস", "এস এ", "আর এস", "বি আর এস", "সিটি জরিপ"]
NEPTUNE = ["১১২২৩ - নেপচুন ল্যান্ড ডেভেলপমেন্ট লিঃ এর পক্ষে ব্যবস্থাপনা পরিচালক", "১৫৯৩৩ - নেপচুন ল্যান্ড ডেঃ"]
# dag -> rows. 19064 is the real answer; the rest follow the 28 Dec run log, with made-up private names.
DAGS = {
    "19062": ["২০২৫-১০০০১১ - পরীক্ষা মালিক এক", "২০২৬-১০০০১২ - পরীক্ষা মালিক দুই"],
    "19063": ["১৬০০১ - নেপচুন ল্যান্ড ডেঃ", "২০২৬-১০০০১৩ - পরীক্ষা মালিক তিন"],
    "19064": NEPTUNE,
    "19065": ["২০২৫-১০১০৫০ - পরীক্ষা মালিক চার", "২০২৬-১০১০৫১ - পরীক্ষা মালিক পাঁচ,..."],
    "19066": ["২০২৫-১০১০৫০ - পরীক্ষা মালিক চার", "২০২৬-১০১০৫১ - পরীক্ষা মালিক পাঁচ,...", "১৬০০৩ - নেপচুন ল্যান্ড ডেঃ"],
    "500": ["৫ - বাংলাদেশ সরকার পক্ষে জেলা প্রশাসক, ঢাকা"],
    "777": [f"{str(10000 + i).translate(L.BN_DIGITS)} - পরীক্ষা মালিক {i} গং" for i in range(30)],
}
PREVIEW = {"১১২২৩": {"খতিয়ান নং": "১১২২৩", "সার্ভে": "নামজারি", "মৌজা": "৭ - বড় কাঠালদিয়া",
                     "মালিকের নাম": "নেপচুন ল্যান্ড ডেভেলপমেন্ট লিঃ এর পক্ষে ব্যবস্থাপনা পরিচালক", "দাগ নং": "১৮১৩৬,..."},
           "১৫৯৩৩": {"খতিয়ান নং": "১৫৯৩৩", "মালিকের নাম": "নেপচুন ল্যান্ড ডেঃ", "দাগ নং": "১৯০৬৪"}}


class Site:
    """A fake DLRMS. `down` = how many opens fail first; `slow` = list names that come back empty."""

    def __init__(self, down=0, slow=(), press=False):
        self.down, self.slow, self.press = down, set(slow), press
        self.chosen, self.typed, self.dags, self.opens, self.tabs, self.previews = {}, [], [], 0, [], []

    def open(self):
        self.opens += 1
        if self.opens <= self.down:
            raise TimeoutError("site did not answer")

    def tab(self, name):
        self.tabs.append(name)

    def items(self, label):
        if label in self.slow:
            return []
        if label == L.DISTRICT:
            return DHAKA_DISTRICTS
        if label == L.UPAZILA:
            return DHAKA_CIRCLES
        if label == L.SURVEY:
            return SURVEYS
        return GULSHAN_MOUZAS

    def choose(self, label, text):
        self.chosen[label] = text

    def search_khatian(self, number):
        self.typed.append(number)
        n = number.translate(L.EN_DIGITS)
        return [r for rows in DAGS.values() for r in rows if L.split_row(r)[0].startswith(n)][:20]

    def search_dag(self, number):
        self.dags.append(number.translate(L.EN_DIGITS))
        return list(DAGS.get(number.translate(L.EN_DIGITS), []))

    def preview(self, row):
        self.previews.append(row)
        f = dict(PREVIEW.get(row.split(" - ")[0], {"খতিয়ান নং": row.split(" - ")[0], "মালিকের নাম": row.split(" - ", 1)[1]}))
        if self.press:
            f["pressed"] = True
        return f


def dag(site=None, **kw):
    a = dict(district="Dhaka", upazila="Gulshan", survey="", mouza="Boro Kathaldia", dag="19064", record="mutation", wait=0)
    a.update(kw)
    return L.by_dag(site or Site(), **a)


# 1. The known answer: United City, dag 19064
def test_s01_united_city_known_answer():
    s = Site()
    out = dag(s, upazila="United City")
    assert s.tabs == [L.TABS["mutation"]] and s.chosen[L.UPAZILA] == "গুলশান রাজস্ব সার্কেল" and s.chosen[L.MOUZA] == "৭ - বড় কাঠালদিয়া"
    d = out["dags"][0]
    assert [k["khatian"] for k in d["khatians"]] == ["11223", "15933"] and d["only_developer"] is True
    assert L.SURVEY not in s.chosen, "mutation records have no survey column"


# 2. The dag ladder: 2 each side, in order, and the shared private owners on 19065 and 19066
def test_s02_dag_ladder():
    s = Site()
    out = dag(s, around=2)
    assert s.dags == ["19062", "19063", "19064", "19065", "19066"]
    by = {d["dag"]: d for d in out["dags"]}
    assert not by["19065"]["only_developer"] and by["19065"]["khatians"][1]["more_owners"]
    shared = {k["khatian"] for k in by["19065"]["khatians"]} & {k["khatian"] for k in by["19066"]["khatians"]}
    assert shared == {"2025-101050", "2026-101051"}


def test_s02b_ladder_is_capped_at_five_each_side():
    s = Site()
    dag(s, around=40)
    assert len(s.dags) == 11


# 3. Bashundhara: the township fills district and circle, the mouza still comes from the deed
def test_s03_bashundhara_with_mouza():
    s = Site()
    dag(s, district="", upazila="Bashundhara R/A", mouza="Vatara", dag="500")
    assert s.chosen[L.UPAZILA] == "গুলশান রাজস্ব সার্কেল" and s.chosen[L.MOUZA] == "১৫ - ভাটারা"


def test_s03b_bashundhara_without_mouza_asks_for_it_and_opens_nothing():
    s = Site()
    with pytest.raises(L.Stop) as e:
        dag(s, district="", upazila="Bashundhara", mouza="")
    assert "deed" in str(e.value) and s.opens == 0


# 4. Misspelled, Bangla and JL forms of the mouza all land on the same one
@pytest.mark.parametrize("m", ["Boro Kathaldia", "Baro Kathaldiya", "boro kathaldia", "Kathaldia", "Bara Kathaldia",
                               "বড় কাঠালদিয়া", "বড় কাঠালদিআ", "7", "৭", "07"])
def test_s04_mouza_spellings(m):
    s = Site()
    dag(s, mouza=m)
    assert s.chosen[L.MOUZA] == "৭ - বড় কাঠালদিয়া", m


# 5. A wrong mouza stops with the closest names and searches nothing
@pytest.mark.parametrize("m", ["Mirpur", "Uttara", "Kath", "99"])
def test_s05_wrong_mouza_stops(m):
    s = Site()
    with pytest.raises(L.Stop) as e:
        dag(s, mouza=m)
    assert "JL number" in str(e.value) and s.dags == []


def test_s05b_two_mouzas_that_look_alike_are_not_guessed():
    s = Site()
    with pytest.raises(L.Stop):
        dag(s, mouza="Palashia Choto Boro")  # between 29 Palashia and 30 Choto Palashia
    out = dag(Site(), mouza="Choto Palashia")
    assert out["mouza"] == "৩০ - ছোট পলাশিয়া"
    assert dag(Site(), mouza="Palashia")["mouza"] == "২৯ - পলাশিয়া"


# 6. Circles: "Gulshan", Bangla, with "circle", and the two Keraniganjs
@pytest.mark.parametrize("u,want", [("Gulshan", "গুলশান রাজস্ব সার্কেল"), ("gulshan circle", "গুলশান রাজস্ব সার্কেল"),
                                    ("গুলশান", "গুলশান রাজস্ব সার্কেল"), ("Mohammadpur", "মোহাম্মদপুর রাজস্ব সার্কেল"),
                                    ("Keraniganj", "কেরানীগঞ্জ"), ("Keraniganj South", "কেরানীগঞ্জ দক্ষিন রাজস্ব সার্কেল"),
                                    ("South Keraniganj", "কেরানীগঞ্জ দক্ষিন রাজস্ব সার্কেল"), ("Savar", "সাভার"),
                                    ("Ashulia", "আশুলিয়া রাজস্ব সার্কেল"), ("Tejgaon", "তেজগাঁও রাজস্ব সার্কেল")])
def test_s06_circles(u, want):
    s = Site()
    dag(s, upazila=u, dag="500")
    assert s.chosen[L.UPAZILA] == want, u


# 7. Districts in English, Bangla or with a slip
@pytest.mark.parametrize("d", ["Dhaka", "dhaka", "DHAKA", "ঢাকা", "Dhaaka"])
def test_s07_districts(d):
    s = Site()
    dag(s, district=d)
    assert s.chosen[L.DIVISION] == "ঢাকা" and s.chosen[L.DISTRICT] == "ঢাকা"


def test_s07b_unknown_district_stops_before_opening():
    s = Site()
    with pytest.raises(L.Stop):
        dag(s, district="Atlantis")
    assert s.opens == 0


# 8. Mutation khatian numbers with a year ("২০২৫-১০০০০১") read whole, and only the exact number counts
def test_s08_year_khatians():
    assert L.split_row("২০২৫-১০০০০১ - মোঃ পরীক্ষা") == ("2025-100001", "মোঃ পরীক্ষা")
    assert L.split_row("১০০০০ - মেসার্স পরীক্ষা প্রঃ লিঃ") == ("10000", "মেসার্স পরীক্ষা প্রঃ লিঃ")
    assert L.split_row("৯ - পাঁচরুখী") == ("9", "পাঁচরুখী")
    out = L.lookup(Site(), "Dhaka", "Gulshan", "", "7", "2025-101050", record="mutation", wait=0)
    assert out["found"] and out["khatian"] == "2025-101050"


def test_s08b_a_number_that_only_starts_the_same_is_not_found():
    out = L.lookup(Site(), "Dhaka", "Gulshan", "", "7", "1600", record="mutation", wait=0)
    assert out["found"] is False and out["other_rows"], "16001 and 16003 are listed as others, not as 1600"


# 9. A dag with many owners: counted whole, the first 25 shown, 'গং' read as 'and others'
def test_s09_many_owners():
    out = dag(dag="777")
    d = out["dags"][0]
    assert d["count"] == 30 and d["shown"] == 25 and all(k["more_owners"] for k in d["khatians"])
    assert d["only_developer"] is False


# 10. The free preview names only the first dag: flagged, never read as "wrong dag"
def test_s10_first_dag_only_preview():
    s = Site()
    out = dag(s, preview=True)
    k = out["dags"][0]["khatians"]
    assert k[0]["preview"]["first_dag"] == "18136" and k[0]["preview"]["more_dags"] and k[0]["first_dag_differs"]
    assert k[1]["preview"]["first_dag"] == "19064" and not k[1]["first_dag_differs"]


def test_s10b_previews_are_capped_at_three_per_dag():
    s = Site()
    dag(s, dag="777", preview=True)
    assert len(s.previews) == 3


def test_s10c_a_touched_cart_button_is_a_safety_stop():
    with pytest.raises(L.Stop) as e:
        dag(Site(press=True), preview=True)
    assert "Safety stop" in str(e.value)


# 11. Site down or slow
def test_s11_site_down_then_up():
    s = Site(down=2)
    dag(s)
    assert s.opens == 3


def test_s11b_site_down_stops_clearly():
    s = Site(down=9)
    with pytest.raises(L.Stop) as e:
        dag(s)
    assert "down or very slow" in str(e.value) and s.opens == 3


@pytest.mark.parametrize("col", [L.DISTRICT, L.UPAZILA, L.MOUZA])
def test_s11c_a_list_that_never_loads_says_slow_not_wrong_name(col):
    with pytest.raises(L.Stop) as e:
        dag(Site(slow=[col]))
    assert "didn't load" in str(e.value)


# 12. Government land on a dag is flagged
def test_s12_government_dag():
    d = dag(dag="500")["dags"][0]
    assert d["government"] and d["khatians"][0]["kind"] == "government"


# 13. Survey records (BRS) by dag: the survey column is picked
def test_s13_brs_by_dag():
    s = Site()
    dag(s, record="survey", survey="BRS")
    assert s.tabs == [L.TABS["survey"]] and s.chosen[L.SURVEY] == "বি আর এস"


def test_s13b_survey_records_need_the_survey():
    with pytest.raises(L.Stop):
        dag(record="survey", survey="")


# 14. Bad numbers stop before the site opens
@pytest.mark.parametrize("bad", ["abc", "19-064x", "", "-5"])
def test_s14_bad_dag(bad):
    s = Site()
    with pytest.raises(L.Stop):
        dag(s, dag=bad)
    assert s.opens == 0


def test_s15_an_empty_dag_is_an_answer_not_an_error():
    d = dag(dag="1")["dags"][0]
    assert d["count"] == 0 and d["khatians"] == [] and d["only_developer"] is False


def test_s16_kinds():
    assert L.kind_of("নেপচুন ল্যান্ড ডেঃ") == "company"
    assert L.kind_of("মেসার্স ইষ্ট ওয়েষ্ট প্রপার্টি ডেভেলপমেন্ট (প্রাঃ) লিমিটেড") == "company"
    assert L.kind_of("বাংলাদেশ সরকার পক্ষে সড়ক ও জনপথ বিভাগ") == "government"
    assert L.kind_of("পরীক্ষা মালিক এক") == "person"


# 17. Guardrails: the browser refuses cart, payment, sign-in and application pages, and keeps the lookup pages
@pytest.mark.parametrize("url", ["https://dlrms.land.gov.bd/cart", "https://dlrms.land.gov.bd/checkout/step1",
                                 "https://dlrms.land.gov.bd/login", "https://portal-citizen.land.gov.bd/nagorik-corner",
                                 "https://securepay.sslcommerz.com/gwprocess", "https://dlrms.land.gov.bd/application/apply"])
def test_s17_blocked_pages(url):
    assert L.blocked_url(url), url


@pytest.mark.parametrize("url", ["https://dlrms.land.gov.bd/", "https://dlrms.land.gov.bd/api/v1/mouza-list?upazila=1",
                                 "https://dlrms.land.gov.bd/assets/app.js", "https://dlrms.land.gov.bd/js/footprint.js",
                                 "https://dlrms.land.gov.bd/application/track"])
def test_s17b_lookup_pages_are_allowed(url):
    assert not L.blocked_url(url), url
