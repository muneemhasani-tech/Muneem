"""Look up one khatian on DLRMS's free public search, the way a person would, and print the result as JSON.

ZeroBrain (the laptop daemon) runs this when he asks, one plot at a time:

    python3 landlookup.py --district Narayanganj --upazila Araihazar --survey RS --mouza 9 --khatian 5
    python3 landlookup.py --district Dhaka --upazila Gulshan --record mutation --mouza "Boro Kathaldia" --dag 19064

It opens dlrms.land.gov.bd in its own headless browser (a separate profile, never his Chrome), picks the
division, district, upazila, survey and mouza in the site's own lists, types the khatian number in the site's
search box and reads the line the site shows: the khatian number and its first owner on record.

It can also search by dag number (the site's own "advanced search"), on the survey records or the mutation
(namjari) records, and open the site's free preview of a khatian (a double-click shows the khatian, its first
owner, its first dag and, on survey records, its area).

What it never does: sign in, press "add to cart" (ঝুড়িতে রাখুন) or "needs correction" (সংশোধন প্রয়োজন), pay, or
order a copy. Copies with every dag, area and share cost Tk 120 and stay his to order.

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
# The two tabs: survey records (CS, SA, RS, BS...) and mutation records (namjari, today's owners after a sale)
TABS = {"survey": "সার্ভে খতিয়ান", "mutation": "নামজারি খতিয়ান"}
# Buttons on the free preview that this program must never press
# The owner/dag form's button. It can carry extra words ("অধিকতর অনুসন্ধান রিসেট"), so match the start.
MORE_SEARCH = re.compile(r"^\s*অধিকতর অনুসন্ধান")
# The ✕ icon (Material "Close") on the button that clears a filtered khatian list.
CLEAR_ICON = "M19 6.41 17.59 5 12 10.59"
# The preview's back arrow icon (Material "ArrowUpward" path, which the site turns to point left).
BACK_ICON = "m4 12 1.41 1.41L11 7.83"
NEVER_PRESS = ("ঝুড়িতে রাখুন", "সংশোধন প্রয়োজন")
# Dhaka's upazila list names revenue circles ("গুলশান রাজস্ব সার্কেল"); people type just "Gulshan"
CIRCLE = ("রাজস্ব সার্কেল", "সার্কেল")
# Private townships people name instead of an upazila: the district and revenue circle they sit in.
# The mouza still comes from the deed: a township spans several mouzas.
TOWNSHIPS = {"unitedcity": ("Dhaka", "Gulshan"), "bashundhara": ("Dhaka", "Gulshan"), "bashundhararesidentialarea": ("Dhaka", "Gulshan"),
             "purbachal": ("Narayanganj", "Purbachal")}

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

# Bangla য়, ড় and ঢ় each have two spellings that look the same but don't match as text: one character
# (U+09DF, U+09DC, U+09DD), which is what DLRMS writes, or the letter plus a dot (U+09BC), which is what this file
# and NFC write. Every comparison with the site's own text goes through same_text() or either().
_SPELLINGS = {"\u09df": "\u09af\u09bc", "\u09dc": "\u09a1\u09bc", "\u09dd": "\u09a2\u09bc"}


def same_text(s: str) -> str:
    """One spelling for comparing: NFC, with য় ড় ঢ় written as the letter plus a dot."""
    s = unicodedata.normalize("NFC", s or "")
    for one, two in _SPELLINGS.items():
        s = s.replace(one, two)
    return s


# What DLRMS puts in the khatian list when a search finds nothing ("খতিয়ান খুঁজে পাওয়া যায়নি", seen 29 Dec 2026).
NOT_FOUND = same_text("খুঁজে পাওয়া যায়নি")


def site_text(s: str) -> str:
    """The same words in DLRMS's spelling: য় ড় ঢ় as one character."""
    s = same_text(s)
    for one, two in _SPELLINGS.items():
        s = s.replace(two, one)
    return s


