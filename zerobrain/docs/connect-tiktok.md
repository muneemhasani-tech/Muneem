# Connect TikTok to ZeroBrain

Written 24 Dec 2026, from TikTok's developer pages as they read that week (links at the end).

> **Not live yet.** This code is on the `zb-tiktok` branch. Steps 1 to 4 (making the TikTok app) you can do any time.
> Steps 5 to 8 only work after the code is live, which you agree to in the main ZeroBrain session.

## What you get

- You schedule a video with `/schedule ... tiktok` like any other post.
- Nothing happens until you tap **✅ Approve**. `/queue pause` stops TikTok too.
- At the time, ZeroBrain sends the video to **your TikTok inbox as a draft**. It sends you the caption in Telegram.
- You open TikTok, tap the notification, paste the caption, and tap **Post**. You always make the last tap.
- Until you connect TikTok, nothing changes: ZeroBrain sends you the caption and you post the video yourself.

## What TikTok allows

| | Before TikTok's audit | After TikTok's audit |
|---|---|---|
| Draft to your inbox (the default) | Should work, up to 5 waiting drafts a day. **Not yet tried** with a real account. | Works. |
| Posting straight to your account (Direct Post) | Only **private** posts ("only me"), and your account must be private while posting. | Public posts allowed. About 15 a day. |
| Photo posts | Not built. TikTok wants photos from a website you prove you own. | Same. |
| Reading or answering TikTok comments | Not possible. TikTok gives ordinary apps no comment access. | Same. |

Not yet proven: whether TikTok also asks for a **private account** before the audit when you only send drafts (its pages say so for posting), and whether drafts work from a **Sandbox** app. If TikTok refuses, ZeroBrain tells you why in plain words.

## 🟨 Decisions only you can make

1. **Stay with drafts, or apply for the audit?** Drafts work now, and you make the last tap anyway. To post publicly without that tap, you must apply for TikTok's audit. TikTok says apps should be "for a wide audience". An app used by one company may be turned down. You decide whether to apply.
2. **Direct Post, if you ever turn it on:** you pick who can see the posts (`TIKTOK_PRIVACY`). There is no default, because TikTok's rules say you must choose. Before the audit, only `SELF_ONLY` works.
3. **Should `all` include TikTok?** Right now `all` means Instagram, Facebook and Threads. TikTok only takes videos, so a photo post sent to `all` would be refused. Name `tiktok` yourself when the post is a video.

## Before you start

- A TikTok account for MRA that you can sign in to.
- A web address for your **Terms of Service** and **Privacy Policy**. TikTok asks for both when you create the app. Pages on mrarealestatebd.com are fine.
- The live Worker's address: it looks like `https://zerobrain-edge-live.<your name>.workers.dev`. You can see it in Cloudflare under Workers.

## Step 1: Make the app

1. Go to **developers.tiktok.com** and click **Log in**. Sign in with your own TikTok or developer account.
2. Click your name (top right), then **Manage apps**, then **Connect an app**.
3. Type the app name, for example "MRA Post Queue". Pick **Individual** or your company.
4. Fill in the **icon**, **category**, **description**, **Terms of Service URL** and **Privacy Policy URL**.
5. Under **Platforms**, tick **Web** and type your website address.

## Step 2: Add the two products

1. In the app, click **Add products**.
2. Add **Login Kit**.
3. Add **Content Posting API**.
4. Inside Content Posting API, leave **Direct Post** off for now. You only need it if you turn on Direct Post later.

## Step 3: Set the redirect address

1. Open **Login Kit** in your app.
2. Under **Redirect URI**, add your Worker's address with `/tiktok-callback` on the end:
   `https://zerobrain-edge-live.<your name>.workers.dev/tiktok-callback`
3. Type it with no `?` and no `#`. Save.
4. That page shows "not found". This is fine: you only copy the address from it in step 5.

## Step 4: Use Sandbox to test first

1. At the top of the app page, switch to **Sandbox** and click **Create sandbox**.
2. In the sandbox, open **Target users** and add your MRA TikTok account. You type its sign-in details into TikTok's own page. It can take up to an hour to show up.
3. Copy the sandbox's **Client key** and **Client secret** from **App details**. Keep the secret private: never paste it into a chat.

Later you can switch to **Production** and click **Submit for review**. Then repeat steps 5 and 6 with the production key and secret.

## Step 5: Get the refresh token

You sign in and tap Authorize. A script does the rest. The secret and the token are typed hidden and never shown.

1. Open PowerShell in the `zerobrain` folder.
2. Run this, with your own Worker address:

   ```powershell
   .\deploy\tiktok-token.ps1 -RedirectUri "https://zerobrain-edge-live.<your name>.workers.dev/tiktok-callback"
   ```

