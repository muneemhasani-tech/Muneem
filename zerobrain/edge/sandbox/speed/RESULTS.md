# ZeroBrain speed check (Dec 26, 2026)

Measured first, fixed the biggest cost, measured again. Nothing here is live.

## How it was measured
- `node sandbox/speed/run.mjs 20` runs the whole cloud Worker in Node on a realistic mix (questions, menu taps,
  a loan sum, a cost question, a photo, the every-minute check), with stand-ins for Telegram and the AI models.
- Live database sizes and rows read came from read-only counts on the live D1 database (nothing changed there).

## What was slow
The code itself is fast: 0.5 to 2 ms per message. The cost is database trips and rows read. The D1 free plan
allows 5 million rows read a day and stops answering until midnight UTC once it is used up.

1. The every-minute check ran 13 clean-up deletes every minute. Each reads its whole table: about 738 rows a
   minute on today's live sizes, about 1.06 million rows a day (a fifth of the allowance), growing with the logs.
2. Each question read the engines' speed with a window query that cost about 1,470 rows read on a 451-row table.

## What changed
1. Clean-up runs once an hour (`src/tidy.ts`, one small claim per job). Nothing it deletes is needed sooner.
2. The speed read takes the rows newest first and picks the last 20 per engine in code: the same numbers.

## Before and after
| | Before | After |
|---|---|---|
| Trips per every-minute check | 57 | 48 |
| Clean-up rows read per day (live sizes) | ~1,060,000 | ~18,000 |
| Rows read for engine stats per question | ~1,774 | ~756 |
| Time per message | 0.5 to 2 ms | same |
| Tests | 585 pass | 588 pass (3 new) |

## Next candidates (small gains, not done)
- The every-minute check reads laptop_seen and brain_seen 3 times each, paused and learn_on twice.
- A question runs 5 engine-stats queries that could be one.