def either(s: str, whole: bool = True):
    """A pattern that finds s in either spelling (whole=True: the text is exactly s, spaces aside)."""
    t, out, i = same_text(s), "", 0
    back = {two: one for one, two in _SPELLINGS.items()}
    while i < len(t):
        if t[i:i + 2] in back:
            out += f"(?:{re.escape(back[t[i:i + 2]])}|{re.escape(t[i:i + 2])})"
            i += 2
        else:
            out += re.escape(t[i])
            i += 1
    return re.compile(rf"^\s*{out}\s*$" if whole else out)

# A rough Bangla to Latin spelling, only to compare with what he types ("Araihazar" with "আড়াইহাজার").
_CONS = {"ক": "k", "খ": "kh", "গ": "g", "ঘ": "gh", "ঙ": "ng", "চ": "ch", "ছ": "chh", "জ": "j", "ঝ": "jh", "ঞ": "n",
         "ট": "t", "ঠ": "th", "ড": "d", "ঢ": "dh", "ণ": "n", "ত": "t", "থ": "th", "দ": "d", "ধ": "dh", "ন": "n",
         "প": "p", "ফ": "f", "ব": "b", "ভ": "bh", "ম": "m", "য": "j", "র": "r", "ল": "l", "শ": "sh", "ষ": "sh",
         "স": "s", "হ": "h", "\u09dc": "r", "\u09dd": "rh", "\u09df": "y", "ৎ": "t", "ং": "ng", "ঃ": "", "ঁ": "n"}
_VOW = {"অ": "o", "আ": "a", "ই": "i", "ঈ": "i", "উ": "u", "ঊ": "u", "ঋ": "ri", "এ": "e", "ঐ": "oi", "ও": "o", "ঔ": "ou",
        "া": "a", "ি": "i", "ী": "i", "ু": "u", "ূ": "u", "ৃ": "ri", "ে": "e", "ৈ": "oi", "ো": "o", "ৌ": "ou", "্": ""}


_NUKTA = {"ড\u09bc": "\u09dc", "ঢ\u09bc": "\u09dd", "য\u09bc": "\u09df"}
_SIGNS = set("ািীুূৃেৈোৌ্\u09bc")


def romanize(bn: str, inherent: bool = False) -> str:
    """Bangla to rough Latin. With inherent=True a consonant followed by another consonant gets the spoken 'o'
    ("বড়" -> "bor"), because people spell "Boro Kathaldia" with vowels the script leaves out."""
    s = unicodedata.normalize("NFC", bn)
    # ড়, ঢ় and য় come as a letter plus a dot (nukta) after NFC; join them back into one letter
    for a, b in _NUKTA.items():
        s = s.replace(a, b)
    out = []
    for i, c in enumerate(s):
        out.append(_CONS.get(c, _VOW.get(c, c)))
        if inherent and c in _CONS and c not in "ংঃঁৎ" and i + 1 < len(s) and s[i + 1] in _CONS and s[i + 1] not in "ংঃঁ":
            out.append("o")
    return "".join(out)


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


def split_row(item: str):
    """A list line into (number, name): '৯ - পাঁচরুখী' -> ('9', 'পাঁচরুখী'), and a mutation khatian
    '২০২৫-১০০০০১ - মোঃ সাফায়েত হোসেন' -> ('2025-100001', 'মোঃ সাফায়েত হোসেন'). No number -> (None, line)."""
    m = re.match(r"\s*([0-9০-৯]+(?:[-/][0-9০-৯]+)?)\s+-\s+(.+)", item) or re.match(r"\s*([0-9০-৯]+)\s*-\s*(.+)", item)
    if not m:
        return (None, item.strip())
    num = "-".join((p.lstrip("0") or "0") for p in re.split(r"[-/]", m.group(1).translate(EN_DIGITS)))
    return (num, m.group(2).strip())


jl_of = split_row  # the older name


