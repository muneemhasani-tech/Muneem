# nine-visual-posts

How Nine makes Instagram statics and carousels, for its own page and for client concepts. ChatGPT does the image generation. The quality comes from a clear brief, the right references, the design system and careful revision rounds. Every post should look designed by hand, not AI-generated, and every element should mean something.

## Fixed rules (decided 27 Nov 2026)
- Size: 1450 x 1450 px, 1:1 square, for every static and every carousel slide.
- Headline font: Gabarito (Bold or Black) for every headline and big numeral. No serif or italic, whatever the mood.
- Body font: Aribau for body copy, list items and sub-headlines.
- Colours (Nine's own posts): only Abyss #000000, White #FFFFFF and Cyber Green #C5DA01, plus at most ONE secondary colour used as one large flat shape. Cyber Green must appear.
- Logo "nine." top-right with clear space, black or white text, lime dot, never recoloured. Text inset from every edge.
- Variety is welcome in layout, imagery, medium and mood. Size, fonts, the lime accent and the logo position stay fixed.

## Steps
1. Brief: `/skill nine-visual-posts brief static|carousel <date> [calendar text]`. Check the format first (one October day turned out to be a motion video). Carousels: confirm the slide count (is the cover one of them?). Check the brief against the calendar yourself, then `approve`. Every image round afterwards is checked against it.
2. References: save 3-6 images from Pinterest/Behance in a folder named for the post. One style family per post (clean grid collages and busy cut-paper collages pull in different directions). Choose for layout, imagery and mood, not fonts. Note what you like in each.
3. Files in ONE message: the nine. Instagram Design System PDF (own posts only), the references, the brief. Client statics: references plus the client's product photos and logo, no PDF.
4. Master prompt: `/skill nine-visual-posts prompt <date> <kind> own|client [reference notes]`.
5. Review and revise, one change per round, and say what stays: `/skill nine-visual-posts revise <what is wrong>`. If ChatGPT offers two images, pick one first. If the chat drifts, start a new one with the best version as the main reference.
6. Carousels: find the style first, then lock it ("Do it in this style exactly"). If ChatGPT drops the content when the style changes, put the real content back.
7. Final checks: `/skill nine-visual-posts check <folder> <kind> [date]` verifies size, slide count and file naming. `review` asks Claude Code to look at the images against the checklist. The rest is yours at 100% zoom: spelling, stat and source, brand, craft, and for carousels swipe through all slides on your phone.
8. Save as 2026-10-09_social-to-purchase.png (date and topic) and log it in the content calendar. If only a few words are wrong, fix the text in Canva or Figma instead of regenerating.
