# Price benchmark and lead quality (owner note 7 Dec 2026)

Built from our own leads, 20 Nov – 7 Dec 2026: 1,369 leads, 387 with a price. Code: `property_finder/benchmark.py`.
Check the bands against newer leads with `python -m property_finder benchmark leads-*.csv` (counts only).

## Why the first per-sqft floors were wrong
- **Land is sold per katha (720 sqft), and about a third of our land prices were per-katha rates stored as the total.** Example: "6 katha, 1.20 crore per katha" was stored as ৳1.2 crore, which looks like ৳2,800/sqft. Land per sqft therefore looked far too cheap.
- **Some prices are token numbers**, typed in only so the site accepts the ad: ৳5,000, ৳10,000, ৳35,000, the size typed into the price box (1550 for a 1550 sqft flat), or ৳1–10 lakh for a plot worth crores. 26 of 387 priced leads (7%) were like this.
- **Portal snippets quote other listings'** prices ("Flat Price in Dhaka 2026 … ৳27 Lakh … ৳5,000").
- **Fringe places borrow an area's name**, and their prices are real but lower: Nadda, Shahjadpur or Niketon as "Gulshan"; Turag or Diabari as "Uttara"; Rayer Bazar as "Dhanmondi"; Navana or Regent Town as "Purbachal".

## Bands (floor · usual low–high · ceiling)
Flats, taka per sqft. Middle half of clean priced leads.

| Area | Floor | Usual | Ceiling | Leads | Seen |
|---|---|---|---|---|---|
| Gulshan | 10,000 | 11,500–22,000 | 45,000 | 33 | median 16,400; Niketon/Nadda 5,200–9,900 |
| Banani | 9,000 | 12,300–17,500 | 35,000 | 18 | median 15,000 |
| Baridhara DZ | 11,000 | 14,200–21,500 | 40,000 | 9 | median 18,500 |
| Dhanmondi | 6,500 | 10,000–14,000 | 30,000 | 21 | median 11,100; West Dhanmondi 5,500–7,500 |
| Bashundhara | 5,000 | 7,000–11,000 | 18,000 | 24 | median 8,000 |
| Uttara | 4,000 | 5,800–8,300 | 15,000 | 25 | median 7,500 |
| Purbachal | 2,500 | 4,000–7,000 | 12,000 | 3 | too few, low confidence |

Land, lakh taka per katha. Read listing by listing.

| Area | Floor | Usual | Ceiling | What we saw |
|---|---|---|---|---|
| Gulshan | 250 | 450–870 | 1,500 | 550 North Gulshan, 650 corner, 800 Gulshan-1, 870 Gulshan-2 corner; 250 public plot |
| Banani | 250 | 330–550 | 1,000 | 360 L Block; houses on 5 katha at 520–540 |
| Baridhara DZ | 400 | 650–900 | 1,500 | 790, 820 |
| Dhanmondi | 250 | 350–550 | 1,000 | 350–550 R/A plots; commercial at 505 |
| Bashundhara | 25 | 90–125 | 250 | blocks A–N 92–120; extensions (I, P) 25–98 |
| Uttara | 100 | 140–180 | 400 | sectors 14–17: 143–167, sector 10: 270; Turag "near Uttara" 27–95 |
| Purbachal | 55 | 70–110 | 200 | RAJUK plots 57–135 (median about 86); private projects 15–32 |

## Which Purbachal and Uttara leads count (owner note 7 Dec)
Only government plots and flats in the RAJUK towns: Purbachal New Town (plots with a sector) and Uttara Model Town (sectors 1-18).
Private towns beside them use the name as a keyword and are not our leads (`scrape.PRIVATE_PURBACHAL`, `scrape.PRIVATE_UTTARA`).
Their prices are a second check: a Purbachal plot under 55 lakh a katha or an Uttara plot under 1 crore a katha is flagged.

## How a price is read
1. **"Per katha" rate:** turned into the total when the text says "per katha / প্রতি কাঠা / করে কাঠা", or when the total is below any real price but makes sense as a per-katha rate. If the rate is written in the text and the stored total already equals rate × size, the total is kept.
2. **"Per sqft" rate:** a flat price between ৳2,000 and ৳80,000 with "per sqft" in the text is multiplied by the size.
3. **Token price:** counts as "price on call", not as a fault. This applies to a price that is:
   - under ৳5 lakh;
   - equal to the size;
   - made of repeated digits (1111111) or a counting sequence (1234567);
   - under a quarter of the area's floor.

   These leads still go out, marked "token price in the ad: the real price is given on call".
4. **Below floor:**
   - **Keep:** if the title names the area, the lead stays with a warning naming the likely cheaper place (or "private project, not a RAJUK plot" for Purbachal plots).
   - **Drop:** if only the snippet names the area, the lead is dropped as a mixed-up post.
5. **Above ceiling** (for example "1. 85 cr" read as 85 crore): the price is cleared and the lead stays.

## Lead grade (A / B / C)
| Points | For |
|---|---|
| +3 | a seller number |
| +2 | owner wording |
| +1 | a size |
| +1 | a plot with RAJUK, sector or road details (a government allotment) |
| +3 / +2 / +1 | price status: good / market / premium |
| 0 | token price or price on call |
| −2 / −1 | price status: below / above |

A = 6 or more, B = 3 to 5, C = under 3. "Today's 3 to call" are picked by these points.

On the past data: 269 market, 31 premium, 28 good, 27 below, 26 token, 6 above.
