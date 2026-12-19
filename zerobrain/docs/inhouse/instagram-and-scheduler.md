# In-house ManyChat and Buffer for ZeroBrain

Plan written 19 Dec 2026. Nothing here is built yet. Goal: replace ManyChat (comment-to-DM, keyword replies,
lead capture, AI replies) and Buffer (post queue and timed publishing) with features of ZeroBrain, running on the
Cloudflare Worker so they work with the laptop off, controlled from Telegram with tap buttons.

Every number below comes from the platform's own developer docs as read on 19 Dec 2026, with the source URL in
the tables. Where the docs did not give a number, this file says so. Re-check before building: platforms change
these often.

## 0. The one finding that shapes everything

1. **Instagram comment webhooks need Meta App Review.** Meta's webhooks page says: "Advanced Access is required to
   receive comments and live_comments webhook notifications", and Advanced Access needs App Review and Business
   Verification. So on day one ZeroBrain cannot be *told* about new comments. It can still *ask*: with Standard
   Access on his own account, the Worker's every-minute cron reads the comments on his recent reels and answers the
   new ones. Same result, up to about a minute later. Webhooks become an upgrade after review, not a blocker.
2. **The Meta app must be switched to Live for public results.** Meta's app modes page: "Any data generated while an
   app is in Development mode, such as test posts, can only be seen by role users." A post published from an app in
   Development mode would be invisible to his followers, and the webhooks page says "Your app must be set to Live in
   the App Dashboard for Meta to send webhook notifications." In Live mode, "permissions with Standard Access can
   only be requested from role users", which is fine because the only user is him. The docs did not say in plain
   words whether an app with only Standard Access can go Live without App Review; the App Review page says review
   is not required "when your app serves only a business you own or manage". Test this first (see section 6).
3. **X has no free tier any more.** The X pricing page lists pay-per-use only: creating a post costs $0.015, and a
   post *with a URL* costs $0.200. His X posts end with mrarealestatebd.com, so 5 a day would cost about $30 a
   month, the price of ManyChat. Default plan: X stays one tap and manual (section 3.6).
4. **Instagram only takes JPEG.** "JPEG is the only supported image format." MRA visuals are PNG today, so they are
   converted before upload.

## 1. What exists today (read from the repo)

- `edge/src/index.ts`: the Worker. Routes `/tg/webhook`, `/edge/*` (keyed with `EDGE_KEY`), `/health`. The
  `scheduled()` handler runs every minute (`crons = ["* * * * *"]`) and calls `sweep`, `learnJob`, `workJob`.
  D1 binding `DB`, Workers AI binding `AI`. Tables are created on demand (`CREATE TABLE IF NOT EXISTS`), so a deploy
  needs no manual migration. Telegram file downloads use `/file/bot<TOKEN>/<path>`, so a Telegram file URL contains
  the bot token and must never be handed to Meta or anyone else.
- `edge/src/engines.ts`, `docs/AUTONOMY.md`: the engine router, token ledger (`eng_calls`), verifier and 👍/👎
  learning. New AI replies plug into this.
- `edge/src/buttons.ts`: inline buttons with callback data `fb:`, `c:<command>`, `p:<prompt>`, 64-byte limit.
- `edge/src/learn.ts`, `learnloop.ts`: lessons (`lesson-<topic>` facts) and nightly learning from 👎 and /fix.
- `src/skills/posts.rs` with `skills/mra-written-posts/skill.json`: daily X, Threads, LinkedIn drafts at 15:00,
  every rule enforced by code (no dashes, length, banned words, CTA, unverifiable numbers, repeats).
- `skills/mra-visual-posts`: 1080 x 1350 statics and carousels, owner approves the final image.
- Cloudflare R2 is not enabled on his account yet (per the channel notes of 12 Dec), so there is no media storage.

## 2. Tool 1: ManyChat replacement ("DM desk")

### 2.1 What it does

