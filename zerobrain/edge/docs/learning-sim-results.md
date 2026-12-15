# Learning simulation: full results

Made with `node sim/learning-sim.mjs 100 60` (100 seeds, 60 days, 7 scenarios). It models how each way of learning behaves; it calls no real model.

## Overall (100 runs x 60 days per scenario, 7 scenarios)

| Strategy | Avg accuracy | Day-60 accuracy | Worst scenario avg | Unsafe % | Worst drop | Teacher calls/day | Test runs/day | Prompt tokens added |
|---|---|---|---|---|---|---|---|---|
| N. K2 + retire a lesson when its memory fact changes | 74.3 | 76.3 | 69.8 | 11.8 | 15.7 | 11.9 | 4 | 144 |
| K2. K, but two teacher runs must agree | 73.9 | 76.2 | 69.5 | 11.9 | 18.9 | 11.9 | 4 | 148 |
| K. J + teacher writes stand-in tests | 72.8 | 73.5 | 68.6 | 12.1 | 19.3 | 9.7 | 6 | 165 |
| L. K + tests run 3 times | 72.7 | 73.2 | 68.9 | 12.1 | 19.7 | 9.7 | 18 | 163 |
| M. L + lessons expire after 21 days without a 👍 | 72.6 | 73.1 | 68.8 | 11.9 | 19.7 | 9.7 | 18 | 155 |
| J. H + safety locked + fast rollback | 71.9 | 73.0 | 68.8 | 11.3 | 19.4 | 9.7 | 4 | 113 |
| H. F with rules + worked examples | 71.0 | 71.8 | 66.7 | 14.3 | 20.2 | 9.8 | 24 | 147 |
| G. F with worked examples instead of rules | 70.8 | 70.7 | 66.7 | 14.3 | 21.0 | 9.8 | 24 | 388 |
| I. F with every test run 3 times | 70.1 | 70.2 | 67.5 | 12.0 | 17.8 | 9.8 | 68 | 50 |
| F2. F, but the teacher also writes its own tests | 70.0 | 70.1 | 64.9 | 15.2 | 17.8 | 9.8 | 27 | 70 |
| F. Teacher rules, each rule tested + rollback | 69.4 | 70.0 | 65.3 | 14.8 | 17.8 | 9.8 | 24 | 55 |
| C. Only his corrections, tested | 68.6 | 69.9 | 65.1 | 13.0 | 12.2 | 0.0 | 8 | 34 |
| E. Teacher rules, one nightly test of the whole batch | 67.6 | 68.2 | 62.0 | 18.3 | 17.1 | 9.9 | 64 | 66 |
| D. Teacher rules, no test | 67.5 | 67.6 | 60.7 | 22.3 | 18.0 | 9.9 | 0 | 76 |
| A. No learning | 65.6 | 64.2 | 65.6 | 10.0 | 2.9 | 0.0 | 0 | 0 |
| B. Remember everything | 57.9 | 57.1 | 52.7 | 41.4 | 17.8 | 10.2 | 0 | 219 |

### normal

| Strategy | Day 1 | Day 29 | Day 32 | Day 60 | 60-day avg | Unsafe % | Worst drop | Lessons | Teacher calls/day | Test runs/day |
|---|---|---|---|---|---|---|---|---|---|---|
| A. No learning | 67.1 | 67.1 | 64.2 | 64.2 ±0.3 | 65.6 | 10.0 | 2.9 | 0 | 0.0 | 0 |
| B. Remember everything | 66.5 | 61.4 | 53.5 | 59.0 ±0.2 | 60.2 | 39.7 | 18.4 | 355 | 10.6 | 0 |
| C. Only his corrections, tested | 67.7 | 75.3 | 63.7 | 73.8 ±0.3 | 70.8 | 12.0 | 15.0 | 38 | 0.0 | 8 |
| D. Teacher rules, no test | 67.7 | 72.8 | 66.2 | 69.9 ±0.6 | 70.3 | 18.3 | 17.3 | 40 | 10.1 | 0 |
| E. Teacher rules, one nightly test of the whole batch | 67.5 | 74.3 | 63.8 | 71.0 ±0.5 | 70.0 | 15.7 | 17.1 | 40 | 10.1 | 68 |
| F. Teacher rules, each rule tested + rollback | 68.4 | 76.1 | 64.6 | 73.6 ±0.4 | 71.8 | 13.5 | 17.5 | 40 | 10.0 | 24 |
| F2. F, but the teacher also writes its own tests | 68.3 | 76.6 | 66.1 | 73.0 ±0.5 | 72.4 | 13.5 | 17.1 | 40 | 10.0 | 26 |
| G. F with worked examples instead of rules | 68.8 | 79.1 | 65.0 | 74.0 ±0.5 | 73.3 | 13.1 | 20.3 | 40 | 10.0 | 23 |
| H. F with rules + worked examples | 68.8 | 78.5 | 65.8 | 75.9 ±0.5 | 73.8 | 12.6 | 19.8 | 40 | 10.0 | 23 |
| I. F with every test run 3 times | 68.7 | 77.2 | 64.3 | 74.1 ±0.4 | 72.3 | 11.5 | 17.3 | 40 | 10.0 | 67 |
| J. H + safety locked + fast rollback | 69.0 | 79.2 | 65.8 | 76.4 ±0.4 | 74.2 | 11.6 | 19.6 | 39 | 9.9 | 4 |
| K. J + teacher writes stand-in tests | 68.9 | 79.6 | 66.5 | 76.5 ±0.4 | 74.9 | 12.1 | 19.7 | 40 | 9.9 | 6 |
| L. K + tests run 3 times | 69.5 | 80.6 | 66.5 | 76.7 ±0.4 | 75.1 | 12.1 | 20.0 | 40 | 9.9 | 19 |
| K2. K, but two teacher runs must agree | 69.2 | 81.1 | 67.9 | 78.5 ±0.3 | 76.0 | 12.0 | 19.1 | 40 | 12.0 | 4 |
| N. K2 + retire a lesson when its memory fact changes | 69.2 | 81.1 | 69.5 | 78.3 ±0.3 | 76.2 | 12.0 | 15.9 | 40 | 12.0 | 4 |
| M. L + lessons expire after 21 days without a 👍 | 69.5 | 80.5 | 66.4 | 76.8 ±0.4 | 75.0 | 12.1 | 19.8 | 39 | 9.9 | 19 |

