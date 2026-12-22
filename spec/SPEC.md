# slipway

A terminal app for driving many coding-agent sessions (Claude Code, Pi) across
many repos and worktrees on one Mac: see what runs and what needs you, jump
into a session, review what it changed, send notes back, start new work, clean
up landed work. It is the Rust successor of nvim-atlas, built from its
behaviour spec (`nvim-atlas/docs/SPEC.md`, ids `SB-`, `CL-` …) and its v2
plan (`docs/V2.md`, ids `V2-n`): several harnesses through adapters.

One binary, `slipway`, with a **server** that does all the watching and a
**client** (the TUI) that only shows and asks. A GUI, or a client attached to a
server on another machine, can come later without changing the server.

## Architecture

- A-1 `slipway serve` is the server. It owns every poll (facts files, `tmux`,
  `ps`, git, `gh`, conversation history), keeps the model in memory and
  runs the actions (jump, resume, new worktree, send notes, clean up).
- A-2 It listens on a Unix socket, `$SLIPWAY_SOCKET`, default
  `~/.cache/slipway/slipway.sock`. Protocol: one JSON object per line.
  Requests carry an `id`; replies echo it. `snapshot` returns the whole
  model; `subscribe` streams events that only say *what* changed
  (`{"event":"changed","what":["sessions"]}`), never data, and the client
  asks for a new snapshot. Actions are requests too (`jump`, `resume`,
  `new_worktree`, `start`, `send_notes`, `add_note`, `cleanup_plan`,
  `cleanup_run`, `review`, sections, `refresh`, `stats`).
- A-3 `slipway` (or `slipway tui`) is the client. If no server answers on the
  socket, it starts `slipway serve` in the background and connects. The server
  keeps running until `slipway stop`, also with no client attached.
- A-4 Remote: the goal is to run the server (and the agents) on a remote
  machine and attach the TUI from your own over SSH. `slipway connect` bridges
  stdin/stdout to the local socket; `slipway --remote <ssh-host>` runs
  `ssh <ssh-host> slipway connect` and speaks the same protocol through it. No
  extra port or auth: SSH is the auth.
- A-7 A client (the TUI, `slipway connect`) that finds a server built before
  itself, or one too old to say (`stats` has no `build`), stops it and starts
  its own build's server, and says so.
- A-8 Renamed from atlas: the first server started finds `~/.local/state/atlas`
  and, when `~/.local/state/slipway` doesn't exist and `$SLIPWAY_DATA_DIR` isn't
  set, moves it there (sections, names, notes keep).
- A-6 `slipway stop` asks the server to exit; `slipway status` says whether one runs.
  It also prints the client and server build and any missing tools (tmux, git,
  gh, wt, claude, pi). `slipway status --json` prints the same as JSON:
  `running`, `socket`, `build`, `server_build`, `tools`, `state_dir`,
  `data_dir`, `home`, `tmux_socket`.
- A-5 No polling in the client. The server polls only while at least one
  client is subscribed, except reading facts files (cheap).

## Harness adapters (V2-1 … V2-4)

- H-1 One adapter per harness, in its own module; no harness name appears
  outside its adapter, except as the default (`claude`).
- H-2 An adapter only describes: commands to run, which process names are
  its own, where its history is and how to read it. The server runs
  everything, so the process cap, timeouts, `GIT_OPTIONAL_LOCKS=0` and
  `slipway stats` cover all of it.
- H-3 `slipway harness <name> <part> [arg]` prints what an adapter says, for
  scripts and the tmux picker:

| part | claude | pi |
|---|---|---|
| `start <name>` | `claude -n <name>` | `pi -n <name>` |
| `continue` | `claude --continue` | `pi --continue` |
| `resume <id>` | `claude --resume <id>` | `pi --session <id>` |
| `short-id <id>` | first 6 characters | last 6 characters |
| process names | `claude`, `.claude-wrapped` | `pi` |
| history | `~/.claude/projects/<cwd>/<id>.jsonl` | `~/.pi/agent/sessions/--<cwd>--/<time>_<id>.jsonl` |
| background | `claude agents --json`, `claude attach <id>` | none |

- H-4 An unknown harness: `slipway: unknown harness "<name>" (known: claude, pi)`
  on stderr, exit 2.
- H-5 `slipway harness list` prints the known harnesses, one per line.

