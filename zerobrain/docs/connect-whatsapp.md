# Connect WhatsApp to ZeroBrain

ZeroBrain can answer WhatsApp messages the same way it answers Instagram and Facebook:

- A message with one of your keywords gets the reply you wrote for that keyword.
- A question with no keyword gets a draft written by the free AI engines.
- Each one comes to you on Telegram first, with **Send**, **Edit** and **Skip**. Nothing goes out until you tap Send.

It is built, but it is **switched off**. It stays off until you do every step below and then send `/ig wa on`.

> **You decide (1 of 3): do you want this at all?**
> This guide is only for if you want it. Nothing changes while you don't follow it.

---

## 1. What it costs: you pay nothing

You said you will not pay for anything. ZeroBrain is built so it **only ever sends free messages**.

Meta charges for WhatsApp **per message delivered**, not per chat. This started on 1 July 2025.

| Kind of message | What it is | Cost | Does ZeroBrain send it? |
|---|---|---|---|
| Messages people send **to you** | A buyer writes to your number | Free | (it only receives them) |
| **Service messages** | Your reply within 24 hours of their last message | Free for the first **1,000 a month** per business number. From the 1,001st, paid if a card is on file. | Yes, but only these, and only up to **950 a month** |
| **Template messages** (marketing, utility, login codes) | Pre-approved messages that can be sent any time, even after 24 hours | Paid for every message | **Never** |

The answers to your three questions, as Meta's pages say them:

1. **Are replies inside the 24 hours free with no limit?** No, there is a limit. They are free up to 1,000 a month. Meta's page says each business number has "one free tier of 1,000 delivered service messages per month", starting 1 October 2026. Up to 30 September 2026 its table showed them as not charged. Older guides that say "1,000 free **conversations**" describe an older system.
2. **Does Meta need a card to use the free messages?** Meta's pricing page says that without a payment method, Meta delivers service messages within the free tier and does "not deliver them after the free tier has been used". So the free messages work with no card. After 1,000, replies simply stop arriving. You are not charged.
3. **Is the "coexistence" route free?** Messages you send from the WhatsApp Business app stay free. Messages sent through the API, which is what ZeroBrain uses, cost the same as above. Coexistence has a different catch, explained in section 2.

What ZeroBrain does to keep it free:

- **No templates, ever.** It only sends plain text replies.
- **No replies outside the 24 hours.** It refuses, and the card says why.
- **It stops at 950 replies a month,** counted from the 1st of each month in Dhaka time, below Meta's 1,000.
  - The margin covers a different time zone on the WhatsApp account, or replies sent around midnight on the 1st.
  - At 950 it sends nothing more that month. The card says so, and auto mode tells you once on Telegram.
  - `/ig` shows how many free replies are used this month.
- **Don't add a card to the WhatsApp account.** With no card, even a mistake can't be charged.

> **Needs payment details, owner declined:** if any Meta screen in the steps below asks for a card or payment method before it lets you go on, **stop there**. Don't add one, and tell Claude which screen it was. Meta's pages say none is needed for the free messages. Meta's screens may still ask, and nobody here has seen them yet.

Sources (read on 24 Dec 2026):
- Meta, *Pricing on the WhatsApp Business Platform*: https://developers.facebook.com/docs/whatsapp/pricing. It covers per-message pricing from 1 July 2025, the 1,000 free service messages a month from 1 October 2026, charging only on delivery, and delivery stopping after the free tier when there is no payment method.
- Meta, *Pricing updates*: https://developers.facebook.com/docs/whatsapp/pricing/updates-to-pricing.
- The page has no "last updated" date, so check it again before you turn this on.

### The 24-hour rule

WhatsApp lets a business send its own words only **within 24 hours of the person's last message**. Every new message from them starts a new 24 hours.

- Each draft card shows the time your reply has to go by: *"⏳ WhatsApp allows your reply until …"*
- If you tap Send too late, ZeroBrain sends nothing and tells you why.
- After 24 hours, only a paid template could reach them, and ZeroBrain never sends those. Answer from your phone, or wait until they write again.

---

## 2. Which phone number

MRA's current WhatsApp number is almost certainly **already in use** in the WhatsApp app or the WhatsApp Business app on a phone. Meta says numbers already used with WhatsApp "cannot be registered unless they are deleted first". So there are two ways to go.

ZeroBrain never needs to know the number itself. It only gets a *Phone number ID*, a long code that Meta gives you (step 3).

### Option A: keep MRA's number in the WhatsApp Business app and add ZeroBrain too ("coexistence")

Meta has a way to use one number in **both** the WhatsApp Business app and the API. It is called *onboarding WhatsApp Business app users*, often called coexistence.

What you would keep:
- Chats keep working in the WhatsApp Business app.
- Messages sent from the app and from ZeroBrain show up in both places.
- Up to 6 months of chat history is copied over.
- Messages you send from the app stay free.

