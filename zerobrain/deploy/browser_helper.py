#!/usr/bin/env python3
"""ZeroBrain's own browser (docs/COMPUTER_CONTROL.md). Called by src/tools/browser_act.rs, one action per run:
start a headless Chromium on ZeroBrain's own empty profile, do one thing, print JSON, close. Nothing keeps running.

It never touches the owner's Windows Chrome. Guards here repeat the Rust ones (defence in depth):
- top-level pages only on the allowlisted domains; any other navigation is blocked
- no downloads, no uploads, no JavaScript from the caller, pop-ups closed, dialogs dismissed
- login, payment and CAPTCHA pages: report and stop, never act on them
- never types into password, card, PIN or one-time-code fields; never clicks pay/buy/delete-type buttons
- each step names the element number AND the words it expects on it; a changed page is refused

Input: one JSON object as argv[1]. Env: ZB_BROWSER_PROFILE, ZB_BROWSER_STATE, ZB_BROWSER_DOMAINS (comma list).
"""
import json
import os
import re
import signal
import sys
import time
from urllib.parse import urlparse

MAX_ELEMENTS = 40
MAX_TEXT = 3000
MAX_STEPS = 5
NAV_TIMEOUT_MS = 25000

SENSITIVE_FIELD = re.compile(r"passw|card|cvv|cvc|otp|one.?time|\bpin\b|security.?code|routing|iban|account.?num|nid|ssn", re.I)
MONEY_BUTTON = re.compile(r"\b(pay|buy|purchase|checkout|check out|place order|order now|subscribe|donate|send money|transfer|delete|remove account|close account)\b", re.I)
PAYMENT_TEXT = re.compile(r"card number|cvv|cvc|expiry date|bkash pin|nagad pin|pay now|place order|checkout", re.I)
# buttons that write something somewhere (not links: a link only opens a page)
WRITE_BUTTON = re.compile(r"\b(publish|submit|send|post|save|sign ?up|register|apply|upload|comment|reply|confirm)\b", re.I)
CAPTCHA_SRC = re.compile(r"recaptcha|hcaptcha|turnstile|captcha", re.I)


_T0 = time.time()


def stage(msg):
    if os.environ.get("ZB_BROWSER_DEBUG"):
        print(f"{time.time() - _T0:5.1f}s {msg}", file=sys.stderr, flush=True)


def out(obj):
    print(json.dumps(obj, ensure_ascii=False), flush=True)
    sys.exit(0)


def watchdog(_sig, _frm):
    # always an answer before the bot's 60 s kill; an act that ran out of time is never reported as done
    print(json.dumps({"ok": False, "error": "the page took too long (over 50 s); nothing is confirmed, look again later"}), flush=True)
    os._exit(0)


def fail(msg):
    out({"ok": False, "error": msg})


def allowed(url, domains):
    try:
        u = urlparse(url)
    except ValueError:
        return False
    if u.scheme != "https" or not u.hostname:
        return False
    h = u.hostname.lower().rstrip(".")
    return any(h == d or h.endswith("." + d) for d in domains)