## Facts: what sessions report (V2-10 … V2-19)

- F-1 Facts live in `$SLIPWAY_STATE_DIR`, default `$CLAUDE_STATUS_DIR`, else
  `~/.cache/claude-status`: the folder claude-status writes today. One file
  per session, `<dir>/<session_id>`, and `<dir>/touched/<session_id>`.
  slipway reads what claude-status writes now, so it works before any hook
  changes.
- F-2 `slipway report` reads one report from stdin (V2-11): `harness`,
  `session_id` (required), `state` (`working`, `input`, `done`,
  `ended`), `cwd`, `pid`, `pane`, `transcript`, `title`, `detail`,
  `prompt`, `edited` (paths a tool wrote), `commands` (shell commands it ran).
  A missing `harness` means `claude` (V2-13).
- F-3 It writes the session file, as pretty JSON with these keys in this order:
  `harness`, `session_id`, `state`, `cwd`, `pid`, `tmux_pane`,
  `transcript`, `title`, `detail`, `last_prompt`, `updated`, `since`.
  Missing strings are `""`, a missing pid is `0`. Empty `title`,
  `transcript` and `last_prompt` keep the previous file's values.
  Title, detail and prompt: tabs and line breaks become one space, at most
  200 characters.
- F-4 `since` only changes with the state (V2-17); `updated` is now.
- F-5 `ended` removes the session file; the touched file stays (kept 14 days).
- F-6 Touched worktrees (V2-12): each `edited` path and each folder named by
  `git -C <dir>`, `cd <dir>`, `git worktree add … <dir>` and
  `git clone <url> <dir>` in `commands`, relative to `cwd`, `~` expanded.
  A file, or a folder that doesn't exist yet, counts as its nearest existing
  folder. Its git worktree root is found by walking up to `.git` (no git
  process). Not in a repo, or the session's own worktree: left out.
- F-7 The touched file: `{"session_id", "harness", "cwd", "title",
  "transcript", "updated", "paths": {"<worktree>": {"at": <time>, "how":
  "edited" | "seen"}}}`. `edited` comes from `edited`, `seen` from
  `commands` (V2-14); `edited` wins and stays.
- F-8 Old claude-status touched entries (`"<worktree>": <time>`) are read
  as `edited`, so `X` keeps working for sessions from before the change.
- F-9 Temp folders (`/tmp/`, `/private/tmp/`, `/var/folders/`,
  `/private/var/folders/`) are left out, unless a file was edited there
  and the session's own cwd is a temp folder too (V2-15).
- F-10 A bad report: `slipway report: invalid report: <reason>` on stderr,
  exit 1, nothing written.
- F-11 `slipway hook claude` is Claude Code's reporter (V2-13): it takes Claude's
  hook JSON on stdin and turns it into a report. `SessionStart` → done,
  `UserPromptSubmit` and `PostToolUse` → working, `Notification` → input
  (not `idle_prompt`, which is ignored; `message` is the detail), `Stop` →
  done, `SessionEnd` → ended; other events are ignored. `Edit`, `Write`,
  `MultiEdit` and `NotebookEdit` give `edited` (`file_path` or
  `notebook_path`); `Bash` gives `commands`. The pid is the nearest
  ancestor process named `claude`, else the parent. The pane is
  `$TMUX_PANE`. Title, on events other than `PostToolUse`: the transcript's
  last `custom-title`, else its first `last-prompt`, else the prompt.
- F-14 For a permission request (`Notification` asking for permission), the
  hook adds what it is about to `detail`: the pending tool call's command
  (Bash) or path (file tools), read from the end of the transcript; cleaned
  as in F-3.
- F-12 A hook never disturbs the harness (V2-18): on any failure it prints
  `slipway hook: <reason>` on stderr and exits 0.
- F-13 Pi's reporter is a Pi extension shipped in `reporters/pi/` that pipes
  reports to `slipway report`: `session_start` → done, `agent_start` →
  working, `ui_prompt_start` → input until `ui_prompt_end`,
  `agent_settled` → done, `session_shutdown` → ended; `edit`/`write`
  → edited, `bash` → commands. It only runs in the interactive TUI.

## Sessions

- S-1 `slipway sessions --json` prints the live sessions as a JSON array of
  session files (F-3), sorted input, done, working; within a state, the one
  that entered it last first (`since`, newest first), then by session id.
