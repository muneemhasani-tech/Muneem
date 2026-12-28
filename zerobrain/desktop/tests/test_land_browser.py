"""landlookup.Browser, the part that drives the real page, against an offline copy of DLRMS's layout (29 Dec 2026).

The copy is spelled the way DLRMS spells it: য় ড় ঢ় as one character (U+09DF, U+09DC, U+09DD), while landlookup.py
writes them as the letter plus a dot. On 29 Dec the live test failed on exactly that: the survey/mutation switch, the
survey-type column and the khatian list were never found. The copy also has the statistics card lower down that
carries the same words as the mutation switch and does nothing when clicked. No network: the page is set in place.
"""
import os
import tempfile

import pytest

import landlookup as L

pytest.importorskip("playwright.sync_api")

ONE = lambda s: L.site_text(s)  # the site's spelling

PAGE = """<!doctype html><html><body>
<div class="cards">
  <div class="card"><p class="khatian-search" data-mode="survey">{survey_tab}</p></div>
  <div class="card"><p class="khatian-search" data-mode="mutation">{mutation_tab}</p></div>
</div>
<p id="title">{survey_title}</p>
<div id="table"></div>
<div class="stats"><div class="stat"><div>২,১৫,২০,৪৬৯</div><p class="DocumentaryCard-text">{stat_label}</p></div></div>
<script>
const T = {titles};
const COLS = {cols};
const DATA = {data};
let mode = "survey";
function col(label, items, onpick) {{
  const box = document.createElement("div");
  const head = document.createElement("div"); head.className = "tableHeading"; head.textContent = label; box.appendChild(head);
  const ul = document.createElement("ul"); box.appendChild(ul);
  (items || []).forEach(t => {{ const li = document.createElement("li"); li.textContent = t;
    li.onclick = () => onpick && onpick(t); ul.appendChild(li); }});
  return box;
}}
let picked = [];
function draw() {{
  const table = document.getElementById("table"); table.innerHTML = "";
  const cols = COLS[mode];
  cols.forEach((label, i) => {{
    const items = i == 0 ? DATA.division : (picked.length >= i ? DATA[cols[i]] : []);
    table.appendChild(col(label, items, t => {{ picked = picked.slice(0, i); picked.push(t); draw(); }}));
  }});
}}
document.querySelectorAll(".khatian-search").forEach(p => p.onclick = () => {{
  mode = p.dataset.mode; picked = []; document.getElementById("title").textContent = T[mode]; draw(); }});
draw();
</script></body></html>"""


def build():
    import json
    survey_cols = [ONE(L.DIVISION), ONE(L.DISTRICT), ONE(L.UPAZILA), ONE(L.SURVEY), ONE(L.MOUZA), ONE(L.KHATIANS)]
    mutation_cols = [c for c in survey_cols if c != ONE(L.SURVEY)]
    data = {"division": ["ময়মনসিংহ", "ঢাকা"], ONE(L.DISTRICT): ["মানিকগঞ্জ", "ঢাকা"],
            ONE(L.UPAZILA): ["মিরপুর রাজস্ব সার্কেল", "গুলশান রাজস্ব সার্কেল"],
            ONE(L.SURVEY): ["বি আর এস", "আর এস", "এস এ", "সি এস", ONE("দিয়ারা")],
            ONE(L.MOUZA): [ONE("৬ - ডুমনী"), ONE("৭ - বড় কাঠালদিয়া"), ONE("১৫ - ভাটারা")], ONE(L.KHATIANS): []}
    return PAGE.format(
        survey_tab=ONE(L.TABS["survey"]), mutation_tab=ONE(L.TABS["mutation"]),
        survey_title=ONE(L.TABS["survey"] + "ের তথ্য"),
        stat_label=L.same_text(L.TABS["mutation"]),  # the decoy card, in the other spelling, as on the site
        titles=json.dumps({m: ONE(L.TABS[m] + "ের তথ্য") for m in L.TABS}, ensure_ascii=False),
        cols=json.dumps({"survey": survey_cols, "mutation": mutation_cols}, ensure_ascii=False),
        data=json.dumps(data, ensure_ascii=False))


class OfflineBrowser(L.Browser):
    def open(self):
        self.page.goto("about:blank")  # a fresh page each time, so the copy's script starts clean
        self.page.set_content(build())
        self._column(L.DIVISION).locator("li").first.wait_for(timeout=10000)


@pytest.fixture(scope="module")
def browser():
    try:
        b = OfflineBrowser(tempfile.mkdtemp(prefix="zb-land-test-"))
    except Exception as e:  # no Chromium on this machine
        pytest.skip(f"Chromium not available: {type(e).__name__}")
    yield b
    b.close()


def test_the_page_copy_really_uses_the_one_character_spelling():
    page = build()
    assert "\u09df" in page and "\u09af\u09bc" in page  # site labels one way, the decoy card the other


def test_mutation_switch_is_found_and_the_mouza_list_loads(browser):
    picked = L.place(browser, "Dhaka", "Gulshan", "", "Boro Kathaldia", record="mutation", tries=1)
    assert picked["record"] == "mutation"
    assert L.same_text(picked["mouza"]) == L.same_text("৭ - বড় কাঠালদিয়া")
    assert browser.page.get_by_text(L.either(L.TABS["mutation"] + "ের তথ্য")).count() == 1


def test_survey_type_column_is_found_in_the_site_spelling(browser):
    picked = L.place(browser, "Dhaka", "Gulshan", "RS", "Dumni", record="survey", tries=1)
    assert picked["survey"] == "আর এস" and L.same_text(picked["mouza"]) == L.same_text("৬ - ডুমনী")


def test_diara_survey_matches_in_either_spelling(browser):
    picked = L.place(browser, "Dhaka", "Gulshan", "diara", "Vatara", record="survey", tries=1)
    assert L.same_text(picked["survey"]) == L.same_text("দিয়ারা")


def test_a_switch_that_never_changes_the_title_stops_instead_of_carrying_on(browser):
    browser.open()
    with pytest.raises(L.Stop):
        browser.tab("নেই এমন খতিয়ান")


def test_either_and_same_text():
    assert L.same_text("\u09df") == L.same_text("\u09af\u09bc")
    assert L.either("খতিয়ান").match(ONE("খতিয়ান")) and L.either("খতিয়ান").match(L.same_text("খতিয়ান"))
    assert L.either("বড়").match("\u09ac\u09dc") and not L.either("বড").match("\u09ac\u09dc")


def test_cart_button_check_holds_in_the_site_spelling():
    # the preview's safety check reads the row's text; DLRMS writes ঝুড়িতে with one-character ড়
    row = "১১২২৩ - নেপচুন " + ONE(L.NEVER_PRESS[0])
    assert any(L.same_text(w) in L.same_text(row) for w in L.NEVER_PRESS)
