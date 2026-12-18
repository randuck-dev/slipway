# slipway GUI review and redesign proposal

> **Decision (2026-12-11):** the user likes **Signal** (dark) and **Paper** (light) from the palette comparison (section 6). The GUI is to be keyboard-first and vim-inspired (section 5).

Scope: `gui/src/*` as of today, the server model (`src/model.rs`), a real snapshot (`gui/docs/snapshot-sample.json`).
Mockup of the recommended design: `gui/docs/mockup.html` (open it over http or file, no build). Screenshot: `.playwright-mcp/slipway-mockup.png` in the hub worktree.
Nothing in the app was changed.

## 1. What the current GUI does poorly (terminal heritage)

1. **One monospace tree is the whole UI.** `rows.ts` mirrors `tui/rows.rs` one to one and `Sidebar.tsx` renders each row as a 24px line of text (`styles.css`: `.row{height:24px}`, `.tree{font-family:var(--mono)}`). Hierarchy is expressed by indentation and `▸`/`▾` glyphs, so a session, its worktree, a PR and an idle worktree all look like the same kind of line.
2. **No "needs you" concept.** Order is repo group, then the server's session order. With ~100 repos a session waiting for input in repo 63 is a gold dot in a scrolled list. The only signal is a 14px glyph (`●` gold, `◆` iris). Nothing at the window level (title, dock badge, notification) says anything.
3. **State is colour-only glyphs.** `●`/`◆` differ by hue only; no text, no `aria-label`, no contrast with the row background. Hard for colour-blind users and on a dim display.
4. **Cryptic suffix and wasted width.** Titles are `slipway-experience-d0fd63` (the `-<6 hex>` suffix of the start name), shown in full. The sidebar is a fixed 340px column with one text line per entity; the main area is a single pane. Full window width is not used for anything on big screens.
5. **Time is the only metadata, and it is lossy.** `fmtDur` gives `6h`, `1d` never (it stops at hours: 165h). In the sample five sessions have been "done" for ~6 days; the list looks the same as if they finished a minute ago.
6. **Touched worktrees are inline children** (`rows.ts`: `session()` pushes one row per worktree). A single session in the sample touched five worktrees; 8 sessions produce 14 extra rows, and the same worktree (`infra-config`, `.dotfiles`) repeats under several sessions. (User decision: hidden by default, on demand. See proposal 2.)
7. **Keyboard hint bar copied from the TUI** (`.hint`: "⏎ open  v side..."), because there was no room elsewhere. In a GUI, actions should be discoverable as buttons and a palette, not as a line of letters.
8. **One view at a time.** `App.tsx` has `View = none | term | text | review`. Watching two sessions, or glancing at a terminal while reviewing a diff of another, needs the sidebar jump and loses context. Review replaces the terminal.
9. **Right-click and double-click as the discoverability story** (`ContextMenu.tsx`, `onDoubleClick`). Fine as an addition, poor as the only way to reach "review", "clean up", "move to section".
10. **Status area is a 28px line** with a dot and one message; `snap.messages` (missing `gh`, etc.) vanish into a tooltip. Empty, loading and error states are one line of grey text ("connecting…", "not connected").
11. **Sorting and filtering are a single substring filter.** The user likes sortable tables for data; sessions, worktrees and idle worktrees are exactly that kind of data and the GUI cannot sort or filter by state, PR or "has changes".
12. **Nothing is clickable on PR/CI.** `WorktreeLine` prints `#123 ✓`; the PR url exists in `Pr.url` but opening it needs a context menu or `o`.

## 2. Proposals, ranked by value for this user

Effort: S = under a day, M = a few days, L = a week or more. "Server" says whether the Rust server must change.

### 1. "Needs you" first: attention grouping plus a state summary in the top bar (S, client only)
- **What:** The session list is grouped by attention, not by repo: **Needs you** (input) at the top, then **Working**, **Your turn** (done), and **Parked > 1 day** (done and old, dimmed, collapsible). Top bar pills show counts (`● 1 needs you · ◆ 7 your turn · ◔ 1 working`); the pill pulses when something needs you. "By repo" stays as a second grouping (segmented control) and shows idle worktrees with a Continue button.
- **Why:** The core need is "which sessions need me or finished". The sample shows five done sessions parked for 6 days; the inbox view makes that obvious and lets you clean them up.
- **Data:** Already there: `Session.state`, `since`. Grouping and thresholds are client side.

