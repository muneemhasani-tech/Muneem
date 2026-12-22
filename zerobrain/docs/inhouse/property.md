# Property tools for a Dhaka agent

ZeroBrain's cloud answers these straight away, with the laptop on or off, at no AI cost
(only `/listing` uses an engine). Open them from **➕ More → 🏠 Property tools**, or type the command.

## What is built

| Command | What it does | Example |
|---|---|---|
| `/cost` | Buyer's registration cost: stamp duty, registration fee, local government tax, VAT on a developer flat, small fees, mutation on land | `/cost 1.2cr flat 1450 sqft developer` |
| `/cost rates`, `/cost set stamp 1`, `/cost reset` | See and change the rates the cost uses | |
| `/emi` (`/loan`) | Monthly home loan payment, total paid, interest | `/emi 80 lakh 11% 20y down 20%` |
| `/yield` | Gross and net rental yield and payback years | `/yield 1.2cr 45k service 5k vacant 1` |
| `/units` (`/convert`) | katha, decimal (shatak), bigha, acre, sqft, sqm | `/units 5 katha` |
| `/rate` (`/persqft`) | Price per sqft or per katha, against your own area figures | `/rate 1.2cr 1450 sqft bashundhara` |
| `/fee` | MRA's fee: brokerage 2% plus due diligence 0.75%; NRB bundle 3 to 3.5% | `/fee 1.2cr nrb` |
| `/docs land`, `/docs flat`, `/docs building` | Papers to check before a deal | |
| `/listing` | A clean listing written only from the facts you give | `/listing 3 bed flat, Bashundhara Block D, 1,650 sqft, 1.4cr` |
| `/place`, `/floorplan` | Already built: what is near an address, and floor plans | |

Money can be written as `1.2cr`, `85 lakh`, `85L`, `45k` or `৳85,00,000`.

## Rates: check before you quote

The defaults follow public 2026 sources: stamp duty 1.5%, registration fee 1%, local government
tax 3% in a city corporation (2% pourashava, 1% union), VAT 2% on a developer flat up to 1,600 sqft
and 4.5% above, about ৳20,000 of small fees, ৳1,170 mutation. The seller pays the source tax.

Your laptop notes say stamp duty on flats is 1%. If that is right, send `/cost set stamp 1` once and
every answer uses it. A January 2026 proposal to cut registration costs was in the news; whether it
was adopted is not confirmed. The bot shows the rates it used under each answer.

The area figures in `/rate` are your own mid-2026 notes (Bashundhara flats ৳9,000 to ৳11,000 per sqft,
land ৳60 lakh to ৳1.1 crore per katha; Purbachal land about ৳76 lakh per katha). They are labelled
as yours, not as market data.

## What is not built, and why

| Wanted | What it needs |
|---|---|
| Live listings and price comparisons from Bproperty, Bikroy and others | Their terms forbid scraping; a paid data feed or partner access |
| ZeroBrain reading and updating the MRA Leads CRM sheet | A Google service account on the sheet, and your yes |
| Sending WhatsApp messages to clients | WhatsApp Business API (paid per conversation) and your yes for each send |
| Official, always-current rates | A source the government keeps up to date; for now you set them with `/cost set` |
| Valuations from recent sales | Paid sales data, or your own past deals entered as a table |

## Going live

These need the Worker redeployed from the laptop: `cd ~/Muneem/zerobrain/edge && npx wrangler deploy`.
No new secrets are needed.