def number_of(text: str) -> str:
    """What he typed as a number, in the site's own form: '019064' -> '19064', '২০২৫-১০০০০১' -> '2025-100001'."""
    t = text.strip().translate(EN_DIGITS).replace("/", "-")
    if not t or t.startswith("-") or t.endswith("-") or "--" in t:
        return t  # left as typed, so the digit check refuses it
    return "-".join((p.lstrip("0") or "0") for p in t.split("-") if p != "")


def bare(name: str) -> str:
    """A list name without the revenue-circle words, so 'গুলশান রাজস্ব সার্কেল' compares as 'গুলশান'."""
    n = unicodedata.normalize("NFC", name).strip()
    for w in CIRCLE:
        n = n.replace(unicodedata.normalize("NFC", w), "").strip()
    return n


# English words for the Bangla ones in place names ("Keraniganj South" = "কেরানীগঞ্জ দক্ষিন")
_DIRECTIONS = {"south": "dakshin", "north": "uttar", "east": "purba", "west": "paschim", "big": "boro", "small": "choto",
               "new": "nutan", "old": "puran", "circle": "", "thana": "", "upazila": ""}


def latin_target(w: str) -> str:
    if re.search(r"[\u0980-\u09ff]", w):
        return squash(romanize(w))
    words = re.findall(r"[A-Za-z0-9']+", w.lower())
    # "Keraniganj South" and "South Keraniganj" both mean "কেরানীগঞ্জ দক্ষিন" (name, then direction)
    names = [x for x in words if x not in _DIRECTIONS]
    dirs = [_DIRECTIONS[x] for x in words if x in _DIRECTIONS and _DIRECTIONS[x]]
    return squash(" ".join(names + dirs))


def _score(item: str, target: str) -> float:
    name = bare(split_row(item)[1])
    return max(difflib.SequenceMatcher(None, squash(romanize(name, v)), target).ratio() for v in (False, True))


def best(items, wanted: str, min_score: float = 0.72):
    """The site's list item that he meant: same JL number, the same Bangla, or the closest spelling. None if unsure."""
    w = unicodedata.normalize("NFC", wanted.strip())
    if not w:
        return None
    num = w.translate(EN_DIGITS)
    if num.isdigit():
        for it in items:
            if split_row(it)[0] == (num.lstrip("0") or "0"):
                return it
        return None  # a JL number that the site doesn't list: never fall back to a name guess
    for it in items:
        name = split_row(it)[1]
        if unicodedata.normalize("NFC", name) == w or bare(name) == bare(w) or it.strip() == w:
            return it
    # Bangla he typed with a small slip: compare it in Latin like the rest
    target = latin_target(w)
    scored = sorted(((_score(it, target), it) for it in items), reverse=True)
    # a close second means he could mean either: ask, don't guess
    margin = 0.04 if scored and scored[0][0] >= 0.9 else 0.15
    if scored and scored[0][0] >= min_score and (len(scored) == 1 or scored[0][0] - scored[1][0] >= margin):
        return scored[0][1]
    return None


def closest(items, wanted: str, n: int = 5):
    target = latin_target(wanted.strip())
    return sorted(items, key=lambda x: -_score(x, target))[:n]


GOVERNMENT = ("সরকার", "খাস", "জেলা প্রশাসক", "পানি উন্নয়ন", "ইউনিয়ন পরিষদ", "সড়ক ও জনপথ", "বন বিভাগ", "রেলওয়ে", "রাজউক")
COMPANY = ("লিঃ", "লিমিটেড", "লি:", "প্রাঃ", "প্রাইভেট", "ডেভেলপমেন্ট", "ডেঃ", "মেসার্স", "কোম্পানী", "হাউজিং", "প্রপার্টি")


def is_government(owner: str) -> bool:
    o = unicodedata.normalize("NFC", owner)
    return any(unicodedata.normalize("NFC", k) in o for k in GOVERNMENT)


