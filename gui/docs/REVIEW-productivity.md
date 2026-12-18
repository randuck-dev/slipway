# slipway GUI: productivity review

Reviewed: the running GUI at `184e608` (one header line, inspector collapsed), driven only by keyboard in headless Chromium at 1440x900 against an isolated server (`/tmp/atp`: 3 repos, 7 linked worktrees, 8 sessions in their own tmux server, a fake `gh` on the server's PATH so PR and CI chips were real: in review + pending, changes requested + failing, approved + passing, draft, merged). Screenshots: `hub.slipway-rust-app/.playwright-mcp/prod-*.png`. No app code was changed.

## Implemented

Everything below was built in `gui/` (branch `gui3` worktree) and checked against an isolated server (own tmux server, own slipway socket and state, fake `gh`, Vite on 5199, relay on 7521): 9 sessions in 2 repos, PRs in every state, driven by keyboard in headless Chromium. `bun test src` (108 tests), `bun run build` and `cargo clippy -- -D warnings` in `src-tauri` pass.

**Quick wins.** 1 `⌃q` returns to the list with the cursor on the session (beside a review: back to the review); `⌃\ ⌃n` and `⌃[` still give NORMAL inside the terminal. 2 `]c`/`[c` land on the first changed line of the next/previous hunk and continue across files ("file 2/3 · path", "last change" / "first change" at the ends); the review opens on the first change; `]f`/`[f` and a clicked file do the same; `a` on a header notes the hunk's first changed line. 3 PR chips carry a word (review, approved, changes, draft, landed, closed) and each kind has its own icon or colour (new icons for approved and changes requested); the tooltip keeps the long wording and CI. 4 overview `o` cycles every column (adds changes, PR, notes; counts start with the most), `f` adds PR, CI failing, landed; `:sort pr|changes|notes`, `:filter pr|ci-failing|landed` with completion. 5 the top bar is gone; the status line holds mode, pane, connection (only when not online), the lane counts and the row position; session name, branch and palette name left it; the facts line shrinks the harness name first (broken item 8). 6 "your turn" counts only finished sessions you have not looked at; a finished session shown in the main pane for 3 s is marked seen (localStorage `slipway.seen`, keyed by id + time of finish, 14 days) and moves to a quiet Done group. 7 `]p`/`[p` (CI failing or changes requested first, then approved and green) and `]l`/`[l` (landed). 8 palette: all words in any order plus subsequence matching, input first then best score, `⇧⏎` goes and types, entries "new worktree in <repo>" and "continue <idle worktree>". 9 `␣w v`/`⌃w v` ask which session goes in the second pane (alternate session first); split headers show only name and state. 10 dock badge (needs-you count) and a system notification when a session starts waiting while the window is unfocused: Tauri commands `set_badge` and `notify` (osascript, text passed as arguments), no new dependency; the toast now says "]q jumps".

**Bigger ideas.** 11 lanes: needs you · PR needs you · your turn · working · ready · done (+ parked), from PR and CI facts; the counts and the groups use the same function. 12 `⌃w v` in a review puts the session's live terminal beside the diff (`⌃w l`, `i`, `⌃q` back, `⌃w c` closes). 13 `e` (GUI side): `open_file` with the cursor's new-side line, from a worktree row its first changed file; works against the current server. 14 `V` + `j`/`k` + `a` notes a range (start/end), highlighted, shown as "L20–21". 15 client half: `landed` = merged PR, `]l`, the landed filter, `:clean landed` (one `cleanup_plan` per candidate, four at a time, one overlay, grouped `cleanup_run`). Also `r` reloads the review (R-1), and the note message counts what the server holds for the session (broken item on "1 pending" vs 2). `gy`/`gn` first show a session that is not on screen (a review open, clicked list row) and say "gy again to answer".

**Broken list.** 1, 2 (dead `a`, silent `]c`), 3 (sort by keyboard), 4 (approved vs in review), 5 (pill 3 vs 2), 8 (truncated facts) fixed.

**Deliberately not done**
- 15 server half (`Worktree.landed`, `cleanup_plan {repo}`), 17 (the command a permission prompt is about) and broken 6 and 7 (`git.rs`, `notes.rs`): server work, and this change stays inside `gui/`. A branch merged without a PR is therefore not "landed" yet.
- 16 (drop the tab strip): the review itself says it is taste and conditional on 5; with 5 done the tab line still carries the facts, and `gt`, `gT`, `␣q` work today, so it stays.
- `spec/SPEC.md` G-6 (grouping wording: lanes, Done) is outside `gui/`; it still lists "needs you, working, your turn, parked".
- The dock badge and notification compile (clippy) but could not run: headless Chromium has no Tauri. A native notification plugin was not added (new dependency); osascript shows the notification under its own name.
- A note on a changed line shows under both its `-` and `+` row when both carry the same number (unchanged behaviour).

**Keystrokes per loop, before → after** (measured in the isolated setup; every physical key press counts, so `]c` is two and `␣r` is two)
| Loop | Before | After |
|---|---|---|
| 1 cold start | 0 | 0 (the counts now mean something: 1 needs you, 2 PR needs you, 1 your turn, 1 working, 2 ready) |
| 2 answer a permission prompt, next | `gy ]q` = 4 | 4 (`gy` only answers what is on screen) |
| 2 question, then browse the list | `⏎ … ⌃q h j` (⌃q + 2) | `⏎ … ⌃q j` (⌃q + 1) |
| 3 open the PR of the next one needing action | `␣t`, read, `{n}G ␣p` = 5–6 | `]p ␣p` = 4, the chip says why |
| 3 sort the overview by PR | mouse only | `o` ×7 or `:sort pr⏎` |
| 4 one file, one note, send, close | `␣r ]c j a ⏎ ␣s q` = 10 | `␣r a ⏎ ␣s q` = 7 |
| 4 every hunk of every file | `]c … ]f ]c …`, silent stops | `]c` per hunk (4 presses crossed 2 files), "last change" at the end |
| 5 clean one landed worktree | `]d`… then `␣x ⏎` | `]l ␣x ⏎` = 5 |
| 5 clean all landed | one at a time | `:cl⇥ la⇥⏎ ⏎` = 10, one overlay |
| 6 find, go, type | `␣f q ⏎ ⏎` = 4 + query | `␣f q ⇧⏎` = 3 + query; "lay rep" finds "Report layout" |
| 7 watch two sessions | `␣w v` = 3 (silent pick) | `␣w v ⏎` = 4 (you choose; alternate preselected) |


## Verdict

The core is right and fast. On a cold start the cursor is already on the first session that needs you and its terminal is live beside the list: zero keys to see what needs you and why. `]q`, `gy`/`gn`, `␣r`, `a`, `␣s` and `␣x` all work end to end (notes went into the pane as a paste, cleanup removed the worktree and closed the pane).

Three things cost the most:
1. **The attention model only knows the session state.** PR and CI facts are in the model but play no part in "needs you": a failing CI, changes requested, an approved green PR ready to merge, and a merged PR waiting for cleanup all look like any other row. Approved and in review even look the same.
2. **The review loop has avoidable stops.** `]c` lands on the `@@` line, where `a` refuses; `]c` stops at the end of a file without saying so; there is no `e` (open in Neovim at the line), no range note, and no way to see the session while reviewing it.
3. **Chrome still repeats itself.** The session's name and branch appear three times (list row, header line, status line), and the state counts twice (top-bar pills, status line). The top bar is one 38 px line that holds only the logo and the counts.

## The loops, in keystrokes

Notation: `␣` = space, `⏎` = Enter, `⌃` = Ctrl. Counted from the state the previous step left.

### 1. "What needs me right now?" (cold start)
- **Now:** 0 keys. The cursor is on the first session that needs you, the row shows the waiting text, and the terminal is live. 
- **Frictions:**
  - The "your turn" pill counts parked sessions too: it showed **3** while the group said **Your turn 2** and **Parked 1** (`counts()` counts every `done`).
  - "Your turn" never clears: a session you looked at an hour ago still counts, so after a day of ~8 sessions the number is noise.
  - Nothing outside the window says anything: no macOS notification and no dock badge. The in-app toast lasts 6 s and has no key to jump to it.
  - PR and CI trouble isn't counted (see loop 3).
- **Proposed:** still 0 keys, but the counts mean something: *needs you* (input) · *PR needs you* (CI failing, changes requested) · *ready* (approved and green, or merged so it can be cleaned) · *your turn* (done and not looked at yet). Add a dock badge with the needs-you count, a notification when a session starts waiting and the window isn't focused, and the toast says "`]q` jumps".

### 2. Jump into the waiting session, answer, get out, go to the next
- **Now:**
  - A permission prompt: `gy` (2 keys, without opening it), then `]q` (2) to the next one.
  - A question: `⏎` (INSERT), type the answer, `⌃q`, then `]q` `⏎` for the next one.
  - To browse the list instead: `⌃q` leaves you in NORMAL **in the terminal**, so `j` scrolls the pane (tmux copy mode) instead of moving the list. You need `⌃q h`.
- **Frictions:**
  - The "out" key doesn't take you out to the list. It's a focus trap for anyone who expects `⌃q` to return to the list, and `j` silently scrolls the pane.
  - When your answer moves the session from Needs you to Working, the cursor follows the row into the middle of the list (T-7). That's correct for the list, but you lose your place in the triage.
  - `gy` approves without the command on screen when the main pane shows something else (a split or a review). The row only says "Claude needs your permission to use Bash".
- **Proposed:**
  - `⌃q` = back to the list, cursor on that session.
  - `⌃\ ⌃n` (already bound) stays the way to get NORMAL inside the terminal, for scrolling.
  - Next waiting session: `⌃q ]q ⏎`. Browse: `⌃q j`.
  - `gy`/`gn` only fire when the main pane shows that session (otherwise they first show it and say "gy again to approve").

### 3. Which sessions have PRs, what is their CI, open one
- **Now:**
  - Scan the list's PR chips, or `␣t` (overview, 2 keys) and read the PR column. Then `{n}G` and `␣p` (3–4 keys). `q` goes back.
  - In the overview, `o` cycles the sort through state, name, repo, branch, time and touched, but **not PR, changes or notes**. `:sort` doesn't accept `pr` either. Sorting by PR needs a mouse click on the header, which goes against G-6 ("nothing needs the mouse").
  - `f` filters have no "has PR", "CI failing" or "landed".
- **Frictions:**
  - Approved and in review use the same green PR icon and the same check, so #17 (approved) and #5 (in review) were identical. Changes requested is only a red tint of the same icon. The words exist only as a hover tooltip.
  - Draft with no CI shows a bare grey number.
- **Proposed:**
  - The PR chip carries its state in one character after the number: `#17 ✓approved`, `#42 ✗changes`, `#41 …`. Keep the CI icon.
  - `]p`/`[p` = next PR that needs action (CI failing or changes requested first, then approved and green).
  - In the overview, `o` also cycles `pr` and `ch`, and `f` adds `pr`, `ci-failing` and `landed`. `:sort pr` and `:filter landed` work too.
  - Open one: `]p ␣p` = 4 keys from anywhere.

### 4. From a session to reviewing its code, a note, send, return
- **Now (one file, one note):** `␣r` (2). The cursor sits on the first context line, not on the change. `]c` lands on the `@@` header, where `a` answers "put the cursor on a code line first", so you also need `j`. Then `a`, type, `⏎`, `␣s` (2), `q`. That's about 9 keys plus the note.
- **All files, hunk by hunk:** `]c` stops silently at the last hunk of a file, so you alternate `]c … ]f ]c …` and can't tell when a file is done.
- **Frictions:**
  - No `e` to open the file at that line in Neovim (spec R-1 lists `e`). No `r` reload in the review (R-1). No range note (R-4: "a line or a selected range"; the GUI always sends start = end).
  - The session's terminal disappears during the review, so you can't watch it react after `␣s`, or check what it said while reading its diff.
  - A touched worktree takes `zo j ⏎`.
  - The note message counted only the notes it knew locally ("1 pending" while the header said 2).
- **Proposed:**
  - `]c`/`[c` go to the first *changed* line of the next or previous hunk and cross file boundaries, with a message "file 2/3" when they cross. The review opens on the first change. Then "all files, hunk by hunk" is just `]c ]c ]c …`.
  - `a` on a header line notes the hunk's first changed line.
  - `V` + `j/k` + `a` for a range.
  - `e` opens `$EDITOR +line file` in a tmux window. This needs a server request, the same pattern as `side_by_side`.
  - `⌃w v` in a review puts the session's terminal next to the diff (review in one pane, the terminal in the other).
  - Path: `␣r ]c a … ⏎ ␣s q` = 7 keys plus the note.

### 5. Clean up landed work
- **Now:** `]d` repeatedly to reach a candidate (2 keys each), then `␣x` (2): an overlay with removable items preselected and the reasons shown. `⏎` runs it. That's 3 keys plus navigation per session, and it worked.
- **Frictions:**
  - Nothing says "landed" until you press `␣x`. The merged-PR icon is the only hint, and a branch that was merged without a PR has no hint at all.
  - Parked mixes landed and unlanded work.
  - There is no bulk action.
- **Proposed:**
  - Show "landed" on a row whose PR is merged, or whose branch is in its target with no PR (client: `pr.kind === "merged"` now; server: a `landed` flag later).
  - `]l` jumps to the next landed row.
  - `:clean landed` lists all candidates in one overlay. Client first, by calling `cleanup_plan` per candidate; a `cleanup_plan {repo}` bulk request later for the ~40-worktree repo.
  - Path: `:clean landed⏎ ⏎`.

### 6. Find a session among many
- **Now:** `␣f`, query, `⏎` moves the cursor (the terminal shows), `⏎` again to type. That's 4 keys plus the query. `/` with `n`/`N` also works.
- **Frictions:**
  - The matching is one contiguous substring (`includes`), so "fix round" doesn't find "Fix tax rounding". With ~100 repos and ~40 worktrees in one, that's the wrong matcher.
  - Idle worktrees can't be continued from the palette, and there is no "new worktree in `<repo>`" entry.
- **Proposed:**
  - Fuzzy matching: subsequence plus independent words, ranked with input first, then the best match.
  - `⏎` jumps; `⇧⏎` jumps and enters INSERT.
  - Entries for repos ("new worktree in api") and idle worktrees ("continue").

### 7. Watch two sessions
- **Now:** `␣w v` (3 keys). The **second pane is picked for you**: the first other tab, else any session with a pane. I got "Rate limiter", which I didn't ask for. The left pane follows the cursor and the right one stays pinned. `⌃w l` moves into it. `:vsplit <name>` picks a specific one.
- **Frictions:**
  - You can't choose the second session by keyboard short of typing its name.
  - Each split pane has its own header with the name, harness, branch and pane id: a third and fourth copy of facts the header line already shows.
- **Proposed:**
  - `␣w v` opens the palette to pick the second session, with the alternate session (`''`) preselected, so `␣wv⏎` = 4 keys for the common case.
  - Split headers show only name and state.

## Ranked changes

### Quick wins (S, client only unless noted)

1. **`⌃q` returns to the list.** It's the most frequent action in loop 2, and today it leaves you in a mode where `j` scrolls the pane. Keep `⌃\ ⌃n` for NORMAL in the terminal. Files: `store.ts` (`insertKey`, `leaveInsert`), `Bars.tsx` (the INSERT hint).
2. **`]c`/`[c` land on the first changed line and cross files. The review opens on the first change, and `a` on a header notes the first changed line.** That makes "every hunk of every file" a single repeated key and removes the dead `a`. Files: `reviewlines.ts` (`hunkFrom`, a `firstChange`), `store.ts` (`reviewHunk`, `doReview`, `startNote`), `reviewlines.test.ts`.
3. **The PR chip says what the PR needs.** Today approved and in review look identical, and changes requested is a tint. Show a short word or glyph after the number (`✓`, `✗chg`, `draft`, `merged`), and the CI icon as now. Files: `format.ts` (`PR_IC`: a distinct icon or colour for approved), `SessionList.tsx` (`PrChip`), `Overview.tsx`.
4. **Overview sort and filter by keyboard for every column.** Add `pr`, `ch` and `notes` to `OV_SORTS`; add `pr`, `ci-failing` and `landed` to `OV_FILTERS`; and add `:sort pr`. Today this is mouse-only, against G-6. Files: `list.ts`, `store.ts` (`runCmd` sort and filter), `cmdline.ts` (completions), `list.test.ts`.
5. **Remove the top bar.** Its counts are already in the status line, and the connection state can go in the status line too. Drop the session name and branch from the status line, since the header line shows them, and the palette name, which is noise. That's one line back for the session and no repeated facts. Files: `App.tsx`, `Bars.tsx`, `styles.css`.
6. **Fix the "your turn" count, and let it clear.** The pill counts parked sessions (3 vs 2). Also mark a done session as seen once it has been shown in the main pane for about 3 s after it finished (localStorage keyed by `id + since`). Seen ones move to a quiet "Done" group below Working, so "Your turn" means *new*. Files: `store.ts` (`counts`, a seen map), `list.ts` (the groups), `format.ts` (`kindOf`).
7. **`]p` / `]l`: jump to the next PR needing action / landed row.** The same mechanism as `]q`/`]d`, using `Worktree.pr` that the client already has. It makes loops 3 and 5 two keys. Files: `keymap.ts`, `store.ts` (`nextState` → a predicate version), `keymap.test.ts`.
8. **Fuzzy palette.** Subsequence plus word-order-free matching, ranked input first; `⇧⏎` opens in INSERT; repos and idle worktrees as entries. Files: `store.ts` (`findItems`), `Overlays.tsx`; a small `fuzzy.ts` with a test.
9. **Pick the second split pane.** `␣w v` opens a pick list (alternate session first) instead of choosing silently. Files: `store.ts` (`doSplit`), `Overlays.tsx` (reuse `pick`).
10. **Dock badge plus a notification when a session starts waiting and the window is unfocused.** The transition detection already exists (`applySnapshot`); it only lacks an output outside the window. Files: `store.ts`, `gui/src-tauri` (notification plugin, `set_badge_count`); Tauri only, a no-op in the browser.

### Bigger ideas (M/L)

11. **Attention lanes that include PR facts (M, client).** The groups become: Needs you (input) · PR needs you (CI failing or changes requested, on sessions that aren't working) · Your turn (new done) · Working · Ready (approved and green, or landed) · Done/parked. That's the real answer to "what needs attention, what has PRs", and it costs no server work: every fact is in the snapshot. Files: `list.ts` (`buildList` attention branch), `format.ts`, `SessionList.tsx`, `list.test.ts`.
12. **Review beside the terminal (M, client).** Allow `⌃w v` from a review so the session's live terminal sits next to the diff. After `␣s` you watch the session pick the notes up without leaving. Today `review` replaces the whole main pane (`MainPane.tsx`), so it has to become a pane kind like `term`/`term2`. Files: `MainPane.tsx`, `store.ts` (zones, `closeReview`), `ReviewView.tsx`.
13. **`e` in the review: open the file at the line in Neovim (S client + S server).** Spec R-1 has it; a Neovim person reaches for it constantly. It needs a server request, e.g. `open_editor {worktree, file, line, client}`, that opens a tmux window like `side_by_side` does. Files: `src/model.rs` (`Call`), `src/server.rs`, `keymap.ts`, `store.ts`.
14. **Range notes with `V` (S–M, client).** R-4 allows ranges and `add_note` takes `start`/`end` already. Files: `store.ts` (a visual anchor in `ReviewState`), `ReviewView.tsx` (highlighting the range), `keymap.ts`.
15. **Landed as a server fact plus bulk cleanup (M, server).** Add `Worktree.landed: bool`, computed with the cleanup verdict on the existing schedule, and `cleanup_plan {repo}` for the ~40-worktree repo. The client-side `pr.kind === "merged"` heuristic in (7) misses branches merged without a PR. Files: `src/model.rs`, `src/collect.rs`, `src/server.rs`, `list.ts`, `Overlays.tsx`.
16. **Drop the tab strip (S–M, client), keep the header facts.** Tabs are a second copy of the list. They grow with every `⏎` and are never pruned, and `gt` duplicates `]q`, marks and `''`. The main pane already follows the cursor. Use the freed space for the facts line and keep `''` as the "previous session" key. *I'd defend this, but it's taste: try (5) first and see whether the tabs still earn their row.*
17. **Show the command a permission prompt is about (M, server).** Claude's Notification hook only carries "needs your permission to use Bash". The command is in the hook's transcript, or in the pane's last lines. With it, `gy` from the list is safe even when the terminal isn't on screen. Files: `src/hook.rs`/facts (`detail`), `SessionList.tsx`.

## Broken or wrong (with repro)

1. **`a` refuses after `]c`.** Open a review (`␣r`), press `]c` or `[c`: the cursor lands on the `@@` line (`hunkFrom` returns the header index). `a` then says "put the cursor on a code line first". Fixed by change 2.
2. **`]c` at the last hunk of a file does nothing, and says nothing.** Repro: any single-hunk file, `]c`. Fixed by change 2.
3. **Overview can't sort by PR, changes or notes without the mouse.** `OV_SORTS` leaves them out, and `:sort` accepts only state, time, name, branch and repo. Fixed by change 4.
4. **Approved and in review are indistinguishable.** `PR_IC.in_review` and `PR_IC.approved` are both `["pr_open", "c-ok"]`. Repro: an approved PR and an open unreviewed PR, both with passing CI, render identically (screenshot `prod-05-overview.png`, #17 vs #5). Fixed by change 3.
5. **The "your turn" pill counts parked sessions.** Repro: one session done for more than 24 h. The pill says N+1 and the group says N (`prod-01-cold.png`: 3 vs 2). Fixed by change 6.
6. **Main checkouts of local-only repos show the whole repo as changes.** A session in a repo with no remote, in the main checkout on `main`, showed `+201 −0` (every line of the repo). `review_base` deliberately treats "no remote and on the target branch" as a new repo (RV-2), and the diffstat and `changes` inherit that. After adding an `origin` remote the chip disappeared. It matters for local-only projects (ultra-prep has no GitHub repo yet): every main-checkout session gets a misleading change chip. Suggest: a main checkout with commits and no remote counts as clean unless `git status` says otherwise. Files: `src/git.rs` (`review_base`/`has_changes`), `src/collect.rs`.
7. **Minor, notes with a symlinked path aren't counted.** A notes file whose `worktree` is `/tmp/...` is ignored by the snapshot count and the review (both compare with the canonical `/private/tmp/...`), but `slipway notes message` and `send_notes` still include it. So `␣s` can send notes the GUI says don't exist. It only happens when a path written somewhere isn't canonical (the GUI writes canonical paths), so it's low priority; comparing canonicalized paths on read would close it. Files: `src/notes.rs`.
8. **Cosmetic: the header facts line truncates mid-word with the inspector open** ("nee…" for "needs you" at 1440 px; `prod-13-inspector.png`). Drop the harness name first, or wrap.

What I could not check: a real Claude Code prompt with `gy` (`1` without Enter is still unverified, as REVIEW.md section 7 says), and the Tauri-only paths (`openUrl`, the shell). PR data came from a fake `gh` returning realistic `gh pr list` JSON, so the chips and cleanup verdicts are real server output, but the PR states themselves were made up.
