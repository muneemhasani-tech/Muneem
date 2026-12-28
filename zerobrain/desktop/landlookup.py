"""Look up one khatian on DLRMS's free public search, the way a person would, and print the result as JSON.

ZeroBrain (the laptop daemon) runs this when he asks, one plot at a time:

    python3 landlookup.py --district Narayanganj --upazila Araihazar --survey RS --mouza 9 --khatian 5

It opens dlrms.land.gov.bd in its own headless browser (a separate profile, never his Chrome), picks the
division, district, upazila, survey and mouza in the site's own lists, types the khatian number in the site's
search box and reads the line the site shows: the khatian number and its first owner on record.

What it never does: sign in, double-click a khatian (that starts an application), add anything to the cart,
pay, or order a copy. Copies with dags, areas and shares cost Tk 120 and stay his to order.

Needs, once: python3 -m pip install playwright && python3 -m playwright install --with-deps chromium
"""
import argparse
import difflib
import json
import os
import re
import sys
import time
import unicodedata

SITE = "https://dlrms.land.gov.bd/"

# The site's own column names (Bangla), left to right.
DIVISION, DISTRICT, UPAZILA, SURVEY, MOUZA, KHATIANS = "বিভাগ", "জেলা", "উপজেলা/থানা", "খতিয়ানের ধরন", "মৌজা", "খতিয়ানের তালিকা"

# district (as people type it) -> its division, in the site's Bangla
DISTRICTS = {
    "dhaka": "ঢাকা", "gazipur": "ঢাকা", "narayanganj": "ঢাকা", "narsingdi": "ঢাকা", "munshiganj": "ঢাকা", "manikganj": "ঢাকা",
    "tangail": "ঢাকা", "kishoreganj": "ঢাকা", "faridpur": "ঢাকা", "gopalganj": "ঢাকা", "madaripur": "ঢাকা", "rajbari": "ঢাকা",
    "shariatpur": "ঢাকা",
    "chattogram": "চট্টগ্রাম", "chittagong": "চট্টগ্রাম", "coxsbazar": "চট্টগ্রাম", "cox's bazar": "চট্টগ্রাম", "feni": "চট্টগ্রাম",
    "noakhali": "চট্টগ্রাম", "lakshmipur": "চট্টগ্রাম", "cumilla": "চট্টগ্রাম", "comilla": "চট্টগ্রাম", "chandpur": "চট্টগ্রাম",
    "brahmanbaria": "চট্টগ্রাম", "rangamati": "চট্টগ্রাম", "khagrachhari": "চট্টগ্রাম", "bandarban": "চট্টগ্রাম",
    "khulna": "খুলনা", "bagerhat": "খুলনা", "satkhira": "খুলনা", "jessore": "খুলনা", "jashore": "খুলনা", "jhenaidah": "খুলনা",
    "magura": "খুলনা", "narail": "খুলনা", "kushtia": "খুলনা", "chuadanga": "খুলনা", "meherpur": "খুলনা",
    "rajshahi": "রাজশাহী", "bogura": "রাজশাহী", "bogra": "রাজশাহী", "pabna": "রাজশাহী", "sirajganj": "রাজশাহী", "natore": "রাজশাহী",
    "naogaon": "রাজশাহী", "chapainawabganj": "রাজশাহী", "joypurhat": "রাজশাহী",
    "rangpur": "রংপুর", "dinajpur": "রংপুর", "gaibandha": "রংপুর", "kurigram": "রংপুর", "lalmonirhat": "রংপুর", "nilphamari": "রংপুর",
    "panchagarh": "রংপুর", "thakurgaon": "রংপুর",
    "sylhet": "সিলেট", "moulvibazar": "সিলেট", "habiganj": "সিলেট", "sunamganj": "সিলেট",
    "barishal": "বরিশাল", "barisal": "বরিশাল", "bhola": "বরিশাল", "patuakhali": "বরিশাল", "pirojpur": "বরিশাল", "jhalokati": "বরিশাল",
    "barguna": "বরিশাল",
    "mymensingh": "ময়মনসিংহ", "jamalpur": "ময়মনসিংহ", "netrokona": "ময়মনসিংহ", "sherpur": "ময়মনসিংহ",
}

# survey types as people type them -> how the site writes them
SURVEYS = {"cs": "সি এস", "rs": "আর এস", "sa": "এস এ", "bs": "বি এস", "brs": "বি আর এস", "bds": "বিডিএস", "peti": "পেটি",
           "diara": "দিয়ারা", "city": "সিটি জরিপ"}

BN_DIGITS = str.maketrans("0123456789", "০১২৩৪৫৬৭৮৯")
EN_DIGITS = str.maketrans("০১২৩৪৫৬৭৮৯", "0123456789")

