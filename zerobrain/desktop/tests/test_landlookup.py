"""landlookup.py against a fake DLRMS whose lists are copied from the real site (28 Dec 2026): Dhaka division,
Narayanganj, Araihazar, RS, mouza 9 Panchrukhi, khatian 5."""
import pytest

import landlookup as L

DISTRICTS = ["টাঙ্গাইল", "শরীয়তপুর", "রাজবাড়ী", "নরসিংদী", "নারায়ণগঞ্জ", "মুন্সিগঞ্জ", "মানিকগঞ্জ", "মাদারীপুর", "কিশোরগঞ্জ",
             "গোপালগঞ্জ", "গাজীপুর", "ফরিদপুর", "ঢাকা"]
UPAZILAS = ["ফতুল্লা রাজস্ব সার্কেল", "সিদ্ধিরগঞ্জ রাজস্ব সার্কেল", "কাঁচপুর রাজস্ব সার্কেল", "পুর্বাচল রাজস্ব সার্কেল", "আড়াইহাজার",
            "সোনারগাঁ", "বন্দর", "নারায়নগঞ্জ সদর", "রূপগঞ্জ"]
SURVEYS = ["সি এস", "আর এস", "এস এ", "পেটি"]
MOUZAS = ["১ - চাইরগাও", "২ - সাতগাঁও", "৩ - উরিয়াম", "৮ - পাঁচগাও", "৯ - পাঁচরুখী", "১০ - বান্ডি", "৩২ - আড়াইহাজার", "১২৬ - কল্যানদি খাস"]


class FakeSite:
    def __init__(self, rows=None):
        self.chosen = {}
        self.typed = None
        self.rows = rows if rows is not None else ["৫ - বাংলাদেশ সরকার পক্ষে সড়ক ও জনপথ বিভাগ"]
        self.opened = False

    def open(self):
        self.opened = True

    def items(self, label):
        return {L.DISTRICT: DISTRICTS, L.UPAZILA: UPAZILAS, L.SURVEY: SURVEYS, L.MOUZA: MOUZAS}[label]

    def choose(self, label, text):
        self.chosen[label] = text

    def search_khatian(self, number):
        self.typed = number
        return self.rows


def test_a_khatian_is_found_by_english_names_and_the_jl_number():
    s = FakeSite()
    out = L.lookup(s, "Narayanganj", "Araihazar", "RS", "9", "5")
    assert s.chosen == {L.DIVISION: "ঢাকা", L.DISTRICT: "নারায়ণগঞ্জ", L.UPAZILA: "আড়াইহাজার", L.SURVEY: "আর এস", L.MOUZA: "৯ - পাঁচরুখী"}
    assert s.typed == "৫", "the site's box gets Bangla digits"
    assert out["found"] and out["first_owner"] == "বাংলাদেশ সরকার পক্ষে সড়ক ও জনপথ বিভাগ"
    assert out["government"] is True


def test_a_mouza_by_its_english_name():
    s = FakeSite()
    L.lookup(s, "narayanganj", "araihazar", "rs", "Panchrukhi", "5")
    assert s.chosen[L.MOUZA] == "৯ - পাঁচরুখী", "not 8 Panchgaon"


def test_an_unclear_mouza_stops_with_the_closest_names_and_nothing_is_searched():
    s = FakeSite()
    with pytest.raises(L.Stop) as e:
        L.lookup(s, "Narayanganj", "Araihazar", "RS", "Panch", "5")
    assert "JL number" in str(e.value) and s.typed is None


def test_a_khatian_the_site_does_not_list_is_not_found():
    out = L.lookup(FakeSite(rows=[]), "Narayanganj", "Araihazar", "RS", "9", "999")
    assert out["found"] is False and out["first_owner"] == ""


def test_a_private_owner_is_not_flagged_as_government():
    out = L.lookup(FakeSite(rows=["৫ - মোঃ আব্দুল করিম"]), "Narayanganj", "Araihazar", "RS", "9", "5")
    assert out["found"] and out["government"] is False


def test_unknown_district_and_survey_stop_before_the_site_opens():
    s = FakeSite()
    with pytest.raises(L.Stop):
        L.lookup(s, "Atlantis", "x", "RS", "1", "1")
    with pytest.raises(L.Stop):
        L.lookup(s, "Dhaka", "x", "XYZ", "1", "1")
    assert not s.opened


def test_spelling_helpers():
    assert L.jl_of("১২৬ - কল্যানদি খাস") == ("126", "কল্যানদি খাস")
    assert L.best(UPAZILAS, "Sonargaon") == "সোনারগাঁ"
    assert L.best(UPAZILAS, "Rupganj") == "রূপগঞ্জ"
    assert L.best(DISTRICTS, "Munshiganj") == "মুন্সিগঞ্জ"
    assert L.best(DISTRICTS, "Gazipur") == "গাজীপুর"