def kind_of(owner: str) -> str:
    """'government', 'company' (a developer or firm) or 'person', from the owner line alone."""
    o = unicodedata.normalize("NFC", owner)
    if is_government(o):
        return "government"
    if any(unicodedata.normalize("NFC", k) in o for k in COMPANY):
        return "company"
    return "person"


def more_owners(owner: str) -> bool:
    """The site cuts a list of owners with ',...' and Bangla deeds write 'গং' for 'and others'."""
    return owner.rstrip().endswith(",...") or owner.rstrip().endswith("...") or " গং" in owner or owner.rstrip().endswith("গং")


# Pages and calls this program must never reach: the cart, checkout, payment, sign-in, sign-up and applications.
# The browser refuses any request whose address has one of these, so a stray click can't order or sign in.
BLOCKED_WORDS = ("cart", "checkout", "payment", "pay/", "ekpay", "sslcommerz", "login", "signin", "sign-in", "register",
                 "signup", "otp", "application/apply", "apply", "order")
# A pause between two searches on the site, so a dag ladder doesn't hammer a government server
PAUSE_SECONDS = 1.5


def blocked_url(url: str) -> bool:
    u = url.lower().split("?")[0]
    if "dlrms.land.gov.bd" not in u and "land.gov.bd" in u:
        return True  # other land.gov.bd portals (citizen sign-in, payment) are never needed
    # whole words only, so a script named "footprint.js" isn't taken for "otp"
    return any(re.search(rf"(?<![a-z]){re.escape(w.rstrip('/'))}(?![a-z])", u) for w in BLOCKED_WORDS)


class Stop(Exception):
    """A step that can't go on: the message says which and what to do."""


def _district(district: str):
    d = district.strip()
    if re.search(r"[\u0980-\u09ff]", d):  # typed in Bangla: compare with the English keys in Latin
        target = squash(romanize(d, True))
        scored = sorted(((difflib.SequenceMatcher(None, squash(k), target).ratio(), k) for k in DISTRICTS), reverse=True)
        return DISTRICTS[scored[0][1]] if scored[0][0] >= 0.75 else None
    key = d.lower()
    hit = DISTRICTS.get(key.replace(" ", "")) or DISTRICTS.get(key)
    if hit:
        return hit
    scored = sorted(((difflib.SequenceMatcher(None, squash(k), squash(d)).ratio(), k) for k in DISTRICTS), reverse=True)
    return DISTRICTS[scored[0][1]] if scored and scored[0][0] >= 0.85 else None


def _items(site, col, what):
    items = site.items(col)
    if not items:
        raise Stop(f"The site's {what} list didn't load. DLRMS is slow or down right now; try again in a few minutes.")
    return items


def _open(site, tries: int = 3, wait: float = 4.0):
    last = None
    for i in range(tries):
        try:
            site.open()
            return
        except Stop:
            raise
        except Exception as e:  # site down, timed out, or a network hiccup
            last = e
            if i + 1 < tries:
                time.sleep(wait * (i + 1))
    raise Stop(f"DLRMS didn't open after {tries} tries ({type(last).__name__}). The site is down or very slow; try again later.")