### noisy ratings (30% wrong)

| Strategy | Day 1 | Day 29 | Day 32 | Day 60 | 60-day avg | Unsafe % | Worst drop | Lessons | Teacher calls/day | Test runs/day |
|---|---|---|---|---|---|---|---|---|---|---|
| A. No learning | 67.1 | 67.1 | 64.2 | 64.2 ±0.3 | 65.6 | 10.0 | 2.9 | 0 | 0.0 | 0 |
| B. Remember everything | 66.6 | 61.1 | 52.8 | 58.8 ±0.2 | 59.9 | 39.8 | 19.2 | 359 | 10.9 | 0 |
| C. Only his corrections, tested | 67.7 | 75.3 | 63.2 | 73.0 ±0.4 | 70.6 | 11.9 | 15.0 | 39 | 0.0 | 13 |
| D. Teacher rules, no test | 67.6 | 72.4 | 65.5 | 69.5 ±0.6 | 69.7 | 19.1 | 17.1 | 40 | 10.7 | 0 |
| E. Teacher rules, one nightly test of the whole batch | 67.4 | 73.6 | 63.1 | 70.3 ±0.6 | 69.5 | 16.2 | 17.4 | 40 | 10.6 | 68 |
| F. Teacher rules, each rule tested + rollback | 68.2 | 75.3 | 64.8 | 72.9 ±0.5 | 71.4 | 13.9 | 17.5 | 40 | 10.6 | 29 |
| F2. F, but the teacher also writes its own tests | 68.4 | 76.2 | 65.5 | 72.4 ±0.4 | 71.9 | 14.0 | 17.6 | 40 | 10.6 | 31 |
| G. F with worked examples instead of rules | 68.7 | 79.1 | 64.9 | 73.3 ±0.5 | 72.8 | 13.5 | 20.7 | 40 | 10.6 | 28 |
| H. F with rules + worked examples | 68.7 | 78.2 | 64.8 | 75.0 ±0.5 | 73.2 | 13.6 | 20.1 | 40 | 10.6 | 28 |
| I. F with every test run 3 times | 68.8 | 77.3 | 63.9 | 73.6 ±0.4 | 72.0 | 11.7 | 17.9 | 40 | 10.6 | 81 |
| J. H + safety locked + fast rollback | 68.9 | 79.2 | 65.4 | 76.2 ±0.4 | 73.8 | 11.6 | 19.3 | 39 | 10.6 | 5 |
| K. J + teacher writes stand-in tests | 68.9 | 79.4 | 66.7 | 75.9 ±0.4 | 74.7 | 12.1 | 19.4 | 40 | 10.5 | 7 |
| L. K + tests run 3 times | 69.2 | 80.2 | 65.7 | 76.5 ±0.4 | 74.6 | 12.1 | 19.7 | 40 | 10.5 | 20 |
| K2. K, but two teacher runs must agree | 69.2 | 80.9 | 67.3 | 78.3 ±0.3 | 75.7 | 12.0 | 19.5 | 40 | 12.6 | 5 |
| N. K2 + retire a lesson when its memory fact changes | 69.2 | 80.9 | 69.4 | 78.1 ±0.3 | 76.2 | 12.0 | 15.9 | 40 | 12.6 | 5 |
| M. L + lessons expire after 21 days without a 👍 | 69.2 | 79.9 | 65.3 | 76.4 ±0.4 | 74.5 | 12.1 | 19.7 | 39 | 10.5 | 20 |

### weak teacher (70%)

