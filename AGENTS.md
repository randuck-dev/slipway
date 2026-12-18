# AGENTS.md

slipway: a Rust server (`slipway serve`) that watches coding-agent sessions, tmux
and git, plus two clients: a ratatui TUI (`slipway`) and a Tauri + React app
(`gui/`). Read [`README.md`](README.md) for what it does.

## Spec first

- [`spec/SPEC.md`](spec/SPEC.md) is the source of truth for behaviour, by id
  (`F-3`, `T-9`, `ST-6`, `G-6`). Change a behaviour in the spec and the code
  together, and cite ids in commits and doc comments.
- `spec/cases/` are user-approved CLI cases (trycmd format, run by
  rust-anything). A failing approved case means the code is wrong. Only the
  user approves cases (`rust-anything spec approve .`); an edited case fails
  as "changed since approval" until they do.
- The verdict is `rust-anything spec check .`: cases, fmt, clippy
  `-D warnings`, tests, unsafe audit. Run it before calling Rust work done.
  In `.out/` list only files the app must write; dotfiles in `.in/` aren't
  copied into the sandbox.
- The app's look and keys come from `gui/docs/mockup.html` and the key map in
  `gui/docs/REVIEW.md` section 5 (spec G-6). Drafts not yet built live in
  `docs/` (e.g. `SANDBOX.md`).

## Layout

- `src/model.rs`: the wire protocol and snapshot model, shared by server and
  clients. Change it first when a feature needs new data, then the server,
  then `gui/src/protocol.ts` (hand-mirrored).
- Server: `server.rs` (socket, calls, polling), `collect.rs` (builds the
  snapshot), `stream.rs` (pane streaming via tmux control mode). System layer:
  `proc.rs` (every process goes through its `Runner`: cap, timeouts,
  `GIT_OPTIONAL_LOCKS=0`, stats), `git.rs`, `tmux.rs`, `store.rs`.
- Harness adapters in `src/harness/`; no harness name outside them except the
  default.
- TUI in `src/tui/`; the app in `gui/src` (`store.ts` state and keys,
  `keymap.ts`, `list.ts`).

## Testing without touching real sessions

Tests and manual checks run against an **isolated** tmux server and slipway
server, never the user's:

- tmux: `tmux -L <name>` with `TMUX_TMPDIR` set to a short dir under `/tmp`
  (long paths break tmux sockets).
- slipway: `SLIPWAY_SOCKET`, `SLIPWAY_STATE_DIR`, `SLIPWAY_DATA_DIR` in a temp dir and
  `SLIPWAY_TMUX_SOCKET=<name>`; server code takes a `Config` so tests avoid env.
- The app headless: `gui/scripts/dev-relay.ts` (WebSocket ↔ `slipway connect`)
  with the isolated env, Vite on a free port, a headless browser driven by
  keyboard. Clean up what you start by port or socket, never a broad `pkill`.

Background git must never take `.git/index.lock` (agents commit in those
worktrees at the same time): go through `proc::Runner`.

## Public repository

This repo is public-bound: commits, docs, fixtures and mockups hold only
made-up names, paths and data (e.g. `/home/dev/projects`, `ledger`,
`acme`). Describe large setups as "~100 repos", without saying where.

## Commands

`cargo build --release`, `cargo test`; in `gui/`: `bun test src`,
`bun run build`, `bun run tauri dev`. CI (`.github/workflows/build.yml`)
runs the checks and uploads the binaries and the macOS app as artifacts.
