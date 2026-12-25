# Connect Threads to ZeroBrain

This guide connects your Threads account to ZeroBrain, so ZeroBrain can post there for you.

**The safety rules stay the same:**

- Every post waits for your **✅ Approve** tap. Nothing goes out without it.
- `/queue pause` stops all posts and replies at once. `/queue resume` turns them back on.

**When to do this:** Steps 1 to 8 work any time. The detailed Threads messages in Step 9 show up only after the
new ZeroBrain version with this Threads update is live. Until then, `/queue check` shows a shorter line (it is in
the Step 9 table too).

You do every step yourself. Nobody else should type your keys. Plan on about 20 minutes. You need your laptop, a
web browser, and PowerShell open in the `zerobrain\edge` folder.

> **Before you start:** your Threads profile should be **public**. Meta says that from 22 March 2027, only public
> profiles of people 18 or older can use the Threads API. Public profiles also keep their permission when the key
> is renewed. Private profiles must allow ZeroBrain again every 90 days.

---

## Step 1. Add Threads to your Meta app

1. Go to **developers.facebook.com/apps** and open your app **ZeroBrain Poster** (app id 2390016875078627).
2. In the left menu, click **Use cases**.
3. Click **Add use case** and pick **Access the Threads API**.

**If you don't see Threads there:** Meta may not let Threads share an app with Facebook and Instagram. Then make a
second app just for Threads. Click **Create app**, pick **Access the Threads API**, and name it
"ZeroBrain Threads". Every step below works the same way in that app.

## Step 2. Turn on the two permissions ZeroBrain needs

1. In **Use cases**, click **Access the Threads API**, then **Customize**.
2. Find **threads_basic**. It is already on, and it can't be removed.
3. Find **threads_content_publish** and click **Add** next to it.

That's all. ZeroBrain only publishes posts on Threads. It does not read or answer Threads replies, so leave the other
permissions off.

## Step 3. Copy the Threads app id and set a return address

1. Inside the Threads use case, click **Settings** in the left menu.
2. You will see a **Threads app ID** and a **Threads app secret**. **They are not the same** as the app id
   above. Keep this page open; you need both soon.
3. Under **Client OAuth Settings**, find **Valid OAuth Redirect URIs**. Add this address:
   `https://mrarealestatebd.com/`
   (Threads sends you back to this page with a one-time code in the address bar. The page itself doesn't matter.
The code may show up in the website's visit logs. That's fine: it works only once, and only with your app
secret.)
4. If Meta asks for a **Deauthorize callback URL** and a **Data Deletion Requests URL**, put the same address in
   both.
5. Click **Save**.

## Step 4. Add your Threads account as a tester and accept

1. On the same Settings page, click **Add or Remove Threads Test Users**. This opens **App roles > Roles**.
2. Click **Add People** and choose **Threads Tester**.
3. Type your Threads username and click **Add**.
4. Now accept the invite. Open Threads (the app or threads.com) and go to **Settings > Account > Website
   permissions**. Look for the invite from your app (it may be under **Invites**) and tap **Accept**.

## Step 5. Get a one-time code

1. Copy the line below into Notepad. Replace `THREADS_APP_ID` with your Threads app ID from Step 3.

   ```text
   https://threads.com/oauth/authorize?client_id=THREADS_APP_ID&redirect_uri=https://mrarealestatebd.com/&scope=threads_basic,threads_content_publish&response_type=code
   ```

2. Paste the finished line into your browser's address bar and press Enter.
3. Log in to Threads if it asks, and tap **Allow**.
4. Your browser opens mrarealestatebd.com. Look at the address bar. It shows `?code=` followed by a long code,
   sometimes with `#_` at the end. Copy only the code: everything after `code=`, and nothing from `#` on.

The code works **once**, and only for **one hour**. If something goes wrong, do Step 5 again to get a new one.

> Some Meta dashboards also show a **User Token Generator** on the Threads Settings page, with a **Generate**
> button next to your tester account. If you see it, you can use it instead of Steps 5 and 6. Generate the
> token, then run this line in PowerShell and paste the token when it asks:
>
> ```powershell
> . "C:\Users\user\Desktop\Claude Code\Muneem\zerobrain\deploy\ask.ps1"; $long = @{ access_token = (Read-Answer "Paste the token" -Hidden) }
> ```
>
> Then go on with Step 7. (We could not confirm that this button exists, or how long its tokens last. If
> `/queue check` later says the key was refused, use Steps 5 and 6.)

## Step 6. Turn the code into a 60-day key