- Someone comments a keyword (for example `PRICE`, `GULSHAN`, `CALC`) on a reel or post. ZeroBrain sends them one
  private DM with the link or details he wrote for that keyword, and optionally a short public reply ("Sent you a
  DM"). Only comments that contain an active keyword get anything.
- Someone DMs a keyword. Same template answer.
- Someone DMs a question. ZeroBrain drafts an answer from his notes with the free engines. Clear, safe answers can
  go out (once he turns that on); anything unclear or risky goes to him on Telegram with buttons first.
- Names, handles, areas, budgets and phone numbers people choose to send become lead rows, with a Telegram ping.

### 2.2 Flow

```
Instagram comment ──► (day 1) cron polls /media + /comments every minute     ┐
                  └─► (after App Review) POST /meta/webhook (comments)       ├─► ig_events (dedupe by comment id)
Instagram DM ──────► POST /meta/webhook (messages) or cron polls Conversations ┘
ig_events ─► keyword match? ─ yes ─► template ─► private reply (comment) or Send API (DM) ─► log, count
                         └─ no (DM only) ─► engines draft + code guard ─► safe and auto on? ─► send
                                                                     └─► Telegram card: ✅ Send / ✏️ Edit / ❌ Skip
any message with contact details or a stated need ─► leads row ─► Telegram "New lead" card
```

### 2.3 Keyword to reply

- `ig_triggers` rows hold: keyword (one word or short phrase), match mode (`word` by default, so `price` matches
  "Price?" and "price pls" but not "priceless"), scope (all media, or one media id), the DM text he wrote, an
  optional link, up to 3 public-reply variants, active flag, hit count.
- Matching is code, not a model: lowercase, strip punctuation and emoji, also accept the Bangla spelling he adds as
  a second keyword. First active trigger by priority wins. No match on a comment means no action at all.
- The DM text is his own words, sent as written. No model touches a keyword reply, so a keyword answer can never
  invent a price.
- Public replies rotate between his variants so the account does not post the same sentence a hundred times.
- From Telegram: `/trigger add PRICE | Here is the price list for Bashundhara: <link>`, `/triggers` (list with
  ⏸ and 🗑 buttons), `/trigger stats`. Adding a trigger also offers "Apply to: all reels / latest reel" buttons.

### 2.4 Platform rules the design respects

- A private reply is one message per comment, within 7 days of the comment ("Only one message can be sent to the
  commenter"). Live comments only during the broadcast. Rate limit 750 private replies per hour on post and reel
  comments.
- After a private reply, further messages are allowed only if the person writes back, inside the 24-hour window.
- The 24-hour standard messaging window applies to all DMs. The Human Agent tag gives 7 days, but Meta says it is
  "for manual human replies", so ZeroBrain uses it only for a reply he typed or edited himself, never for an
  automated one.
- Meta's policy recommends telling people when a chat is automated, and requires it where the law does. The first
  automated DM to a person carries one short line, for example "Auto reply from MRA. A person reads every chat."
- Bots must "respond to user input within 30 seconds" (Meta policy). Keyword DMs from webhooks meet this. Polled
  comments are private replies, not answers to DMs, so the poll delay is fine there. AI drafts that wait for his
  approval are a human reply; set the account's response setting to hybrid as the policy describes.
- No spam: ZeroBrain never starts a DM with someone who did not comment a keyword or write first, never DMs
  followers in bulk, honours `stop` / `unsubscribe` (sets `opted_out`, sends nothing more), and logs every send.
- Messages from non-followers land in his Requests folder (Meta's words); that is normal.

### 2.5 AI replies with his lessons and approval rules

- Engine call goes through the existing router (`engines.ts`) with a new task kind `dm` mapped to `write` rules,
  so it is counted in `eng_calls` and judged like any other answer.
- Context: notes tagged for DMs (`mem_facts` with tag `mra-dm`: listings he has published, office hours, the
  calculator link, what MRA does and does not do), the lessons picked by `pickLessons`, the last 6 messages of that
  conversation. Prompt rules come from a new `skills/mra-dm-replies/skill.json` (banned words reused from
  `mra-written-posts`).
- The engine must answer JSON: `{reply, needs_owner, why, facts_used, lead:{name, phone, area, budget, need}}`.
- A code guard (a TypeScript mirror of the number check in `posts.rs`) then decides, not the model:
  - any price, size, number, date, "available", "booked", "guaranteed", legal or tax claim in the reply must appear
    word for word in one of the `facts_used` notes, otherwise `needs_owner`;
  - banned words, over 1000 bytes (the Send API text limit), a link not on his allowlist, or an empty
    `facts_used` on a factual question: `needs_owner`;
  - the person seems angry, asks for a call or a visit, mentions money transfer, or writes in a way the model marks
    unclear: `needs_owner`.
- `needs_owner` sends him a Telegram card: who wrote, their message, the draft, why it was held, how many hours are
  left in the 24-hour window, buttons ✅ Send, ✏️ Edit (Telegram reply box; his text is sent as written and tagged
  human), ❌ Skip, 🔇 Stop auto for this chat. Callback data like `dm:ok:<id>` stays under 64 bytes.
- Auto-send is **off** at first: every AI draft waits for his tap. `/dm auto on` lets drafts that passed the
  guard go out; he can turn it off any time. Keyword templates are always automatic.
- Learning: ✅ unchanged sets the ledger verdict to 1; ✏️ Edit sets 0 and stores his text as a `/fix` style
  correction, so the nightly learning run turns his edits into lessons. ❌ Skip sets 0 with reason. This is the same
  loop as 👍/👎 today.

### 2.6 Lead capture

- `leads` table in D1: source (comment, dm), platform, handle, IG-scoped id, name, phone, email, area, budget,
  need, first message, trigger keyword, status (new, contacted, closed), created time.
- Filled from what the person wrote (code finds phone numbers and emails; the engine's `lead` field fills area,
  budget, need). Only what they chose to send is stored. ZeroBrain asks for a phone number only if his template
  says to.
- Telegram: "🟢 New lead: @handle, Bashundhara, 1.2 crore budget (their words)" with buttons Open chat, Mark
  contacted. `/leads` lists the week; `/leads csv` sends a CSV file.
- Sheet or CRM sync is optional and second: the laptop daemon (when on) pulls new leads from a keyed
  `/edge/social/leads` endpoint into his sheet or MRA CRM; or a Google Apps Script web app he owns receives them.

## 3. Tool 2: Buffer replacement ("post queue")

### 3.1 What it does

- He sends a photo, an album, or a video to the bot with a caption (or the daily written posts come out of
  `posts.rs`), picks platforms and a time with buttons, and the Worker publishes at that time with the laptop off,
  then reports links back.

### 3.2 Telegram flow

1. He sends media plus text, or `/schedule <text>`. The Worker stores the media in R2 (copying it from Telegram
   server-side, so the bot token never leaves the Worker) and makes a draft.
2. Card: platform toggles `[IG ✅] [FB ✅] [Threads] [LinkedIn] [X] [TikTok]`, time chips `[Tonight 20:00]
   [Tomorrow 09:00] [Pick time]`, and `[Preview]`. Each platform gets its own caption: the engines adapt his text,
   then the same code rules as `posts.rs` check it (Threads no hashtags, X 220 characters, CTA present, no dashes,
   no unverifiable numbers). Failing captions are fixed or shown to him.
3. `✅ Queue` saves it. He gets "Queued for Fri 20:00 on IG, FB" with `[Post now] [Change time] [Cancel]`.
4. `/queue` lists the next 10 with the same buttons. `/queue week` shows a day-by-day list.
5. The daily 15:00 written posts get a `📤 Queue these` button: the laptop sends them to a keyed
   `POST /edge/social/queue` and he picks times once for the batch (for example X 10:00, Threads 13:00, LinkedIn
   09:00 next day).
6. When the laptop is on, Telegram updates reach the laptop first, so the laptop passes `/schedule`, `/queue`,
   `/trigger`, `/dm`, `/leads` and their buttons straight to the Worker (same pattern as the cloud commands).

### 3.3 Publishing at the time

- Cron each minute: `SELECT ... FROM sched_posts WHERE state = 'queued' AND due_at <= now LIMIT 3`, then one step per
  platform per tick, saved after every step, so a tick that dies halfway never repeats a step:
  - **Instagram image or carousel**: create item containers, then the carousel container, then (next tick) check
    `status_code`; `FINISHED` means `media_publish`; then read the permalink. Containers expire after 24 hours.
    Meta asks to check status "once per minute, for no more than 5 minutes", which matches the cron.
  - **Instagram reel**: container with `media_type=REELS` and `video_url` (an R2 link), same status checks.
  - **Facebook Page**: text or link post on `/page_id/feed`, photo on `/page_id/photos` with `url`, reel through
    `/page_id/video_reels` (start, upload by `file_url`, finish with `video_state=PUBLISHED`).
  - **Threads**: create a container on the Threads API, then publish it on a later tick.
  - **LinkedIn**: register the image, upload it, then `POST /v2/ugcPosts` as his personal profile.
  - **X and TikTok**: see 3.6.
- Media links: the Worker serves `/m/<random 32 characters>` from R2, valid until the post is published plus one
  day, then deleted. Meta fetches media from a public URL "at the time of the publishing attempt". Facebook's
  `file_url` host must allow the `facebookexternalhit/1.1` user agent in robots.txt, so the Worker serves a
  robots.txt that allows it.
- Before publishing on Instagram, `GET /<IG_ID>/content_publishing_limit` checks the quota.

### 3.4 Report back

- One Telegram message per post: "✅ Published 20:00: IG <link>, FB <link>. ❌ LinkedIn: token expired" with
  `[🔁 Retry LinkedIn]`. A daily line in the morning brief: "Today: 3 queued, 2 published yesterday, 1 failed".

### 3.5 Failure handling

- Retries: a network or 5xx error retries after 1, 5 and 15 minutes, then marks the platform failed and tells him.
  A 4xx error (bad media, caption too long, policy) does not retry; it tells him what Meta said.
- Never publish twice: the container id or post id is saved before the next step; before any retry of a publish
  step, the Worker reads his latest media to see if it already went out.
- Quota: if the platform limit is reached, the post waits and he is told.
- Laptop off: nothing here needs the laptop. Laptop on: same Worker path, so there is one publisher, not two.
- **Tokens** (stored encrypted in D1 with a key held as a Worker secret, because refreshed tokens change and Worker
  secrets cannot be updated from inside the Worker):
  - Instagram (Instagram Login): long-lived token "valid for 60 days", refreshed with
    `GET graph.instagram.com/refresh_access_token?grant_type=ig_refresh_token` once it is "at least 24 hours old
    but has not expired". The Worker refreshes every 7 days.
  - Facebook Page: a Page token made from a long-lived user token "do[es] not have an expiration date" but can be
    invalidated (password change, removed role). The Worker checks it daily with a cheap read.
  - Threads: long-lived 60 days, refreshed with `grant_type=th_refresh_token` once 24 hours old. Refreshed weekly.
    "Tokens that have not been refreshed in 60 days will expire and can no longer be refreshed."
  - LinkedIn: access tokens are valid 60 days; programmatic refresh tokens are only for "approved Marketing Developer
    Platform (MDP) partners". So he re-authorises every 60 days: a Telegram reminder 7 days and 1 day before, with a
    button that opens the Worker's own `/oauth/linkedin/start` page.
  - Any token that fails: that platform is paused (posts wait, nothing is lost), he gets one message with what to do.
- OAuth: the Worker exposes `/oauth/<platform>/start` and `/oauth/<platform>/callback`. Start only works with a
  one-time code the Worker sends him on Telegram, valid 10 minutes, so no one else can connect an account. Tokens
  are never pasted into Telegram.

### 3.6 X and TikTok

- **X**: no free tier on the pricing page (pay-per-use, $0.015 per post, $0.200 per post with a URL, and a spending
  limit can be set). Default: at the time, ZeroBrain sends him the ready X post with an `[Open in X]` button that
  opens X's post composer with the text filled in; he taps Post. Optional paid mode only if he says yes and sets a
  spending limit; posts without links would cost $0.015 each.
- **TikTok**: until the app passes TikTok's Content Posting API audit, "every direct post is restricted to private
  viewing". Day one: no TikTok publishing, or send the video as a draft to his TikTok inbox (scope `video.upload`,
  at most 5 pending drafts in 24 hours) so he finishes it in the app. Direct posting only after the audit.

## 4. Platform tables

### 4.1 Instagram (choose Instagram API with Instagram Login: no Facebook Page link needed, one token)

| Feature | API and endpoint | Permission | Review needed for his own account? | Limits (from docs) | Cost | Source |
|---|---|---|---|---|---|---|
| Read comments (polling) | `GET /<IG_MEDIA_ID>/comments` on graph.instagram.com | instagram_business_basic, instagram_business_manage_comments | No: Standard Access if you "own or manage the accounts and have added them to your app" | Business Use Case limit: "Calls within 24 hours = 4800 * Number of Impressions"; no per-endpoint number given | Free | developers.facebook.com/docs/instagram-platform/comment-moderation, /overview |
| Comment webhook | `comments` field, `POST /me/subscribed_apps` | same | **Yes**: "Advanced Access is required to receive comments and live_comments webhook notifications"; app must be Live; account must be public | Batches of up to 1000 updates; retries for 36 hours | Free | developers.facebook.com/docs/instagram-platform/webhooks |
| Private reply to comment | `POST /<IG_ID>/messages` with `recipient.comment_id` | instagram_business_basic, instagram_business_manage_comments | No (Standard Access, own account); test it | 1 message per comment, within 7 days; 750 per hour on post and reel comments | Free | developers.facebook.com/docs/instagram-platform/private-replies, /overview |
| Public reply | `POST /<IG_COMMENT_ID>/replies` | instagram_business_manage_comments | No | Not stated | Free | /comment-moderation |
| DM webhook | `messages`, `messaging_postbacks` fields | instagram_business_manage_messages | Docs require Live mode; they do not say Advanced Access is needed for messages (only for comments). Test whether DMs from non-role users arrive with Standard Access; if not, poll | Not stated | Free | /webhooks |
| Send DM | `POST graph.instagram.com/<IG_ID>/messages` | instagram_business_basic, instagram_business_manage_messages | No for own account ("Standard Access is enough if you own or manage those accounts ... though some features may not work until Advanced Access is granted") | 24-hour window; Human Agent tag 7 days for manual replies; text up to 1000 bytes; Send API 100 per second for text, 10 per second audio or video; Conversations API 2 per second | Free | /instagram-api-with-instagram-login/messaging-api, /overview |
| Publish image, carousel, reel, story | `POST /<IG_ID>/media` then `/media_publish` | instagram_business_basic, instagram_business_content_publish | No for own account (Standard Access) | Guide says "100 API-published posts within a 24-hour moving period", its Limitations section says 50; check `content_publishing_limit`. Carousel counts as 1, up to 10 items, cropped to the first item's ratio. JPEG only. No shopping tags, branded content tags or filters. Containers expire in 24 hours | Free | developers.facebook.com/docs/instagram-platform/content-publishing |
| Token | Instagram User token | instagram_business_basic | No | Short-lived 1 hour; long-lived 60 days, refreshable when at least 24 hours old | Free | /overview, /reference/refresh_access_token |

App Review for Advanced Access needs: business verification, a screencast per permission, at least one successful
call per permission, a 1024 x 1024 icon, privacy policy URL, category and business email (Meta's App Review page).

### 4.2 Facebook Page

| Feature | API | Permission | Review for own Page? | Limits | Cost | Source |
|---|---|---|---|---|---|---|
| Text, link, photo post | `POST /page_id/feed`, `/page_id/photos` | pages_manage_posts, pages_read_engagement (+ pages_manage_engagement, pages_read_user_engagement) | No for a Page he manages (Standard Access, role user); docs did not state this for Pages in so many words | Native scheduling: `scheduled_publish_time` between 10 minutes and 30 days ahead. No posting limit stated | Free | developers.facebook.com/docs/pages-api/posts |
| Reel | `/page_id/video_reels` start, upload, finish | pages_show_list, pages_read_engagement, pages_manage_posts | Same | 30 API-published reels per 24 hours; 3 to 90 seconds; 9:16; 1080 x 1920 recommended | Free | developers.facebook.com/docs/video-api/guides/reels-publishing |
| Private reply to Page comment | `POST /PAGE-ID/messages` with `comment_id` | pages_messaging (+ comment read permission) | Not stated for own Page; test | 1 message per comment, within 7 days | Free | developers.facebook.com/docs/messenger-platform/instagram/features/private-replies |
| Token | Page token from a long-lived user token | | | User token about 60 days; Page token has no expiry date but can be invalidated | Free | developers.facebook.com/docs/facebook-login/guides/access-tokens/get-long-lived |

Note: one Meta app can use Instagram Login or Facebook Login for Instagram "but not both". Use Instagram Login for
Instagram and Facebook Login only for the Page (pages_* permissions). If that mix is refused in the dashboard,
make a second app for the Page.

### 4.3 Threads

| Feature | API | Permission | Review | Limits | Cost | Source |
|---|---|---|---|---|---|---|
| Publish text, image, video, carousel | Threads API container then publish | threads_basic, threads_content_publish | Docs read did not say; Meta's general rule (Standard Access for role users) should cover his own profile. Test | 250 posts per 24 hours (carousel counts 1), 1000 replies, 100 deletes; text 500 characters; carousel 2 to 20 items; images JPEG or PNG up to 8 MB; video up to 300 seconds, 1 GB | Free | developers.facebook.com/docs/threads/overview |
| Token | long-lived | | | 60 days, refresh with `th_refresh_token` when 24 hours old | Free | developers.facebook.com/docs/threads/get-started/long-lived-tokens |

### 4.4 LinkedIn

| Feature | API | Permission | Review | Limits | Cost | Source |
|---|---|---|---|---|---|---|
| Post as his personal profile | `POST https://api.linkedin.com/v2/ugcPosts` (Share on LinkedIn product) | w_member_social | No: added from the Products tab of his app | 150 requests per member per UTC day; image and video by register then upload | Free | learn.microsoft.com/en-us/linkedin/consumer/integrations/self-serve/share-on-linkedin |
| Post as an MRA company page | Community Management API | (organization posting scopes) | **Yes**: "only available to registered legal organizations for commercial use cases only", business email, Page super admin verifies, Development tier then Standard tier with screen recording; a rejected app cannot re-apply | Not stated on that page | Free | learn.microsoft.com/en-us/linkedin/marketing/community-management-app-review |
| Token | OAuth 2.0 | | | 60 days; refresh tokens only for approved MDP partners, so re-authorise every 60 days | Free | learn.microsoft.com/en-us/linkedin/shared/authentication/programmatic-refresh-tokens |

### 4.5 X

| Feature | API | Permission | Review | Limits | Cost | Source |
|---|---|---|---|---|---|---|
| Create post | X API v2 | OAuth user context | Developer account and payment card | Pay-per-use; no post cap stated; reads capped at 3 million per month | $0.015 per post; $0.200 per post with URL; $20 credit offered to new users after a first purchase | docs.x.com/x-api/getting-started/pricing |
| Manual fallback | X post composer link | none | none | none | Free | |

### 4.6 TikTok

| Feature | API | Permission | Review | Limits | Cost | Source |
|---|---|---|---|---|---|---|
| Direct post | `/v2/post/publish/video/init/` | video.publish | **Audit** needed for public posts; before it "every direct post is restricted to private viewing" | 6 requests per minute per user token; a daily cap exists (error `spam_risk_too_many_posts`) but no number given; caption up to 2200 UTF-16 runes; `PULL_FROM_URL` needs a verified domain | Not stated (no price on the page) | developers.tiktok.com/doc/content-posting-api-get-started, /content-posting-api-reference-direct-post |
| Draft to his inbox | upload as draft | video.upload | Scope approval needed; the page did not mention an audit | At most 5 pending drafts per 24 hours | Not stated | developers.tiktok.com/doc/content-posting-api-get-started-upload-content |

### 4.7 Cloudflare side

Everything runs on what he already has: Worker, D1, cron, Workers AI. New: R2 for media (he must enable it; the
docs read today were not checked for R2's free allowance, so confirm it in his dashboard). The Workers free plan
limits outgoing requests per run, so each cron tick does a few steps and saves state.

## 5. D1 tables (created on demand, mirrored in `edge/schema.sql`)

```sql
CREATE TABLE IF NOT EXISTS social_accounts (platform TEXT PRIMARY KEY, account_id TEXT, name TEXT, token_enc TEXT,
  expires_at INTEGER, refreshed_at INTEGER, status TEXT NOT NULL DEFAULT 'ok', note TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS ig_triggers (id INTEGER PRIMARY KEY AUTOINCREMENT, keyword TEXT NOT NULL, mode TEXT NOT NULL DEFAULT 'word',
  media_id TEXT, dm_text TEXT NOT NULL, link TEXT, public_replies TEXT NOT NULL DEFAULT '[]', priority INTEGER NOT NULL DEFAULT 0,
  active INTEGER NOT NULL DEFAULT 1, hits INTEGER NOT NULL DEFAULT 0, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS ig_events (id INTEGER PRIMARY KEY AUTOINCREMENT, platform TEXT NOT NULL, kind TEXT NOT NULL,
  ext_id TEXT NOT NULL UNIQUE, media_id TEXT, user_id TEXT, username TEXT, text TEXT NOT NULL, at INTEGER NOT NULL,
  state TEXT NOT NULL DEFAULT 'new', trigger_id INTEGER, reply TEXT, err TEXT);          -- new|replied|held|skipped|failed
CREATE TABLE IF NOT EXISTS ig_chats (user_id TEXT PRIMARY KEY, username TEXT, last_in INTEGER, last_out INTEGER,
  disclosed INTEGER NOT NULL DEFAULT 0, opted_out INTEGER NOT NULL DEFAULT 0, auto INTEGER NOT NULL DEFAULT 1, lead_id INTEGER);
CREATE TABLE IF NOT EXISTS dm_held (id INTEGER PRIMARY KEY AUTOINCREMENT, event_id INTEGER NOT NULL, draft TEXT NOT NULL,
  why TEXT NOT NULL, eng_row INTEGER, state TEXT NOT NULL DEFAULT 'wait', at INTEGER NOT NULL);  -- wait|sent|edited|skipped|expired
CREATE TABLE IF NOT EXISTS leads (id INTEGER PRIMARY KEY AUTOINCREMENT, source TEXT NOT NULL, platform TEXT NOT NULL,
  handle TEXT, user_id TEXT, name TEXT, phone TEXT, email TEXT, area TEXT, budget TEXT, need TEXT, first_text TEXT,
  keyword TEXT, status TEXT NOT NULL DEFAULT 'new', synced INTEGER NOT NULL DEFAULT 0, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS sched_posts (id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL,   -- text|image|carousel|reel
  platforms TEXT NOT NULL, captions TEXT NOT NULL, media TEXT NOT NULL DEFAULT '[]', due_at INTEGER NOT NULL,
  state TEXT NOT NULL DEFAULT 'draft', origin TEXT NOT NULL, at INTEGER NOT NULL);          -- draft|queued|publishing|done|partial|failed|cancelled
CREATE TABLE IF NOT EXISTS sched_results (post_id INTEGER NOT NULL, platform TEXT NOT NULL, step TEXT NOT NULL,
  container_id TEXT, ext_id TEXT, permalink TEXT, attempts INTEGER NOT NULL DEFAULT 0, next_at INTEGER, err TEXT,
  PRIMARY KEY (post_id, platform));
CREATE TABLE IF NOT EXISTS media_links (key TEXT PRIMARY KEY, r2_key TEXT NOT NULL, mime TEXT NOT NULL, expires_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS sched_due ON sched_posts(state, due_at);
CREATE INDEX IF NOT EXISTS ig_events_state ON ig_events(state, at);
```

Polling cursors (last comment time per media, last seen message per conversation) live in the existing `kv` table.
Housekeeping in the existing sweep: events older than 90 days, results older than 30 days, expired media links.

## 6. What he must set up himself (his accounts, his tokens; ZeroBrain only describes)

1. Instagram account is a **professional** account (Business or Creator) and **public** (needed for comment
   notifications).
2. A Meta developer account and one app of type Business at developers.facebook.com. Add the Instagram product with
   "API setup with Instagram login", add his Instagram account as a tester and accept the invite, and give the app a
   privacy policy URL (a page on mrarealestatebd.com), icon, category and contact email so it can be switched to
   Live. Webhook callback URL `https://<worker>/meta/webhook` and a verify token of his choice.
3. Switch the app to **Live** and check that his own permissions still work (first test of the build). If Meta
   refuses Live without review, publishing stays private to him until review, and the plan moves review earlier.
4. For Facebook Page posting: Facebook Login for Business with the pages_* permissions (same app if the dashboard
   allows, else a second app). He must have full control of the Page. If the Page asks for Page Publishing
   Authorization, finish it.
5. For Threads: add the Threads use case to a Meta app and add his Threads profile as a tester.
6. LinkedIn: an app at linkedin.com/developers tied to his MRA LinkedIn Page, add "Share on LinkedIn" and "Sign In
   with LinkedIn using OpenID Connect". Company page posting only if he applies for Community Management API as a
   registered business.
7. Cloudflare: enable R2 and create a bucket (the connector here cannot deploy code; he deploys with wrangler as in
   `docs/GO_LIVE.md`). New Worker secrets: `META_APP_ID`, `META_APP_SECRET`, `META_VERIFY_TOKEN`, `SOCIAL_KEY`
   (encrypts tokens in D1), `LINKEDIN_CLIENT_ID`, `LINKEDIN_CLIENT_SECRET`, optional `THREADS_APP_SECRET`.
8. Later, for comment webhooks and wider DM features: Meta Business Verification (registered business documents)
   and App Review with screencasts. Meta's docs give no review timeline.
9. Optional: TikTok developer app and audit; X developer account with a spending limit if he ever wants paid X posts.

He connects each account once through the Worker's `/oauth/<platform>/start` link with the one-time code from
Telegram. He never pastes tokens into chat.

## 7. Files this would add or touch

New:
- `edge/src/social.ts`: schema, encrypted token store (WebCrypto AES-GCM), OAuth start and callback, refresh job.
- `edge/src/meta.ts`: Instagram, Facebook Page and Threads clients (comments, private replies, Send API, containers,
  publish, status, limits), webhook verify and `X-Hub-Signature-256` check with the app secret.
- `edge/src/linkedin.ts`: image register and upload, `ugcPosts`.
- `edge/src/dmdesk.ts`: comment poller, trigger matching, keyword replies, AI drafts through `engines.ts`, the
  reply guard, held-draft cards, opt-out, lead extraction.
- `edge/src/postqueue.ts`: drafts, caption checks, the per-platform publish state machine, retries, reports.
- `edge/test/dmdesk.test.ts`, `edge/test/postqueue.test.ts`, `edge/test/guard.test.ts` with mocked Graph API.
- `skills/mra-dm-replies/SKILL.md` and `skill.json`: DM rules, banned words, allowed links, disclosure line.

Touched:
- `edge/src/index.ts`: routes `/meta/webhook` (GET verify, POST events), `/m/<key>` and `/robots.txt`,
  `/oauth/*`, keyed `/edge/social/queue`, `/edge/social/leads`, `/edge/social/cmd`; `scheduled()` adds
  `socialJob` (poll, publish, refresh); command handling for `/schedule /queue /trigger /dm /leads /social`.
- `edge/src/buttons.ts`: callback prefixes `dm:`, `sc:`, `tr:`; a "📣 Social" row in the menu.
- `edge/src/logic.ts`: `HELP_TEXT`, routing of the new commands as cloud commands.
- `edge/src/engines.ts`: task kind `dm` (or map it to `write`).
- `edge/schema.sql`, `edge/wrangler.toml` (R2 binding, secret names in comments), `edge/wrangler.live.toml`,
  `edge/wrangler.test.toml`.
- `src/skills/posts.rs`: "Queue these" output that posts the approved drafts to `/edge/social/queue`.
- `src/telegram.rs` or `src/dispatch.rs`: pass the social commands and their buttons to the Worker when the laptop
  has the update.
- `docs/AUTONOMY.md` and `README.md`: a short section and the new commands.

## 8. Risks

- **Instagram account restriction.** Automated DMs that look like spam can get the account limited. Keyword-only
  triggers, one DM per comment, varied public replies, opt-out, no cold DMs and a disclosure line keep it within
  Meta's rules, but Meta's enforcement is not published as numbers.
- **Wrong facts in an AI reply** (a price, availability, a legal promise). Mitigated by the code guard and approval
  by default; keyword replies use only his text.
- **Review dependency.** Comment webhooks need Advanced Access, which needs Business Verification. Polling covers
  this, at up to a minute's delay and some API calls; the Business Use Case limit scales with his impressions, so a
  quiet day gives fewer calls. Poll only the latest few posts every minute and older ones every 15 minutes.
- **Live mode uncertainty.** If Meta does not let a Standard-Access-only app go Live, posts made through the API are
  visible only to him. Test on day one with a throwaway post.
- **Token expiry.** Handled by refresh jobs and reminders; LinkedIn needs his tap every 60 days.
- **Media.** JPEG only on Instagram; carousels crop to the first item (make the first slide 4:5); Telegram limits how
  large a file a bot can download through the normal Bot API (I could not load that part of Telegram's docs today,
  so check the size before relying on it for long reels); for big videos the laptop can upload to R2 instead.
- **Leaking the bot token.** Never pass a Telegram file URL to any platform; always copy to R2 first.
- **Personal data.** Leads hold phone numbers. Keep them in D1 only, show them only in his private chat, delete on
  request, and do not send them to engines beyond the conversation being answered.
- **X cost** if paid mode is ever turned on; keep a spending limit.
- **TikTok** stays manual or draft-only until audit.
- **Doc drift.** Instagram's own guide gives both 50 and 100 posts per 24 hours; the code reads the live limit.

## 9. First-weekend build list

Before Saturday (him, about 1 to 2 hours): steps 1, 2, 3, 6 and 7 of section 6.

Saturday (DM desk, laptop off works):
1. `social.ts`: tables, token encryption, Instagram OAuth start and callback, weekly refresh, `/social` status card.
2. `meta.ts`: list recent media, list comments, private reply, public reply, Send API. Webhook verify and signature
   check, ready for later.
3. `dmdesk.ts`: comment poller in the cron (latest 5 posts each minute, 20 older every 15 minutes), trigger
   matching, keyword private replies with rotation, opt-out, disclosure, `/trigger add|list|off|stats`.
4. DM webhook (`messages`) with keyword replies; if Standard Access does not deliver DMs, poll conversations.
5. Leads: extraction from comments and DMs, Telegram ping, `/leads`, `/leads csv`.
6. Tests with mocked Graph API; one real test: comment the keyword from a second account, get the DM.

Sunday (post queue):
7. R2 bucket binding, `/m/<key>` links, copying Telegram media to R2, PNG to JPEG handled by sending images to the
   bot as photos (Telegram stores photos as JPEG) or converting on the laptop.
8. `/schedule` and `/queue` cards with platform and time buttons; caption checks reused from the posts rules.
9. Publisher state machine for Instagram image, carousel and reel; Facebook Page photo and text; Threads text and
   image; LinkedIn text and image; X as an `[Open in X]` reminder at the time.
10. Reports, retries, quota check, token alerts, and the "📤 Queue these" button on the daily written posts.

Next week: AI DM drafts with the guard, held-draft cards and learning from his edits; Facebook Page reels and
Page comment replies; lead sync to his sheet or CRM; then Business Verification and App Review for comment
webhooks; TikTok drafts if he wants them.

Effort estimate (Claude Code doing the coding, his time for setup): about 2 days of build for the keyword DM desk
and the queue for IG, FB, Threads and LinkedIn; about 1 more day for AI replies with approval and lead sync; App
Review and Business Verification take as long as Meta takes (no number in the docs).

## Sources read (19 Dec 2026)

- https://developers.facebook.com/docs/instagram-platform/private-replies/
- https://developers.facebook.com/docs/instagram-platform/content-publishing/
- https://developers.facebook.com/docs/instagram-platform/webhooks
- https://developers.facebook.com/docs/instagram-platform/overview
- https://developers.facebook.com/docs/instagram-platform/instagram-api-with-instagram-login/messaging-api
- https://developers.facebook.com/docs/instagram-platform/comment-moderation
- https://developers.facebook.com/documentation/instagram-platform/app-review
- https://developers.facebook.com/documentation/instagram-platform/reference/refresh_access_token
- https://developers.facebook.com/documentation/development/build-and-test/app-modes
- https://developers.facebook.com/documentation/business-messaging/messenger-platform/policy
- https://developers.facebook.com/docs/messenger-platform/instagram/features/private-replies/
- https://developers.facebook.com/docs/pages-api/posts
- https://developers.facebook.com/docs/video-api/guides/reels-publishing
- https://developers.facebook.com/docs/facebook-login/guides/access-tokens/get-long-lived
- https://developers.facebook.com/docs/threads/overview
- https://developers.facebook.com/docs/threads/get-started/long-lived-tokens/
- https://learn.microsoft.com/en-us/linkedin/consumer/integrations/self-serve/share-on-linkedin
- https://learn.microsoft.com/en-us/linkedin/marketing/community-management-app-review
- https://learn.microsoft.com/en-us/linkedin/shared/authentication/programmatic-refresh-tokens
- https://docs.x.com/x-api/getting-started/pricing
- https://developers.tiktok.com/doc/content-posting-api-get-started
- https://developers.tiktok.com/doc/content-posting-api-reference-direct-post
- https://developers.tiktok.com/doc/content-posting-api-get-started-upload-content
