# Installer & auto-update

The in-app self-updater (Settings → "Check for updates") swaps **only the app
binary** — it downloads the new `captili.exe`, verifies its minisign signature, and
replaces the running executable in place (per-user dir, no elevation). The NSIS
installer (`Captili-Setup.exe`) is for the **first install** only; it ships
`captili.exe` + the ffmpeg sidecar + shortcuts.

```
app polls  →  https://github.com/CGRLabs/Captili/releases/latest/download/latest.json
              { version, platforms.windows-x86_64.{ url, signature } }
                            │
              downloads captili.exe, verifies `signature` against the public key
              baked into the app (src/settings.rs UPDATE_PUBKEY), swaps it in,
              relaunches (--updated) and exits. ffmpeg + shortcuts untouched.
```

Why only the binary: the installer is ~30 MB (mostly the 97 MB ffmpeg, which
never changes between versions). Shipping just `captili.exe` makes each update
~4 MB instead of re-downloading the whole installer.

## Files here

| File | Tracked? | Purpose |
|------|----------|---------|
| `captili.nsi` | ✅ | NSIS script — per-user install (`%LOCALAPPDATA%\Programs\Captili`, no UAC), used for the first install. |
| `build.ps1` | ✅ | Builds installer → signs `captili.exe` → writes `latest.json`. |
| `installer-header.bmp`, `installer-sidebar.bmp` | ✅ | Installer branding. |
| `Captili-Setup.exe`, `latest.json` | ❌ (git-ignored) | Build outputs. |

No binaries are vendored: install the signing tool yourself (below).

## Prerequisites

- **makensis** — from your [NSIS](https://nsis.sourceforge.io) install; `build.ps1`
  finds it on `PATH` or under `Program Files`, or set `$env:MAKENSIS` to its path.
- **`ffmpeg.exe` at `target\release\ffmpeg.exe`** — the GIF-export sidecar the
  installer ships. It is ~97 MB, so it is not vendored in the repo and `cargo
  build` does not produce it: copy a Windows x86_64 `ffmpeg.exe` there yourself
  before running `build.ps1`. (`build.ps1` checks for it and stops with this
  message; without the check makensis fails with a bare "file not found".)
- **rsign2** on PATH — `cargo install rsign2`. The key in `.keys` is rsign-format,
  and rsign2 produces a minisign-compatible signature the app verifies (the same
  `minisign-verify` crate). Pure Rust, nothing vendored in the repo.
- **The minisign secret key** whose public half is embedded in the app
  (`src/settings.rs` `UPDATE_PUBKEY` = `RWQJ2P1z…`), paired with
  `.keys\captili.key.pub` in the `.keys` folder next to the repo. The key is
  passwordless (`rsign generate -W`) so `build.ps1` can sign unattended.
  `build.ps1 -Key` defaults to `..\..\.keys\captili.key` (resolved from the
  script, not a fixed drive). Keep the secret key out of the repo and back it up:
  if you sign with a *different* key, update `UPDATE_PUBKEY` and ship that build
  first, or the download is rejected.

## Cut a release

1. Bump the version in **two** places (they're independent):
   - `Cargo.toml` → `[package] version` (this gates the update: the feed version
     must be **greater** than what users run, or nothing is offered).
   - `installer/captili.nsi` → `!define APP_VERSION` (+ `VIProductVersion`).
2. `cargo build --release` (from the repo root) — bakes the version/keys into
   `captili.exe`.
3. From this folder:
   ```powershell
   powershell -ExecutionPolicy Bypass -File build.ps1
   ```
   Builds `Captili-Setup.exe`, signs `captili.exe`, and writes `latest.json`
   (prompts for the key password while signing).
4. Publish a GitHub release and upload **three** assets — the installer (first
   install), the signed binary (self-update target), and the feed:
   ```powershell
   gh release create v<version> `
     installer\Captili-Setup.exe `
     target\release\captili.exe `
     installer\latest.json `
     --title "Captili <version>" --notes "Captili <version>"
   ```
   It must be the latest (non-prerelease) release — that's the `releases/latest/`
   path the app polls.

> First release at `0.1.0` won't update anyone already on `0.1.0` — semver
> comparison only offers a *greater* version. Updates kick in from `0.1.0`.
