# atlas

One place to drive many coding-agent sessions (Claude Code, Pi) across many
repos and git worktrees: see which sessions need you, jump into them, review
what they changed, send them notes, start new work and clean up what landed.

atlas is a **server** that watches your sessions, tmux and git, and
**clients** that show it: a terminal UI and a desktop app. The server can run
on another machine (where your agents run) and you attach over SSH.

```
sessions (Claude Code, Pi)        atlas serve                     clients
  hooks ── atlas report ──▶  facts · tmux · git · gh  ◀── socket ──  atlas (TUI)
  tmux panes ◀────────────── jump · stream · keys     ◀── ssh ─────  atlas.app (GUI)
```

## Features

- **Needs you first.** Sessions grouped by attention: waiting for input,
  working, your turn, parked. Counts at a glance.
- **Live sessions.** The TUI shows a session's real tmux pane beside the
  list; the desktop app streams it, and you type straight into it.
- **Touched worktrees.** Every worktree a session edited, even in other repos,
  with changes (+/−), PR and CI state, on demand per session.
- **Review and notes.** Diff against the merge base, notes on lines, sent back
  to the session as one message.
- **Start and clean up.** New worktree and session in one step; remove landed
  worktrees safely (never forced, never with unpushed work).
- **Keyboard first.** Vim-style keys throughout the app: modes, counts, `]q`
  to the next session that needs you, a `␣` leader with which-key, `:`
  commands.
- **Several harnesses.** Claude Code and Pi through small adapters.
- **Built for scale.** ~100 repos and dozens of worktrees per repo; git runs
  without taking locks, every process has a timeout, `atlas stats` shows
  where time goes.

## Install

Download from the latest successful run under **Actions → build**:

| Artifact | What |
|---|---|
| `atlas-aarch64-apple-darwin` | `atlas` for Apple silicon Macs |
| `atlas-x86_64-unknown-linux-gnu`, `atlas-aarch64-unknown-linux-gnu` | `atlas` for Linux (e.g. a remote host) |
| `atlas-app-macos-arm64` | the desktop app |

Put `atlas` on your `PATH`. The app is not signed yet: after unzipping, open
it once with right-click → Open, or run `xattr -dr com.apple.quarantine atlas.app`.

Or build from source (Rust stable, and Bun for the app):

```sh
cargo build --release            # target/release/atlas
cd gui && bun install && bun run tauri build
```

## Requirements

tmux and git; `gh` for PRs and CI (optional); `claude` and/or `pi` for the
sessions; `wt` (worktrunk) for new worktrees if you use it, else plain
`git worktree`.

## Use

```sh
atlas                 # the TUI; starts the server when none runs
atlas --remote host   # the TUI against a server on another machine (over SSH)
atlas stop            # the server runs until you stop it
atlas stats           # what the server spends time on
atlas tmux-key        # a tmux binding that jumps back to the atlas window
```

The desktop app connects to the local server the same way, or to a remote one
(settings: SSH host).

### Reporting sessions

Sessions report their state through hooks:

- **Claude Code:** add `atlas hook claude` as the command for the
  `SessionStart`, `SessionEnd`, `UserPromptSubmit`, `PostToolUse`, `Stop`
  and `Notification` hooks in `~/.claude/settings.json`. atlas also reads the
  files the `claude-status` script writes, so either works.
- **Pi:** install the extension in `reporters/pi/`.

Any harness can report with `atlas report` (JSON on stdin; see the spec).

### Keys

In the TUI: `j`/`k` move, `⏎` shows a session or reviews a worktree, `n` new
worktree, `c` start, `s` send notes, `X` clean up, `?` all keys.

In the app press `?` for the full key map; the essentials:

| Keys | |
|---|---|
| `j` `k` `gg` `G` `5j` | move |
| `⏎` / `i` | into the session (INSERT); `⌃q` back |
| `]q` `[q` | next / previous session that needs you |
| `zo` `zc` | show / hide a session's worktrees |
| `␣` | leader: `␣f` find, `␣n` new, `␣r` review, `␣s` send notes, `␣x` clean up, `␣t` overview |
| `:` | commands: `:new <branch>`, `:review`, `:colorscheme`, … |
| `gy` `gn` | answer a waiting permission prompt |

### Configuration

| Variable | Default | |
|---|---|---|
| `ATLAS_SOCKET` | `~/.cache/atlas/atlas.sock` | server socket |
| `ATLAS_STATE_DIR` | `$CLAUDE_STATUS_DIR`, else `~/.cache/claude-status` | session facts |
| `ATLAS_DATA_DIR` | `~/.local/state/atlas` | sections, notes, names |
| `ATLAS_TMUX_SOCKET` | (default tmux server) | use `tmux -L <name>` |
| `ATLAS_SIDEBAR_WIDTH` | 48 | TUI sidebar width |

## Documentation

- [`spec/SPEC.md`](spec/SPEC.md): what atlas does, behaviour by behaviour.
- [`gui/docs/REVIEW.md`](gui/docs/REVIEW.md): the desktop app's design and key map.
- [`docs/SANDBOX.md`](docs/SANDBOX.md): draft, sessions in Docker sandboxes.

## Status

Young and moving fast; built for one person's workflow first. Issues and
ideas welcome.

## License

[MIT](LICENSE)
