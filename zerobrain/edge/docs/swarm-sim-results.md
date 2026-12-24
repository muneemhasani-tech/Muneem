# Swarm token simulation: full results

Run with `node sim/swarm-token-sim.mjs 100 30` from `zerobrain/edge`. Relative paid cost: free cloud model and laptop model = 0, haiku = 1, main Claude model = 3 per input token, output tokens 5x, cached prefix 10%. A model of token flows with assumed skill levels, not a measurement.

## Overall (100 runs x 30 days per scenario, 4 scenarios)

| Strategy | Tasks done right | Worst scenario | Paid cost per task (relative) | vs ZeroBrain today | Tokens read per task | Model calls per task | Free cloud calls per day | Seconds per task |
|---|---|---|---|---|---|---|---|---|
| M8. M7 + free laptop model for sub-agents when it's on | 73.8% | 72.1% | 15,373 | 20% | 11,404 | 2.4 | 24 | 26 |
| M7. M6 + cheap models for sub-agents (haiku), Claude main model only to plan and check | 76.8% | 76.7% | 20,049 | 26% | 11,513 | 2.4 | 24 | 26 |
| M9. M6 + pick the sub-agent model by kind of work (haiku for routine and comparisons, main model for research) | 77.7% | 77.3% | 27,854 | 36% | 11,476 | 2.4 | 24 | 26 |
| X1. M9 but split every heavy task, coding too (no effort scaling) | 76.8% | 76.4% | 28,061 | 36% | 11,544 | 2.7 | 24 | 28 |
| X2. M9 but even simple chat goes through a coordinator and a sub-agent | 78.1% | 77.8% | 28,297 | 36% | 14,314 | 4.0 | 72 | 34 |
| M6. M5 + routine steps run as scripts with no model | 78.2% | 77.8% | 30,493 | 39% | 11,382 | 2.4 | 24 | 26 |
| M5. M4 + small preload and recall on demand, frozen cache prefix | 76.5% | 76.0% | 34,893 | 45% | 12,994 | 3.0 | 24 | 28 |
| M2. Coordinator with short scoped briefs and condensed results | 73.7% | 73.1% | 41,435 | 54% | 15,129 | 3.1 | 24 | 27 |
| M4. M3 + split only when the work splits well (effort scaling) | 74.5% | 73.9% | 41,709 | 54% | 15,437 | 3.0 | 24 | 28 |
| M3. M2 + results passed as saved files, not pasted text | 74.2% | 73.6% | 41,732 | 54% | 15,200 | 3.1 | 24 | 28 |
| M1. Swarm where every agent sees the shared thread (group-chat style) | 76.1% | 75.7% | 68,034 | 87% | 23,962 | 3.1 | 24 | 28 |
| S1. ZeroBrain today (budgeted context, free model for chat, one Claude run for heavy work) | 71.7% | 71.5% | 78,836 | 100% | 28,674 | 2.3 | 24 | 55 |
| S0. One agent, whole history in every call | 72.6% | 69.8% | 1,431,954 | 1,925% | 476,780 | 2.3 | 0 | 55 |

### normal

| Strategy | Done right | Paid cost per task | research done right | research cost | code done right | code cost | routine cost |
|---|---|---|---|---|---|---|---|
| S0 | 73.8% | 1,015,530 | 41.4% | 3,788,276 | 78.8% | 968,691 | 2,057,765 |
| S1 | 71.7% | 65,827 | 58.7% | 517,153 | 87.3% | 94,502 | 102,414 |
| M1 | 75.7% | 59,136 | 78.2% | 354,584 | 92.5% | 116,207 | 116,543 |
| M2 | 73.1% | 36,657 | 80.6% | 186,995 | 81.1% | 93,077 | 72,045 |
| M3 | 73.6% | 37,035 | 82.4% | 187,340 | 82.1% | 93,975 | 71,161 |
| M4 | 73.9% | 37,050 | 82.0% | 187,668 | 86.9% | 95,499 | 70,930 |
| M5 | 76.0% | 30,762 | 83.5% | 165,351 | 89.2% | 83,539 | 53,144 |
| M6 | 77.8% | 26,087 | 83.1% | 165,494 | 89.5% | 83,973 | 17,281 |
| M7 | 76.7% | 18,007 | 73.4% | 81,926 | 89.2% | 83,311 | 15,416 |
| M8 | 74.0% | 13,893 | 55.7% | 44,159 | 89.4% | 83,674 | 14,342 |
| M9 | 77.3% | 23,851 | 83.0% | 165,571 | 89.1% | 83,257 | 15,388 |
| X1 | 76.4% | 24,088 | 83.2% | 165,526 | 82.2% | 79,518 | 21,314 |
| X2 | 77.8% | 24,333 | 83.6% | 166,470 | 82.4% | 79,504 | 21,348 |

### laptop often off (50%)

