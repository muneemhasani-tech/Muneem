"""Search-engine results as listings: Facebook groups/Marketplace posts, developer sites and the open web.

Facebook and Google forbid crawling their pages, so this never fetches them. It asks an official search
API (Brave Search or Serper.dev, which returns Google results) and reads the title and snippet the engine
returns. Developer and other pages found this way are then opened only when their robots.txt allows it.
"""
from __future__ import annotations

import json
import os
import re
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

from . import parse, store

CONF = json.loads((Path(__file__).parent / "sources.json").read_text(encoding="utf-8"))
QUERIES: list[dict] = CONF.get("web_queries", [])
AREA_BN = {"gulshan": "গুলশান", "banani": "বনানী", "purbachal": "পূর্বাচল", "uttara": "উত্তরা",
           "dhanmondi": "ধানমন্ডি", "bashundhara": "বসুন্ধরা", "baridhara": "বারিধারা ডিপ্লোমেটিক"}
SALE = re.compile(r"sale|sell|selling|বিক্রি|বিক্রয়|বিক্রয়", re.I)  # not "buy": that is a buyer's post
WANTED = re.compile(r"\bwant(?:ed)?\b|looking (?:for|to buy|to purchase)|need (?:a|an)\b|need (?:flat|plot|land|apartment|house)|"
                    r"\b(?:want|wish|planning) to (?:buy|purchase)|\bbuyer (?:needed|wanted)|\brequire(?:d|ment)?\b|"
                    r"কিনতে চাই|কিনতে আগ্রহী|কিনবো|কিনব\b|কিনতে|খুঁজছি|খুজছি|লাগবে|প্রয়োজন|প্রয়োজন|চাই|"
                    r"(?:মিডিয়া|এজেন্ট|লোক) দরকার|কারণ কী|কারন কী|করতে চান\s*\?", re.I)  # buyers' and other non-listing posts; "টাকার দরকার" stays
# "Share" flats and plots (a part of a building or plot, sold to many buyers) are never listed (owner note 6 Dec). Facebook's own
# "Like · Share" buttons and "শেয়ার করুন" are not posts about shares, so a bare "share" does not count.
SHARE = re.compile(r"(?:land|plot|flat|apartment|জমি|প্লট|ফ্ল্যাট)\s*[-–]?\s*share(?!\s*[-:–=]?\s*\d)|share\s*[-–]?\s*(?:flat|apartment|plot|land|basis|sale|বিক্রি)|"
                   r"on\s+share|shares?\s+of\s+(?:a|the|\d)|শেয়ার(?!\s*কর)|শেয়ার(?!\s*কর)|শেয়ারে|অংশীদারি|অংশ\s*বিক্রি", re.I)
# In these areas a flat this small is almost always a mis-lead (owner note 6 Dec: Gulshan under 2500 sqft). Unknown size passes.
MIN_FLAT_SQFT = {"gulshan": 2500}
RENT = re.compile(r"\brent\b|to-let|to let|ভাড়া|ভাড়া|sublet|bachelor", re.I)


def provider(con) -> tuple[str, str]:
    """(provider, key) from env first, then the key saved in the dashboard."""
    for name, env in (("serper", "SERPER_API_KEY"), ("brave", "BRAVE_API_KEY")):
        if os.environ.get(env):
            return name, os.environ[env]
    row = con.execute("SELECT value FROM settings WHERE key='websearch'").fetchone()
    if row:
        cfg = json.loads(row[0])
        if cfg.get("key"):
            return cfg.get("provider", "serper"), cfg["key"]
    return "", ""


