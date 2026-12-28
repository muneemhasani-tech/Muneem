"""Stress tests for RAJUK's free owner search (rajuk.py) on a fake site laid out like epms.rajuk.gov.bd on 28 Dec 2026:
five menus (type, project, sector, road, plot), one result row with the owner's name and a details link. Owner names
are made up. The details page (parents, ID number, home address) is never opened or read."""
import json

import pytest

import rajuk as R

N1 = "নিকুঞ্জ-১ আবাসিক এলাকা"
U1, U3 = "উত্তরা আবাসিক মডেল টাউন (১ম পর্যায়)", "উত্তরা আবাসিক মডেল টাউন (৩য় পর্যায়)"
PB = "পূর্বাচল নতুন শহর প্রকল্প"
SITE = {
    N1: {"নিকুঞ্জ ১": {"৭": ["১", "৩", "৩১", "৩৩", "৩৫"], "৭বি": ["২", "৪"], "লেকড্রাইভ": ["১"]}},
    U1: {"সেক্টর-৪": {"১৩": ["২০", "২২"]}, "সেক্টর-৬": {"১": ["৫"]}},
    U3: {"সেক্টর-১৫": {"৩": ["৭"]}},
    PB: {"সেক্টর-০১": {"২০১": ["১১"]}, "সেক্টর-০২": {"৩০১": ["৯"]}},
}
OWNERS = {(N1, "৭", "৩৩"): "পরীক্ষা মালিক", (U1, "১৩", "২২"): "পরীক্ষা উত্তরা", (U3, "৩", "৭"): "পরীক্ষা তৃতীয়", (PB, "২০১", "১১"): "পরীক্ষা পূর্বাচল"}
PROJECT_MENU = ["প্রকল্প নির্বাচন", "ঝিলমিল আবাসিক প্রকল্প প্লট", PB, U1, "উত্তরা আবাসিক মডেল টাউন (২য় পর্যায়)", U3, N1, "নিকুঞ্জ-২ আবাসিক এলাকা"]


class Site:
    def __init__(self, down=False):
        self.chosen, self.opens, self.details_opened, self.down = {}, 0, False, down

    def open(self):
        self.opens += 1
        if self.down:
            raise TimeoutError("down")
        self.chosen = {}

    def options(self, i):
        c = self.chosen
        if i == R.TYPE:
            return ["প্রজেক্টের ধরণ", "প্লট", "ফ্ল্যাট"]
        if i == R.PROJECT:
            return PROJECT_MENU
        proj = SITE.get(c.get(R.PROJECT), {})
        if i == R.SECTOR:
            return ["সেক্টর/ব্লক"] + list(proj)
        roads = proj.get(c.get(R.SECTOR), {})
        if i == R.ROAD:
            return ["রাস্তা"] + list(roads)
        return ["প্লট"] + roads.get(c.get(R.ROAD), [])

    def choose(self, i, label):
        assert label in self.options(i), (i, label)
        self.chosen[i] = label

    def search(self):
        c = self.chosen
        o = OWNERS.get((c[R.PROJECT], c[R.ROAD], c[R.PLOT]))
        if not o:
            return []
        # the row as the site shows it; the details link is a cell's text only, never followed
        return [[c[R.PROJECT], c[R.SECTOR], c[R.ROAD], c[R.PLOT], o, " বিস্তারিত"]]

    def close(self):
        pass


def test_r01_nikunja_1_road_7_plot_33_gives_the_owner_name_only():
    out = R.find(Site(), {"project": "Nikunja 1", "road": "7", "plot": "33"})
    assert out["ok"] and out["owners"] == ["পরীক্ষা মালিক"] and out["sector"] == "নিকুঞ্জ ১"
    assert out["plots_on_road"] == ["1", "3", "31", "33", "35"], "the plots on the road show the numbering"
    assert set(out) == {"ok", "source", "project", "sector", "road", "plot", "owners", "plots_on_road", "found"}, "nothing else is returned"