def place(site, district: str, upazila: str, survey: str, mouza: str, record: str = "survey", tries: int = 3, wait: float = 4.0) -> dict:
    """Open the site and pick division, district, upazila, survey (survey records only) and mouza.
    Stops, with what to send, whenever it can't be sure which item he meant."""
    record = (record or "survey").strip().lower()
    record = {"namjari": "mutation", "mutation": "mutation", "survey": "survey", "": "survey"}.get(record)
    if not record:
        raise Stop("The record type is survey or mutation (namjari).")
    key = re.sub(r"[^a-z]", "", (upazila or "").lower())
    town = next((v for k, v in TOWNSHIPS.items() if key and (key == k or key.startswith(k))), None)
    if town and (not district.strip() or district.strip().lower() == town[0].lower()):
        district, upazila = town
    if not district.strip():
        raise Stop("I need the district, like Dhaka or Narayanganj.")
    division = _district(district)
    if not division:
        raise Stop(f"I don't know the district '{district}'. Use its English name, like Narayanganj.")
    survey_bn = None
    if record == "survey":
        survey_bn = SURVEYS.get(survey.strip().lower().replace(" ", "").replace(".", ""))
        if not survey_bn:
            raise Stop(f"Survey '{survey}' is not one I know. Use CS, SA, RS, BS, BRS, BDS, Peti or Diara.")
    if not mouza.strip():
        raise Stop("I need the mouza: its name or JL number, as written in the deed's schedule (তফসিল).")
    _open(site, tries, wait)
    if hasattr(site, "tab"):
        site.tab(TABS[record])
    site.choose(DIVISION, division)

    picked = {"record": record}
    steps = [(DISTRICT, district, "district"), (UPAZILA, upazila, "upazila")]
    if record == "survey":
        steps.append((SURVEY, survey_bn, "survey"))
    for col, wanted, what in steps:
        items = _items(site, col, what)
        if col == SURVEY:
            it = next((x for x in items if same_text(x.strip()) == same_text(survey_bn)), None)
        else:
            it = best(items, wanted)
        if not it:
            near = closest(items, wanted, 8) if col != SURVEY else items[:12]
            raise Stop(f"The site has no {what} matching '{wanted}'. Closest on the site: {', '.join(near)}")
        site.choose(col, it)
        picked[what] = it
    items = _items(site, MOUZA, "mouza")
    it = best(items, mouza)
    if not it:
        raise Stop(f"I couldn't tell which mouza '{mouza}' is. Closest on the site: {', '.join(closest(items, mouza))}. Send its JL number from the deed.")
    site.choose(MOUZA, it)
    picked["mouza"] = it
    picked.setdefault("survey", "নামজারি" if record == "mutation" else "")
    return picked


def lookup(site, district: str, upazila: str, survey: str, mouza: str, khatian: str, record: str = "survey", preview: bool = False, **kw) -> dict:
    """One khatian by its number."""
    want = number_of(khatian)
    if not want or not re.fullmatch(r"[0-9]+(-[0-9]+)?", want):
        raise Stop(f"The khatian number should be digits, like 5 or 2025-100001 (got '{khatian}').")
    picked = place(site, district, upazila, survey, mouza, record, **kw)
    rows = site.search_khatian(want.translate(BN_DIGITS))
    exact = [r for r in rows if (split_row(r)[0] or "") == want]
    found = exact[0] if exact else None
    owner = split_row(found)[1] if found else ""
    out = {
        "ok": True, "mode": "khatian", "found": bool(found),
        "district": picked["district"], "upazila": picked["upazila"], "survey": picked["survey"], "mouza": picked["mouza"],
        "record": picked["record"], "khatian": want, "first_owner": owner,
        "government": bool(found) and is_government(owner), "kind": kind_of(owner) if found else "",
        "more_owners": bool(found) and more_owners(owner),
        "other_rows": [r for r in rows if r != found][:5], "site": SITE,
    }
    if found and preview and hasattr(site, "preview"):
        out["preview"] = read_preview(site, found)
    return out


def read_preview(site, row: str) -> dict:
    """The site's free preview of one khatian, as label -> value, with the parts ZeroBrain uses named."""
    raw = site.preview(row) or {}
    if raw.get("pressed"):
        raise Stop("Safety stop: a cart or correction button was touched. Nothing was ordered; check the laptop's lookup program.")
    get = lambda *keys: next((v for k, v in raw.items() if any(same_text(x) in same_text(k) for x in keys)), "")
    first_dag = get("দাগ")
    return {
        "khatian": number_of(re.sub(r"[^0-9০-৯\-/]", "", get("খতিয়ান"))) if get("খতিয়ান") else split_row(row)[0],
        "owner": get("মালিক"), "first_dag": number_of(re.sub(r",?\.\.\..*$", "", first_dag).split(",")[0]) if first_dag else "",
        "more_dags": "..." in first_dag or "," in first_dag, "area": get("পরিমাণ", "জমি", "আয়তন"),
        "survey": get("সার্ভে"), "fields": raw,
    }