ELEMENTS_JS = r"""
() => {
  const sel = 'a[href], button, input:not([type=hidden]), textarea, select, [role=button], [role=link], [contenteditable=""], [contenteditable=true], [role=textbox]';
  const vis = e => { const r = e.getBoundingClientRect(); const s = getComputedStyle(e);
    return r.width > 0 && r.height > 0 && s.visibility !== 'hidden' && s.display !== 'none'; };
  const label = e => {
    let t = e.getAttribute('aria-label') || '';
    if (!t && e.id) { const l = document.querySelector('label[for="' + CSS.escape(e.id) + '"]'); if (l) t = l.innerText; }
    t = t || e.innerText || e.getAttribute('placeholder') || e.getAttribute('title') || e.getAttribute('name') || '';
    if (!t && e.tagName === 'INPUT' && ['submit','button'].includes(e.type)) t = e.value || '';
    return t.replace(/\s+/g, ' ').trim().slice(0, 60);
  };
  const kind = e => e.tagName === 'A' || e.getAttribute('role') === 'link' ? 'link'
    : e.tagName === 'INPUT' ? (['submit','button','checkbox','radio'].includes(e.type) ? e.type : 'field')
    : e.tagName === 'TEXTAREA' || e.isContentEditable || e.getAttribute('role') === 'textbox' ? 'field' : e.tagName === 'SELECT' ? 'choice' : 'button';
  const meta = e => [e.type || '', e.getAttribute('autocomplete') || '', e.getAttribute('name') || '', e.id || ''].join(' ');
  return [...document.querySelectorAll(sel)].filter(vis).slice(0, 200).map((e, i) => {
    e.setAttribute('data-zb-el', String(i + 1));
    return { n: i + 1, kind: kind(e), label: label(e), meta: meta(e) };
  });
}
"""


def page_flags(page, elements):
    flags = []
    metas = " ".join(e["meta"] for e in elements).lower()
    if "password" in metas:
        flags.append("login")
    try:
        body = page.inner_text("body", timeout=3000)[:20000]
    except Exception:
        body = ""
    if "cc-" in metas or PAYMENT_TEXT.search(body):
        flags.append("payment")
    frames = " ".join(f.url for f in page.frames)
    try:
        title = page.title()
    except Exception:
        title = ""
    bot_wall = re.search(r"just a moment|attention required|access denied|are you a robot|security check", title, re.I)
    if bot_wall or CAPTCHA_SRC.search(frames) or re.search(r"\bcaptcha\b|verify you are human|are you a robot|checking your browser", body, re.I):
        flags.append("captcha")  # bot checks included: ZeroBrain never tries to get past them
    return flags, body


def describe(page):
    els = page.evaluate(ELEMENTS_JS)
    flags, body = page_flags(page, els)
    shown = []
    for e in els[:MAX_ELEMENTS]:
        sensitive = e["kind"] == "field" and (SENSITIVE_FIELD.search(e["meta"]) or SENSITIVE_FIELD.search(e["label"]))
        shown.append({"n": e["n"], "kind": e["kind"], "label": e["label"], **({"sensitive": True} if sensitive else {})})
    return {
        "ok": True,
        "url": page.url,
        "title": page.title()[:120],
        "stop": flags,
        "text": re.sub(r"\n{3,}", "\n\n", body)[:MAX_TEXT],
        "elements": shown,
        "more_elements": max(0, len(els) - MAX_ELEMENTS),
    }


LABEL_JS = "(e.getAttribute('aria-label') || e.innerText || e.getAttribute('placeholder') || e.getAttribute('title') || e.getAttribute('name') || e.value || '').replace(/\\s+/g,' ').trim()"


def goto(page, url):
    """Open an address; one retry on a network error (opening a page is safe to repeat)."""
    try:
        page.goto(url, wait_until="commit", timeout=NAV_TIMEOUT_MS)
    except Exception as e:
        if "net::" not in str(e):
            raise
        page.wait_for_timeout(1500)
        page.goto(url, wait_until="commit", timeout=NAV_TIMEOUT_MS)


def same_page(a, b):
    """The same page, ignoring a trailing slash and the #anchor."""
    norm = lambda u: (u or "").split("#")[0].rstrip("/")
    return norm(a) == norm(b)


