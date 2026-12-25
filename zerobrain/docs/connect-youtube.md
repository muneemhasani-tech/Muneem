# Connect YouTube to ZeroBrain

This guide connects your YouTube channel to ZeroBrain's post queue. When it's done, you can send a video in Telegram, and ZeroBrain uploads it at the time you pick.

The rules stay the same as on every other platform:

- Nothing goes up until you tap **✅ Approve**.
- `/queue pause` stops everything, YouTube included.
- New videos go up as **private** until you change that yourself.

It takes about 20 minutes. You do every step that involves signing in or a secret. Claude never sees your keys.

> **Never paste a key into Telegram or into a chat with Claude.** Keys only go into Google's own pages and into the `wrangler secret put` prompt in step 7.

---

## Your decisions (read this first)

These choices are yours. ZeroBrain works with whichever you pick.

1. **Testing or In production** (step 3)
   - In **Testing**, Google ends your sign-in after **7 days**. When that happens, ZeroBrain tells you, and you repeat step 6 (about 3 minutes).
   - In **In production**, the sign-in doesn't end after 7 days. You will see a "Google hasn't verified this app" screen when you sign in. That's normal for an app only you use.
   - If you switch to In production later, **make a new refresh token** (step 6). A token made while the app was in Testing still dies after 7 days.

2. **Private, unlisted or public**
   - ZeroBrain starts with **private**: only you can see the video.
   - Change it in Telegram with `/queue youtube public` (or `unlisted`, or `private`).
   - Your post's card shows the setting before you tap Approve.

3. **Google's private-only rule and Google's audit**
   - From 2020, Google kept every video uploaded by an unchecked ("unverified") app private until the app passed Google's audit.
   - Google's pages, read on 24 Dec 2026, say that rule ended on **2 Nov 2026**.
   - If YouTube still makes a video private when you asked for public, ZeroBrain tells you right away. The fix then is Google's audit: the [YouTube API Services Audit and Quota Extension Form](https://support.google.com/youtube/contact/yt_api_form). It asks for things like a privacy policy and can take weeks.
   - You also need the audit if you ever want more than Google's free daily amount. ZeroBrain posts at most 6 videos a day, which is far below that.

4. **Which channel**
   - When you sign in (step 6), pick the account or Brand Account that **owns the MRA channel**.
   - `/queue check` shows the channel's name, so you can confirm you picked the right one.

5. **YouTube in "all"**
   - Right now `/schedule … all` does **not** include YouTube, because YouTube only takes a video. Name it with `yt` instead.
   - Tell Claude if you want this changed.

6. **Comment replies: not built yet**
   - YouTube replies are public comments, not private messages, so they need your decision first.
   - They also need one more permission (`youtube.force-ssl`). Adding it means doing step 6 again.

---

## Step 1: Make a Google Cloud project