@pytest.mark.parametrize("typed,label", [("Nikunja-1", N1), ("nikunja 1 R/A", N1), ("Nikunja-2", "নিকুঞ্জ-২ আবাসিক এলাকা"),
                                         ("Purbachal New Town", PB), ("Uttara 3rd phase", U3), ("Jhilmil", "ঝিলমিল আবাসিক প্রকল্প প্লট")])
def test_r02_project_names_as_people_type_them(typed, label):
    # the code's own table, compared in either spelling of য় (the site writes it as one character)
    assert R.same_text(label) in [R.same_text(x) for x in R.projects_for(typed)]


def test_r03_plain_uttara_finds_the_phase_from_the_sector():
    out = R.find(Site(), {"project": "Uttara", "sector": "15", "road": "3", "plot": "7"})
    assert out["project"] == U3 and out["owners"] == ["পরীক্ষা তৃতীয়"]
    assert R.find(Site(), {"project": "Uttara", "sector": "4", "road": "13", "plot": "22"})["project"] == U1


@pytest.mark.parametrize("road,label", [("7b", "৭বি"), ("7B", "৭বি"), ("7", "৭"), ("Lake Drive", "লেকড্রাইভ"), ("১৩", "১৩")])
def test_r04_road_names_with_letters(road, label):
    assert R.road_label(road) == label


def test_r05_a_plot_not_on_the_road_lists_the_plots_there():
    with pytest.raises(R.Stop) as e:
        R.find(Site(), {"project": "Nikunja 1", "road": "7", "plot": "34"})
    assert "no plot 34 on road 7" in str(e.value) and "33" in str(e.value)


def test_r06_a_sector_is_asked_for_when_there_are_several():
    with pytest.raises(R.Stop) as e:
        R.find(Site(), {"project": "Purbachal", "road": "201", "plot": "11"})
    assert "Which sector or block?" in str(e.value) and "01" in str(e.value)
    out = R.find(Site(), {"project": "Purbachal", "sector": "1", "road": "201", "plot": "11"})
    assert out["owners"] == ["পরীক্ষা পূর্বাচল"]


def test_r07_missing_road_or_plot_is_asked_for_and_nothing_is_opened():
    s = Site()
    with pytest.raises(R.Stop) as e:
        R.find(s, {"project": "Nikunja 1", "plot": "33"})
    assert "the road" in str(e.value) and s.opens == 0


def test_r08_an_unknown_area_says_which_areas_are_covered():
    with pytest.raises(R.Stop) as e:
        R.find(Site(), {"project": "Bashundhara", "road": "5", "plot": "12"})
    assert "isn't a RAJUK area" in str(e.value) and "Nikunja" in str(e.value)


def test_r09_no_record_is_said_plainly():
    out = R.find(Site(), {"project": "Nikunja 1", "road": "7", "plot": "35"})
    assert out["ok"] and not out["found"] and out["owners"] == []


@pytest.mark.parametrize("url,blocked", [
    ("https://epms.rajuk.gov.bd/search-plot-info", False),
    ("https://epms.rajuk.gov.bd/current-owner-details/abc/def", True),
    ("https://epms.rajuk.gov.bd/login", True),
    ("https://eservice.rajuk.gov.bd/apply", True),
    ("https://rajuk.gov.bd/", True),
    ("https://cdn.jsdelivr.net/npm/jquery.js", False),
])
def test_r10_the_details_page_sign_in_and_other_portals_are_blocked(url, blocked):
    assert R.blocked_url(url) is blocked


def test_r11_whole_program_prints_json_and_the_site_down_is_a_plain_error(capsys):
    R.main(["--project", "Nikunja 1", "--road", "7", "--plot", "33"], make_browser=lambda p: Site())
    out = json.loads(capsys.readouterr().out.strip().splitlines()[-1])
    assert out["owners"] == ["পরীক্ষা মালিক"]
    R.main(["--project", "Nikunja 1", "--road", "7", "--plot", "33"], make_browser=lambda p: Site(down=True))
    out = json.loads(capsys.readouterr().out.strip().splitlines()[-1])
    assert not out["ok"] and "try again later" in out["error"]