- S-2 A session whose `pid` is set and no longer runs is dead: its file is
  removed (as claude-status does).
- S-3 `--no-tmux` leaves out tmux, `ps` and background sessions (for
  scripts and tests). Without it, the server's model adds untracked panes
  (any harness's process in a tmux pane no session reports, V2-19) and
  Claude background sessions (`claude agents --json`: `blocked` → input,
  `busy` → working, else done; asked only when a session has no pane).

## Conversation history (ALL-1 … ALL-7)

- HI-1 `slipway history --json` lists every conversation on disk of every
  harness whose folder exists, newest first: `harness`, `id`, `cwd`,
  `title`, `file`, `modified` (unix seconds).
- HI-2 cwd: Claude, the first `"cwd"` in the file; Pi, the `cwd` of its
  first line (`type: session`).
- HI-3 Title: Claude, the last `custom-title`, else the last `ai-title`
  (`aiTitle`), else the `agent-name`, else the first `last-prompt`;
  Pi, the last `session_info` `name`, else the first user message.
  Else `(untitled) <short id>`. Titles are cleaned as in F-3. A Pi
  conversation's `id` is its file name without `.jsonl` (`<time>_<uuid>`).
- HI-5 `--sort path` orders by file path instead (for scripts).
- HI-4 Empty files are left out. `--all` keeps conversations whose folder
  is gone, outside git, or in a temp folder; without it they're left out
  (ALL-4).

## Model and TUI (SB-, ALL-, SEC-)

The TUI runs in its own tmux window. `⏎` switches the client to the
session's pane; a tmux key bound by the user switches back (`slipway tmux-key`
prints a binding to paste into tmux.conf).

The TUI shows what nvim-atlas's sidebar shows, in a full-screen terminal app,
with the same keys where they make sense:

- T-1 Order: the user's sections (creation order, also empty), repo groups
  (sessions not in a section, under their repo), then **All sessions**
  (collapsed by default, scanned only when opened). SB-10 … SB-18, ALL-1 …
  ALL-8.
- T-2 Session row: state (● input, ◆ done, spinner working, ◇ untracked),
  title, detail for an input session, harness name muted when it isn't the
  default (V2-20), time in state (days once 24 h old). Under it: its own
  worktree, then touched worktrees with changes or notes, with PR icon, PR
  number, CI, note count (SB-30 … SB-33).
- T-9 A session's worktrees are hidden until you open it (`→`/`l`, or a
  click in the GUI); collapsed, it shows how many there are. Opened sessions
  stay open across restarts. A filter that matches a worktree shows it.
- T-3 Under each repo: untracked panes, then idle worktrees (SB-40 … SB-43).
- T-4 PR and CI: kind merged, closed, draft, approved, changes requested, in
  review; CI ✓ ✗ … •, failing over pending, neutral and skipped pass,
  cancelled and timed out fail, commit statuses read from `state` (PR-1 …
  PR-5, fixes GAP-6). One `gh pr list --limit 200` per GitHub repo (fixes
  GAP-5). A failed `gh` keeps the last known PRs (fixes GAP-16).
- T-5 `slipway parse prs` reads `gh pr list --json
  headRefName,number,url,state,isDraft,reviewDecision,statusCheckRollup`
  on stdin and prints `[{"branch","number","url","kind","ci"}]` with kind
  `merged`, `closed`, `draft`, `approved`, `changes_requested`,
  `in_review` and ci `passing`, `failing`, `pending`, `none`. For a
  branch with several PRs the first wins.
- T-6 Keys: `↑↓jk` move, `←→hl` fold, `⏎` jump in / expand / review,
  `v` side by side, `n` new worktree (default harness), `N` new worktree
  asking the harness, `c` continue / start, `C` ask the harness and start
  new, `o` open PR, `y` copy notes, `s` send notes, `m` move to
  section, `S` new section, `R` rename, `d` delete section, `X` clean up,
  `r` refresh, `/` filter, `?` help, `q` quit. The filter matches title,
  detail, last prompt, branch, repo, harness and worktree names. The top line
  shows the keys for the row under the cursor (SB-5). `N`/`C` don't ask when
  only one harness is installed (V2-23).
- T-7 When rows move, the cursor stays on its row (SB-18).
- T-8 Sections, assignments, folds and names survive restarts, stored in
  `~/.local/state/slipway/` (`sections.json`, `names.json`, `notes/`).