What you would lose or change in the app:
- **Broadcast lists** are turned off. Old lists become read-only.
- **Disappearing messages**, **view once** and **live location** are turned off in one-to-one chats.
- **Group chats** are not copied to the API.
- All linked devices, such as WhatsApp Web, are **unlinked once**. You can link up to four again, but not **WhatsApp for Windows** or WearOS watches.

The catch: Meta only offers this through a special sign-up flow ("Embedded Signup"). Meta's page says: "You must already be a Solution Partner or Tech Provider."
- ZeroBrain Poster is your own app, not a Tech Provider.
- Becoming one means extra Meta checks.
- The other way in is a WhatsApp partner company, and most of them charge a monthly fee. That goes against "pay nothing".

Other limits:
- The WhatsApp Business app must be version 2.24.17 or newer.
- It must be the **WhatsApp Business** app. If the number is in the normal WhatsApp app, it would first have to move to WhatsApp Business.
- **Bangladesh: not confirmed.** Meta's coexistence page has no country list. Some countries are reported as excluded, and I could not confirm whether Bangladesh is one of them.

Source: Meta, *Onboarding WhatsApp Business app users*: https://developers.facebook.com/docs/whatsapp/embedded-signup/custom-flows/onboarding-business-app-users (read on 24 Dec 2026).

### Option B: a separate number just for ZeroBrain

Use a number that has **never been used on WhatsApp**: a spare SIM you already have, or an office landline that can get a voice call for the code.
- MRA's current number stays exactly as it is, on the phone, with nothing turned off.
- ZeroBrain answers the new number, for example the one you put on ads and posts.
- Setup is direct in your own app, ZeroBrain Poster. No partner or Tech Provider is needed.
- After it is connected, that number can't also be used in a WhatsApp app on a phone.
- **Cost:** a SIM you already own is free. Buying a new SIM costs a little, so use one you have.

### Recommendation: Option B, a separate number

- It costs nothing if you use a SIM or landline you already have.
- It never touches MRA's main WhatsApp: no lost broadcast lists, no unlinked devices, no risk to the number customers already know.
- It works with your own Meta app today. Option A needs a Tech Provider sign-up or a paid partner, and Bangladesh support is not confirmed.
- If coexistence becomes easy later, you can still move MRA's main number over then.

> **You decide (2 of 3): Option A or Option B, and which number?** Recommended: Option B with a SIM you already have.

**Try first with Meta's free test number.** When you add WhatsApp to the app (step 3), Meta gives you a test number automatically. It can only message phone numbers you add to a short list under *API Setup*. That lets you try everything with your own phone before you choose.

Source: Meta, *Phone numbers*: https://developers.facebook.com/docs/whatsapp/cloud-api/phone-numbers (read on 24 Dec 2026).

---

## 3. Add WhatsApp to your Meta app "ZeroBrain Poster"

Use the app you already have, **ZeroBrain Poster** (app id `2390016875078627`).

Meta changes its screens often, so the button names below may be a little different. The order of the steps stays the same.

1. Go to https://developers.facebook.com/apps and open **ZeroBrain Poster**.
2. Click **Add use case** (or **Add product**), pick **Connect with customers through WhatsApp**, and follow the steps.
   - Pick, or make, a **WhatsApp Business Account** under your business.
   - Meta gives you a **test number**. You can add your real spare number later, under *API Setup → Add phone number*.
3. On **API Setup**, copy the **Phone number ID**. It is a long number. It is **not** the phone number itself. This becomes `WA_PHONE_NUMBER_ID`.
4. Copy the **App secret**: *App settings → Basic → App secret → Show*. This becomes `WA_APP_SECRET`. ZeroBrain uses it to check that each message really comes from Meta.

### A key that lasts (`WA_TOKEN`)

The key shown on the API Setup page is only for a quick test and stops working soon. Make a longer-lasting one:

1. Open **Business Settings** (business.facebook.com/settings), then **Users → System users → Add**. Make an *Admin* system user, for example "ZeroBrain".
2. **Assign assets**: give it the app **ZeroBrain Poster** (Manage app) and your **WhatsApp account** (Manage WhatsApp Business accounts).
3. Click **Generate new token**, pick ZeroBrain Poster, and tick:
   `whatsapp_business_messaging`, `whatsapp_business_management` and `business_management`.
4. Copy the token. This becomes `WA_TOKEN`. Meta's guide picks a 60-day expiry, so put a reminder in your calendar to make a new one before it ends. If it expires, ZeroBrain tells you on Telegram.

Source: Meta, *Get started*: https://developers.facebook.com/docs/whatsapp/cloud-api/get-started (read on 24 Dec 2026).

---

## 4. Choose a verify word (`WA_VERIFY_TOKEN`)