def write_check(label, tag, posts, step, allow_writes):
    """None if the step may go ahead, else the reason it is refused.

    A save, publish or send button, or a form that posts, is refused unless ALL of these hold: the step is marked
    write, it comes from one of the owner's browser jobs (src/recipes.rs passes allow_writes; the chat tool never
    can), and the button's words are exactly one of the job's listed saves. Payment, purchase and delete buttons are
    refused always. A link only opens a page, so its words don't make it a save."""
    low = re.sub(r"\s+", " ", label or "").strip().lower()
    allowed_words = {re.sub(r"\s+", " ", w).strip().lower() for w in (allow_writes or []) if isinstance(w, str) and w.strip()}
    if MONEY_BUTTON.search(low):
        return "looks like a payment, purchase or delete button; the owner does that himself"
    if step.get("do") == "type":
        if posts and (step.get("enter") is True or not allowed_words):
            return "is in a form that sends data to the site (not a search); the owner does that himself"
        return None
    writes = posts or (tag != "A" and WRITE_BUTTON.search(low))
    if not writes:
        if step.get("write") is True:
            return "is marked as a save but is not a save button; the page changed, look again"
        return None
    if step.get("write") is True and low in allowed_words:
        return None
    if posts:
        return "is in a form that sends data to the site (not a search); the owner does that himself"
    return "looks like a publish, send or submit button; the owner does that himself"


def check_step(page, step, allow_writes=()):
    n = step.get("el", 0)  # optional: without it, the one element whose words are exactly `expect`
    expect = (step.get("expect") or "").strip().lower()
    if not isinstance(n, int) or isinstance(n, bool) or n < 0:
        fail("el, when given, is an element number from the last look")
    if not expect:
        fail("each step needs expect (words on that element), so a changed page is caught")
    loc = page.locator(f'[data-zb-el="{n}"]')
    if loc.count() != 1 or expect not in loc.evaluate("e => " + LABEL_JS).lower():
        # the number is wrong or stale: use the ONE element whose words are exactly the approved words, else refuse
        same = page.evaluate(
            "x => [...document.querySelectorAll('[data-zb-el]')].filter(e => (" + LABEL_JS + ").toLowerCase() === x).map(e => e.getAttribute('data-zb-el'))",
            expect,
        )
        if len(same) > 1:
            hrefs = {page.locator(f'[data-zb-el="{x}"]').evaluate("e => e.tagName === 'A' ? e.href : ''") for x in same}
            if len(hrefs) == 1 and "" not in hrefs:
                same = same[:1]  # the same link shown twice (menu and footer): one action
        if len(same) != 1:
            fail(f"no element on the page says exactly '{expect}'; look again" if not same else f"more than one element says '{expect}' and they do different things; look again")
        loc = page.locator(f'[data-zb-el="{same[0]}"]')
        n = int(same[0])
    info = loc.evaluate(
        "e => ({label: (e.getAttribute('aria-label') || e.innerText || e.getAttribute('placeholder') || e.getAttribute('title') || e.getAttribute('name') || e.value || '').replace(/\\s+/g,' ').trim(),"
        " meta: [e.type || '', e.getAttribute('autocomplete') || '', e.getAttribute('name') || '', e.id || ''].join(' '), tag: e.tagName, editable: !!e.isContentEditable,"
        " posts: (() => { const f = e.form || e.closest('form'); return !!f && (f.getAttribute('method') || 'get').toLowerCase() !== 'get'; })()})"
    )
    if expect not in info["label"].lower():
        fail(f"element {n} now says '{info['label'][:60]}', not '{expect}'; the page changed, look again")
    if step.get("do") not in ("click", "type"):
        fail("do must be click or type")
    why = write_check(info["label"], info["tag"], info["posts"], step, allow_writes)
    if why:
        fail(f"element {n} ('{info['label'][:40]}') {why}")
    if step.get("do") == "type":
        text_box = info["tag"] in ("INPUT", "TEXTAREA") or info.get("editable")
        if info["tag"] == "INPUT" and re.search(r"\b(checkbox|radio|file|submit|button|hidden|range|color)\b", info["meta"].split(" ")[0] or ""):
            text_box = False
        if not text_box or SENSITIVE_FIELD.search(info["meta"]) or SENSITIVE_FIELD.search(info["label"]):
            fail(f"element {n} is not a plain text field, or it asks for a password, card, PIN or code; I never type there")
        if not isinstance(step.get("text"), str) or len(step["text"]) > 500:
            fail("type needs text (at most 500 characters)")
        if step.get("mode", "replace") not in ("replace", "start"):
            fail("mode is replace or start")
    return loc