def save_key(con, prov: str, key: str, budget: int | None = None) -> None:
    cur = json.loads((con.execute("SELECT value FROM settings WHERE key='websearch'").fetchone() or ['{}'])[0])
    cur.update(provider=prov if prov in ("serper", "brave") else "serper")
    if key:
        cur["key"] = key.strip()
    if budget:
        cur["budget"] = int(budget)
    con.execute("INSERT INTO settings(key,value) VALUES('websearch',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                (json.dumps(cur),))
    con.commit()


def status(con) -> dict:
    prov, key = provider(con)
    cur = json.loads((con.execute("SELECT value FROM settings WHERE key='websearch'").fetchone() or ['{}'])[0])
    month = time.strftime("%Y-%m")
    used = con.execute("SELECT COUNT(*) FROM web_queries WHERE month=?", (month,)).fetchone()[0]
    return {"provider": prov, "configured": bool(key), "key_hint": ("…" + key[-4:]) if key else "",
            "budget": int(cur.get("budget", 300)), "used_this_month": used}


def _http(url: str, data: bytes | None, headers: dict) -> tuple[int, dict]:
    """(status, body). On an HTTP error the body is still read, so "Not enough credits" can be told apart from a bad query."""
    req = urllib.request.Request(url, data=data, headers=headers, method="POST" if data else "GET")
    try:
        with urllib.request.urlopen(req, timeout=25) as r:
            return r.status, json.loads(r.read().decode("utf-8", "replace"))
    except urllib.error.HTTPError as e:
        try:
            text = e.read().decode("utf-8", "replace")[:500]
        except Exception:  # noqa: BLE001
            text = ""
        try:
            body = json.loads(text)
            return e.code, body if isinstance(body, dict) else {"_text": text}
        except ValueError:
            return e.code, {"_text": text}
    except Exception:  # noqa: BLE001
        return 0, {}


# ---- several search engines, one after another ---------------------------------------------
# When one runs out of credit (Serper's free 2,500 ran out on 27 Dec 2026 and the scout found nothing for two
# days), the next one takes over for the rest of the run. Order: SEARCH_ORDER env, else serper, brightdata, brave.
# Daily caps keep each free plan inside its free allowance, so a fallback never turns into a bill:
#   Bright Data: 5,000 free a month -> 150 a day.  Brave: $5 free credit a month (about 1,000) -> 28 a day.
ORDER = ("serper", "brightdata", "brave")
DEFAULT_CAPS = {"serper": 0, "brightdata": 150, "brave": 28}  # 0 = no cap (Serper credits are prepaid and simply stop)
_lock = threading.Lock()
_used: dict[str, int] = {}
_dead: dict[str, str] = {}  # provider -> why it was dropped in this run


def _env_keys() -> list[tuple[str, str]]:
    env = {"serper": os.environ.get("SERPER_API_KEY", ""),
           "brightdata": os.environ.get("BRIGHTDATA_API_KEY", "") if os.environ.get("BRIGHTDATA_ZONE") else "",
           "brave": os.environ.get("BRAVE_API_KEY", "")}
    order = [p.strip().lower() for p in os.environ.get("SEARCH_ORDER", "").split(",") if p.strip().lower() in env] or list(ORDER)
    keys = [(p, env[p]) for p in order if env[p]]
    hits_file = os.environ.get("SEARCH_HITS_FILE", "")
    if hits_file and Path(hits_file).is_file():  # the last resort, needs no account: results the routine's own Claude web search saved
        keys.append(("claude", hits_file))
    return keys


def _file_hits(path: str, q: str) -> list[dict]:
    try:
        d = json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return []
    rows = d.get(q, []) if isinstance(d, dict) else []
    return [{"title": str(r.get("title", ""))[:300], "url": str(r.get("url", "")), "snippet": str(r.get("snippet", ""))[:600],
             "date": "", "via": ""} for r in rows if isinstance(r, dict) and str(r.get("url", "")).startswith("http")][:20]


def cap(prov: str) -> int:
    try:
        return int(os.environ.get(f"SEARCH_DAILY_CAP_{prov.upper()}", DEFAULT_CAPS.get(prov, 0)))
    except ValueError:
        return DEFAULT_CAPS.get(prov, 0)


def out_of_credit(code: int, body: dict) -> bool:
    """True when the engine says the account can't search any more (as opposed to one bad query)."""
    if code in (401, 402, 403, 429):
        return True
    text = json.dumps(body, ensure_ascii=False).lower() if body else ""
    return code == 400 and bool(re.search(r"credit|quota|balance|insufficient|limit|payment|suspend", text))


def search_report() -> dict:
    """For the stats file: searches per engine, engines dropped this run with the reason, and whether every engine
    with a key was dropped (then the routine runs its own web search fallback)."""
    with _lock:
        keyed = [p for p, _ in _env_keys() if p != "claude"]
        return {"used": dict(_used), "dropped": dict(_dead), "all_dropped": bool(keyed) and all(p in _dead for p in keyed)}


SITE_OP = re.compile(r"\bsite:(\S+)\s*")


def for_web_search(q: str) -> dict:
    """A planned query as Claude's own web search takes it. Tested 31 Dec 2026: that search ignores site:, quotes and
    OR groups, so the site goes to the domain filter and the words are kept short ("Uttara flat sale"). With the
    facebook.com filter, short words returned Marketplace items and page posts; the Google-style form returned none."""
    m = SITE_OP.search(q)
    dom = m.group(1).split("/")[0].removeprefix("www.") if m else ""
    words = re.sub(r"\([^)]*\)|-\S+|\bOR\b", " ", SITE_OP.sub("", q)).replace('"', " ")
    return {"q": q, "search": " ".join(words.split()), "domain": dom}


def reset_chain() -> None:
    with _lock:
        _used.clear()
        _dead.clear()


def provider_from_env() -> tuple[str, str]:
    """("auto", ...) whenever at least one engine key is set: run_query then tries them in order."""
    keys = _env_keys()
    return ("auto", ",".join(p for p, _ in keys)) if keys else ("", "")


def run_query(prov: str, key: str, q: str, tbs: str = "", page: int = 1) -> tuple[int, list[dict]]:
    """[{title, url, snippet, date}] from the engine. tbs: Google time filter (qdr:d, qdr:w, qdr:m). page: Google results page (1 = first 10).
    prov "auto": try each engine with a key, in order, skipping one that ran out of credit or reached its daily cap."""
    if prov != "auto":
        return _one(prov, key, q, tbs, page)[:2]
    last = 402
    for name, k in _env_keys():
        with _lock:
            if name in _dead:
                continue
            c = cap(name)
            if c and _used.get(name, 0) >= c:
                _dead[name] = f"daily cap {c} reached"
                continue
            _used[name] = _used.get(name, 0) + 1
        code, hits, body = _one(name, k, q, tbs, page)
        if code == 200:
            return code, hits
        if out_of_credit(code, body):
            with _lock:
                _dead.setdefault(name, f"HTTP {code}: " + str(body.get("message") or body.get("error") or body.get("_text") or "")[:80])
            last = code
            continue
        return code, hits  # a real error for this one query: don't burn another engine's credit on it
    return last, []


def _one(prov: str, key: str, q: str, tbs: str = "", page: int = 1) -> tuple[int, list[dict], dict]:
    if prov == "claude":
        return 200, (_file_hits(key, q) if page == 1 else []), {}
    if prov == "brightdata":
        params = {"q": q, "gl": "bd", "num": 10, "brd_json": 1}
        if tbs:
            params["tbs"] = tbs
        if page > 1:
            params["start"] = (page - 1) * 10
        st, d = _http("https://ub.api.brightdata.com/request",
                      json.dumps({"zone": os.environ.get("BRIGHTDATA_ZONE", ""), "format": "raw",
                                  "url": "https://www.google.com/search?" + urllib.parse.urlencode(params)}).encode(),
                      {"Authorization": "Bearer " + key, "Content-Type": "application/json"})
        items = d.get("organic", []) if st == 200 else []
        return st, [{"title": i.get("title", ""), "url": i.get("link", ""), "snippet": i.get("description", ""),
                     "date": i.get("last_modified_date", ""), "via": i.get("display_link", "")} for i in items], d
    if prov == "serper":
        body = {"q": q, "gl": "bd", "num": 10}
        if tbs:
            body["tbs"] = tbs
        if page > 1:
            body["page"] = page
        st, d = _http("https://google.serper.dev/search", json.dumps(body).encode(),  # free accounts allow 10 per query
                      {"X-API-KEY": key, "Content-Type": "application/json"})
        items = d.get("organic", [])
        return st, [{"title": i.get("title", ""), "url": i.get("link", ""), "snippet": i.get("snippet", ""),
                     "date": i.get("date", ""), "via": i.get("displayedLink", "")} for i in items], d
    st, d = _http("https://api.search.brave.com/res/v1/web/search?" + urllib.parse.urlencode({"q": q, "count": 20, "country": "BD", "offset": min(page - 1, 9)}),
                  None, {"X-Subscription-Token": key, "Accept": "application/json"})
    items = (d.get("web") or {}).get("results", [])  # Brave has no exact equivalent of tbs; it is ignored
    return st, [{"title": i.get("title", ""), "url": i.get("url", ""), "snippet": re.sub(r"<[^>]+>", "", i.get("description", "")),
                 "date": i.get("age", "")} for i in items], d


def via_host(via: str) -> str:
    """The site Google shows under a result ("https://credencere.com › flat" -> credencere.com). Social posts show "7 likes" instead: ""."""
    m = re.match(r"\s*(?:https?://)?(?:www\.)?((?:[a-z0-9-]+\.)+[a-z]{2,})(?![a-z0-9.])", (via or "").lower())
    return m.group(1) if m else ""


WWW = re.compile(r"\s*(?:https?://)?www\.", re.I)


def via_url(via: str) -> str:
    """The page address Google shows as a breadcrumb under a redirect result ("https://www.bdhousing.com › details › 247897 ›
    used-flat") rebuilt as a URL. A part Google cut short ("used-fl...") is dropped. "" when there is no site in it."""
    host = via_host(via)
    if not host:
        return ""
    parts = [p.strip() for p in re.split(r"\s*›\s*", via.strip())[1:]]
    keep = []
    for p in parts:
        if not p or "..." in p or "…" in p or not re.fullmatch(r"[\w\-.~%]+", p):
            break
        keep.append(p)
    www = "www." if WWW.match(via) else ""
    return f"https://{www}{host}/" + "/".join(keep) if keep else ""


def expand(areas: list[str]) -> list[tuple[dict, str, str]]:
    """(query spec, area, query text) for every template x area."""
    out = []
    for spec in QUERIES:
        for a in areas:
            out.append((spec, a, spec["q"].format(area=a.capitalize(), area_bn=AREA_BN.get(a, a))))
    return out


CRAWLED = re.compile(r"(?:^|\.)(bproperty\.com|bdhousing\.com|aabason\.com|homefairbd\.com|propertyfinderbd\.com|concordcps\.com)$")
NOT_A_LISTING = re.compile(
    r"youtube\.com|youtu\.be|wikipedia\.org|/(?:areas?|locations?|service-area|types?|phases?|category|categories|"
    r"pages|tags?|blog|news|search)(?:/|$)|bikroy\.com/(?:bn|en)/(?!ad/)[^/]+/[^/]*for-(?:sale|rent)/?(?:$|[?#]|/[^/]{1,19}/?(?:$|[?#]))|[?&]q=", re.I)


FOREIGN = re.compile(r"purvanchal|purvanchal\s*express|lucknow|varanasi|gorakhpur|prayagraj|allahabad|noida|ghaziabad|uttar pradesh|bihar|patna|karachi|lahore|islamabad|pakistan|kolkata|calcutta|india\b|₹|\brs\.?\s?\d|gulshan[\s-]*e[\s-]*(?:iqbal|maymar|mehran)|bilawal|\b\d+\s*(?:sq\.?\s*)?yards?\b|maymar|rajarhat|new town,? kol|\d?\s?bhk\b|\bgaz\b|\bandal\b|kanker|\bmumbai\b|\bdelhi\b|\bkarachi\b", re.I)
PROPERTY_WORD = re.compile(r"flat|apartment|plot|land|katha|kata\b|sq\.? ?ft|sqft|\bsft\b|duplex|house|building|penthouse|ফ্ল্যাট|প্লট|জমি|কাঠা|বাড়ি|ভবন|বিক্রি|বিক্রয়", re.I)
FOREIGN_HOSTS = re.compile(r"\.pk$|\.in$|(?:^|\.)(?:zameen\.com|magicbricks\.com|99acres\.com|housing\.com|nobroker\.in|graana\.com|olx\.com\.pk)$")
GENERIC_SLUG = re.compile(r"^(?:(?:property|properties|for|sale|flats?|apartments?|dhaka|bangladesh|buy|residential|commercial|ready|all|in)[-_]?)+$", re.I)
CATEGORY_TITLE = re.compile(r"^\s*\d+\+|^\s*(?:flats|apartments|properties|plots|houses|lands)\b|price list|দাম ২০", re.I)


# Bikroy's category and filter pages ("4 Bedrooms Flat for sale in basundhara - Dhaka", "Property in Gulshan for rent & sale")
PORTAL_CATEGORY = re.compile(r"^\s*(?:\d+\+?\s+|\d+\s+bedrooms?\s+)?(?:furnished\s+)?(?:houses\s*&\s*apartments|flats?|apartments?|land\s*&\s*plots|"
                             r"commercial\s+land|plots?|property|properties)\s+for\s+(?:sale|rent)\s+in\s+[\w ]+(?:\s*-\s*dhaka)?\s*(?:\.{3}|…)?\s*$"
                             r"|for\s+rent\s*&\s*sale", re.I)


def is_listing(url: str, title: str = "", dev: bool = False, portals_ok: bool = False) -> bool:
    """One property in Bangladesh: not a category page, an area guide, a whole group or a foreign site."""
    u = urllib.parse.urlparse(url)
    host, path = u.netloc.lower().removeprefix("www."), u.path.rstrip("/")
    if (CRAWLED.search(host) and not portals_ok) or FOREIGN_HOSTS.search(host) or NOT_A_LISTING.search(url) or CATEGORY_TITLE.search(title):
        return False
    if host == "google.com" and path == "/goto":  # Google wraps some portal ads (Bikroy) in its own redirect link
        return portals_ok and not PORTAL_CATEGORY.search(title)
    if "facebook.com" in host:  # a post, a permalink or a Marketplace item; never a bare group or page
        return bool(re.search(r"/posts/|/permalink/|/marketplace/item/|story_fbid|/photos?/|/videos/(?:[^/]+/)?\d{6,}|/reel/\d", url))
    if "bikroy.com" in host:  # Google indexes ads as /<area>/<category>/<ad-slug>; shorter paths are category pages
        segs = [x for x in path.split("/") if x]
        return "/ad/" in path or (len(segs) >= 3 and len(segs[-1]) >= 20 and segs[-1] not in ("furnished",))
    last = path.rsplit("/", 1)[-1]
    if GENERIC_SLUG.match(last):
        return False
    if dev:  # developer project pages often have short names (/projects/Diorama)
        return bool(last)
    return len(last) >= 12 or bool(re.search(r"\d", last))  # a real listing has a long or numbered slug


def same_post(title: str, snippet: str, strict: bool = True) -> bool:
    """True only when the preview text is clearly about the post named in the title. Google often splices a neighbouring
    post into a Facebook preview, and its phone, price and size then belong to someone else.
    Different post if: sizes or prices disagree, three or more phone numbers, or different block letters.
    Same post (strict, for Google redirect links): the preview repeats most of the title's first words, or states the same size."""
    t, sn = parse.facts(title), parse.facts(snippet)
    tn, snl = parse.norm(title).lower(), parse.norm(snippet).lower()
    if t["size_sqft"] and sn["size_sqft"] and abs(t["size_sqft"] - sn["size_sqft"]) > 0.1 * t["size_sqft"]:
        return False
    tp = parse.parse_price(parse.norm(title))
    if tp and sn["price"] and abs(tp - sn["price"]) > 0.1 * tp:
        return False
    if len({re.sub(r"\D", "", m.group(1))[-10:] for m in parse.PHONE.finditer(parse.norm(snippet))}) > 2:
        return False
    blk = lambda x: set(re.findall(r"\bblock[\s:#-]*([a-p])\b|\b([a-p])[\s-]*block\b", x))
    tb, sb = {a or b for a, b in blk(tn)}, {a or b for a, b in blk(snl)}
    if tb and sb and not tb & sb:
        return False
    if not strict:
        return True  # a direct post link: its preview comes from that post, so no contradiction is enough
    words = re.findall(r"[a-z0-9ঀ-৿]{2,}", tn)[:4]
    if len(words) >= 3 and sum(w in snl for w in words) >= 3:
        return True
    return bool(t["size_sqft"] and sn["size_sqft"])  # same size stated (a different one returned False above)


def price_of(title: str, snippet: str, facts_price: float | None = None) -> float | None:
    """Total asking price: the title's price first (a snippet can quote a neighbouring ad), a bare 7-10 digit title number,
    then the snippet; a per-katha price is multiplied by the katha count."""
    text = f"{title} {snippet}"
    price = facts_price if facts_price is not None else parse.facts(text)["price"]
    tp = parse.parse_price(title)
    if not tp:
        bare = re.search(r"(?<![\d+])([1-9]\d{6,9})(?!\d)", title)  # "3 Katha Plot Sale Purbachal | 26000000"
        tp = float(bare.group(1)) if bare and 5e5 <= float(bare.group(1)) <= 5e9 else None
    if tp:
        price = tp
    katha = re.search(r"(\d+(?:\.\d+)?)\s*(?:katha|kata|kotha|কাঠা)", text, re.I)
    if price and katha and re.search(r"(?:per|/)\s*(?:katha|kata|kotha|কাঠা)|প্রতি কাঠা", text, re.I) and price < 5e7:
        price *= float(katha.group(1))  # "BDT 90,00,000 per katha" for a 10 katha plot
    return price


def to_listing(hit: dict, spec: dict, query: str, area_hint: str) -> dict | None:
    from .scrape import area_of  # same area rule as every other source
    hit = {**hit, "title": parse.norm(hit["title"]), "snippet": parse.norm(hit["snippet"])}
    host = urllib.parse.urlparse(hit["url"]).netloc.lower()
    if spec.get("host") and not re.search(spec["host"], host):  # results are filtered by site here, not with site:
        return None
    if spec.get("exclude") and re.search(spec["exclude"], host):
        return None
    from .scrape import GROUP_NAME
    text = f"{hit['title']} {GROUP_NAME.sub(' ', hit['snippet'])}"  # a group's name ("Flat Buy & Sale") says nothing about the post
    if not is_listing(hit["url"], hit["title"], spec["id"].startswith("dev_"), spec.get("portals_ok", False)) or FOREIGN.search(text) or (not PROPERTY_WORD.search(text) and not spec["id"].startswith("dev_")):
        return None
    path = urllib.parse.urlparse(hit["url"]).path.lower()
    if spec["id"].startswith("dev_") and (path in ("", "/") or re.search(r"/(about|blog|news|career|contact|csr|gallery)", path)
                or re.search(r"^(projects?|residential|commercial)\b.*\b(projects?|masterpieces)\b|full of quality", hit["title"], re.I)):
        return None  # a company page, not a project
    dev = spec["id"].startswith("dev_")  # developers sell by definition; their pages seldom say "for sale"
    if (not dev and not SALE.search(text)) or WANTED.search(text):
        return None
    area = area_of(hit["title"], hit["snippet"])  # the title names the property; snippets often mention nearby areas
    if not area:
        return None
    if re.search(r"iqbal|karachi|uttar badda|north badda", text, re.I):  # name clashes with other places
        return None
    if not re.search(r"facebook|google\.com/goto", hit["url"] + spec["id"], re.I) or same_post(
            hit["title"], hit["snippet"], strict="google.com/goto" in hit["url"]):
        f = parse.facts(text)
        f["price"] = price_of(hit["title"], hit["snippet"], f["price"])
    else:  # Google mixed another post into this Facebook preview: its phone, price and size belong to someone else
        f = parse.facts(hit["title"])
        f["price"] = price_of(hit["title"], "", f["price"])
        text = hit["title"]
    katha = re.search(r"(\d+(?:\.\d+)?)\s*(?:katha|kata|kotha|কাঠা)", text, re.I)
    ptype = parse.ptype_of(hit["title"], hit["snippet"]) or "apartment"
    if dev and not re.search(r"plot|land|katha|কাঠা", hit["title"] + hit["url"], re.I):
        ptype = "commercial" if re.search(r"commercial|office", hit["title"] + hit["url"], re.I) else "apartment"
    size = f["size_sqft"] or (float(katha.group(1)) * 720 if katha else None)
    if SHARE.search(hit["title"] + " " + hit["snippet"]):
        return None
    if ptype == "apartment" and f["size_sqft"] and f["size_sqft"] < MIN_FLAT_SQFT.get(area, 0):
        return None
    from .benchmark import assess
    stated = f.get("price") or 0
    a = assess(f.get("price"), size, ptype, area, text)  # our own price benchmark (docs/PRICE_BENCHMARK.md)
    f["price"] = a["price"]  # a per-katha or per-sqft rate becomes the total; a token number becomes "price on call"
    if a["status"] == "below" or (a["status"] == "token" and stated >= 500_000):
        from .scrape import AREA_RX
        if not re.search(AREA_RX[area], GROUP_NAME.sub(" ", hit["title"].lower())):
            return None  # the area came only from the snippet and the price fits somewhere cheaper: a mixed-up post
    elif a["status"] == "above":
        f["price"] = None  # a misread price ("1. 85 cr" read as 85 crore)
    # No value is dropped for looking odd: sellers hide details on purpose. store.data_flags marks them to clear.
    return {**f, "title": re.sub(r"\s*[|\-–]\s*Facebook\s*$", "", hit["title"])[:200], "url": hit["url"],
            "source": spec["id"], "area": area, "purpose": "rent" if RENT.search(hit["title"]) else "sale",
            "ptype": ptype, "image": "", "size_sqft": size,
            "snippet": hit["snippet"][:600], "found_via": f"{spec['engine_label']}: {query}", "evidence": "search result"}


def search_web(areas: list[str], max_queries: int | None = None, enrich: int = 10) -> list[dict]:
    """Run the query library within this month's budget. Returns one result row per channel."""
    from .scrape import may_fetch, fetch, crawl_delay
    con = store.connect()
    prov, key = provider(con)
    if not key:
        con.close()
        return [{"source": s["id"], "status": 0, "found": 0, "new": 0,
                 "error": "add a Serper.dev or Brave Search API key under Web search"} for s in QUERIES]
    st_ = status(con)
    left = max(0, st_["budget"] - st_["used_this_month"])
    if max_queries is not None:
        left = min(left, max_queries)
    recent = {q for (q,) in con.execute("SELECT q FROM web_queries WHERE ts > ?", (time.time() - 20 * 3600,))}
    res: dict[str, dict] = {s["id"]: {"source": s["id"], "status": 200, "found": 0, "new": 0, "error": ""} for s in QUERIES}
    for spec, area, q in expand(areas):
        if q in recent:
            continue
        if left <= 0:
            res[spec["id"]]["error"] = res[spec["id"]]["error"] or "monthly search budget used up"
            continue
        left -= 1
        code, hits = run_query(prov, key, q)
        con.execute("INSERT INTO web_queries(q, ts, month, results, hits) VALUES(?,?,?,?,?)",
                    (q, time.time(), time.strftime("%Y-%m"), len(hits), json.dumps(hits, ensure_ascii=False)))
        if code != 200:
            res[spec["id"]].update(status=code, error={400: "query rejected by the search plan (free Serper allows 10 results per search)", 401: "API key rejected", 403: "API key rejected", 429: "search API rate limit"}.get(code, f"search API error {code}"))
            continue
        for h in hits:
            r = to_listing(h, {**spec, "engine_label": "Google (Serper)" if prov == "serper" else "Brave Search"}, q, area)
            if not r:
                continue
            host = urllib.parse.urlparse(r["url"]).netloc.lower()
            # Open the page itself only when it is not Facebook/Google and robots.txt allows it.
            if enrich > 0 and not re.search(r"facebook\.com|fb\.com|google\.", host) and may_fetch(r["url"])[0]:
                enrich -= 1
                time.sleep(max(1.5, crawl_delay(r["url"])))
                st, page = fetch(r["url"])
                d = parse.detail_record(page, r["url"]) if st == 200 else None
                if d and d.get("price"):
                    r.update({k: d[k] for k in ("price", "size_sqft", "beds", "baths") if d.get(k)})
                    r["phone"] = r.get("phone") or d.get("phone", "")
                    r["evidence"] = "search result + listing page"
            if con.execute("SELECT 1 FROM listings WHERE url=?", (r["url"],)).fetchone():
                continue  # the same post found by another query
            res[spec["id"]]["found"] += 1
            if r["purpose"] == "rent":
                store.add_rent(con, r)
            else:
                res[spec["id"]]["new"] += store.upsert(con, r)
        con.commit()
        time.sleep(0.5)
    con.commit()
    con.close()
    return list(res.values())


def reprocess() -> int:
    """Re-read every cached search result with the current rules. Costs no searches."""
    con = store.connect()
    con.execute("DELETE FROM listings WHERE evidence LIKE 'search%'")
    specs = {}
    for spec, area, q in expand(list(AREA_BN)):
        specs[q] = (spec, area)
    n = 0
    for q, hits in con.execute("SELECT q, hits FROM web_queries WHERE hits IS NOT NULL ORDER BY ts").fetchall():
        if q not in specs:
            continue
        spec, area = specs[q]
        for h in json.loads(hits):
            r = to_listing(h, {**spec, "engine_label": "Google (Serper)"}, q, area)
            if r and not con.execute("SELECT 1 FROM listings WHERE url=?", (r["url"],)).fetchone():
                n += store.upsert(con, r) if r["purpose"] == "sale" else 0
    con.commit()
    con.close()
    return n
