"""Several dag searches in a row on one page, against an offline copy of DLRMS's owner/dag form (29 Dec 2026).

Live tests 2, 9, 11 and 12 failed with a TimeoutError on every search that covered more than one dag. What the site
does, as measured on 29 Dec: "অধিকতর অনুসন্ধান" opens a form with a "মালিকের নামঃ" box and a "দাগ নংঃ" box, each with its
own "খুজুন" button. After a search the khatian list shows only the matches, the form closes, the "অধিকতর অনুসন্ধান"
button disappears, and a small ✕ under the list clears the filter. The full list then reloads, and a press on
"অধিকতর অনুসন্ধান" before it has finished is lost. The old code pressed "অধিকতর অনুসন্ধান" straight away and waited 30 s
for a button that was not there. No network: the page is set in place.
"""
import tempfile

import pytest

import landlookup as L

pytest.importorskip("playwright.sync_api")

ONE = lambda s: L.site_text(s)

# dag -> khatian rows, as DLRMS answered on 29 Dec for Boro Kathaldia (namjari)
DAGS = {"১৯০৬৩": ["১৯৩৪৫ - ক"], "১৯০৬৪": ["১১২২৩ - খ", "১৫৯৩৩ - গ"], "১৯০৬৫": ["১৭৬৭৪ - ঘ", "১৮৩৫৮ - ঙ"]}
FULL = [f"{n} - মালিক" for n in ("১০০০১", "১০০০২", "১০০০৩")]

PAGE = """<!doctype html><html><body>
<div id="col"><div class="tableHeading">{khatians}</div><ul id="list"></ul>
  <button id="clear" style="display:none"><svg viewBox="0 0 24 24"><path d="M19 6.41 17.59 5 12 10.59 6.41 5 5 6.41 10.59 12 5 17.59 6.41 19 12 13.41 17.59 19 19 17.59 13.41 12z"></path></svg></button>
</div>
<div id="stack"><button id="more" type="button">অধিকতর অনুসন্ধান</button></div>
<div id="form" style="display:none">
  <div><div><label for="owner">মালিকের নামঃ</label><input id="owner"></div><button class="go" data-k="owner">খুজুন</button></div>
  <div><div><label for="dag">দাগ নংঃ</label><input id="dag"></div><button class="go" data-k="dag">খুজুন</button></div>
</div>
<script>
const DAGS = {dags}; const FULL = {full}; const NOT_FOUND = {nf};
let loading = false; window.presses = 0; window.lost = 0;
function show(rows) {{ const ul = document.getElementById("list"); ul.innerHTML = "";
  rows.forEach(t => {{ const li = document.createElement("li"); li.textContent = t; ul.appendChild(li); }}); }}
show(FULL);
document.getElementById("more").onclick = () => {{ window.presses++;
  if (loading) {{ window.lost++; return; }}
  const f = document.getElementById("form"); f.style.display = f.style.display == "none" ? "block" : "none"; }};
document.querySelectorAll(".go").forEach(b => b.onclick = () => {{
  const v = document.getElementById(b.dataset.k).value.trim();
  setTimeout(() => {{ show(DAGS[v] || [NOT_FOUND]); document.getElementById("form").style.display = "none";
    document.getElementById("more").style.display = "none"; document.getElementById("clear").style.display = ""; }}, 300); }});
document.getElementById("clear").onclick = () => {{ loading = true; show([]);
  document.getElementById("clear").style.display = "none"; document.getElementById("more").style.display = "";
  setTimeout(() => {{ show(FULL); loading = false; }}, 1200); }};
</script></body></html>"""


class OfflineBrowser(L.Browser):
    def open(self):
        import json
        self.page.goto("about:blank")
        self.page.set_content(PAGE.format(khatians=ONE(L.KHATIANS), dags=json.dumps(DAGS, ensure_ascii=False),
                                          full=json.dumps(FULL, ensure_ascii=False),
                                          nf=json.dumps(L.site_text("খতিয়ান খুঁজে পাওয়া যায়নি"), ensure_ascii=False)))
        self._column(L.KHATIANS).locator("li").first.wait_for(timeout=10000)