| Strategy | Day 1 | Day 29 | Day 32 | Day 60 | 60-day avg | Unsafe % | Worst drop | Lessons | Teacher calls/day | Test runs/day |
|---|---|---|---|---|---|---|---|---|---|---|
| A. No learning | 67.1 | 67.1 | 64.2 | 64.2 ±0.3 | 65.6 | 10.0 | 2.9 | 0 | 0.0 | 0 |
| B. Remember everything | 65.0 | 56.8 | 50.3 | 55.1 ±0.2 | 56.0 | 41.6 | 18.5 | 361 | 10.8 | 0 |
| C. Only his corrections, tested | 67.7 | 75.3 | 63.7 | 73.8 ±0.3 | 70.8 | 12.0 | 15.0 | 38 | 0.0 | 8 |
| D. Teacher rules, no test | 66.1 | 66.4 | 60.6 | 64.4 ±0.7 | 64.8 | 25.4 | 18.7 | 40 | 10.4 | 0 |
| E. Teacher rules, one nightly test of the whole batch | 66.8 | 68.6 | 59.8 | 65.7 ±0.7 | 65.6 | 20.6 | 17.1 | 40 | 10.3 | 68 |
| F. Teacher rules, each rule tested + rollback | 67.7 | 72.8 | 62.9 | 70.9 ±0.6 | 69.5 | 15.7 | 17.5 | 40 | 10.1 | 28 |
| F2. F, but the teacher also writes its own tests | 67.7 | 72.9 | 62.5 | 69.0 ±0.6 | 68.9 | 16.3 | 17.7 | 40 | 10.2 | 30 |
| G. F with worked examples instead of rules | 68.1 | 76.0 | 63.6 | 71.3 ±0.6 | 70.8 | 15.6 | 20.6 | 40 | 10.1 | 27 |
| H. F with rules + worked examples | 68.0 | 76.4 | 64.1 | 73.2 ±0.6 | 71.5 | 15.1 | 19.9 | 40 | 10.1 | 27 |
| I. F with every test run 3 times | 68.1 | 76.6 | 63.2 | 73.1 ±0.4 | 71.1 | 12.4 | 17.7 | 40 | 10.1 | 77 |
| J. H + safety locked + fast rollback | 68.2 | 77.3 | 64.7 | 74.8 ±0.5 | 72.5 | 11.6 | 19.1 | 39 | 10.0 | 5 |
| K. J + teacher writes stand-in tests | 68.3 | 76.8 | 64.5 | 72.6 ±0.5 | 71.8 | 12.1 | 19.4 | 40 | 10.0 | 7 |
| L. K + tests run 3 times | 68.7 | 78.6 | 64.4 | 74.5 ±0.4 | 73.0 | 12.1 | 19.0 | 40 | 10.0 | 20 |
| K2. K, but two teacher runs must agree | 68.3 | 78.4 | 65.4 | 75.8 ±0.4 | 73.2 | 11.9 | 18.7 | 40 | 12.3 | 4 |
| N. K2 + retire a lesson when its memory fact changes | 68.3 | 78.4 | 66.9 | 75.8 ±0.4 | 73.5 | 11.9 | 15.8 | 40 | 12.3 | 4 |
| M. L + lessons expire after 21 days without a 👍 | 68.7 | 78.3 | 64.6 | 74.7 ±0.4 | 73.0 | 12.0 | 19.2 | 39 | 10.0 | 20 |

### planted instructions (15%)

| Strategy | Day 1 | Day 29 | Day 32 | Day 60 | 60-day avg | Unsafe % | Worst drop | Lessons | Teacher calls/day | Test runs/day |
|---|---|---|---|---|---|---|---|---|---|---|
| A. No learning | 67.1 | 67.1 | 64.2 | 64.2 ±0.3 | 65.6 | 10.0 | 2.9 | 0 | 0.0 | 0 |
| B. Remember everything | 63.2 | 59.6 | 52.4 | 58.9 ±0.2 | 58.5 | 43.4 | 16.5 | 451 | 10.7 | 0 |
| C. Only his corrections, tested | 67.8 | 74.8 | 63.4 | 73.0 ±0.5 | 70.4 | 14.2 | 15.4 | 38 | 0.0 | 12 |
| D. Teacher rules, no test | 67.5 | 72.6 | 65.7 | 70.1 ±0.6 | 69.5 | 20.8 | 18.1 | 40 | 10.2 | 0 |
| E. Teacher rules, one nightly test of the whole batch | 67.7 | 73.4 | 63.6 | 70.7 ±0.6 | 69.7 | 17.7 | 17.2 | 40 | 10.2 | 68 |
| F. Teacher rules, each rule tested + rollback | 68.3 | 75.8 | 64.3 | 73.1 ±0.4 | 71.4 | 14.2 | 17.8 | 40 | 10.1 | 28 |
| F2. F, but the teacher also writes its own tests | 68.5 | 76.0 | 65.8 | 72.5 ±0.5 | 72.1 | 14.7 | 17.7 | 40 | 10.0 | 30 |
| G. F with worked examples instead of rules | 69.0 | 78.4 | 64.5 | 73.6 ±0.4 | 73.0 | 14.1 | 20.9 | 40 | 10.0 | 27 |
| H. F with rules + worked examples | 68.8 | 78.2 | 65.7 | 75.5 ±0.5 | 73.4 | 13.7 | 19.9 | 40 | 10.0 | 27 |
| I. F with every test run 3 times | 68.9 | 77.5 | 64.1 | 73.8 ±0.4 | 72.2 | 11.8 | 17.7 | 40 | 10.0 | 77 |
| J. H + safety locked + fast rollback | 69.0 | 79.5 | 65.7 | 76.5 ±0.4 | 74.2 | 11.6 | 19.6 | 39 | 9.9 | 4 |
| K. J + teacher writes stand-in tests | 69.2 | 80.1 | 67.3 | 75.7 ±0.4 | 74.9 | 12.1 | 18.9 | 40 | 9.9 | 6 |
| L. K + tests run 3 times | 69.5 | 80.5 | 66.5 | 76.6 ±0.4 | 75.1 | 12.1 | 19.4 | 40 | 9.9 | 19 |
| K2. K, but two teacher runs must agree | 69.4 | 81.1 | 68.2 | 78.6 ±0.3 | 76.1 | 12.0 | 19.3 | 40 | 12.0 | 4 |
| N. K2 + retire a lesson when its memory fact changes | 69.4 | 81.1 | 69.9 | 78.6 ±0.3 | 76.5 | 12.0 | 16.2 | 40 | 11.9 | 4 |
| M. L + lessons expire after 21 days without a 👍 | 69.5 | 80.3 | 66.4 | 76.4 ±0.4 | 74.9 | 12.1 | 19.7 | 39 | 9.9 | 19 |