# A rough Bangla to Latin spelling, only to compare with what he types ("Araihazar" with "আড়াইহাজার").
_CONS = {"ক": "k", "খ": "kh", "গ": "g", "ঘ": "gh", "ঙ": "ng", "চ": "ch", "ছ": "chh", "জ": "j", "ঝ": "jh", "ঞ": "n",
         "ট": "t", "ঠ": "th", "ড": "d", "ঢ": "dh", "ণ": "n", "ত": "t", "থ": "th", "দ": "d", "ধ": "dh", "ন": "n",
         "প": "p", "ফ": "f", "ব": "b", "ভ": "bh", "ম": "m", "য": "j", "র": "r", "ল": "l", "শ": "sh", "ষ": "sh",
         "স": "s", "হ": "h", "ড়": "r", "ঢ়": "rh", "য়": "y", "ৎ": "t", "ং": "ng", "ঃ": "", "ঁ": "n"}
_VOW = {"অ": "o", "আ": "a", "ই": "i", "ঈ": "i", "উ": "u", "ঊ": "u", "ঋ": "ri", "এ": "e", "ঐ": "oi", "ও": "o", "ঔ": "ou",
        "া": "a", "ি": "i", "ী": "i", "ু": "u", "ূ": "u", "ৃ": "ri", "ে": "e", "ৈ": "oi", "ো": "o", "ৌ": "ou", "্": ""}


def romanize(bn: str) -> str:
    s = unicodedata.normalize("NFC", bn)
    # ড়, ঢ় and য় can arrive as a letter plus a dot (nukta)
    s = s.replace("ড\u09bc", "ড়").replace("ঢ\u09bc", "ঢ়").replace("য\u09bc", "য়")
    return "".join(_CONS.get(c, _VOW.get(c, c)) for c in s)


def squash(s: str) -> str:
    """Spelling that ignores what Bangla to English spellings disagree on: case, vowels a/o/e, z/j, w/v/b, doubles."""
    s = s.lower().translate(EN_DIGITS)
    s = re.sub(r"\(.*?\)", " ", s)
    s = re.sub(r"[^a-z0-9]", "", s)
    for a, b in (("ee", "i"), ("oo", "u"), ("ou", "o"), ("z", "j"), ("w", "b"), ("v", "b"), ("ph", "f"), ("q", "k"),
                 ("chh", "ch"), ("sh", "s"), ("th", "t"), ("dh", "d"), ("kh", "k"), ("gh", "g"), ("bh", "b"), ("y", "i")):
        s = s.replace(a, b)
    s = re.sub(r"[aoe]", "a", s)
    return re.sub(r"(.)\1+", r"\1", s)


def jl_of(item: str):
    """'৯ - পাঁচরুখী' -> ('9', 'পাঁচরুখী'); a line with no number -> (None, line)."""
    m = re.match(r"\s*([0-9০-৯]+)\s*-\s*(.+)", item)
    return (m.group(1).translate(EN_DIGITS).lstrip("0") or "0", m.group(2).strip()) if m else (None, item.strip())


def best(items, wanted: str, min_score: float = 0.72):
    """The site's list item that he meant: same JL number, the same Bangla, or the closest spelling. None if unsure."""
    w = wanted.strip()
    if not w:
        return None
    num = w.translate(EN_DIGITS)
    if num.isdigit():
        for it in items:
            if jl_of(it)[0] == (num.lstrip("0") or "0"):
                return it
    for it in items:
        name = jl_of(it)[1]
        if unicodedata.normalize("NFC", name) == unicodedata.normalize("NFC", w) or it.strip() == w:
            return it
    target = squash(w)
    scored = sorted(((difflib.SequenceMatcher(None, squash(romanize(jl_of(it)[1])), target).ratio(), it) for it in items), reverse=True)
    # a close second means he could mean either: ask, don't guess
    margin = 0.04 if scored and scored[0][0] >= 0.9 else 0.15
    if scored and scored[0][0] >= min_score and (len(scored) == 1 or scored[0][0] - scored[1][0] >= margin):
        return scored[0][1]
    return None


def is_government(owner: str) -> bool:
    return any(k in owner for k in ("সরকার", "খাস", "জেলা প্রশাসক", "পানি উন্নয়ন", "ইউনিয়ন পরিষদ", "সড়ক ও জনপথ", "বন বিভাগ"))


class Stop(Exception):
    """A step that can't go on: the message says which and what to do."""


