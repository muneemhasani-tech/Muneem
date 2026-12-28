# mra-visual-posts

How MRA Real Estate makes Instagram statics and carousels. ChatGPT does the image generation. The quality comes from a clear brief, the right references, the brand rules and careful revision rounds. Every post should look designed by hand, not AI-generated, and every element should mean something. Nothing is posted without the owner's approval of the final image.

## Made by ZeroBrain (28 Dec 2026)
Tap Jobs > Make a picture post, or send `/skill mra-visual-posts make static|carousel|auto <what it is about>`,
or just say it: "Make a carousel on why plot buyers should check the khatian" (also "a 5-slide carousel on ...",
"a static post about ...", "a picture post on ...").
ZeroBrain writes the words, checks them against the rules below in code (no phone number, no dashes, the rates
line when taxes or fees come up, numbers he did not give are flagged), and draws the pages in the fixed MRA layout:
navy, white, one gold word, Playfair Display and Poppins, the logo top right, the footer. The pictures come to
Telegram with three buttons: ✅ Use these (opens the post buttons: where, which words, when), ✏️ Change words (one
change at a time; ZeroBrain remembers each change for the next designs) and 🔁 New words. Every post still waits for
his ✅ Approve. Designs are text-led (no photos or AI images); the ChatGPT steps below stay for image-led posts.

## Fixed rules
- Size: 1080 x 1350 px (4:5 portrait) for every static and every carousel slide.
- Colours: Navy #0B163E (background, must appear), White #FFFFFF (text), Gold #C8922A (accent, one key word of the headline). No secondary colour.
- Headline font: Playfair Display. Body font: Poppins.
- Logo: white house mark with "MRA" and "REAL ESTATE", transparent cutout, top-right, never recoloured. Text inset from every edge.
- Footer: mrarealestatebd.com and contact@mrarealestatebd.com only. Never a phone number.
- No client names, testimonials or screenshots without written permission. No realistic faces. No flowcharts or graphs.
- Prices are asking or quoted prices, rounded, one number per line. Tax rates and fees only with "Rates can change. Verify before you pay."
- Variety is welcome in layout, imagery and mood. Size, colours, fonts, logo and footer stay fixed.

## Steps
1. Brief: `/skill mra-visual-posts brief static|carousel <date> [calendar text]`. Check the format first. Carousels: confirm the slide count (is the cover one of them?). Check the brief against the calendar yourself, then `approve`. Every image round afterwards is checked against it.
2. References: save 3-6 images in a folder named for the post. One style family per post. Choose for layout, imagery and mood. Note what you like in each.
3. Files in ONE message: the references, the logo file and the brief. The brand rules are written into the prompt.
4. Master prompt: `/skill mra-visual-posts prompt <date> <kind> [reference notes]` (own post is the default; add `client` for a references-only concept).
5. Review and revise, one change per round, and say what stays: `/skill mra-visual-posts revise <what is wrong>`. If ChatGPT offers two images, pick one first. If the chat drifts, start a new one with the best version as the main reference.
6. Carousels: find the style first, then lock it ("Do it in this style exactly"). If ChatGPT drops the content when the style changes, put the real content back.
7. Final checks: `/skill mra-visual-posts check <folder> <kind> [date]` verifies size, slide count and file naming. `review` asks Claude Code to look at the images against the checklist. The rest is yours at 100% zoom: spelling, prices and sources, brand, footer, and for carousels swipe through all slides on your phone.
8. Save as 2026-10-09_khas-land-check.png (date and topic) and log it in the content calendar. If only a few words are wrong, fix the text in Canva or Figma instead of regenerating.

## Picture library (ZeroBrain)

The designs use real pictures from MRA's own library, kept on the laptop in `<skill>/library/`.

- **His own photos:** send a photo in Telegram with the caption `library` and a few words (`library Bashundhara flat night`), or drop JPEG/PNG files in `library/inbox/` and tap "Add from the folder". The file name becomes its words.
- **Free photos:** "Find free photos" searches Openverse (CC0, public domain and CC BY only) and Pexels (if `PEXELS_API_KEY` is set). Nothing is kept until he taps Keep. Each kept photo keeps its licence, credit and source page; CC BY credits are added to the post text by themselves.
- **Pinterest:** style reference only. Pinterest pictures belong to other people and are never stored, posted or redrawn.
- **How a picture is picked:** each page's copy has a few "picture" words; the library photo whose words match best goes on that page, his own photos first, least used first, never the same photo twice in one post. If nothing matches, the page stays text only.
- **Looks (from his saved pins):** a cover with a photo becomes a full-bleed photo poster with a warm film grade and navy shade under the words; a slide with a photo gets a tilted cream photo card with one gold circle (bright daytime photos become halftone dots); every page has a faint navy fabric texture and carousel page numbers 01 02 03 with NEXT.

## The look (from MRA's posted carousels, Dec 28)

Taken from the three carousels in the "MRA carousels" Drive folder (June 2026). ZeroBrain draws this look by default; `ZB_DESIGN_STYLE=classic` keeps the older navy pages.

- **Every page is a real Dhaka photo** (dusk or night buildings, aerial city), darkened toward the bottom into near-black. With no photo, a dark dusk page.
- **Top row:** MRA REAL ESTATE on the left, the logo in the middle, REAL ESTATE AGENCY on the right, small.
- **Headline:** a big, light serif (Newsreader), white, low on the page, 2 to 4 lines. The key words are pale yellow italics.
- **Text under it:** short uppercase lines with wide letter spacing (Work Sans). A list uses ring bullets.
- **Slides:** a big yellow italic number (01, 02, 03) on the left, and progress dots with a long arrow on the right. The cover says SCROLL TO FIND OUT MORE! with an outlined arrow button.
- **Slide count:** a hook, 3 to 6 points, and an end page (5 to 8 in all).
- **Hooks that were posted:** "3 mistakes to avoid before buying a flat in Dhaka", "Here's why Gulshan never loses", "Banani is not for every investor. Are you the right one?"
- **End page:** the logo large on a navy band, one line in serif capitals, MRA's handles (@mra.realestate on Instagram and TikTok, @mradhaka on Facebook, @MRARealEstate on YouTube), and a yellow ask such as "Comment GULSHAN and we will send you a full rental breakdown".
- **Changes from the older rules:** navy now appears on the end page, not every page; pale yellow replaces gold for the key words; the website and email line is on statics and the end page only. Still never a phone number, a client name or a realistic face.