| Strategy | Done right | Paid cost per task | research done right | research cost | code done right | code cost | routine cost |
|---|---|---|---|---|---|---|---|
| S0 | 73.8% | 1,015,530 | 41.4% | 3,788,276 | 78.8% | 968,691 | 2,057,765 |
| S1 | 71.7% | 65,827 | 58.7% | 517,153 | 87.3% | 94,502 | 102,414 |
| M1 | 75.7% | 59,136 | 78.2% | 354,584 | 92.5% | 116,207 | 116,543 |
| M2 | 73.1% | 36,657 | 80.6% | 186,995 | 81.1% | 93,077 | 72,045 |
| M3 | 73.6% | 37,035 | 82.4% | 187,340 | 82.1% | 93,975 | 71,161 |
| M4 | 73.9% | 37,050 | 82.0% | 187,668 | 86.9% | 95,499 | 70,930 |
| M5 | 76.0% | 30,762 | 83.5% | 165,351 | 89.2% | 83,539 | 53,144 |
| M6 | 77.8% | 26,087 | 83.1% | 165,494 | 89.5% | 83,973 | 17,281 |
| M7 | 76.7% | 18,007 | 73.4% | 81,926 | 89.2% | 83,311 | 15,416 |
| M8 | 75.1% | 15,473 | 62.8% | 59,521 | 89.4% | 83,609 | 14,821 |
| M9 | 77.3% | 23,851 | 83.0% | 165,571 | 89.1% | 83,257 | 15,388 |
| X1 | 76.4% | 24,088 | 83.2% | 165,526 | 82.2% | 79,518 | 21,314 |
| X2 | 77.8% | 24,333 | 83.6% | 166,470 | 82.4% | 79,504 | 21,348 |

### long history (4x memory)

| Strategy | Done right | Paid cost per task | research done right | research cost | code done right | code cost | routine cost |
|---|---|---|---|---|---|---|---|
| S0 | 73.0% | 2,203,816 | 40.3% | 7,915,880 | 78.2% | 2,082,642 | 4,536,355 |
| S1 | 71.7% | 65,827 | 58.7% | 517,153 | 87.3% | 94,502 | 102,414 |
| M1 | 75.7% | 59,136 | 78.2% | 354,584 | 92.5% | 116,207 | 116,543 |
| M2 | 73.1% | 36,657 | 80.6% | 186,995 | 81.1% | 93,077 | 72,045 |
| M3 | 73.6% | 37,035 | 82.4% | 187,340 | 82.1% | 93,975 | 71,161 |
| M4 | 73.9% | 37,050 | 82.0% | 187,668 | 86.9% | 95,499 | 70,930 |
| M5 | 76.0% | 30,762 | 83.5% | 165,351 | 89.2% | 83,539 | 53,144 |
| M6 | 77.8% | 26,087 | 83.1% | 165,494 | 89.5% | 83,973 | 17,281 |
| M7 | 76.7% | 18,007 | 73.4% | 81,926 | 89.2% | 83,311 | 15,416 |
| M8 | 74.0% | 13,893 | 55.7% | 44,159 | 89.4% | 83,674 | 14,342 |
| M9 | 77.3% | 23,851 | 83.0% | 165,571 | 89.1% | 83,257 | 15,388 |
| X1 | 76.4% | 24,088 | 83.2% | 165,526 | 82.2% | 79,518 | 21,314 |
| X2 | 77.8% | 24,333 | 83.6% | 166,470 | 82.4% | 79,504 | 21,348 |

### research-heavy week

| Strategy | Done right | Paid cost per task | research done right | research cost | code done right | code cost | routine cost |
|---|---|---|---|---|---|---|---|
| S0 | 69.8% | 1,492,939 | 41.0% | 4,177,388 | 78.2% | 1,085,883 | 2,326,902 |
| S1 | 71.5% | 117,865 | 58.6% | 522,792 | 87.1% | 95,280 | 101,847 |
| M1 | 77.2% | 94,728 | 78.5% | 352,742 | 92.8% | 116,386 | 116,623 |
| M2 | 75.3% | 55,769 | 80.6% | 186,792 | 80.4% | 93,003 | 72,114 |
| M3 | 76.0% | 55,823 | 82.0% | 187,491 | 81.7% | 93,776 | 70,894 |
| M4 | 76.3% | 55,686 | 82.2% | 187,423 | 86.8% | 95,292 | 70,911 |
| M5 | 78.0% | 47,284 | 83.2% | 165,495 | 89.3% | 83,886 | 52,947 |
| M6 | 79.4% | 43,708 | 82.7% | 165,661 | 89.4% | 82,853 | 17,199 |
| M7 | 76.9% | 26,174 | 73.0% | 81,713 | 89.2% | 82,696 | 15,226 |
| M8 | 72.1% | 18,231 | 56.4% | 44,992 | 89.8% | 83,997 | 14,239 |
| M9 | 78.7% | 39,864 | 83.4% | 165,462 | 89.4% | 83,213 | 15,343 |
| X1 | 77.9% | 39,982 | 83.1% | 165,360 | 82.5% | 79,164 | 21,227 |
| X2 | 79.1% | 40,190 | 83.5% | 165,360 | 82.0% | 79,535 | 21,248 |