Make up a long random word that only you know, for example 30 letters and numbers. Meta sends it back once, when it first checks your webhook. Don't reuse a password.

---

## 5. Store the four secrets

Open PowerShell and run these, one at a time. Each one asks you to paste the value (right-click), then press Enter. The value is never written into any file.

```powershell
& "C:\Users\user\Desktop\Claude Code\Muneem\zerobrain\deploy\save-secret.ps1" WA_TOKEN
```

```powershell
& "C:\Users\user\Desktop\Claude Code\Muneem\zerobrain\deploy\save-secret.ps1" WA_PHONE_NUMBER_ID -Visible
```

```powershell
& "C:\Users\user\Desktop\Claude Code\Muneem\zerobrain\deploy\save-secret.ps1" WA_APP_SECRET
```

```powershell
& "C:\Users\user\Desktop\Claude Code\Muneem\zerobrain\deploy\save-secret.ps1" WA_VERIFY_TOKEN
```

`save-secret.ps1` asks for the value, shows only stars, and keeps asking if the answer comes back empty. (Typing straight into `npx wrangler secret put`, or into a plain `Read-Host`, saved empty keys in some terminals, because a stray Enter answered the question.) It works from any folder and always saves to the live bot.

Setting secrets does not turn replies on. It only makes them possible.

**Check it:** wait one minute, then send `/ig` to ZeroBrain. It should show **WhatsApp: ⏸ off** and **0 of 950** free replies used. That means all four secrets arrived. (`/queue check` has no WhatsApp line: it checks posting, and WhatsApp is only for replies.)

---

## 6. Tell Meta where to send messages (the webhook)

The new code has to be live first (see "Before this works" below).

1. In ZeroBrain Poster, open the WhatsApp settings: **Use cases → Customize → Configuration** (on older screens, **WhatsApp → Configuration**). Under **Webhook**, click **Edit**.
2. **Callback URL:** your Worker's address plus `/wa/webhook`. It looks like:
   `https://zerobrain-edge-live.<your-subdomain>.workers.dev/wa/webhook`
   (Your Worker's address is in the Cloudflare dashboard, under *Workers & Pages → zerobrain-edge-live*.)
3. **Verify token:** the word you made in step 4.
4. Click **Verify and save**. Meta checks the address. If the word matches, it is saved.
5. Under **Webhook fields**, click **Subscribe** next to **messages**.
6. Put the app in **Live** mode (the switch at the top of the app page). Meta's guide says some webhooks are not sent while an app is in Development mode.

Source: Meta, *Set up webhooks*: https://developers.facebook.com/docs/whatsapp/cloud-api/guides/set-up-webhooks (read on 24 Dec 2026).

---

## 7. Turn it on, and how to control it

Send these to ZeroBrain on Telegram:

| Command | What it does |
|---|---|
| `/ig wa on` | Turns WhatsApp replies on in **ask mode**. Every reply, keyword ones too, waits for your Send tap. Only messages from now on are answered. |
| `/ig wa auto` | Keyword replies go out by themselves, with exactly your words. AI drafts still wait for your Send. |
| `/ig wa ask` | Back to every reply waiting for your Send. |
| `/ig wa off` | Off. New messages are not even saved. |
| `/ig pause` | **Stops everything**: no posts and no replies on any channel. Same as `/queue pause`. |
| `/ig resume` | Starts sending again. |
| `/ig` | Shows the status of each channel. |

Keywords are shared with Instagram and Facebook. `/ig add PRICE | Here is the price list | https://…` works for WhatsApp too.

If someone writes **STOP**, ZeroBrain never messages them again.

> **You decide (3 of 3): ask or auto?** Start with `/ig wa on` (ask mode). Move to auto only after you trust your keyword replies.

---

## Before this works

- The WhatsApp code is on the git branch `zb-whatsapp`. It is **not live yet**. Someone has to merge and deploy it, and that needs your OK.
- Until then, the steps above that use Meta and the secrets are safe to do. Meta's webhook check (step 6) will only pass after the deploy.

## What is not tested yet

Everything was tested on this computer with made-up messages. Nothing was tried against Meta's real servers. After going live, try it first with the free test number and your own phone:

1. Send "PRICE" from your phone to the test number.
2. Within about a minute, a card should arrive on Telegram.
3. Tap Send, and check that your phone gets the reply.

If no card arrives, check these first: the app is in Live mode, **messages** is subscribed, and the key has `whatsapp_business_messaging`.

"✅ Sent" means WhatsApp accepted the reply. If WhatsApp fails to deliver it later, for example when the free 1,000 are used up and there is no card, ZeroBrain sends you a ⚠️ line saying why.

Some WhatsApp users now have usernames instead of showing their number. Meta may then leave out the phone number. ZeroBrain can't reply to those people yet. It skips them, and you can answer in Meta's inbox.