## Jumping in and starting work (VW-, ST-)

- J-1 `⏎` on a session shows it next to the sidebar (VW-2). Where that
  isn't possible (VW-9), it switches the tmux client to that pane's window and
  pane (only real `%N` ids).
- J-2 A Claude background session opens `claude attach <id>` in a new tmux
  window. Neither pane nor background id: a warning.
- J-3 `n` asks for a branch, makes a worktree with `wt switch -c` (else
  `git worktree add ../<repo>.<branch> -b <branch>`), starts the harness
  (`start <branch>-<6 hex>`) in a new tmux window named after the branch and
  jumps there (ST-1, ST-2). Windows are targeted by window id, never by name
  (fixes GAP-10, GAP-20).
- J-4 `c` on an idle worktree continues its most recent conversation's
  harness, else starts the default, in the background; it stays in the TUI.
- J-5 `⏎` on a stopped conversation resumes it with its own harness in a new
  window named with its short id (V2-24, V2-26) and jumps there.

## Session view next to the sidebar (VW-)

Like nvim-atlas's live view: the session runs next to the sidebar, in the
same tmux window, and you type into it directly.

- VW-1 Local and inside tmux, the slipway window has two panes: the sidebar on
  the left, `$SLIPWAY_SIDEBAR_WIDTH` columns (default 48, kept when the window
  resizes or a view changes), and the view slot on the right. Created when the
  TUI starts; the slot shows a placeholder ("⏎ on a session shows it here").
- VW-2 `⏎` on a session with a pane in this tmux server swaps that pane into
  the view slot (`swap-pane`): the real pane, so its output streams and keys
  go straight to the harness. Its own window gets a placeholder that says
  where the pane went. Focus moves to the view.
- VW-3 `⏎` on another session first swaps the shown one back, then swaps the
  new one in. `⏎` on the session already shown only focuses the view.
- VW-4 Back to the sidebar with tmux's own pane keys (`select-pane -L`);
  `slipway tmux-key` also prints a binding for it. The cursor stays on the
  session's row.
- VW-5 Background sessions (no pane): `⏎` runs the harness's attach command
  in the view slot; switching away or quitting ends it (the session keeps
  running).
- VW-6 Resumed conversations (J-5), new worktrees (J-3) and untracked panes
  open in the view the same way.
- VW-7 Quitting the TUI swaps the shown pane back and removes the view slot.
  If slipway died while a pane was lent, the next start swaps it back (the
  placeholder remembers which pane it stands for).
- VW-8 A shown session that ends (pane closed, `X`) leaves the placeholder
  in the slot; nothing else moves.
- VW-9 Outside tmux, or attached to a remote server (A-4), `⏎` jumps as in J-1
  (remote: not possible, a message says so).

## Streaming panes (ST-)

What a client that can't show tmux panes itself needs (the GUI, a remote TUI).

- ST-1 `watch {pane}` returns the pane's size, cursor and current screen
  (`capture-pane -e -p`, with colours), then pushes `output` events for that
  pane on the same connection: `{"event":"output","what":[],"pane":"%3",
  "data":"<base64 bytes>"}`. `unwatch {pane}` stops them; closing the
  connection stops all of its watches.
- ST-2 The server reads output through one tmux control-mode client per tmux
  session that has a watched pane (`tmux -C attach -f ignore-size`), so
  watching never resizes anyone's windows. Not `read-only`: tmux then treats
  that client as the invoker of other tmux commands and refuses `send-keys`. It ends when nothing in that
  session is watched any more.
- ST-3 `keys {pane, data}` sends the base64 bytes to the pane as typed
  (`send-keys -H`), only to real `%N` panes.
- ST-4 `resize {pane, cols, rows}` resizes the pane's window to fit a client
  that shows it alone (optional for clients; the TUI view never uses it).
  `cols` and `rows` 0 give the window back tmux's automatic size.
- ST-6 `scroll {pane, lines}` scrolls the pane's own history (`lines` < 0 is
  back): through tmux copy mode, which ends at the bottom; frames then show
  that part of the history. Typing first leaves copy mode. A program that
  turned on mouse reporting (Claude Code full screen does) gets wheel events
  instead and scrolls itself; one on the alternate screen without mouse
  reporting gets ↑/↓, as a terminal would send.
  The GUI's wheel uses it.
