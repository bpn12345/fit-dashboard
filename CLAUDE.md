Garmin FIT dashboard: React and TypeScript in `src/`, Rust and DuckDB in `src-tauri/`. Ships as a web app and a Tauri desktop app.

- Frontend: `npm run dev` (port 5173)
- Backend: `cd src-tauri && cargo run --release --features web` (port 8080)
- Tests: `npm test`, `cd src-tauri && cargo test --features web`, and `python3 scripts/test_squats.py`
- No linter is configured; `npm run lint` does nothing.
- UI text lives in `src/i18n/`; update every language file together.
- Never commit `.fit` files, databases or the Garmin API key.
- Small changes: skip the parent POC planning workflow. Use it for multi-part features.

## Logging a set

When the user reports a set, often from their phone ("deadlift 225 x 5, felt heavy"), save it right away and keep the reply to one or two lines. No plan, tests or code reading.

- Run `python3 scripts/squats.py log <exercise> <lb> <reps> [--at "YYYY-MM-DD HH:MM"] [--note "their words"]` once per set. "3x5 at 205" is three sets of 5.
- Weight comes before reps; 0 is bodyweight. Convert kg to lb. Without `--at` the time is now; for an earlier day, ask roughly when.
- Ask if the weight, reps or exercise is missing or unclear. Never guess. Use `--new` only after the user confirms a new exercise name.
- Repeat the SAVED line back. If it is wrong, run `squats.py undo` (removes the last logged set) and log it again.
- Never edit the files behind it by hand to log a set. It always writes to the main folder's `local/`, even from a worktree.

A video is optional and only reviewed when asked. `squats.py link <exercise> <iCloud folder link>` remembers a folder once, then `squats.py fetch <exercise>` copies its new videos. Match the video to the logged set by recording date and time, and ask if two could match. Review it into that same row (fill in `clip` and the rest, keep `id`, and keep the user's note in the verdict); add a new row only if the set was never logged. Squats and pull-ups follow the review steps below. Other lifts are in `local/strength-sessions.json`: fill in `clip`, `verdict` and `fix` from still frames, and give no measured angles or tempo.

## Squat reviews

These rules override the `squat-form-review` skill on where things are saved. Everything lives in `local/squat/`, which git ignores.

1. Get videos with `python3 scripts/squats.py fetch <iCloud folder link>`, or copy an attached video to `local/squat/videos/` without overwriting. Never change or delete the originals. ffmpeg is not installed; macOS AVFoundation through `osascript -l JavaScript` can extract frames.
2. Read `local/squat/squat-log.md` for history (not `claude/squat-log.md`). Review only videos that are not in it.
3. Save one image per rep as `frames/<session id>-rep-NN.jpg`, and add to `sessions.json`, `reps.json` and `plan.json` in the same form as the existing rows. `recorded_at` needs its time zone.
4. Run `python3 scripts/squats.py build`. It checks the data, then writes `squat-log.md` and the dashboard's `local/squat-sessions.json`. Never edit those two by hand.
5. Do not publish or update anything on claude.ai unless asked in that conversation. Then publish only the output of `python3 scripts/squats.py summary`: no images, videos, rep data or coaching notes.

Pull-up reviews work the same way in `local/pull-up/`, with `squats.py fetch-pull-ups <link>` and `squats.py build-pull-ups`, which writes `pull-up-log.md` and `local/pull-up-sessions.json`. There is no summary command, so ask before publishing anything. A second set on the same day gets an id like `2026-01-31-set2`. The tracking code is in `local/pull-up/method/`; reuse it so numbers stay comparable.