def by_dag(site, district: str, upazila: str, survey: str, mouza: str, dag: str, record: str = "mutation", around: int = 0,
           preview: bool = False, limit: int = 25, **kw) -> dict:
    """Every khatian the site lists for a dag (and, with around=N, the N dags each side): the 'dag ladder'."""
    d = number_of(dag)
    if not re.fullmatch(r"[0-9]+", d or ""):
        raise Stop(f"The dag number should be digits, like 19064 (got '{dag}').")
    around = max(0, min(int(around or 0), 5))
    picked = place(site, district, upazila, survey, mouza, record, **kw)
    dags = []
    for n in range(int(d) - around, int(d) + around + 1):
        if n <= 0:
            continue
        rows = site.search_dag(str(n).translate(BN_DIGITS))
        khatians = []
        for r in rows[:limit]:
            num, owner = split_row(r)
            k = {"khatian": num or "", "owner": owner, "kind": kind_of(owner), "more_owners": more_owners(owner)}
            if preview and hasattr(site, "preview") and len(khatians) < 3:
                pv = read_preview(site, r)
                k["preview"] = pv
                # the free preview names only the khatian's FIRST dag; the dag search is what ties it to this dag
                k["first_dag_differs"] = bool(pv.get("first_dag")) and pv["first_dag"] != str(n)
            khatians.append(k)
        kinds = {k["kind"] for k in khatians}
        dags.append({
            "dag": str(n), "count": len(rows), "shown": len(khatians), "khatians": khatians,
            "only_developer": bool(khatians) and kinds == {"company"},
            "government": "government" in kinds,
        })
    return {"ok": True, "mode": "dag", "record": picked["record"], "district": picked["district"], "upazila": picked["upazila"],
            "survey": picked["survey"], "mouza": picked["mouza"], "dag": d, "around": around, "dags": dags, "site": SITE}


