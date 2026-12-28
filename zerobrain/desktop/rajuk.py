"""Look up who RAJUK lists as the owner of one plot, on RAJUK's free ownership search, and print it as JSON.

For RAJUK areas (Nikunja, Uttara, Purbachal, Jhilmil, Gulshan, Banani, Baridhara and the rest of the list on the
site) the owner is RAJUK's lessee, so this comes before DLRMS:

    python3 rajuk.py --project "Nikunja 1" --road 7 --plot 33
    python3 rajuk.py --project Uttara --sector 4 --road 13 --plot 22

It opens epms.rajuk.gov.bd/search-plot-info ("মালিকানা তথ্য অনুসন্ধান") in its own headless browser, picks the
type (plot), the project, the sector or block, the road and the plot in the site's own menus, presses search and
reads the one result row. It returns the owner's name only, and the plot numbers the site lists on that road (which
shows the numbering on each side). It never opens the row's details page ("বিস্তারিত"), which shows the owner's
parents, ID number and home address: those are never read, passed on or saved. No sign-in, no forms beyond the
search menus, no applications, nothing paid.

Needs, once: python3 -m pip install playwright && python3 -m playwright install --with-deps chromium
"""
import argparse
import json
import os
import re
import sys
import time
import unicodedata

SITE = "https://epms.rajuk.gov.bd/search-plot-info"
HOST = "epms.rajuk.gov.bd"
TYPE, PROJECT, SECTOR, ROAD, PLOT = 0, 1, 2, 3, 4  # the five menus, left to right
PLOT_TYPE = "প্লট"
SEARCH = "অনুসন্ধান করুন"
PAUSE_SECONDS = 1.0
BN = str.maketrans("0123456789", "০১২৩৪৫৬৭৮৯")
EN = str.maketrans("০১২৩৪৫৬৭৮৯", "0123456789")

# What people type, and the project names on the site's menu (28 Dec 2026). "Uttara" alone tries each phase.
PROJECTS = [
    (("nikunja 1", "nikunja-1", "nikunja1", "nikunja one"), ["নিকুঞ্জ-১ আবাসিক এলাকা"]),
    (("nikunja 2", "nikunja-2", "nikunja2", "nikunja two"), ["নিকুঞ্জ-২ আবাসিক এলাকা"]),
    (("uttara 1st phase", "uttara phase 1", "uttara 1st", "uttara first phase"), ["উত্তরা আবাসিক মডেল টাউন (১ম পর্যায়)"]),
    (("uttara 2nd phase", "uttara phase 2", "uttara 2nd", "uttara second phase"), ["উত্তরা আবাসিক মডেল টাউন (২য় পর্যায়)"]),
    (("uttara 3rd phase", "uttara phase 3", "uttara 3rd", "uttara third phase"), ["উত্তরা আবাসিক মডেল টাউন (৩য় পর্যায়)"]),
    (("uttara",), ["উত্তরা আবাসিক মডেল টাউন (১ম পর্যায়)", "উত্তরা আবাসিক মডেল টাউন (২য় পর্যায়)", "উত্তরা আবাসিক মডেল টাউন (৩য় পর্যায়)"]),
    (("purbachal",), ["পূর্বাচল নতুন শহর প্রকল্প"]),
    (("jhilmil",), ["ঝিলমিল আবাসিক প্রকল্প প্লট"]),
    (("gulshan",), ["গুলশান আবাসিক এলাকা"]),
    (("banani",), ["বনানী আবাসিক এলাকা"]),
    (("baridhara",), ["বারিধারা আবাসিক এলাকা"]),
    (("badda",), ["বাড্ডা আবাসিক এলাকা"]),
    (("tongi",), ["টঙ্গী আবাসিক এলাকা"]),
    (("gendaria",), ["গেন্ডারিয়া আবাসিক এলাকা"]),
    (("nam village", "nam villa"), ["ন্যাম ভিলেজ এবং ন্যাম ভিলা"]),
    (("shyampur", "kadamtali"), ["শ্যামপুর কদমতলী শিল্প এলাকা"]),
    (("jurain",), ["জুরাইন"]),
    (("postogola",), ["পোস্তগোলা"]),
]
# road suffix letters as the site writes them ("৭বি" is 7B)
LETTERS = {"a": "এ", "b": "বি", "c": "সি", "d": "ডি", "e": "ই", "f": "এফ"}
ROAD_WORDS = {"lake drive": "লেকড্রাইভ", "lakedrive": "লেকড্রাইভ", "ld": "এলডি"}