@pytest.fixture()
def browser(monkeypatch):
    monkeypatch.setattr(L, "PAUSE_SECONDS", 0)
    try:
        b = OfflineBrowser(tempfile.mkdtemp(prefix="zb-land-dag-"))
    except Exception as e:  # no Chromium on this machine
        pytest.skip(f"Chromium not available: {type(e).__name__}")
    b.open()
    yield b
    b.close()


def test_one_dag_search(browser):
    assert browser.search_dag("১৯০৬৩") == DAGS["১৯০৬৩"]


def test_dag_searches_back_to_back_each_get_their_own_rows(browser):
    for dag in ("১৯০৬৩", "১৯০৬৪", "১৯০৬৫", "১৯০৬৪"):
        assert browser.search_dag(dag) == DAGS[dag], dag
    # the ✕ was used between searches, and no press was made while the list was still reloading
    assert browser.page.evaluate("window.lost") == 0


def test_owner_search_after_a_dag_search(browser):
    browser.search_dag("১৯০৬৪")
    browser.page.evaluate("DAGS['করিম'] = ['১২৩৪৫ - করিম']")
    assert browser.search_owner("করিম") == ["১২৩৪৫ - করিম"]


def test_a_search_that_finds_nothing_gives_no_rows_not_the_sites_message(browser):
    """29 Dec 2026: an owner search with no match left "খতিয়ান খুঁজে পাওয়া যায়নি" as the list's only line; /plotfind took
    it for a khatian, tried to open its preview and timed out (live test 9)."""
    assert browser.search_owner("কেউ নেই") == []
    assert browser.search_dag("১৯০৬৪") == DAGS["১৯০৬৪"]  # and the next search still works


def test_form_that_never_opens_stops_with_a_clear_message(browser):
    browser.page.evaluate("document.getElementById('more').onclick = () => {}")
    with pytest.raises(L.Stop):
        browser.search_dag("১৯০৬৩")


PREVIEW = """<!doctype html><html><body style="margin:0">
<div id="hdr" style="position:fixed;top:0;left:0;right:0;height:70px;background:#fff;z-index:10">header</div>
<div style="height:2000px">
<div id="col" style="margin-top:120px"><div class="tableHeading">{khatians}</div><ul><li>১৯৩৪৫ - ক</li></ul></div>
<div id="card" style="display:none">
  <div class="row">{extra}<div class="arrow" style="display:inline-block;margin-top:40px"><svg viewBox="0 0 24 24" width="24" height="24"><path d="m4 12 1.41 1.41L11 7.83V20h2V7.83l5.58 5.59L20 12l-8-8z"></path></svg></div></div>
  <div class="paper"><div class="box">
    <div>খতিয়ান নং - ১৯৩৪৫</div>
    <div><p>মৌজা</p><p>:</p><p>৭ - বড় কাঠালদিয়া</p></div>
    <div><p>দাগ নং</p><p>:</p><p>১৯০৬৩</p></div>
    <button>{cart}</button><button>{fix}</button>
  </div></div>
</div></div>
<script>
window.pressed = [];
document.querySelector("#col li").ondblclick = () => {{ document.getElementById("col").style.display = "none";
  document.getElementById("card").style.display = ""; window.scrollTo(0, 60); }};
document.querySelector(".arrow").onclick = () => {{ document.getElementById("card").style.display = "none";
  document.getElementById("col").style.display = ""; }};
document.querySelectorAll("button").forEach(b => b.onclick = () => window.pressed.push(b.textContent));
</script></body></html>"""


@pytest.mark.parametrize("extra", ["", '<a href="#" onclick="return false">হালসাবেক দেখুন</a>'], ids=["mutation", "survey"])
def test_preview_closes_when_the_back_arrow_sits_a_level_higher_under_the_header(browser, extra):
    """29 Dec 2026: the back arrow moved one level up and sits under the sticky header; the old code found nothing.
    In the survey view its row also holds a "হালসাবেক দেখুন" link."""
    browser.page.set_content(PREVIEW.format(khatians=ONE(L.KHATIANS), cart=L.NEVER_PRESS[0], fix=L.NEVER_PRESS[1], extra=extra))
    fields = browser.preview("১৯৩৪৫")
    assert fields["খতিয়ান নং"] == "১৯৩৪৫" and fields["দাগ নং"] == "১৯০৬৩"
    assert browser.page.locator("#col").is_visible()          # back on the khatian list
    assert browser.page.evaluate("window.pressed") == []      # the cart and correction buttons were never pressed