class Browser:
    """The real site, in its own headless Chromium profile. Only reads, the site's lists and its search boxes."""

    def __init__(self, profile: str, shot: str = ""):
        from playwright.sync_api import sync_playwright  # imported here so the tests run without Playwright
        self._pw = sync_playwright().start()
        self.ctx = self._pw.chromium.launch_persistent_context(profile, headless=True, locale="bn-BD", viewport={"width": 1400, "height": 900})
        # guardrail: no request to a cart, payment, sign-in or application page ever leaves this browser
        self.ctx.route("**/*", lambda route: route.abort() if blocked_url(route.request.url) else route.continue_())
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

    def tab(self, name):
        # The switch is a card at the top of the page. The same words also label a statistics card lower down,
        # which does nothing, so click each match in page order until the table's title says it switched.
        title = either(name + "ের তথ্য")
        tabs = self.page.get_by_text(either(name))
        for i in range(min(tabs.count(), 4)):
            self._press(tabs.nth(i))
            time.sleep(1.0)
            if self.page.get_by_text(title).count():
                self._column(DIVISION).locator("li").first.wait_for(timeout=30000)
                return
        raise Stop(f"I couldn't switch DLRMS to {name}. The site's page may have changed; check the laptop's lookup program.")

    @staticmethod
    def _press(loc, double: bool = False):
        """One click (or double-click) on loc. DLRMS's page sometimes keeps shifting for a while after it loads, and
        Playwright then waits up to 30 s for the element to stand still. Wait 5 s at most, then click it where it is:
        still one real click on the same element. Nothing here is ever pressed that a normal click wouldn't press."""
        act = loc.dblclick if double else loc.click
        try:
            act(timeout=5000)
        except Exception:
            act(timeout=10000, force=True)

    @staticmethod
    def _label(label):
        """XPath for the element whose own text is label, in either spelling."""
        return f"//*[normalize-space(text())='{site_text(label)}' or normalize-space(text())='{same_text(label)}']"

    def _column(self, label):
        return self.page.locator(f"xpath={self._label(label)}/parent::*").first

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
        # one click on the list item: the same as a person choosing it
        self._press(self._column(label).locator("li").filter(has_text=text).first)
        time.sleep(0.6)

    def _rows(self, wait=25.0):
        col = self._column(KHATIANS)
        end = time.time() + wait
        rows = []
        while time.time() < end:
            rows = [t.strip() for t in col.locator("li").all_inner_texts() if t.strip()]
            if rows and all(NOT_FOUND in same_text(r) for r in rows):
                return []  # the site's "khatian not found" line, not a khatian
            if rows:
                break
            time.sleep(0.5)
        return rows

    def search_khatian(self, number):
        box = self.page.get_by_placeholder(either("খতিয়ান নং"))
        box.fill(number)
        self._press(self.page.get_by_role("button", name="খুজুন").first)
        rows = self._rows()
        if self.shot:
            try:
                self.page.locator(f"xpath={self._label(KHATIANS)}/ancestor::*[4]").first.screenshot(path=self.shot)
            except Exception:
                pass
        return rows

    def _more_form(self):
        """Open the owner/dag form ("অধিকতর অনুসন্ধান") unless its dag box is already showing, and return that box."""
        box = self.page.get_by_role("textbox", name="দাগ নংঃ")
        if box.is_visible():
            return box
        more = self.page.get_by_role("button", name=MORE_SEARCH).first
        if not more.is_visible():
            # After a filtered search DLRMS hides that button and shows a small ✕ under the khatian list that clears
            # the filter (seen 29 Dec 2026). Pressing it only resets the list on screen.
            self._press(self.page.locator(f"button:has(svg path[d^='{CLEAR_ICON}'])").last)
            more.wait_for(state="visible", timeout=15000)
            self._rows()  # the full list reloads first; a press before that is lost
            time.sleep(1.0)
        for _ in range(2):
            self._press(more)
            try:
                box.wait_for(state="visible", timeout=6000)
                return box
            except Exception:
                time.sleep(1.0)
        raise Stop("DLRMS's owner/dag search form did not open.")

    def _search(self, box, value):
        """Fill one box of the form, press its search button, and return the khatian rows. The list from the previous
        search stays on screen until the new one arrives, so wait up to 8 s for it to change (neighbouring dags can
        share a khatian, so an unchanged list is accepted after that)."""
        before = self._rows(wait=0.5)
        box.fill(value)
        self._press(box.locator("xpath=ancestor::*[2]").get_by_role("button", name="খুজুন").first)
        time.sleep(1.0)
        end = time.time() + 8
        rows = self._rows()
        while before and rows == before and time.time() < end:
            time.sleep(0.5)
            rows = self._rows(wait=0.5)
        return rows

    def search_dag(self, number):
        time.sleep(PAUSE_SECONDS)
        box = self._more_form()
        self.page.get_by_role("textbox", name="মালিকের নামঃ").fill("")
        return self._search(box, number)

    def search_owner(self, name):
        """The same free form as search_dag, with the owner box filled instead of the dag box."""
        time.sleep(PAUSE_SECONDS)
        self._more_form().fill("")
        return self._search(self.page.get_by_role("textbox", name="মালিকের নামঃ"), name)

    def preview(self, row):
        """Double-click opens the free preview. Read its label: value lines, then close it with its back arrow.
        The two buttons in NEVER_PRESS are only read, never clicked."""
        target = self._column(KHATIANS).locator("li").filter(has_text=row).first
        if any(same_text(w) in same_text(target.inner_text() or "") for w in NEVER_PRESS):
            return {"pressed": True}
        time.sleep(PAUSE_SECONDS)
        self._press(target, double=True)
        head = self.page.get_by_text(re.compile("^" + either("খতিয়ান নং - ", whole=False).pattern)).first
        head.wait_for(timeout=20000)
        box = head.locator("xpath=..")
        fields = {"খতিয়ান নং": head.inner_text().split("-", 1)[-1].strip()}
        for line in box.locator("xpath=./*[count(*)=3]").all():
            parts = [p.strip() for p in line.locator("xpath=./*").all_inner_texts()]
            if len(parts) == 3 and parts[1] == ":":
                fields[parts[0]] = parts[2] or (line.locator("xpath=./*[3]").get_attribute("title") or "")
        self._close_preview(head)
        return fields

    def _close_preview(self, head):
        """Press the preview's back arrow: the arrow icon just before the preview card. DLRMS moves it between
        layouts (on 29 Dec 2026 it sat one level higher than before, and in the survey view it shares its row with a
        "হালসাবেক দেখুন" link), so look in the nearest earlier sibling, at any level, for the arrow-shaped icon
        (Material "ArrowUpward", turned to point back). The cart and correction buttons are never pressed here."""
        path = f".//*[local-name()='path'][starts-with(@d,'{BACK_ICON}')]"
        icon = head.locator(f"xpath=ancestor::*[preceding-sibling::*[1][{path}]][1]/preceding-sibling::*[1]"
                            f"{path[1:]}/ancestor::*[local-name()='svg'][1]/..").first
        if not icon.count():
            raise Stop("Could not find the preview's back arrow on DLRMS.")
        if any(same_text(w) in same_text(icon.inner_text() or "") for w in NEVER_PRESS):
            raise Stop("DLRMS's back arrow sits with a button this tool never presses; stopped.")
        self._press(icon)
        try:
            head.wait_for(state="hidden", timeout=5000)
        except Exception:
            # the site's sticky header can cover the icon; send the same single click to the icon directly
            icon.dispatch_event("click")
            try:
                head.wait_for(state="hidden", timeout=8000)
            except Exception:
                raise Stop("DLRMS's preview did not close.")
        time.sleep(0.8)