### 2. Worktrees on demand: a count chip on the row, a real inspector on the right (M, client only; S more with diffstat)
- **What:** A session row shows only `⎇ branch`, a `±` chip when its own worktree has changes, and a chip `▸ 3 touched`. Clicking the chip expands the touched list inline; selecting the session also fills a right-hand **inspector** with tabs Worktrees / Notes / History. The inspector shows the own worktree as a card, and "Touched worktrees (hide/show 3)" collapsed by default with the names in one muted line. Each card: name, edited/seen tag, branch, PR chip (link), diff stat, buttons Review / Shell / Clean up. The same worktree touched by several sessions (`infra-config`) is one card with "also touched by: ...".
- **Why:** Implements the user's decision (hidden by default, on demand) without losing the data, and gives the per-worktree actions (review, clean up, notes) a visible home instead of a context menu.
- **Data:** `Session.worktrees`, `Worktree.{name,branch,how,changes,pr,notes}` exist. **Server change for the diffstat chip** (`+64 −16, 5 files`): add `stat: {files, added, removed}` to `Worktree` (the server already runs git per worktree for `changes`; `git diff --shortstat <merge-base>` is one more call on the same schedule, P-1). Also needed: the session's **own** branch when its own worktree has no changes (today `worktrees` omits it, so a clean session shows no branch; the mockup derives it from `cwd`). Add `Session.branch`.

### 3. ⌘K command palette (M, client only; S for fuzzy matching)
- **What:** One palette for sessions, worktrees, repos and actions ("New worktree in hub", "Clean up landed work", "Review selected"). Prefixes: `>` actions, `#` worktrees, `@` repos. Results ordered with input first. It replaces the `/` filter and the hint bar, scales to ~100 repos and is how a tmux person navigates.
- **Why:** At scale (~100 repos, ~40 worktrees in one) a tree is the wrong tool for "get me to X"; typing is the fast path.
- **Data:** Everything is in the snapshot. Conversation titles in "All sessions" are only present once that section is opened (ALL-2); searching history needs the server to return them (optional: a `search_history` request, not needed for v1).

### 4. Notifications and window badge when a session starts waiting (S to M; client only)
- **What:** Compare snapshots on each `changed` event; when a session goes to `input` (or `working` → `done` after more than N seconds), fire a macOS notification (Tauri notification plugin) with the title and detail, set the dock badge to the number of input sessions, and show an in-app toast; clicking it focuses the session. Don't notify for the session you are already looking at.
- **Why:** "Watches things live." The GUI becomes the thing you can leave in the background.
- **Data:** Transition detection is client side. **Server change (S) for a good message:** `Session.detail` (F-3 already stores `detail`, e.g. the permission request text; and `last_prompt`). Add both to `Session` in `model.rs`.

### 5. Answer from the list: quick replies on input sessions (S, client + existing `keys`; needs detail from proposal 4)
- **What:** A session in "Needs you" shows the request text and `Allow once / Deny / Open` buttons on the row. They send the keys through the existing `keys` request (ST-3) without opening the terminal.
- **Why:** Most "input" is a yes/no permission. This turns it into a one-click inbox. Risk: a blind "Allow" is dangerous, so only offer buttons when the detail is a recognised permission prompt and always show the exact command text.
- **Data:** `Session.detail` (server change, see 4), `keys` exists. Only for sessions with a `pane`.

