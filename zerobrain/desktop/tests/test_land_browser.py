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
const KH = {kh};
const MORE = {more};
const FULL = {full};
const BY_DAG = {by_dag};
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
// The khatian list, as on the site: a khatian box, and "অধিকতর অনুসন্ধান", which opens the owner/dag form inside
// the list. After a result that button reads "অধিকতর অনুসন্ধান রিসেট"; pressing it reloads the full list and the
// plain button comes back. Answers come a little late, like the site's.
function rows(ul, items) {{ ul.innerHTML = ""; items.forEach(t => {{ const li = document.createElement("li"); li.textContent = t; ul.appendChild(li); }}); }}
function khatianCol(label, ready) {{
  const box = document.createElement("div");
  const head = document.createElement("div"); head.textContent = label; box.appendChild(head);
  const search = document.createElement("div");
  search.innerHTML = '<input placeholder="খতিয়ান নং"><button>খুজুন</button>'; box.appendChild(search);
  const more = document.createElement("button"); more.textContent = MORE; box.appendChild(more);
  const ul = document.createElement("ul"); box.appendChild(ul);
  if (ready) rows(ul, FULL);
  more.onclick = () => {{
    if (more.dataset.result) {{
      delete more.dataset.result; more.style.display = "none"; ul.innerHTML = "";
      setTimeout(() => {{ rows(ul, FULL); more.textContent = MORE; more.style.display = ""; }}, 400);
      return;
    }}
    ul.innerHTML = '<div class="form"><div class="f">মালিকের নামঃ <input aria-label="মালিকের নামঃ"></div>' +
      '<div class="f">দাগ নংঃ <input aria-label="দাগ নংঃ"></div><button>খুজুন</button></div>';
    ul.querySelector(".form button").onclick = () => {{
      const dag = ul.querySelectorAll("input")[1].value.trim();
      ul.innerHTML = ""; more.style.display = "none";
      setTimeout(() => {{ rows(ul, BY_DAG[dag] || []); more.textContent = MORE + " রিসেট"; more.dataset.result = "1"; more.style.display = ""; }}, 500);
    }};
  }};
  return box;
}}
function draw() {{
  const table = document.getElementById("table"); table.innerHTML = "";
  const cols = COLS[mode];
  cols.forEach((label, i) => {{
    if (label === KH) {{ table.appendChild(khatianCol(label, picked.length >= i)); return; }}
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
        data=json.dumps(data, ensure_ascii=False), kh=json.dumps(ONE(L.KHATIANS), ensure_ascii=False),
        more=json.dumps(L.MORE, ensure_ascii=False), full=json.dumps(FULL, ensure_ascii=False),
        by_dag=json.dumps(BY_DAG, ensure_ascii=False))


# Made-up rows (never real names): the full list, and what a dag search answers for three dags side by side.
FULL = ["১০০০১ - করিম উদ্দিন", "১০০০২ - রহিমা খাতুন", "১০০০৩ - নমুনা ডেভেলপমেন্ট লিমিটেড"]
BY_DAG = {"১৯০৬৩": ["১১১১১ - নমুনা হাউজিং লিমিটেড"], "১৯০৬৪": ["২২২২২ - নমুনা হাউজিং লিমিটেড", "২২২২৩ - সালমা বেগম"],
          "১৯০৬৫": ["৩৩৩৩৩ - আবুল হোসেন"]}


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


def test_a_search_over_three_dags_reads_each_dag_and_never_the_full_list(browser):
    """Live tests 2, 9, 11 and 12 on 29 Dec: the second search waited for the plain button, which after a result
    reads "অধিকতর অনুসন্ধান রিসেট", and timed out."""
    out = L.by_dag(browser, "Dhaka", "Gulshan", "", "Boro Kathaldia", "19064", record="mutation", around=1, tries=1)
    got = {d["dag"]: [k["khatian"] for k in d["khatians"]] for d in out["dags"]}
    assert got == {"19063": ["11111"], "19064": ["22222", "22223"], "19065": ["33333"]}


def test_an_owner_search_after_a_dag_search_opens_the_form_again(browser):
    L.place(browser, "Dhaka", "Gulshan", "", "Boro Kathaldia", record="mutation", tries=1)
    assert browser.search_dag("১৯০৬৫") == ["৩৩৩৩৩ - আবুল হোসেন"]
    assert browser.search_owner("নমুনা") == []  # the copy answers nothing for owners; what counts is no timeout
