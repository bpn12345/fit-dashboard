Garmin FIT dashboard: React and TypeScript in `src/`, Rust and DuckDB in `src-tauri/`. Ships as a web app and a Tauri desktop app.

- Frontend: `npm run dev` (port 5173)
- Backend: `cd src-tauri && cargo run --release --features web` (port 8080)
- Tests: `npm test`, and `cd src-tauri && cargo test --features web`
- No linter is configured; `npm run lint` does nothing.
- UI text lives in `src/i18n/`; update every language file together.
- Never commit `.fit` files, databases or the Garmin API key.
- Small changes: skip the parent POC planning workflow. Use it for multi-part features.
