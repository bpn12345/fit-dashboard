Garmin FIT dashboard: React and TypeScript in `src/`, Rust and DuckDB in `src-tauri/`. Ships as a web app and a Tauri desktop app.

- Frontend: `npm run dev` (port 5173)
- Backend: `cd src-tauri && cargo run --release --features web` (port 8080)
- Tests: `npm test`, `cd src-tauri && cargo test --features web`, and `python3 scripts/test_squats.py`
- No linter is configured; `npm run lint` does nothing.
- UI text lives in `src/i18n/`; update every language file together.
- Never commit `.fit` files, databases or the Garmin API key.
- Small changes: skip the parent POC planning workflow. Use it for multi-part features.

## Squat reviews

These rules override the `squat-form-review` skill on where things are saved. Everything lives in `local/squat/`, which git ignores.

1. Get videos with `python3 scripts/squats.py fetch <iCloud folder link>`, or copy an attached video to `local/squat/videos/` without overwriting. Never change or delete the originals. ffmpeg is not installed; macOS AVFoundation through `osascript -l JavaScript` can extract frames.
2. Read `local/squat/squat-log.md` for history (not `claude/squat-log.md`). Review only videos that are not in it.
3. Save one image per rep as `frames/<session id>-rep-NN.jpg`, and add to `sessions.json`, `reps.json` and `plan.json` in the same form as the existing rows. `recorded_at` needs its time zone.
4. Run `python3 scripts/squats.py build`. It checks the data, then writes `squat-log.md` and the dashboard's `local/squat-sessions.json`. Never edit those two by hand.
5. Do not publish or update anything on claude.ai unless asked in that conversation. Then publish only the output of `python3 scripts/squats.py summary`: no images, videos, rep data or coaching notes.

A video is optional for squats. When the user gives only numbers, ask for any of date, start time, weight or reps they left out, then add one row to `sessions.json`: `id`, `label`, `time`, `recorded_at`, `clip` as `""`, `weight_lb`, `weight_status` "Confirmed" and `reps`, with their note, if any, as `verdict`. Leave form fields out and never guess them, add nothing to `reps.json`, then build. If a video of that session comes later, review it into the same row instead of adding a second one.

Pull-up reviews work the same way in `local/pull-up/`, with `squats.py fetch-pull-ups <link>` and `squats.py build-pull-ups`, which writes `pull-up-log.md` and `local/pull-up-sessions.json`. There is no summary command, so ask before publishing anything. A second set on the same day gets an id like `2026-01-31-set2`. The tracking code is in `local/pull-up/method/`; reuse it so numbers stay comparable.