1. Go to [console.cloud.google.com](https://console.cloud.google.com) and sign in with your Google account.
2. Click the project picker at the top left, then click **New project**.
3. For the name, type `ZeroBrain YouTube`. Click **Create**.
4. Make sure the new project is selected in the project picker.

## Step 2: Turn on the YouTube API

1. In the menu (☰), click **APIs & Services → Library**.
2. Search for **YouTube Data API v3** and click it.
3. Click **Enable**.

## Step 3: Set up the consent screen

1. In the menu, click **Google Auth Platform**. (On older screens this is **APIs & Services → OAuth consent screen**.) Click **Get started**.
2. Fill in the form:
   - **App name:** `ZeroBrain`
   - **Support email:** your email
   - **Audience:** **External**
   - **Contact email:** your email
3. Agree to the policy and click **Create**.
4. Click **Audience**. Under **Test users**, click **Add users** and add your own Gmail address (the one that owns the channel). Click **Save**.
5. **Your decision:** leave **Publishing status** on **Testing**, or click **Publish app** for **In production**. See decision 1 above.

## Step 4: Add the two permissions

1. Click **Data access**, then **Add or remove scopes**.
2. Find and tick these two. You can paste each address into the filter box.
   - `https://www.googleapis.com/auth/youtube.upload`: lets ZeroBrain upload videos.
   - `https://www.googleapis.com/auth/youtube.readonly`: lets `/queue check` read your channel's name.
3. Click **Update**, then **Save**.

## Step 5: Make the OAuth client

1. Click **Clients**, then **Create client**.
2. For **Application type**, pick **Web application**. For the name, type `ZeroBrain`.
3. Under **Authorized redirect URIs**, click **Add URI** and paste this exactly:
   `https://developers.google.com/oauthplayground`
4. Click **Create**.
5. A window shows your **Client ID** and **Client secret**. Keep that window open for steps 6 and 7. Don't paste them anywhere else.

## Step 6: Get the refresh token (you sign in and approve)

This uses Google's own OAuth Playground page.

1. Open [developers.google.com/oauthplayground](https://developers.google.com/oauthplayground).
2. Click the ⚙️ gear at the top right (OAuth 2.0 configuration).
3. Tick **Use your own OAuth credentials**.
4. Paste your **Client ID** and **Client secret** from step 5. Close the gear box.
5. On the left, find the box **Input your own scopes** and paste this line:
   `https://www.googleapis.com/auth/youtube.upload https://www.googleapis.com/auth/youtube.readonly`
6. Click **Authorize APIs**.
7. Sign in with the account that owns the channel. If it asks, **pick the MRA channel or Brand Account**.
8. You may see "Google hasn't verified this app". Click **Advanced**, then **Go to ZeroBrain**. It's your own app.
9. Tick both permissions and click **Continue** (or **Allow**).
10. Back in the Playground, click **Exchange authorization code for tokens**.
11. Copy the **Refresh token**. It is the long value that starts with `1//`. You'll paste it in the next step.

When you use your own client like this, the Playground doesn't cancel the token after 24 hours. Only Testing mode's 7-day limit applies (decision 1).

## Step 7: Store the three keys on the live ZeroBrain

1. Open PowerShell.
2. Go to the edge folder:

   ```powershell
   cd "C:\Users\user\Desktop\Claude Code\Muneem\zerobrain\edge"
   ```

3. Run each command below, one at a time. Each one asks for a value. Paste it and press Enter. You see stars, not what you pasted, and that's normal.

   ```powershell
   & "C:\Users\user\Desktop\Claude Code\Muneem\zerobrain\deploy\save-secret.ps1" YT_CLIENT_ID
   ```

   ```powershell
   & "C:\Users\user\Desktop\Claude Code\Muneem\zerobrain\deploy\save-secret.ps1" YT_CLIENT_SECRET
   ```

   ```powershell
   & "C:\Users\user\Desktop\Claude Code\Muneem\zerobrain\deploy\save-secret.ps1" YT_REFRESH_TOKEN
   ```

`save-secret.ps1` asks for the value, shows only stars, and keeps asking if the answer comes back empty. (Typing straight into `npx wrangler secret put`, or into a plain `Read-Host`, saved empty keys in some terminals, because a stray Enter answered the question.) It works from any folder and always saves to the live bot.

YouTube only works once the YouTube update is live on ZeroBrain. That happens later, with your OK, in the main session.

## Step 8: Check it

In Telegram, send:

```
/queue check
```

You should see something like this:

`✅ YouTube: connected to "MRA Real Estate". Videos go up as private (only you can see it); at most 6 a day.`

The check uploads nothing and changes nothing.

| If you see | Do this |
|---|---|
| ⚪ not connected yet | One of the three keys is missing. Repeat step 7. |
| ❌ Google refused the sign-in | The token ended (7 days in Testing) or is wrong. Repeat step 6, then put in only `YT_REFRESH_TOKEN` (step 7). |
| ❌ the key can't upload | Step 6 was missing a permission. Repeat it with both permissions. |
| ❌ no YouTube channel | You signed in with the wrong account. Repeat step 6 and pick the channel's account. |

---

## Using it

Send a video in Telegram with this caption:

```
/schedule tomorrow 9am yt
Flat tour in Gulshan
Three beds, south facing. Call 01XXXXXXXXX.
```

- The **first line** is the title (up to 100 characters).
- The **other lines** are the description.
- Then tap **✅ Approve**. At the time, ZeroBrain uploads the video and sends you the link.
- YouTube decides by itself whether a video is a **Short**. A square or tall video up to 3 minutes long becomes a Short. There's no switch for it.
- You can mix platforms, like `yt ig fb`. Each one gets the same video.
- Videos you send in Telegram can be up to about 19 MB (a Telegram limit). A video link can be up to 50 MB.

**If an upload's answer gets lost:** ZeroBrain checks the same upload, so you never get the same video twice. If it really can't tell, it says "Check YouTube Studio before you tap Retry".

---

## Where these facts come from (read 24 Dec 2026)

Google's pages show no "last updated" date, so the dates below are from Google's revision history.

- YouTube Data API revision history, entry of 2 Nov 2026, says unverified projects' uploads are no longer limited to private: [developers.google.com/youtube/v3/revision_history](https://developers.google.com/youtube/v3/revision_history). The audit guide says the same: [quota_and_compliance_audits](https://developers.google.com/youtube/v3/guides/quota_and_compliance_audits).
- Quota: a separate upload limit of 100 uploads a day per project, 10,000 units a day for everything else, and a reset at midnight Pacific time: [determine_quota_cost](https://developers.google.com/youtube/v3/determine_quota_cost) and [videos.insert](https://developers.google.com/youtube/v3/docs/videos/insert). Older pages said 1,600 units per upload, and a Dec 2025 entry said about 100. ZeroBrain's limit of 6 a day is safe under every one of these.
- Resumable upload and checking how far an upload got: [using_resumable_upload_protocol](https://developers.google.com/youtube/v3/guides/using_resumable_upload_protocol).
- Testing mode ends sign-ins after 7 days, and unverified apps show a warning: [Manage App Audience](https://support.google.com/cloud/answer/15549945).
- Refresh tokens (`access_type=offline`) and the `invalid_grant` error: [OAuth 2.0 for web server apps](https://developers.google.com/identity/protocols/oauth2/web-server). The Playground's own-credentials option: [OAuth Playground](https://developers.google.com/oauthplayground).
- Shorts are decided by shape and length, up to 3 minutes: [YouTube Help](https://support.google.com/youtube/answer/15424877).
- Comments: `commentThreads.list` costs 1 unit and `comments.insert` costs 50. Both need the `youtube.force-ssl` permission.