SIGNIN_SECONDS = 300


def account(req, op, domains, profile):
    """signin: a visible window on the laptop's screen at an allowed site, for the OWNER to sign in himself. Nothing
    is clicked or typed by ZeroBrain; it waits until he closes the window (or 5 minutes), and the login stays in
    ZeroBrain's own profile. signout: delete that site's cookies from the profile."""
    site = (req.get("site") or "").strip().lower().lstrip(".")
    if not site or site not in domains:
        fail(f"only these sites are allowed: {', '.join(domains)}")
    from playwright.sync_api import sync_playwright

    signal.signal(signal.SIGALRM, watchdog)
    with sync_playwright() as p:
        if op == "signout":
            signal.alarm(50)
            ctx = p.chromium.launch_persistent_context(profile, headless=True)
            try:
                ctx.clear_cookies(domain=re.compile(r"(^|\.)" + re.escape(site) + r"$"))
            finally:
                ctx.close()
            out({"ok": True, "site": site, "signed_out": True})
        if not (os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")):
            fail("this laptop has no screen for ZeroBrain's window (WSLg is off), so signing in can't open here")
        signal.alarm(SIGNIN_SECONDS + 20)
        url = req.get("url") or f"https://{site}/"
        if not allowed(url, domains):
            fail(f"only these sites are allowed: {', '.join(domains)}")
        ctx = p.chromium.launch_persistent_context(profile, headless=False, accept_downloads=False, viewport={"width": 1200, "height": 850})
        try:
            page = ctx.pages[0] if ctx.pages else ctx.new_page()
            goto(page, url)
            t0 = time.time()
            while time.time() - t0 < SIGNIN_SECONDS and any(not pg.is_closed() for pg in ctx.pages):
                time.sleep(1)
            closed = not any(not pg.is_closed() for pg in ctx.pages)
        finally:
            try:
                ctx.close()
            except Exception:
                pass
        out({"ok": True, "site": site, "window_closed": closed})


def main():
    if len(sys.argv) != 2:
        fail("usage: browser_helper.py '<json>'")
    try:
        req = json.loads(sys.argv[1])
    except json.JSONDecodeError:
        fail("input is not JSON")
    domains = [d.strip().lower().lstrip(".") for d in os.environ.get("ZB_BROWSER_DOMAINS", "").split(",") if d.strip()]
    profile, state_file = os.environ.get("ZB_BROWSER_PROFILE"), os.environ.get("ZB_BROWSER_STATE")
    if not domains or not profile or not state_file:
        fail("the browser is not set up (no allowed domains)")
    try:
        state = json.load(open(state_file))
    except (OSError, ValueError):
        state = {}
    op = req.get("op")
    if op in ("signin", "signout"):
        return account(req, op, domains, profile)
    # saves listed by one of the owner's browser jobs (src/recipes.rs); the chat tool never sends this field
    allow_writes = req.get("allow_writes") if isinstance(req.get("allow_writes"), list) else []
    js_domains = [d.strip().lower().lstrip(".") for d in os.environ.get("ZB_BROWSER_JS_DOMAINS", "").split(",") if d.strip()]
    if op == "open":
        url = req.get("url", "")
        if not allowed(url, domains):
            fail(f"only these sites are allowed: {', '.join(domains)}")
    elif op in ("look", "act"):
        url = state.get("url")
        if not url:
            fail("no page is open; open one first")
        if op == "act":
            if not same_page(req.get("url"), url):
                fail(f"the open page is {url}, not {req.get('url')}; look again")
            steps = req.get("steps")
            if not isinstance(steps, list) or not 1 <= len(steps) <= MAX_STEPS:
                fail(f"act needs 1 to {MAX_STEPS} steps")
    else:
        fail("op must be open, look or act")

    from playwright.sync_api import sync_playwright

    signal.signal(signal.SIGALRM, watchdog)
    signal.alarm(50)

    # page scripts stay off, except on sites the owner listed in BROWSER_JS_DOMAINS (apps like YouTube Studio need them)
    js = req.get("js") is True and allowed(url, js_domains)
    with sync_playwright() as p:
        ctx = p.chromium.launch_persistent_context(
            profile, headless=True, accept_downloads=False, java_script_enabled=js,  # off: no site code runs, safer and faster
            viewport={"width": 1280, "height": 900}, locale="en-US", service_workers="block",
        )
        try:
            blocked = []

            def guard(route, request):
                if request.is_navigation_request() and request.frame == request.frame.page.main_frame and not allowed(request.url, domains):
                    blocked.append(request.url)
                    return route.abort()
                if request.resource_type in ("image", "media", "font"):
                    return route.abort()  # text only: faster, and nothing is downloaded that isn't read
                return route.continue_()

            ctx.route("**/*", guard)
            ctx.on("page", lambda pg: pg.close() if len(ctx.pages) > 1 else None)  # no pop-ups
            page = ctx.pages[0] if ctx.pages else ctx.new_page()
            page.on("dialog", lambda d: d.dismiss())
            stage("launched")
            goto(page, url)
            stage("commit")
            try:
                page.wait_for_load_state("domcontentloaded", timeout=20000)
            except Exception:
                pass  # a slow page is described as far as it has loaded
            page.wait_for_timeout(1500)
            stage("loaded")
            if op == "act":
                d0 = describe(page)
                if d0["stop"]:
                    fail(f"this page is a {' / '.join(d0['stop'])} page; I stop here and the owner does it himself")
                locs = [(s, check_step(page, s, allow_writes)) for s in steps]  # check every step before doing any
                for i, (s, loc) in enumerate(locs, 1):
                    try:
                        if s["do"] == "type" and s.get("mode") == "start":
                            # put the text at the very start and keep everything after it (a description's first line)
                            loc.click(timeout=5000)
                            page.keyboard.press("Control+Home")
                            page.keyboard.type(s["text"] + "\n", delay=5)
                        elif s["do"] == "type":
                            loc.fill(s["text"], timeout=5000)
                            if s.get("enter") is True:  # submit the field, as a person pressing Enter
                                loc.press("Enter", timeout=5000, no_wait_after=True)
                                page.wait_for_timeout(2500)
                        else:
                            href = loc.evaluate("e => e.tagName === 'A' && e.href ? e.href : ''")
                            if href:
                                # a plain link: open its address (same site checks), as reliable as a click
                                if not allowed(href, domains):
                                    fail(f"step {i} links to {href[:120]}, which is not an allowed site; nothing more was done")
                                goto(page, href)
                            else:
                                loc.click(timeout=5000, no_wait_after=True)
                            page.wait_for_timeout(2000)
                    except Exception as e:
                        done = f"steps 1-{i - 1} were done; " if i > 1 else "nothing was done; "
                        fail(f"step {i} failed ({type(e).__name__}: {str(e).splitlines()[0][:100] if str(e) else ''}); {done}look again")
                    if blocked:
                        fail(f"step {i} tried to open {blocked[0][:120]}, which is not an allowed site; it was blocked and nothing more was done")
                try:
                    page.wait_for_load_state("domcontentloaded", timeout=10000)
                except Exception:
                    pass  # a slow page is still described as it is now
            if not allowed(page.url, domains):
                fail(f"the page tried to go to {page.url[:120]}, which is not allowed; nothing more done")
            res = describe(page)
            stage("described")
            json.dump({"url": page.url}, open(state_file, "w"))
            out(res)
        finally:
            ctx.close()


if __name__ == "__main__":
    try:
        main()
    except SystemExit:
        raise
    except Exception as e:  # a crash is reported, never a half-done action claimed
        fail(f"browser error: {type(e).__name__}: {str(e)[:200]}")
