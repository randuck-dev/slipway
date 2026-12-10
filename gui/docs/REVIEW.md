# atlas GUI review and redesign proposal

Scope: `gui/src/*` as of today, the server model (`src/model.rs`), a real snapshot (`gui/docs/snapshot-sample.json`).
Mockup of the recommended design: `gui/docs/mockup.html` (open it over http or file, no build). Screenshot: `.playwright-mcp/atlas-mockup.png` in the hub worktree.
Nothing in the app was changed.

## 1. What the current GUI does poorly (terminal heritage)

1. **One monospace tree is the whole UI.** `rows.ts` mirrors `tui/rows.rs` one to one and `Sidebar.tsx` renders each row as a 24px line of text (`styles.css`: `.row{height:24px}`, `.tree{font-family:var(--mono)}`). Hierarchy is expressed by indentation and `▸`/`▾` glyphs, so a session, its worktree, a PR and an idle worktree all look like the same kind of line.
2. **No "needs you" concept.** Order is repo group, then the server's session order. With ~100 repos a session waiting for input in repo 63 is a gold dot in a scrolled list. The only signal is a 14px glyph (`●` gold, `◆` iris). Nothing at the window level (title, dock badge, notification) says anything.
3. **State is colour-only glyphs.** `●`/`◆` differ by hue only; no text, no `aria-label`, no contrast with the row background. Hard for colour-blind users and on a dim display.
4. **Cryptic suffix and wasted width.** Titles are `atlas-experience-d0fd63` (the `-<6 hex>` suffix of the start name), shown in full. The sidebar is a fixed 340px column with one text line per entity; the main area is a single pane. Full window width is not used for anything on big screens.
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
- **Why:** The review-note-send loop is atlas's main value proposition; today it takes over the whole main area.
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