def main(argv=None, make_browser=None):
    """make_browser(profile, shot) -> a site; the tests pass a fake one to run the whole program."""
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    for a in ("district", "upazila", "mouza"):
        ap.add_argument(f"--{a}", default="")
    ap.add_argument("--survey", default="")
    ap.add_argument("--record", default="survey", help="survey or mutation (namjari)")
    ap.add_argument("--khatian", default="")
    ap.add_argument("--dag", default="")
    ap.add_argument("--around", type=int, default=0, help="also the N dags each side of --dag (at most 5)")
    ap.add_argument("--preview", action="store_true", help="open the site's free preview of what is found")
    ap.add_argument("--profile", default=os.path.expanduser("~/.zerobrain/land-browser"))
    ap.add_argument("--shot", default="")
    a = ap.parse_args(argv)
    if not a.khatian and not a.dag:
        print(json.dumps({"ok": False, "error": "Send a khatian number or a dag number."}))
        return 0
    try:
        b = (make_browser or Browser)(a.profile, a.shot)
    except ImportError:
        print(json.dumps({"ok": False, "setup": True, "error": "Playwright is not installed on this laptop."}))
        return 0
    except Exception as e:  # browser missing or would not start
        print(json.dumps({"ok": False, "setup": True, "error": f"The lookup browser would not start: {str(e).splitlines()[0][:200]}"}))
        return 0
    try:
        if a.dag:
            out = by_dag(b, a.district, a.upazila, a.survey, a.mouza, a.dag, a.record, a.around, a.preview)
        else:
            out = lookup(b, a.district, a.upazila, a.survey, a.mouza, a.khatian, a.record, a.preview)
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
