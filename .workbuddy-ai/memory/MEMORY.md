# Project memory — Captili

- Product identity: Captili, a native screenshot/screen-recording app (Rust + Slint). Rebranded from "Clipo" on 2026-12-13; upstream `0hgawa/Clipo` is kept as git remote `upstream`, the project repo is `CGRLabs/Captili` (`origin`).
- Branding: **Made in Algeria**. UI is Arabic-first: no saved preference → Arabic, except French-locale Windows → French. An explicit language choice in Settings wins. Keep this when touching language defaults, docs or marketing copy.
- Site: `site/index.html` is the English static landing page (no build step, no dependencies); screenshots in `site/assets/`. Additional locales planned ("in English first"). Never publish raw History screenshots — they show real user captures; the published shot is cropped to the title/filter bar.
- Architecture: Windows shell at repo root + `captili-linux` shell; platform-free shared crates under `crates/` (`captili-ui`, `captili-image`, `captili-net`, `captili-settings`, etc.). `captili-platform` is a coarse seam crossed once per user action, never per frame.
- Quality bar: `cargo clippy --workspace --all-targets` (pedantic + nursery) and `cargo test --workspace`; Linux CI builds the platform-free crates to catch Win32 leakage.