3. Paste the **Client key**. Paste the **Client secret** (you won't see it as you type).
4. A TikTok page opens. Sign in with the MRA account, check the permissions, and tap **Authorize**.
5. You land on the "not found" page. Copy the whole address from the address bar and paste it into PowerShell.
6. The script saves the token as `TIKTOK_REFRESH_TOKEN` and prints only how long it lasts.

If it says wrangler can't save it, run `npx wrangler login` in `zerobrain/edge` first, then run the script again.

## Step 6: Store the key and the secret

In PowerShell, run each line, then paste the value when it asks (right-click) and press Enter.

```powershell
& "C:\Users\user\Desktop\Claude Code\Muneem\zerobrain\deploy\save-secret.ps1" TIKTOK_CLIENT_KEY
```

```powershell
& "C:\Users\user\Desktop\Claude Code\Muneem\zerobrain\deploy\save-secret.ps1" TIKTOK_CLIENT_SECRET
```

`save-secret.ps1` asks for the value, shows only stars, and keeps asking if the answer comes back empty. (Typing straight into `npx wrangler secret put`, or into a plain `Read-Host`, saved empty keys in some terminals, because a stray Enter answered the question.) It works from any folder and always saves to the live bot.

## Step 7: Check it

1. Wait one minute. ZeroBrain renews the key once to test it.
2. Send `/queue check` in Telegram. This only reads; it never posts.
3. You want to see: `✅ TikTok: connected as <your name>. It sends videos to your TikTok inbox as drafts.`
4. If you see ❌, the line says what is wrong. Most often the fix is step 5 again.
5. On later days you may see 🟡 "connected" without your name. That is normal: the short key is only renewed when a post needs it.

## Step 8: Your first post

1. Send `/schedule now tiktok`, then the caption on the next line, then a public link to an `.mp4` on its own line.
2. Tap **✅ Approve**.
3. Within a few minutes, TikTok sends you a notification. Open the draft, paste the caption, and post it.

Videos you send straight into Telegram need the Cloudflare R2 bucket first (the same one Instagram and Facebook use). Until it is set up, use a public video link.

## Good to know

- **The key renews itself.** TikTok gives a new refresh token every time ZeroBrain renews. ZeroBrain keeps the newest one, locked, in its database.
- **It may still end one day.** TikTok's pages disagree on how long the connection lasts (they say 180 days in one place and 365 in another), and may count from your first approval. If the end gets close and renewing does not push it back, ZeroBrain tells you, and you run step 5 again.
- **If renewal ever fails,** ZeroBrain tells you once a day in Telegram. Run step 5 again. A new secret always wins over the stored copy.
- **Limits:** up to 5 waiting drafts a day. If you reach it, ZeroBrain waits and tries again later.
- **Videos:** one video up to 64 MB per post.

## Turning on Direct Post later (optional)

Do this only after you decide to (see the decisions above).

1. In your TikTok app, turn on **Direct Post** in Content Posting API.
2. Run step 5 again with `-Direct` on the end, so the key can post.
3. In `zerobrain/edge/wrangler.live.toml`, under `[vars]`, add:

   ```toml
   TIKTOK_POST_MODE = "direct"
   TIKTOK_PRIVACY = "SELF_ONLY"
   ```

4. Deploy, then send `/queue check`.

Every post still waits for your ✅ Approve tap. Before the audit, posts are seen only by you, and your TikTok account must be set to private. With Direct Post the caption goes up with the video, so it must be 2200 characters or fewer; ZeroBrain refuses a longer one when you schedule it.

TikTok's rules for posting apps also ask for a screen where you pick privacy, comments and the music and branded-content agreements for each post. ZeroBrain uses your fixed settings instead. That is fine for your own testing, but TikTok's audit may ask for more.

## Sources (read 24 Dec 2026)

- Content Posting API, get started (updated 16 Dec 2026): developers.tiktok.com/doc/content-posting-api-get-started
- Direct Post reference (updated 22 Dec 2026): developers.tiktok.com/doc/content-posting-api-reference-direct-post
- Upload a video as a draft (updated 16 Dec 2026): developers.tiktok.com/doc/content-posting-api-reference-upload-video
- Photo posts (updated 16 Dec 2026): developers.tiktok.com/doc/content-posting-api-reference-photo-post
- Query creator info (updated 16 Dec 2026): developers.tiktok.com/doc/content-posting-api-reference-query-creator-info
- Get post status (updated 16 Dec 2026): developers.tiktok.com/doc/content-posting-api-reference-get-video-status
- Transfer media files (updated 16 Dec 2026): developers.tiktok.com/doc/content-posting-api-media-transfer-guide
- Content sharing guidelines (updated 30 Nov 2026): developers.tiktok.com/doc/content-sharing-guidelines
- Manage access tokens (updated 30 Nov 2026): developers.tiktok.com/doc/oauth-user-access-token-management
- Get / refresh a user access token (updated 30 Nov 2026): developers.tiktok.com/doc/oauth-get-a-user-access-token, /oauth-refresh-a-user-access-token
- Login Kit for Web (updated 26 Nov 2026): developers.tiktok.com/doc/login-kit-web
- Add a sandbox (updated 30 Nov 2026): developers.tiktok.com/doc/add-a-sandbox
- Scopes reference: developers.tiktok.com/doc/tiktok-api-scopes