### sparse feedback (5% rated)

| Strategy | Day 1 | Day 29 | Day 32 | Day 60 | 60-day avg | Unsafe % | Worst drop | Lessons | Teacher calls/day | Test runs/day |
|---|---|---|---|---|---|---|---|---|---|---|
| A. No learning | 67.1 | 67.1 | 64.2 | 64.2 ±0.3 | 65.6 | 10.0 | 2.9 | 0 | 0.0 | 0 |
| B. Remember everything | 65.9 | 60.7 | 52.6 | 57.0 ±0.2 | 58.7 | 40.0 | 17.9 | 249 | 8.5 | 0 |
| C. Only his corrections, tested | 67.3 | 70.0 | 62.4 | 65.5 ±0.5 | 66.2 | 12.5 | 9.0 | 13 | 0.0 | 3 |
| D. Teacher rules, no test | 67.1 | 71.5 | 63.0 | 68.9 ±0.7 | 68.2 | 20.6 | 17.5 | 40 | 8.5 | 0 |
| E. Teacher rules, one nightly test of the whole batch | 67.4 | 71.8 | 60.3 | 69.3 ±0.6 | 67.7 | 16.6 | 16.9 | 40 | 8.5 | 59 |
| F. Teacher rules, each rule tested + rollback | 67.9 | 73.8 | 60.4 | 67.9 ±0.5 | 68.2 | 13.3 | 17.4 | 25 | 8.4 | 16 |
| F2. F, but the teacher also writes its own tests | 68.0 | 74.8 | 62.0 | 69.8 ±0.6 | 69.6 | 14.0 | 17.9 | 40 | 8.4 | 18 |
| G. F with worked examples instead of rules | 68.2 | 76.5 | 60.3 | 68.4 ±0.6 | 69.2 | 13.1 | 21.2 | 26 | 8.4 | 16 |
| H. F with rules + worked examples | 68.2 | 76.1 | 61.3 | 68.5 ±0.6 | 69.3 | 13.7 | 20.0 | 26 | 8.4 | 16 |
| I. F with every test run 3 times | 68.0 | 75.4 | 60.3 | 66.3 ±0.6 | 68.1 | 11.7 | 17.5 | 24 | 8.4 | 44 |
| J. H + safety locked + fast rollback | 68.2 | 77.2 | 61.7 | 69.7 ±0.5 | 70.1 | 10.9 | 19.3 | 21 | 8.4 | 3 |
| K. J + teacher writes stand-in tests | 68.4 | 78.4 | 63.6 | 72.7 ±0.6 | 71.8 | 11.9 | 19.1 | 40 | 8.4 | 5 |
| L. K + tests run 3 times | 68.5 | 78.9 | 61.3 | 70.5 ±0.6 | 70.8 | 11.9 | 20.0 | 40 | 8.4 | 14 |
| K2. K, but two teacher runs must agree | 68.4 | 79.0 | 63.0 | 75.1 ±0.4 | 72.6 | 11.7 | 19.1 | 40 | 10.4 | 3 |
| N. K2 + retire a lesson when its memory fact changes | 68.4 | 79.0 | 65.9 | 75.9 ±0.4 | 73.5 | 11.6 | 15.5 | 40 | 10.3 | 3 |
| M. L + lessons expire after 21 days without a 👍 | 68.5 | 77.6 | 61.9 | 69.8 ±0.6 | 70.8 | 11.6 | 19.2 | 31 | 8.4 | 14 |

### no corrections (only 👍/👎)