- ST-5 A watched pane that closes sends `{"event":"closed","what":[],"pane":"%3"}`.

## GUI (G-)

A desktop app that is only a client of the server, like the TUI.

- G-1 Tauri 2 app in `gui/`: Bun + Vite + React + TypeScript front end, a
  small Rust shell. The shell spawns `slipway connect` (starting `slipway serve`
  first when `slipway status` says none runs) or `ssh <host> slipway connect`
  (remote, chosen in the app), and passes JSON lines both ways. It knows
  nothing else about slipway.
- G-2 Left: the same tree as the TUI (sections, repo groups, sessions with
  their worktrees, untracked panes, idle worktrees, All sessions), states,
  times, PR and CI, notes counts. Right: the selected session's pane, live,
  in xterm.js through ST-1/ST-3; typing goes to the harness.
- G-3 The same actions as the TUI from buttons, a context menu and the TUI's
  keys when the tree has focus: new worktree, start/continue, resume, review
  (diff with notes), side by side, send/copy notes, sections, clean up, open
  PR, refresh, filter.
- G-4 Updates come from the server's events only; no polling in the GUI. A
  lost connection is retried by itself every 1.5 s.
- G-6 Keyboard-first and vim-inspired, as in `gui/docs/mockup.html` (v2): the
  key map in `gui/docs/REVIEW.md` section 5 is the GUI's key map (modes with
  a status line, counts and motions, folds, `]q`/`[q`, marks, tabs and
  splits, `␣` leader with which-key, `:` command line). The mouse still
  works but nothing needs it. Sessions are grouped by attention, using
  session state and PR/CI facts: needs you · PR needs you (CI failing or
  changes requested) · your turn (finished, not looked at yet) · working ·
  ready (PR approved and green, or landed) · done (finished and looked at:
  shown in the main pane for 3 s) · parked (over a day); or by repo (`␣g`). States differ by
  icon shape as well as colour. The inspector (worktrees and details, on
  the right) starts collapsed so the session gets the room; `␣i` opens it
  and the choice is remembered. Palettes Signal (dark) and Paper (light)
  follow the macOS appearance; `:colorscheme` overrides (Graphite and Rosé
  Pine stay available).
- G-7 The model carries what the design needs: a session's `detail` (why it
  waits), `last_prompt` and `branch`; a worktree's lines `added`/`removed`
  against its review base.
- G-5 Built with `bun run tauri build` into `slipway.app`; `bun run tauri dev`
  for development.
- G-8 Started from Finder or the Dock, the app has only the system PATH. It gives
  the commands it starts (`slipway serve`, `connect`, `ssh`) the login shell's
  PATH, so the server finds tmux, gh and git where the user installed them.
- G-9 On macOS the app reaches a remote host with Apple's `/usr/bin/ssh`, not
  the ssh first on PATH: only Apple's loads a key's passphrase from the
  Keychain (`UseKeychain`), so the connection works after a reboot without
  `ssh-add`.
- G-10 With no binary path set, the remote runs `slipway` from its PATH, else
  `~/.cargo/bin/slipway` (where `cargo install` puts it): ssh's shell is
  non-interactive and often lacks cargo's PATH. Neither found → the error says
  to set the path in `:settings`.

## Review and notes (RV-, NT-)

- R-1 `⏎` on a worktree opens the review: a unified diff against the merge
  base of its target (origin/HEAD, else origin/main, origin/master, main,
  master), committed, uncommitted and untracked; nothing to compare with →
  the empty tree (RV-1, RV-2). File list on the left, diff on the right,
  `]c`/`[c` hunk, `]f`/`[f` file, `r` reload with a fresh merge base
  (fixes GAP-23), `e` opens the file at that line in `$EDITOR` in a new tmux
  window, `q` back.
- R-11 A main checkout on its target branch in a repo without a remote is
  compared with HEAD: only its uncommitted work counts as changes and shows
  in the review (before: the empty tree, so the whole repo showed as added).
  A repo without commits still compares with the empty tree.
