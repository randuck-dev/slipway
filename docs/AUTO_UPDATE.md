# Slipway auto-update (TODO)

Status: draft / not started. Two separate update paths: the CLI + server binary,
and the Tauri desktop app.

## 1. Release pipeline

- [ ] Version releases with git tags (`v0.2.0`); bump `Cargo.toml`,
      `gui/package.json` and `gui/src-tauri/tauri.conf.json` together.
- [ ] Publish a GitHub Release from CI (instead of only workflow artifacts,
      which currently expire after 30 days).
- [ ] Attach platform CLI tarballs (macOS arm64, Linux x86_64, Linux arm64),
      the macOS app zip, and checksums/signatures.
- [ ] Expose the semantic version in `slipway --version`, `status --json` and
      `stats` alongside the existing build timestamp.

## 2. Desktop app (Tauri updater)

- [ ] Add `tauri-plugin-updater` (`gui/src-tauri/Cargo.toml`) and
      `@tauri-apps/plugin-updater` (`gui/package.json`).
- [ ] Generate the Tauri updater signing key pair; keep the private key and
      password in GitHub secrets, put the public key in `tauri.conf.json`.
- [ ] Set `bundle.createUpdaterArtifacts = true`; CI uploads the app archive,
      `.sig` and `latest.json` to each release.
- [ ] Configure the updater endpoint to the release `latest.json`, e.g.
      `https://github.com/randuck-dev/slipway/releases/latest/download/latest.json`.
- [ ] Add a startup/menu "Check for updates" action that downloads, verifies
      and installs, then prompts to restart.
- [ ] Sign the macOS app with a Developer ID and notarize it (currently ad hoc
      signed) so Gatekeeper does not interfere with automatic replacement.

## 3. CLI and server binary

- [ ] Add `slipway update`: check latest release, download the matching
      archive, verify checksum/signature, atomically replace the binary, and
      restart a running local server.
- [ ] Refuse to overwrite a symlink/dev checkout (the local setup links
      `~/.local/bin/slipway` into a source checkout).
- [ ] Support remote servers: `slipway --remote <host> update` (or document a
      remote deploy command) and surface an older remote server build.
- [ ] Add tests for update check, verification failure and atomic replace.