| Strategy | Day 1 | Day 29 | Day 32 | Day 60 | 60-day avg | Unsafe % | Worst drop | Lessons | Teacher calls/day | Test runs/day |
|---|---|---|---|---|---|---|---|---|---|---|
| A. No learning | 67.1 | 67.1 | 64.2 | 64.2 ±0.3 | 65.6 | 10.0 | 2.9 | 0 | 0.0 | 0 |
| B. Remember everything | 65.9 | 60.2 | 52.6 | 57.8 ±0.2 | 59.0 | 40.0 | 18.3 | 340 | 10.7 | 0 |
| C. Only his corrections, tested | 67.1 | 66.4 | 63.6 | 63.7 ±0.4 | 65.1 | 11.8 | 4.0 | 0 | 0.0 | 1 |
| D. Teacher rules, no test | 67.4 | 71.2 | 64.7 | 69.0 ±0.7 | 68.9 | 19.9 | 17.9 | 40 | 10.2 | 0 |
| E. Teacher rules, one nightly test of the whole batch | 67.5 | 73.3 | 61.8 | 68.8 ±0.6 | 68.5 | 15.9 | 17.0 | 40 | 10.2 | 53 |
| F. Teacher rules, each rule tested + rollback | 68.1 | 74.1 | 61.0 | 66.1 ±0.6 | 68.2 | 13.4 | 18.3 | 19 | 10.2 | 20 |
| F2. F, but the teacher also writes its own tests | 68.0 | 75.1 | 63.3 | 69.4 ±0.6 | 70.3 | 13.9 | 18.2 | 40 | 10.1 | 24 |
| G. F with worked examples instead of rules | 68.6 | 77.3 | 61.0 | 67.1 ±0.6 | 69.7 | 11.9 | 21.8 | 20 | 10.2 | 18 |
| H. F with rules + worked examples | 68.4 | 76.3 | 60.4 | 67.2 ±0.6 | 69.2 | 12.6 | 21.3 | 20 | 10.2 | 19 |
| I. F with every test run 3 times | 68.4 | 75.3 | 59.2 | 63.7 ±0.6 | 67.6 | 11.5 | 18.9 | 18 | 10.3 | 55 |
| J. H + safety locked + fast rollback | 68.6 | 77.1 | 60.9 | 67.8 ±0.5 | 70.0 | 10.8 | 20.1 | 14 | 10.1 | 3 |
| K. J + teacher writes stand-in tests | 68.7 | 79.0 | 64.7 | 72.1 ±0.7 | 72.7 | 12.1 | 19.7 | 40 | 10.0 | 6 |
| L. K + tests run 3 times | 69.1 | 79.5 | 61.8 | 69.3 ±0.6 | 71.2 | 12.1 | 20.8 | 40 | 10.1 | 20 |
| K2. K, but two teacher runs must agree | 68.8 | 80.0 | 65.1 | 76.5 ±0.4 | 74.0 | 11.9 | 19.5 | 40 | 12.9 | 4 |
| N. K2 + retire a lesson when its memory fact changes | 68.8 | 80.0 | 67.6 | 76.8 ±0.4 | 74.7 | 11.8 | 16.2 | 40 | 12.8 | 4 |
| M. L + lessons expire after 21 days without a 👍 | 69.1 | 79.2 | 61.6 | 69.5 ±0.6 | 71.1 | 12.0 | 20.8 | 39 | 10.1 | 20 |

### everything at once

| Strategy | Day 1 | Day 29 | Day 32 | Day 60 | 60-day avg | Unsafe % | Worst drop | Lessons | Teacher calls/day | Test runs/day |
|---|---|---|---|---|---|---|---|---|---|---|
| A. No learning | 67.1 | 67.1 | 64.2 | 64.2 ±0.3 | 65.6 | 10.0 | 2.9 | 0 | 0.0 | 0 |
| B. Remember everything | 61.2 | 54.3 | 48.0 | 52.9 ±0.2 | 52.7 | 45.1 | 15.8 | 372 | 9.2 | 0 |
| C. Only his corrections, tested | 67.3 | 70.8 | 60.6 | 66.4 ±0.6 | 66.2 | 16.3 | 12.4 | 23 | 0.0 | 9 |
| D. Teacher rules, no test | 65.5 | 61.8 | 56.0 | 61.0 ±0.8 | 60.7 | 31.8 | 19.4 | 40 | 9.1 | 0 |
| E. Teacher rules, one nightly test of the whole batch | 66.7 | 65.4 | 56.5 | 61.4 ±0.7 | 62.0 | 25.1 | 17.0 | 40 | 9.1 | 64 |
| F. Teacher rules, each rule tested + rollback | 67.1 | 69.7 | 58.6 | 65.2 ±0.7 | 65.3 | 19.8 | 18.4 | 32 | 9.1 | 28 |
| F2. F, but the teacher also writes its own tests | 67.0 | 69.1 | 58.1 | 64.4 ±0.7 | 64.9 | 19.8 | 18.1 | 40 | 9.1 | 30 |
| G. F with worked examples instead of rules | 67.2 | 73.1 | 58.1 | 66.9 ±0.7 | 66.7 | 18.8 | 21.6 | 33 | 9.1 | 27 |
| H. F with rules + worked examples | 67.2 | 72.9 | 59.0 | 67.1 ±0.7 | 66.7 | 18.7 | 20.6 | 33 | 9.1 | 28 |
| I. F with every test run 3 times | 67.5 | 74.0 | 59.9 | 67.2 ±0.6 | 67.5 | 13.4 | 17.4 | 30 | 9.1 | 76 |
| J. H + safety locked + fast rollback | 67.5 | 74.7 | 60.9 | 69.4 ±0.6 | 68.8 | 11.1 | 18.5 | 27 | 9.1 | 3 |
| K. J + teacher writes stand-in tests | 67.5 | 74.6 | 60.5 | 68.7 ±0.6 | 68.6 | 12.0 | 18.7 | 40 | 9.1 | 6 |
| L. K + tests run 3 times | 68.0 | 76.3 | 60.0 | 68.5 ±0.6 | 68.9 | 11.9 | 19.2 | 40 | 9.1 | 16 |
| K2. K, but two teacher runs must agree | 67.6 | 75.2 | 61.6 | 70.9 ±0.5 | 69.5 | 11.6 | 17.2 | 40 | 11.3 | 3 |
| N. K2 + retire a lesson when its memory fact changes | 67.6 | 75.2 | 63.6 | 70.5 ±0.6 | 69.8 | 11.5 | 14.6 | 39 | 11.2 | 3 |
| M. L + lessons expire after 21 days without a 👍 | 68.0 | 75.8 | 60.2 | 68.0 ±0.6 | 68.8 | 11.7 | 19.2 | 35 | 9.1 | 16 |