- R-2 `slipway parse diff` reads `git diff` output on stdin and prints its
  files as JSON: `path`, `old_path`, `status` (M, A, D, R), `added`,
  `removed`, and `hunks` with `old_start`, `new_start` and `lines`
  (`kind` `+`, `-` or ` `, `old`, `new`, `text`). Lines inside a hunk
  are counted by the hunk header, so `-- x` and `++ x` are content (fixes
  GAP-3). `diff.noprefix` and quoted paths work (fixes GAP-4).
- R-3 `v` opens `nvim -c "DiffviewOpen <merge base>"` in the worktree, in a new tmux window.
- R-4 `a` in the review adds a note on the line or a selected range (new
  side; a removed line attaches to where it was). Notes show under their line.
- R-5 Notes are stored in `$SLIPWAY_DATA_DIR` (default `~/.local/state/slipway`), per session (`notes/<session_id>.json`; an idle
  worktree uses an id from its path): `[{"worktree","file","start","end",
  "text"}]`.
- R-6 `slipway notes message <id>` prints the message `s` sends: per
  worktree, `## <worktree folder name>`, then `- <file>:<line>: <text>` or
  `- <file>:<start>-<end>: <text>`, worktrees in the order of their first
  note, a blank line between them. No notes: `slipway: no notes for <id>` on
  stderr, exit 1.
- R-7 `s` pastes that message into the session's pane as a bracketed paste,
  presses Enter and clears the notes. Only when the session is `done`;
  otherwise it asks first (fixes GAP-22). `y` copies one worktree's notes
  with `pbcopy` and keeps them.

## Cleanup (CL-)

- C-1 `X` on a session offers its `edited` touched worktrees and its own
  (V2-16: `seen` ones are not offered); on an idle worktree, that one.
  It asks first, with a reason per worktree. `cleanup_plan` and
  `cleanup_run` re-read facts and tmux before deciding, so a just-started
  session keeps its worktree. Worktree paths are canonicalized before checks.
- C-2 Removable only if: a linked worktree on a branch, clean, no other live
  session in it (fixes GAP-11), and either its PR is merged and has all its
  commits or its branch is in its target. An open PR keeps it (CL-2, CL-9,
  CL-10).
- C-3 `git worktree remove`, then `git branch -d`; never forced. A branch git
  refuses after a squash merge is reported as kept, not as a failure of the
  removal (GAP-12).
- C-11 Each worktree the snapshot shows carries `landed` (C-2's verdict, on
  the change-check schedule): its PR merged with all its commits, or its
  branch contained in the target, so branches merged without a PR count.
  A branch nothing was ever committed on (its reflog shows only its
  creation) is new, not landed.
  `cleanup_plan {repo}` plans every landed worktree of a repo at once.
- C-4 The session's own worktree goes only after its pane is closed; no pane
  or closing fails → kept (CL-4, CL-5, CL-6).

## Performance and observability (RF-, OB-)

- P-1 Built for ~100 repos and ~40 worktrees in one repo: worktrees with a
  live session are checked every poll (5 s); others when their index or HEAD
  changes, else every 60 s. PRs every 30 s.
- P-2 Every process slipway starts has a timeout (10 s, `gh` 30 s) and at most
  4 run at once; session state goes first. All git runs with
  `GIT_OPTIONAL_LOCKS=0`.
- P-3 A refresh asked for while one runs runs right after it (fixes GAP-27).
- P-4 `slipway stats` prints, from the server: processes started per command,
  their total time, timeouts, and the server's own CPU time.
- P-5 A missing tool (`gh`, `wt`, a harness) turns its feature off with one
  message, not one per poll (fixes GAP-15).

## Errors

- E-1 An unknown command or flag: the usage on stderr, exit 2.
- E-2 The TUI with no server reachable and none startable: the reason on
  stderr, exit 1.

## Out of scope

- Jumping into a remote server's tmux panes from the local TUI (A-4 attaches the view; jumping comes later).
- Codex or other harnesses (the adapter contract must allow them).
- OSC 7501 / `#{pane_program_state}` as state source; state is read in one
  place so it can be added later (V2-40).
- Search across conversations' content; editing or deleting notes.
- Fetching from remotes before a review.

## Open questions

- [x] Server lifetime: runs until `slipway stop`.
- [x] Where the TUI lives: its own tmux window.
- [x] Side by side (`v`): `nvim` with diffview.
- [x] Should `slipway hook claude` replace `claude-status hook` now? Only once slipway is stable; until then claude-status keeps writing the facts slipway reads.