class Stop(Exception):
    """A step that can't go on: the message says which and what to send."""


def blocked_url(url: str) -> bool:
    """Only the search page and its own scripts and data. Never the owner details page, sign-in or applications."""
    u = url.lower().split("?")[0]
    host = re.sub(r"^https?://", "", u).split("/")[0]
    if host != HOST and (host == "rajuk.gov.bd" or host.endswith(".rajuk.gov.bd")):
        return True  # other RAJUK portals (applications, payments, sign-in) are never needed
    return any(w in u for w in ("current-owner-details", "login", "signin", "sign-in", "register", "apply", "payment", "otp"))


def projects_for(name: str):
    n = re.sub(r"\s+", " ", (name or "").lower().replace("-", " ").replace("_", " ")).strip()
    n = re.sub(r"\b(r/?a|residential area|model town|new town|town|project|area)\b", "", n).strip()
    n = re.sub(r"\s+", " ", n)
    for words, labels in PROJECTS:
        if any(n == w.replace("-", " ") or n.startswith(w.replace("-", " ") + " ") for w in words):
            return labels
    return []


def bangla(x: str) -> str:
    return str(x).strip().translate(BN)


def road_label(road: str) -> str:
    r = road.strip().lower()
    if r in ROAD_WORDS:
        return ROAD_WORDS[r]
    m = re.fullmatch(r"([0-9০-৯]+)\s*([a-z]?)", r)
    if not m:
        return road.strip()
    return bangla(m.group(1)) + LETTERS.get(m.group(2), m.group(2))


def digits(label: str) -> str:
    return "".join(re.findall(r"[0-9]+", label.translate(EN)))


def same_text(s: str) -> str:
    """One spelling for comparing with the site's menus: য় ড় ঢ় can be one character or the letter plus a dot."""
    s = unicodedata.normalize("NFC", s or "")
    for one, two in (("\u09df", "\u09af\u09bc"), ("\u09dc", "\u09a1\u09bc"), ("\u09dd", "\u09a2\u09bc")):
        s = s.replace(one, two)
    return s.strip()


def pick(options, wanted, what, typed):
    """The menu item that is exactly what he sent, or a stop that lists what the menu has."""
    skip = {same_text(x) for x in ("সেক্টর/ব্লক", "রাস্তা", "প্লট", "প্রকল্প", "প্রকল্প নির্বাচন", "প্রজেক্টের ধরণ")}
    real = [o for o in options if o.strip() and same_text(o) not in skip]
    for o in real:
        if same_text(o) == same_text(wanted):
            return o
    raise Stop(f"RAJUK's list has no {what} {typed}. On the site: {', '.join(x.strip().translate(EN) for x in real[:40])}.")