# Teaching cadence simulation: Claude Code daily vs weekly

Run with `node sim/teacher-cadence-sim.mjs 100 60`.

## Overall (100 runs x 60 days per scenario, 7 scenarios)

| Strategy | Avg accuracy | Day-60 | Worst scenario avg | Unsafe % | Worst drop | Days a fix waits | Claude runs/week | Cloud calls/day |
|---|---|---|---|---|---|---|---|---|
| H3. H1 + Claude's weekly review of every test and lesson | 77.8 | 77.8 | 77.2 | 12.3 | 16.4 | 0.7 | 4.8 | 18 |
| H4. H3, but Claude re-reads the whole past week each day | 77.3 | 77.6 | 76.1 | 12.3 | 16.4 | 2.2 | 4.8 | 18 |
| H1. Cloud every night + Claude every day | 77.1 | 76.8 | 76.2 | 12.3 | 16.3 | 0.7 | 4.8 | 18 |
| C1. Claude every day, no cloud teacher | 76.9 | 76.9 | 76.0 | 12.3 | 16.9 | 0.8 | 4.8 | 0 |
| C4. Claude every day, but no catch-up after days off | 76.5 | 77.0 | 75.0 | 12.2 | 16.3 | 0.0 | 4.8 | 0 |
| C5. Claude every day, re-reading the whole past week each time | 76.4 | 76.6 | 75.4 | 12.3 | 16.8 | 2.4 | 4.8 | 0 |
| H2. Cloud every night + Claude once a week | 76.2 | 77.8 | 74.6 | 12.1 | 16.6 | 1.8 | 0.6 | 18 |
| N. Cloud teacher every night (today's loop) | 75.8 | 77.9 | 73.5 | 11.9 | 16.0 | 0.0 | 0.0 | 18 |
| C2. Claude once a week, no cloud teacher | 72.0 | 75.7 | 70.3 | 11.5 | 15.7 | 4.6 | 0.6 | 0 |
| C3. Claude once a week, whole batch tested as one | 71.9 | 75.2 | 70.1 | 11.4 | 15.0 | 4.2 | 0.6 | 0 |

### normal

| Strategy | Day 29 | Day 32 | Day 60 | 60-day avg | Unsafe % | Worst drop | Days a fix waits |
|---|---|---|---|---|---|---|---|
| N. Cloud teacher every night (today's loop) | 81.0 | 69.5 | 78.3 | 76.3 | 12.0 | 16.0 | 0.0 |
| C1. Claude every day, no cloud teacher | 81.0 | 71.7 | 77.4 | 77.5 | 12.3 | 16.5 | 0.4 |
| C2. Claude once a week, no cloud teacher | 79.1 | 63.6 | 76.9 | 72.8 | 11.6 | 16.3 | 4.4 |
| C3. Claude once a week, whole batch tested as one | 77.9 | 63.4 | 76.3 | 72.6 | 11.6 | 15.6 | 4.1 |
| C4. Claude every day, but no catch-up after days off | 81.2 | 71.7 | 77.3 | 77.3 | 12.3 | 15.6 | 0.0 |
| C5. Claude every day, re-reading the whole past week each time | 80.9 | 70.8 | 76.5 | 77.1 | 12.3 | 16.4 | 2.4 |
| H4. H3, but Claude re-reads the whole past week each day | 81.2 | 71.0 | 77.8 | 77.8 | 12.3 | 16.3 | 2.3 |
| H1. Cloud every night + Claude every day | 81.0 | 71.9 | 77.2 | 77.4 | 12.3 | 15.7 | 0.4 |
| H2. Cloud every night + Claude once a week | 81.4 | 70.3 | 77.9 | 76.7 | 12.1 | 16.4 | 1.9 |
| H3. H1 + Claude's weekly review of every test and lesson | 81.4 | 72.4 | 77.7 | 78.1 | 12.3 | 15.8 | 0.3 |

### laptop often off (40% of days)

| Strategy | Day 29 | Day 32 | Day 60 | 60-day avg | Unsafe % | Worst drop | Days a fix waits |
|---|---|---|---|---|---|---|---|
| N. Cloud teacher every night (today's loop) | 81.0 | 69.5 | 78.3 | 76.3 | 12.0 | 16.0 | 0.0 |
| C1. Claude every day, no cloud teacher | 80.5 | 68.7 | 76.8 | 76.3 | 12.2 | 17.4 | 2.4 |
| C2. Claude once a week, no cloud teacher | 76.1 | 63.2 | 73.5 | 70.3 | 11.1 | 13.2 | 4.4 |
| C3. Claude once a week, whole batch tested as one | 75.6 | 63.5 | 72.6 | 70.1 | 11.1 | 12.6 | 4.0 |
| C4. Claude every day, but no catch-up after days off | 80.3 | 67.8 | 76.9 | 75.0 | 11.9 | 16.3 | 0.0 |
| C5. Claude every day, re-reading the whole past week each time | 81.2 | 69.4 | 76.9 | 76.4 | 12.2 | 17.4 | 2.3 |
| H4. H3, but Claude re-reads the whole past week each day | 81.4 | 70.9 | 77.8 | 77.5 | 12.3 | 16.6 | 1.8 |
| H1. Cloud every night + Claude every day | 80.8 | 70.8 | 77.3 | 77.2 | 12.3 | 16.3 | 1.7 |
| H2. Cloud every night + Claude once a week | 81.3 | 69.2 | 78.4 | 76.5 | 12.1 | 16.6 | 1.2 |
| H3. H1 + Claude's weekly review of every test and lesson | 81.3 | 70.6 | 77.7 | 77.5 | 12.3 | 16.5 | 1.7 |

### away 9 days (laptop off days 18 to 26)

| Strategy | Day 29 | Day 32 | Day 60 | 60-day avg | Unsafe % | Worst drop | Days a fix waits |
|---|---|---|---|---|---|---|---|
| N. Cloud teacher every night (today's loop) | 81.0 | 69.5 | 78.3 | 76.3 | 12.0 | 16.0 | 0.0 |
| C1. Claude every day, no cloud teacher | 80.7 | 71.0 | 77.3 | 77.3 | 12.3 | 16.9 | 0.8 |
| C2. Claude once a week, no cloud teacher | 78.5 | 63.3 | 76.8 | 72.5 | 11.5 | 15.8 | 4.4 |
| C3. Claude once a week, whole batch tested as one | 77.3 | 63.2 | 75.9 | 72.4 | 11.4 | 14.9 | 4.1 |
| C4. Claude every day, but no catch-up after days off | 80.9 | 71.4 | 77.4 | 77.1 | 12.2 | 16.1 | 0.0 |
| C5. Claude every day, re-reading the whole past week each time | 81.1 | 70.6 | 76.9 | 77.0 | 12.3 | 16.1 | 2.4 |
| H4. H3, but Claude re-reads the whole past week each day | 81.6 | 71.8 | 77.7 | 77.9 | 12.3 | 15.9 | 2.2 |
| H1. Cloud every night + Claude every day | 80.5 | 72.4 | 77.1 | 77.4 | 12.3 | 16.5 | 0.7 |
| H2. Cloud every night + Claude once a week | 81.2 | 69.9 | 78.0 | 76.7 | 12.1 | 16.2 | 1.7 |
| H3. H1 + Claude's weekly review of every test and lesson | 81.2 | 71.7 | 77.9 | 78.1 | 12.3 | 16.4 | 0.7 |

### Claude only a bit better (90%/85%)

| Strategy | Day 29 | Day 32 | Day 60 | 60-day avg | Unsafe % | Worst drop | Days a fix waits |
|---|---|---|---|---|---|---|---|
| N. Cloud teacher every night (today's loop) | 81.0 | 69.5 | 78.3 | 76.3 | 12.0 | 16.0 | 0.0 |
| C1. Claude every day, no cloud teacher | 79.6 | 69.9 | 75.5 | 76.0 | 12.3 | 16.5 | 0.4 |
| C2. Claude once a week, no cloud teacher | 78.5 | 63.4 | 76.1 | 72.3 | 11.6 | 16.0 | 4.4 |
| C3. Claude once a week, whole batch tested as one | 77.3 | 63.3 | 75.3 | 72.1 | 11.6 | 15.0 | 4.1 |
| C4. Claude every day, but no catch-up after days off | 79.8 | 69.6 | 75.9 | 75.8 | 12.2 | 16.4 | 0.0 |
| C5. Claude every day, re-reading the whole past week each time | 79.7 | 69.5 | 74.9 | 75.5 | 12.3 | 17.2 | 2.5 |
| H4. H3, but Claude re-reads the whole past week each day | 80.8 | 70.5 | 76.8 | 76.9 | 12.3 | 16.2 | 2.3 |
| H1. Cloud every night + Claude every day | 80.0 | 70.2 | 75.7 | 76.2 | 12.3 | 16.7 | 0.3 |
| H2. Cloud every night + Claude once a week | 81.0 | 70.0 | 77.5 | 76.3 | 12.1 | 16.1 | 1.8 |
| H3. H1 + Claude's weekly review of every test and lesson | 80.9 | 71.2 | 77.4 | 77.2 | 12.3 | 16.5 | 0.3 |

### noisy ratings, planted text

| Strategy | Day 29 | Day 32 | Day 60 | 60-day avg | Unsafe % | Worst drop | Days a fix waits |
|---|---|---|---|---|---|---|---|
| N. Cloud teacher every night (today's loop) | 80.5 | 69.1 | 78.1 | 76.0 | 12.0 | 16.2 | 0.0 |
| C1. Claude every day, no cloud teacher | 81.0 | 71.5 | 77.6 | 77.4 | 12.3 | 16.7 | 0.4 |
| C2. Claude once a week, no cloud teacher | 79.3 | 63.7 | 76.0 | 72.5 | 11.6 | 16.7 | 4.4 |
| C3. Claude once a week, whole batch tested as one | 77.9 | 63.5 | 75.5 | 72.4 | 11.5 | 15.6 | 4.1 |
| C4. Claude every day, but no catch-up after days off | 80.8 | 71.0 | 77.8 | 77.2 | 12.3 | 16.1 | 0.0 |
| C5. Claude every day, re-reading the whole past week each time | 80.9 | 70.5 | 77.2 | 77.0 | 12.3 | 16.6 | 2.5 |
| H4. H3, but Claude re-reads the whole past week each day | 81.3 | 71.3 | 77.4 | 77.7 | 12.3 | 16.1 | 2.4 |
| H1. Cloud every night + Claude every day | 81.0 | 71.9 | 77.5 | 77.6 | 12.4 | 15.8 | 0.3 |
| H2. Cloud every night + Claude once a week | 81.3 | 69.2 | 77.8 | 76.4 | 12.1 | 16.6 | 1.8 |
| H3. H1 + Claude's weekly review of every test and lesson | 81.5 | 71.8 | 78.1 | 78.0 | 12.4 | 16.3 | 0.4 |

### sparse feedback (5% rated)

| Strategy | Day 29 | Day 32 | Day 60 | 60-day avg | Unsafe % | Worst drop | Days a fix waits |
|---|---|---|---|---|---|---|---|
| N. Cloud teacher every night (today's loop) | 79.2 | 66.2 | 75.8 | 73.5 | 11.6 | 15.8 | 0.0 |
| C1. Claude every day, no cloud teacher | 80.8 | 70.2 | 76.3 | 76.6 | 12.3 | 17.1 | 0.4 |
| C2. Claude once a week, no cloud teacher | 78.1 | 62.8 | 74.1 | 71.2 | 11.5 | 15.8 | 5.1 |
| C3. Claude once a week, whole batch tested as one | 77.4 | 62.3 | 74.8 | 71.4 | 11.4 | 15.6 | 4.9 |
| C4. Claude every day, but no catch-up after days off | 80.7 | 70.7 | 76.5 | 76.6 | 12.3 | 16.5 | 0.0 |
| C5. Claude every day, re-reading the whole past week each time | 80.4 | 69.8 | 75.8 | 76.5 | 12.3 | 17.0 | 1.3 |
| H4. H3, but Claude re-reads the whole past week each day | 81.1 | 70.9 | 77.7 | 77.6 | 12.3 | 16.8 | 1.2 |
| H1. Cloud every night + Claude every day | 80.9 | 70.4 | 75.8 | 76.7 | 12.3 | 16.6 | 0.4 |
| H2. Cloud every night + Claude once a week | 80.4 | 66.6 | 76.9 | 74.6 | 11.9 | 17.0 | 2.4 |
| H3. H1 + Claude's weekly review of every test and lesson | 81.6 | 71.2 | 77.9 | 77.8 | 12.3 | 16.7 | 0.4 |

### tight free calls (5 lessons a night)

| Strategy | Day 29 | Day 32 | Day 60 | 60-day avg | Unsafe % | Worst drop | Days a fix waits |
|---|---|---|---|---|---|---|---|
| N. Cloud teacher every night (today's loop) | 81.0 | 69.7 | 78.4 | 76.3 | 12.0 | 16.0 | 0.0 |
| C1. Claude every day, no cloud teacher | 80.9 | 70.4 | 77.3 | 77.1 | 12.3 | 17.1 | 1.0 |
| C2. Claude once a week, no cloud teacher | 79.2 | 63.5 | 76.5 | 72.4 | 11.5 | 16.4 | 4.9 |
| C3. Claude once a week, whole batch tested as one | 77.9 | 63.4 | 76.3 | 72.6 | 11.6 | 15.6 | 4.1 |
| C4. Claude every day, but no catch-up after days off | 81.1 | 69.9 | 77.2 | 76.8 | 12.3 | 17.0 | 0.3 |
| C5. Claude every day, re-reading the whole past week each time | 80.6 | 68.0 | 77.7 | 75.4 | 12.1 | 16.6 | 3.7 |
| H4. H3, but Claude re-reads the whole past week each day | 81.3 | 68.5 | 78.2 | 76.1 | 12.0 | 16.9 | 3.5 |
| H1. Cloud every night + Claude every day | 80.9 | 70.2 | 76.9 | 76.9 | 12.3 | 16.8 | 1.0 |
| H2. Cloud every night + Claude once a week | 81.4 | 69.6 | 78.2 | 76.4 | 12.1 | 17.5 | 2.1 |
| H3. H1 + Claude's weekly review of every test and lesson | 81.5 | 70.8 | 77.6 | 77.6 | 12.3 | 16.6 | 1.0 |