In PowerShell, run these lines one at a time. When PowerShell asks, paste what it asks for. (Typing secrets at a
prompt keeps them out of PowerShell's history. `Read-Answer` keeps asking if the answer comes back empty: in some
terminals a stray Enter answers a plain `Read-Host`, and an empty key got saved.)

```powershell
. "C:\Users\user\Desktop\Claude Code\Muneem\zerobrain\deploy\ask.ps1"
```

```powershell
$appId = Read-Answer "Threads app ID"
```

```powershell
$secret = Read-Answer "Threads app secret" -Hidden
```

```powershell
$code = Read-Answer "The code from the address bar"
```

```powershell
$short = Invoke-RestMethod -Method Post "https://graph.threads.com/oauth/access_token" -Body @{ client_id = $appId; client_secret = $secret; code = $code; grant_type = "authorization_code"; redirect_uri = "https://mrarealestatebd.com/" }
```

That gives you a short key that lasts only one hour. Now trade it for a key that lasts 60 days:

```powershell
$long = Invoke-RestMethod "https://graph.threads.com/access_token?grant_type=th_exchange_token&client_secret=$secret&access_token=$($short.access_token)"
```

## Step 7. Find your Threads user id

```powershell
$me = Invoke-RestMethod "https://graph.threads.com/v1.0/me?fields=id,username&access_token=$($long.access_token)"; $me
```

You should see your username and an `id` (a long number). Use **this** id. Don't use the `user_id` from Step 6,
because Meta says that number can come out slightly wrong.

## Step 8. Give the key and the id to ZeroBrain

First check that Step 7 printed your username. If it showed an error, the key is wrong: stop and go back, because
saving it would only save a broken key. Then, in the `zerobrain\edge` folder, run:

```powershell
cd "C:\Users\user\Desktop\Claude Code\Muneem\zerobrain\edge"
```

```powershell
$long.access_token | npx wrangler secret put THREADS_TOKEN -c wrangler.live.toml
```

```powershell
"$($me.id)" | npx wrangler secret put THREADS_USER_ID -c wrangler.live.toml
```

Always keep `-c wrangler.live.toml`. Without it, the key goes to a different Worker and the live bot never sees it.

Then clear the keys from PowerShell:

```powershell
Remove-Variable appId, secret, code, short, long, me
```

## Step 9. Check it in Telegram

Send ZeroBrain this message:

```text
/queue check
```

It only reads. Nothing is posted. Find the Threads line:

| What you see | What it means | What to do |
|---|---|---|
| ✅ Threads: connected to @you. It can post (0 of 250 posts used in the last 24 hours). | Everything works. | Nothing. |
| ✅ Threads: connected to @you. | The key works. This is the shorter line from before the Threads update is live. | Nothing now. Check again after the update goes live. |
| ❌ Threads: the key is for @someone, whose id is ..., but THREADS_USER_ID is set to ... | The id doesn't match the key. | Do Step 8 again with the id the message shows. |
| ❌ Threads: connected to @you, but the key can't post | threads_content_publish is missing. | Do Step 2, then Steps 5 to 8 again. |
| ❌ Threads: the key was refused | The key is wrong or too old. | Do Steps 5 to 8 again. |
| 🟡 Threads: ... couldn't confirm it may post | Threads didn't answer just now. | Try `/queue check` again in a few minutes. |
| ⚪ Threads: not connected yet. | ZeroBrain can't find the key or the id. | Do Step 8 again, with `-c wrangler.live.toml`. |

## Step 10. Try one post

```text
/schedule in 10m threads Testing ZeroBrain on Threads
```

ZeroBrain shows you the exact text and time. Nothing happens until you tap **✅ Approve**. After you tap it,
the post goes out at its time, and ZeroBrain sends you the link.

---

## Good to know

- **The key renews itself.** ZeroBrain renews the 60-day key every week. If renewing ever fails, ZeroBrain tells
  you in Telegram (at most once a day). The old key keeps working until it runs out. To fix it, do Steps 5 to 8
  again.
- **Threads' rules, checked before a post is queued:** at most 500 characters (an emoji counts as 4 or more), at
  most 5 different links, and 2 to 20 photos or videos in one post. Photos must be JPEG or PNG, up to 8 MB.
  Videos must be MP4 or MOV, up to 5 minutes and 1 GB. Threads allows 250 posts a day.
- **"all" includes Threads** once it is connected. `/schedule tomorrow 9am all ...` posts to Instagram, Facebook
  and Threads, each one only after your ✅ Approve.
- **To stop everything:** send `/queue pause`.
- **To disconnect Threads:** in `zerobrain\edge`, run `npx wrangler secret delete THREADS_TOKEN -c wrangler.live.toml`.