def find(site, ask):
    project = ask.get("project", "")
    labels = projects_for(project)
    if not labels:
        raise Stop(f"'{project}' isn't a RAJUK area I know. RAJUK's search covers Nikunja 1 and 2, Uttara, Purbachal, "
                   "Jhilmil, Gulshan, Banani, Baridhara, Badda, Tongi, Gendaria, NAM Village, Shyampur, Jurain and Postogola.")
    road, plot = str(ask.get("road") or "").strip(), str(ask.get("plot") or "").strip()
    need = [x for x, v in (("the road (road 7)", road), ("the plot number (plot 33)", plot)) if not v]
    if need:
        raise Stop("For RAJUK's free owner search I still need: " + "; ".join(need) + ".")
    sector = str(ask.get("sector") or "").strip()
    last = None
    for label in labels:
        site.open()
        site.choose(TYPE, PLOT_TYPE)
        chosen = pick(site.options(PROJECT), label, "project", project)  # the menu's own words
        site.choose(PROJECT, chosen)
        sectors = [o for o in site.options(SECTOR) if o.strip() and o.strip() != "সেক্টর/ব্লক"]
        if sector:
            hit = [o for o in sectors if digits(sector) and digits(o) and int(digits(o)) == int(digits(sector))] or [o for o in sectors if same_text(o) == same_text(sector)]
        else:
            hit = sectors if len(sectors) == 1 else []
        if not hit:
            last = Stop(f"Which sector or block? {label.translate(EN)} has: {', '.join(s.strip().translate(EN) for s in sectors[:40])}."
                        if not sector else f"RAJUK's list has no sector {sector} in {label.translate(EN)}.")
            continue
        site.choose(SECTOR, hit[0])
        site.choose(ROAD, pick(site.options(ROAD), road_label(road), "road", road))
        plots = [o.strip() for o in site.options(PLOT) if o.strip() and o.strip() != "প্লট"]
        site.choose(PLOT, pick(site.options(PLOT), bangla(plot), "plot", f"{plot} on road {road}"))
        time.sleep(PAUSE_SECONDS)
        rows = site.search()
        owners = [r[4].strip() for r in rows if len(r) >= 5 and r[4].strip()]
        return {"ok": True, "source": "RAJUK ownership search (epms.rajuk.gov.bd)", "project": chosen.strip(), "sector": hit[0].strip(),
                "road": road_label(road), "plot": bangla(plot), "owners": owners[:3],
                "plots_on_road": [p.translate(EN) for p in plots], "found": bool(owners)}
    raise last or Stop("RAJUK's search did not answer as expected.")


class Browser:
    """The real site, in its own headless Chromium profile. Only its five search menus and the search button."""

    def __init__(self, profile: str):
        from playwright.sync_api import sync_playwright
        self._pw = sync_playwright().start()
        self.ctx = self._pw.chromium.launch_persistent_context(profile, headless=True, locale="bn-BD", viewport={"width": 1300, "height": 900})
        self.ctx.route("**/*", lambda route: route.abort() if blocked_url(route.request.url) else route.continue_())
        self.page = self.ctx.new_page()

    def close(self):
        try:
            self.ctx.close()
        finally:
            self._pw.stop()

    def open(self):
        self.page.goto(SITE, wait_until="domcontentloaded", timeout=60000)
        self.page.locator("select").nth(PLOT).wait_for(timeout=30000)

    def options(self, i, wait=15.0):
        sel = self.page.locator("select").nth(i)
        end = time.time() + wait
        texts = []
        while time.time() < end:
            texts = [t.strip() for t in sel.locator("option").all_inner_texts()]
            if len([t for t in texts if t]) > 1:
                break
            time.sleep(0.4)
        return texts

    def choose(self, i, label):
        self.page.locator("select").nth(i).select_option(label=label)
        time.sleep(0.8)

    def search(self):
        self.page.get_by_role("button", name=SEARCH).first.click()
        self.page.locator("table tbody tr").first.wait_for(timeout=20000)
        rows = []
        for tr in self.page.locator("table tbody tr").all()[:5]:
            rows.append([c.strip() for c in tr.locator("td").all_inner_texts()])
        return [r for r in rows if len(r) >= 5]


def main(argv=None, make_browser=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    for a in ("project", "sector", "road", "plot"):
        ap.add_argument(f"--{a}", default="")
    ap.add_argument("--profile", default=os.path.expanduser("~/.zerobrain/rajuk-browser"))
    a = ap.parse_args(argv)
    ask = {"project": a.project, "sector": a.sector, "road": a.road, "plot": a.plot}
    try:
        site = (make_browser or Browser)(a.profile)
    except ImportError:
        print(json.dumps({"ok": False, "setup": True, "error": "Playwright is not installed on this laptop."}))
        return 0
    except Exception as e:
        print(json.dumps({"ok": False, "setup": True, "error": f"The lookup browser would not start: {str(e).splitlines()[0][:200]}"}))
        return 0
    try:
        out = find(site, ask)
    except Stop as e:
        out = {"ok": False, "error": str(e)}
    except Exception as e:
        out = {"ok": False, "error": f"RAJUK's site did not answer as expected ({type(e).__name__}). It may be slow or changed; try again later."}
    finally:
        site.close()
    print(json.dumps(out, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