def lookup(site, district: str, upazila: str, survey: str, mouza: str, khatian: str) -> dict:
    """The steps a person takes on the site. `site` is the real browser or a fake one in tests."""
    division = DISTRICTS.get(district.strip().lower().replace(" ", ""), DISTRICTS.get(district.strip().lower()))
    if not division:
        raise Stop(f"I don't know the district '{district}'. Use its English name, like Narayanganj.")
    survey_bn = SURVEYS.get(survey.strip().lower().replace(" ", ""))
    if not survey_bn:
        raise Stop(f"Survey '{survey}' is not one I know. Use CS, SA, RS, BS, BRS, BDS, Peti or Diara.")
    site.open()
    site.choose(DIVISION, division)

    picked = {}
    for col, wanted, what in ((DISTRICT, district, "district"), (UPAZILA, upazila, "upazila"), (SURVEY, survey_bn, "survey")):
        items = site.items(col)
        it = best(items, wanted) if col != SURVEY else next((x for x in items if x.strip() == survey_bn), None)
        if not it:
            shown = ", ".join(items[:12])
            raise Stop(f"The site has no {what} matching '{wanted}' here. It lists: {shown}")
        site.choose(col, it)
        picked[what] = it
    items = site.items(MOUZA)
    it = best(items, mouza)
    if not it:
        close = sorted(items, key=lambda x: -difflib.SequenceMatcher(None, squash(romanize(jl_of(x)[1])), squash(mouza)).ratio())[:5]
        raise Stop(f"I couldn't tell which mouza '{mouza}' is. Closest on the site: {', '.join(close)}. Send its JL number.")
    site.choose(MOUZA, it)
    picked["mouza"] = it

    rows = site.search_khatian(khatian.translate(BN_DIGITS))
    want = khatian.translate(EN_DIGITS).strip().lstrip("0")
    exact = [r for r in rows if (jl_of(r)[0] or "") == want]
    found = exact[0] if exact else None
    owner = jl_of(found)[1] if found else ""
    return {
        "ok": True,
        "found": bool(found),
        "district": picked["district"], "upazila": picked["upazila"], "survey": picked["survey"], "mouza": picked["mouza"],
        "khatian": want,
        "first_owner": owner,
        "government": bool(found) and is_government(owner),
        "other_rows": [r for r in rows if r != found][:5],
        "site": SITE,
    }


class Browser:
    """The real site, in its own headless Chromium profile. Only reads and the site's own search box."""

    def __init__(self, profile: str, shot: str = ""):
        from playwright.sync_api import sync_playwright  # imported here so the tests run without Playwright
        self._pw = sync_playwright().start()
        self.ctx = self._pw.chromium.launch_persistent_context(profile, headless=True, locale="bn-BD", viewport={"width": 1366, "height": 900})
        self.page = self.ctx.new_page()
        self.shot = shot

    def close(self):
        try:
            self.ctx.close()
        finally:
            self._pw.stop()

    def open(self):
        self.page.goto(SITE, wait_until="domcontentloaded", timeout=60000)
        self._column(DIVISION).locator("li").first.wait_for(timeout=30000)

    def _column(self, label):
        return self.page.locator(f"xpath=//*[normalize-space(text())='{label}']/parent::*").first

    def items(self, label, wait=20.0):
        col = self._column(label)
        end = time.time() + wait
        while time.time() < end:
            texts = [t.strip() for t in col.locator("li").all_inner_texts() if t.strip()]
            if texts:
                return texts
            time.sleep(0.4)
        return []

    def choose(self, label, text):
        # one click on the list item: the same as a person choosing it (never a double-click)
        self._column(label).locator("li").filter(has_text=text).first.click()
        time.sleep(0.6)

    def search_khatian(self, number):
        box = self.page.get_by_placeholder("খতিয়ান নং")
        box.fill(number)
        self.page.get_by_role("button", name="খুজুন").click()
        col = self._column(KHATIANS)
        end = time.time() + 25
        rows = []
        while time.time() < end:
            rows = [t.strip() for t in col.locator("li").all_inner_texts() if t.strip()]
            if rows:
                break
            time.sleep(0.5)
        if self.shot:
            try:
                self.page.locator(f"xpath=//*[normalize-space(text())='{KHATIANS}']/ancestor::*[4]").first.screenshot(path=self.shot)
            except Exception:
                pass
        return rows


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    for a in ("district", "upazila", "survey", "mouza", "khatian"):
        ap.add_argument(f"--{a}", required=True)
    ap.add_argument("--profile", default=os.path.expanduser("~/.zerobrain/land-browser"))
    ap.add_argument("--shot", default="")
    a = ap.parse_args(argv)
    try:
        b = Browser(a.profile, a.shot)
    except ImportError:
        print(json.dumps({"ok": False, "setup": True, "error": "Playwright is not installed on this laptop."}))
        return 0
    except Exception as e:  # browser missing or would not start
        print(json.dumps({"ok": False, "setup": True, "error": f"The lookup browser would not start: {str(e).splitlines()[0][:200]}"}))
        return 0
    try:
        out = lookup(b, a.district, a.upazila, a.survey, a.mouza, a.khatian)
        if a.shot and os.path.exists(a.shot):
            out["screenshot"] = a.shot
    except Stop as e:
        out = {"ok": False, "error": str(e)}
    except Exception as e:
        out = {"ok": False, "error": f"The site did not answer as expected ({type(e).__name__}). It may be slow or changed; try again later."}
    finally:
        b.close()
    print(json.dumps(out, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
