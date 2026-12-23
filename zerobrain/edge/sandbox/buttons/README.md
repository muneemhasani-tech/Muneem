# ZeroBrain, all by tapping (sandbox plan)

Not wired into the bot. This maps every ZeroBrain job to buttons and checks the map before anything is built.

- `map.ts`: 9 home areas (bottom keyboard) and every job, with its questions as chips and the command it runs.
- `sim.ts`: what Telegram would show for each tap; "Did you mean" buttons for loose typed messages; buttons after a photo, file or voice note.
- `buttons.test.ts`: every job is in one area and in Everything, runs in 2 taps plus one per question, ends in a command the bot already understands (cloud or laptop), fits Telegram's 64-byte button limit, has Back and Home, plain words; real answers from the chips; 17 loose messages get the right job in the top 3; typed messages are never rewritten.
- `preview.txt`: every screen as text. `npx tsx sandbox/buttons/preview.ts` rewrites it.

Rules: typing and voice still go to the bot exactly as before. Buttons sit on top of the same commands.