### 6. Overview table (M, client only; PR/CI columns already in the model)
- **What:** A second mode next to Focus: one dense full-width table of all sessions and idle worktrees. Columns: state, session/worktree, repo, branch, harness, touched, changes, PR, CI, notes, time in state. Click a header to sort, chips filter (needs you / your turn / working / idle / has changes). Row click opens the session; PR chips link out.
- **Why:** The user prefers sortable tables for data (ledger's Subscriptions). It is the answer to "which of my 100 worktrees have a merged PR so I can clean them" and "what has been waiting longest".
- **Data:** Existing: `Worktree.pr`, `changes`, `notes`, `last_chat`. For ~100 repos the rows come from `repos[].sessions/idle`; sessions' repo is `Session.repo`.

### 7. Hover peek (S client; needs server for content)
- **What:** After ~350 ms of hover on a non-selected row, a popover shows the last prompt and the last ~6 lines of the pane. Lets you triage the inbox without selecting.
- **Why:** Titles are often not enough to remember what a session was doing, especially after days.
- **Data:** **Server change:** a `peek {pane, lines}` request (`capture-pane -p -S -N`, no colours, rate limited) and/or a snapshot field `Session.tail`. Don't put it in the snapshot (size, refresh churn); use a request on hover. `watch` (ST-1) already returns a screen but starts a control-mode client, which is heavier than needed for a peek.

### 8. Tabs and split view to watch several sessions (M to L, client only)
- **What:** Open sessions become tabs above the terminal; a Split button shows two panes side by side (xterm.js x2, each with its own `watch`). Tabs carry the state dot, so a tab turning gold is the same signal as in the list.
- **Why:** Typical flow is 2 to 3 sessions in parallel, reviewing one while another works. Today a terminal and a review cannot be on screen together either.
- **Data:** None; `watch`/`unwatch` per pane exist. Note `resize` (ST-4) resizes the tmux window for a client showing it alone; with a split, panes must not call it or must scale instead.

### 9. Review as a first-class screen (M, partly server)
- **What:** Keep file list + diff, add: per-file +/- counts in the list (R-2 already returns `added/removed`), a header with branch, PR chip, CI chip, "Send notes (3)" button, a "reviewed" tick per file (client state), side-by-side split diff, and the terminal of the owning session in a collapsible bottom drawer so you can talk to Claude after writing a note.
- **Why:** The review-note-send loop is slipway's main value proposition; today it takes over the whole main area.
- **Data:** existing `Review`; "reviewed" ticks are local (could be stored beside the notes via a new request later).

### 10. Cleanup as a visible queue ("landed work") (S to M)
- **What:** A sidebar or overview filter "Landed" that lists worktrees where the PR is merged or the branch is in its target, with a single "Clean up N" button and the reason per item, instead of discovering candidates one session at a time through `X`.
- **Why:** The user "cleans up landed work" regularly; on a large setup with ~40 worktrees in one repo this is the maintenance loop.
- **Data:** `CleanupPlan` exists per session or worktree. **Server change** for a bulk plan across a repo: `cleanup_plan {repo}` returning all removable items. Without it the client must call per worktree.

### 11. Cleaner names and time (S, client only)
- **What:** Strip the `-<6 hex>` start suffix in display (full id on hover). Format time with days (`6d`) and colour the age: dim after 1 day. The pill and group titles carry the same wording ("needs you", "your turn").
- **Why:** Lower noise per row; the suffix is an implementation detail of `harness start`.

### 12. States, errors, accessibility (S to M)
- **What:** Real empty states ("No sessions. ⌘N to start one"), a connection banner with Reconnect and the error, `snap.messages` shown as dismissible banners, skeletons on first load. State always has text or a shape as well as colour (the mockup uses a pulsing dot, diamond and spinner plus the group name), focus rings, `role="tree"`/`listbox` with arrow-key navigation, `aria-live="polite"` for state changes, respect `prefers-reduced-motion` (the spinner and pulse).

### Considered and not recommended now
- **Drag and drop into sections:** sections (`m`/`S`) are used rarely; the attention grouping covers most of what they were for. Cheap to add later if sections stay in use (it is just `section_move`).
- **Worktree timeline / Gantt:** pretty, but not tied to a decision the user makes. The sortable "In state" and "Last chat" columns answer "what is stale".
- **Session cards in a grid:** roomy cards are worse than dense rows or a table for this user's ~8 to 100 items.

## 3. Server changes in one place

| Change | For proposal | Size |
|---|---|---|
| `Session.detail`, `Session.last_prompt` (already in the session file, F-3) | 4, 5, 7 | S |
| `Session.branch` (own branch even when the own worktree has no changes) | 2 | S |
| `Worktree.stat {files, added, removed}` | 2, 6, 9 | S to M (extra git call, same schedule) |
| `peek {pane, lines}` request | 7 | S |
| `cleanup_plan {repo}` bulk | 10 | M |
| Optional: ack/seen marker for "done" so a finished session stops counting as "your turn" after you looked (could be client local storage first) | 1 | S |

Everything else is client only.

## 4. Recommended layout (what the mockup shows)

- **Top bar:** logo, ⌘K search box, attention pills, Focus / Overview switch, inspector toggle.
- **Left, 372px:** segmented Attention / By repo; session rows as two lines (title and time; branch, chips). Input rows get a gold wash, the request text and quick replies. Idle worktrees live under "By repo".
- **Centre:** session tabs, a header with title, branch, state and Review / Notes / PR / Clean up, one or two live terminals, composer line.
- **Right, 308px:** inspector with worktree cards. Touched worktrees collapsed by default.
- **Overview mode:** a full-width sortable table.

Mockup-only things: terminal text, notes, history entries and diffstat numbers are made up (dashed outline or "illustrative" label); sessions, titles, branches, times, touched worktrees and idle worktrees are from `snapshot-sample.json`. "demo: a session asks for input" flips `daily-digest` to input to show the inbox, the toast and quick replies (the snapshot has no session in input right now).


---

## 5. Mockup v2: keyboard first, vim-style (second round)

`gui/docs/mockup.html` is now v2 (the first version is kept as `gui/docs/mockup-v1.html`). It is a working model, driven only by the keyboard, on the real snapshot. Open it over http, press `?` for the key map, `␣` for the which-key popup, `:` for the command line. `?nodemo` in the URL turns off the simulated "daily-digest asks for input" that fires after 1 s (the snapshot has no waiting session today); `?theme=graphite` picks a palette.

What changed from v1:
- **Modes with a lualine-style status bar:** NORMAL, INSERT, COMMAND, SEARCH, plus FIND (palette), PICK (colorscheme), CLEAN, HELP. The bottom row is vim's command line (messages, `:`, `/`, and the pending keys and count in the right corner, like `showcmd`). The focused pane gets an accent line.
- **Relative line numbers** in the list gutter, so `5j` and `12G` work the way they do in Neovim.
- **Icons:** one inline SVG set, Lucide-style, 1.5 px non-scaling stroke, 13 to 15 px, nothing downloaded. State is shape and colour: needs you = bell, working = spinning arc, your turn = speech bubble, parked (done more than a day) = moon, untracked = dashed circle, background = layers. Also branch, worktree (folder), PR open / draft (dashed line) / merged / closed, CI pass / fail / pending (check, x, clock), notes, changes (plus-minus), search, terminal.
- **Honesty about data:** PR numbers, CI, notes on a few worktrees, diffstats and the terminal text are illustrative (dashed chips); everything else comes from `snapshot-sample.json`.
- The old click-first parts (buttons, tab clicks, hover peek) are gone from the mockup; clicking a list row still moves the cursor. The hover peek of v1 becomes: the main pane follows the cursor (`j`/`k` shows each session's terminal; tabs are the ones you opened with `⏎`).

### INSERT mode and Esc (the one real design decision)
Claude Code and Pi both use **Esc** themselves (interrupt, Esc Esc to rewind, close menus). So in INSERT mode **Esc is sent to the session**, not used to leave. Leave with **`⌃q`**, which goes back to the list with the cursor on that session (beside a review it goes back to the review). `⌃\ ⌃n` and `⌃[` leave INSERT but stay in the terminal's NORMAL mode, where `j` `k` scroll the pane (in a browser or webview `⌃[` is not Esc, so the session never sees it). In NORMAL mode Esc does what it does in vim: cancels pending keys, clears search highlight. Entering INSERT: `i`, `a`, or `⏎` on a session row (opens it and starts typing, like nvim-atlas). Rejected: Esc Esc to leave, because it collides with Claude Code's rewind; and leaving on a timeout, which makes Esc feel laggy.

### Key map
These tables are generated from the `KEYMAP` array in the mockup (`⌃` = Ctrl, `␣` = space, `⏎` = Enter). Counts work on motions (`5j`, `12G`, `2gt`). `.` repeats the last repeatable action (folds, marks, review, send, PR). `u` undoes a section move. `⌘K` is an alias for `␣f`. In a plain browser tab `⌃w` closes the tab, so every `⌃w x` has a twin `␣w x` (LazyVim's window prefix); inside Tauri `⌃w` is free.

**Motions**

| Keys | Does | Where |
|---|---|---|
| `j` | down ({n}j) | everywhere |
| `k` | up | everywhere |
| `⌃d` | half page down | everywhere |
| `⌃u` | half page up | everywhere |
| `g g` | first row | everywhere |
| `G` | last row ({n}G: row n) | everywhere |

**Panes and splits**

| Keys | Does | Where |
|---|---|---|
| `h` | pane left | list,term,term2,insp |
| `l` | pane right | list,term,term2,insp |
| `⌃w h` | pane left | everywhere |
| `⌃w l` | pane right | everywhere |
| `⌃w j` | pane down | everywhere |
| `⌃w k` | pane up | everywhere |
| `⌃w w` | next pane | everywhere |
| `⌃w s` | split horizontal | everywhere |
| `⌃w v` | split vertical | everywhere |
| `⌃w c` | close split | everywhere |
| `⌃w o` | only this pane | everywhere |

**Modes and commands**

| Keys | Does | Where |
|---|---|---|
| `i` | INSERT: type into the session | list,term,term2,insp,ov |
| `a` | INSERT (append) | list,term,term2,insp,ov |
| `⏎` | list: open session + INSERT / review worktree / continue idle | list |
| `:` | command line | everywhere |
| `/` | search | list,ov |
| `?` | key map | everywhere |

**Search**

| Keys | Does | Where |
|---|---|---|
| `n` | next match | list,ov |
| `N` | previous match | list,ov |

**Folds (touched worktrees)**

| Keys | Does | Where |
|---|---|---|
| `z o` | open fold (show touched worktrees) | list,insp |
| `z c` | close fold | list,insp |
| `z a` | toggle fold | list,insp |
| `z R` | open all folds | list,insp |
| `z M` | close all folds | list,insp |

**Jump to sessions**

| Keys | Does | Where |
|---|---|---|
| `] q` | next session that needs you | everywhere |
| `[ q` | previous session that needs you | everywhere |
| `] d` | next session whose turn it is (finished, not looked at yet) | everywhere |
| `[ d` | previous session whose turn it is | everywhere |
| `] p` | next PR that needs action (CI failing / changes requested, then approved and green) | everywhere |
| `[ p` | previous PR that needs action | everywhere |
| `] l` | next landed worktree (PR merged: can be cleaned up) | everywhere |
| `[ l` | previous landed worktree | everywhere |

**Marks**

| Keys | Does | Where |
|---|---|---|
| `m {a-z}` | mark session | list,term,insp |
| `' {a-z}` | jump to marked session | everywhere |
| `' '` | jump back | everywhere |

**Tabs**

| Keys | Does | Where |
|---|---|---|
| `g t` | next tab ({n}gt: tab n) | everywhere |
| `g T` | previous tab | everywhere |

**Actions**

| Keys | Does | Where |
|---|---|---|
| `g y` | answer yes to a waiting permission prompt; when the session is not on screen it shows it first, and `g y` again answers | list,term,insp |
| `g n` | answer no to a waiting permission prompt (same rule) | list,term,insp |
| `e` | open the file in the editor (a tmux window, `$EDITOR` or nvim): in a review at the cursor line, from a worktree row its first changed file | list,insp,ov,review |
| `.` | repeat last action | everywhere |
| `u` | undo section move | list |

**Leader (<space>, which-key popup after 250 ms)**

| Keys | Does | Where |
|---|---|---|
| `␣ f` | find (palette) | everywhere |
| `␣ n` | new worktree | everywhere |
| `␣ r` | review | everywhere |
| `␣ s` | send notes | everywhere |
| `␣ x` | clean up | everywhere |
| `␣ p` | open PR | everywhere |
| `␣ t` | toggle overview table | everywhere |
| `␣ c` | colorscheme | everywhere |
| `␣ g` | group by attention / repo | everywhere |
| `␣ i` | toggle inspector | everywhere |
| `␣ q` | close tab | everywhere |
| `␣ d` | demo: a session asks for input | everywhere |
| `␣ ?` | key map | everywhere |

**Overview table**

| Keys | Does | Where |
|---|---|---|
| `o` | overview: cycle sort (state, name, repo, branch, time, touched, changes, PR, notes) | ov |
| `f` | overview: cycle filter (all, input, done, working, idle, changes, PR, CI failing, landed) | ov |
| `q` | overview: back | ov |

**Review screen**

| Keys | Does | Where |
|---|---|---|
| `] f` | review: next file | review |
| `[ f` | review: previous file | review |
| `] c` | review: next change: the first changed line of the next hunk, on into the next file ("file 2/3"); "last change" at the end | review |
| `[ c` | review: previous change (into the previous file) | review |
| `a` | review: add a note on this line (on a hunk header: the hunk's first changed line; after `V`: the selected range) | review |
| `V` | review: select a range of lines (`j` `k` extend, `a` notes it, `⎋` cancels) | review |
| `r` | review: reload the diff | review |
| `e` | open the file at the cursor line in the editor | review |
| `⌃w v` | review: the session's live terminal beside the diff (`⌃w l` moves there, `⌃q` comes back, `⌃w c` closes it) | review |
| `q` | review: close | review |

The review opens on the first changed line. A touched worktree's review is the same screen.

**Palette (`␣f`)**: every word of the query matches, in any order, loosely (`lay rep` finds "Report layout"); sessions that need you come first. `⏎` goes to the row, `⇧⏎` goes and starts typing (on an idle worktree it continues it); typing a repo name offers "new worktree in <repo>", typing "continue" offers the idle worktrees.

**Lists** (attention grouping, G-6): Needs you · PR needs you (CI failing or changes requested, on sessions that are not working) · Your turn (finished, not looked at yet) · Working · Ready (PR approved and green, or merged) · Done (finished and looked at: shown in the main pane for 3 s; remembered in localStorage per finish) · Parked over a day. The status line counts the same lanes (needs you, PR needs you, your turn, working, ready). A PR chip says what it needs after the number: review, approved, changes, draft, landed, closed.

**Command line** (`:`, Tab or `⌃n`/`⌃p` completes, `↑`/`↓` history, `⌃u` clears, `⌃w` deletes a word)

| Command | Does |
|---|---|
| `:new <branch>` | new worktree + session, opens it in INSERT (adds a session to the list) |
| `:review`, `:send`, `:pr`, `:clean` | same as `␣r`, `␣s`, `␣p`, `␣x` |
| `:section <name>` / `:section -` | move the session into a section (created on the fly) / back; `u` undoes |
| `:sort state\|time\|name\|branch\|repo\|pr\|changes\|notes` | sort the list (state, time, name, branch/repo, pr, changes) and the overview (every column) |
| `:filter all\|input\|done\|working\|idle\|changes\|pr\|ci-failing\|landed` | overview filter |
| `:clean landed` | one list of every worktree whose PR is merged (a clean-up plan per candidate); `⏎` runs the selected ones |
| `:group attention\|repo` | list grouping (`␣g` toggles) |
| `:colorscheme <name>` (`:colo`) | palette, with completion; without a name opens the live-preview picker (`␣c`) |
| `:split`, `:vsplit`, `:only`, `:close` (`:q`) | panes and tabs; `:vsplit` / `⌃w v` without a name asks which session goes in the second pane (the alternate one first, so `␣w v ⏎`) |
| `:go <session>`, `:mark <a-j>` | jump / pin |
| `:overview`, `:help`, `:simulate`, `:quit` | table, key map, demo, no-op |

Server data needed for this design is the same as section 3: `Session.detail` for the waiting text, `peek` is no longer needed because the pane follows the cursor, diffstats and bulk cleanup as before. `gy`/`gn` (answer a waiting prompt) use the existing `keys` request.

## 6. Colour palette: should Rosé Pine stay?

Rosé Pine is a good terminal theme and the right default for matching tmux, but for *this* job it has three weaknesses (numbers below, WCAG 2.x contrast against the sidebar surface):

1. **The "muted" colour fails.** `#6e6a86` on the surface is **3.2:1** (and 2.9:1 on the selected-row background). Times, branches, harness tags and the relative line numbers are all in that colour. WCAG AA for text is 4.5:1.
2. **The state colours are not far enough apart for the one distinction that matters.** Done (iris `#c4a7e7`) and working (foam `#9ccfd8`) are both pale cool pastels; under simulated deuteranopia their distance (CIE76 ΔE) drops to **16.9**, the closest pair of the four state colours. Gold (needs you) is fine (10.1:1) but sits next to rose and love in the same pastel family, so "needs you" does not pop against a list full of other pastels.
3. **Pastel on dark reads as low urgency.** Everything is soft, so the one row that needs you competes with 7 others for attention.

The mockup has a palette switcher (`␣c`, `:colorscheme <name>`, live preview) with four options. Same semantic slots in all of them: needs you, your turn, working, error, ok, accent.

| Palette | Idea | Text | Sub | Muted | Needs you | Your turn | Working | Error | Min state ΔE | Min ΔE (deuteranopia) |
|---|---|---|---|---|---|---|---|---|---|---|
| Rosé Pine | 12.5 | 5.1 | 3.2 | 10.1 | 7.9 | 9.7 | 5.7 | 42.1 | 16.9 (done/work) |
| Graphite | 13.4 | 7.6 | 5.4 | 9.7 | 7.2 | 9.1 | 6.3 | 59.8 | 25.3 (work/err) |
| Signal | 16.9 | 10.3 | 7.2 | 10.1 | 8.1 | 10.0 | 6.6 | 53.4 | 31.9 (input/err) |
| Paper | 13.2 | 6.7 | 5.5 | 5.6 | 5.4 | 5.6 | 6.0 | 47.5 | 25.3 (input/err) |

Contrast ratios are against the sidebar surface (Paper's needs-you colour is 5.6:1 on the surface and 5.0:1 on the selected row after a last tweak). "Min state ΔE" is the smallest CIE76 colour distance among needs you / your turn / working / error, normal vision and simulated deuteranopia (Machado matrix); above about 25 is comfortably distinguishable, below 20 is hard. Every state also differs by **icon shape**, so colour is never the only signal, but a calm palette still reads faster.

**Recommendation: Graphite as the default**, Rosé Pine kept as an option for matching tmux, Paper for daylight.
- Needs you is the **only warm, saturated colour** (amber `#ffb347`, 9.7:1), so it pulls the eye in a list of 100. Your turn is a cool blue, working a teal, error a red-pink.
- Muted text passes AA (5.4:1 on the surface, 4.9:1 on the selected row), so it can stay quiet without failing accessibility.
- Neutral grey surfaces tire less over long sessions than the purple-tinted ones and do not fight with a Rosé Pine terminal inside the pane (the terminal keeps its own colours).
- If colour blindness ever matters, Signal has the largest deuteranopia margin (31.9) and the highest contrast; a user setting would be a one-line switch (`:colorscheme signal`).
It costs nothing to implement: the GUI already uses CSS custom properties; a palette is 14 values. Persist the choice in the GUI settings.

Mockup files: `gui/docs/mockup.html` (v2), `gui/docs/mockup-v1.html` (mouse-first v1). Screenshots live in the hub worktree's `.playwright-mcp/` (`slipway-mockup-v2.png`, `slipway-mockup-v2-palette.png`, `-signal`, `-paper`).

---

## 7. Built (the real GUI, `gui/src`)

The app follows the mockup with real data. Where it differs:
- **No demo or illustrative data.** The dashed chips are real (PR and CI from the server, `+added −removed` once the server sends them) or absent; `␣d` (demo) is gone.
- **Splits fit each pane** to its own half (each pane resizes only its own tmux window; one session is never shown twice). The mockup's scaled font is not used there, it is unreadable for wide panes.
- **`gy` sends `1`, `gn` sends Esc**, only for a Claude session whose `detail` reads like a permission prompt. Esc declining a permission prompt is documented; that `1` selects "Yes" without Enter is not documented (it is the numbered option), so treat `gy` as unverified until tried on a live prompt.
- Extra keys and commands so nothing of the old GUI is lost: `g r` refresh, `␣a` All sessions, `:start [new] [harness]`, `:side`, `:copynotes`, `:section-rename`, `:section-delete`, `:fit on|off`, `:connect`; the idle group, untracked panes and history are groups of the list.
- `:colorscheme auto` (the default) follows the system appearance live: Signal in the dark, Paper in the light.
