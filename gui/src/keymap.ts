// The key map (REVIEW.md section 5): data plus a dispatcher with counts and pending keys. No DOM, no state of the app.
export type Zone = "list" | "term" | "term2" | "insp" | "ov" | "review";
export const ALLZ: Zone[] = ["list", "term", "term2", "insp", "ov", "review"];

export interface Def {
  /** What the app runs for it. */
  id: string;
  /** The sequence, one token per key: "g", "Space", "C-w", "CR", "{a-z}". */
  t: string[];
  desc: string;
  group: string;
  z: Zone[];
  /** `.` repeats it. */
  rep: boolean;
  /** Left out of the help (an alias). */
  hide: boolean;
}

export const DEFS: Def[] = [];

interface Opts { z?: Zone[]; rep?: boolean; hide?: boolean }
function def(id: string, seq: string, desc: string, group: string, o: Opts = {}) {
  DEFS.push({ id, t: seq.split(" "), desc, group, z: o.z ?? ALLZ, rep: !!o.rep, hide: !!o.hide });
}

export const GROUP_NAMES: Record<string, string> = {
  Space: "leader", "Space w": "window", "C-w": "window", g: "goto", z: "fold", "]": "next", "[": "prev", m: "set mark", "'": "jump to mark",
};

const PANES: Zone[] = ["list", "term", "term2", "insp"];
const INS: Zone[] = ["list", "term", "term2", "insp", "ov"];

def("down", "j", "down ({n}j)", "motion"); def("down", "Down", "down", "motion", { hide: true });
def("up", "k", "up", "motion"); def("up", "Up", "up", "motion", { hide: true });
def("halfdown", "C-d", "half page down", "motion"); def("halfup", "C-u", "half page up", "motion");
def("first", "g g", "first row", "motion"); def("last", "G", "last row ({n}G: row n)", "motion");
def("left", "h", "pane left", "panes", { z: PANES }); def("right", "l", "pane right", "panes", { z: PANES });
for (const [p, hide] of [["C-w", false], ["Space w", true]] as const) {
  def("left", p + " h", "pane left", "panes", { hide }); def("right", p + " l", "pane right", "panes", { hide });
  def("right", p + " j", "pane down", "panes", { hide }); def("left", p + " k", "pane up", "panes", { hide });
  def("nextpane", p + " w", "next pane", "panes", { hide });
  def("split_s", p + " s", "split horizontal", "panes", { hide }); def("split_v", p + " v", "split vertical", "panes", { hide });
  def("close_split", p + " c", "close split", "panes", { hide }); def("only", p + " o", "only this pane", "panes", { hide });
}
def("insert", "i", "INSERT: type into the session", "modes", { z: INS }); def("insert", "a", "INSERT (append)", "modes", { z: INS, hide: true });
def("cr_list", "CR", "list: open session + INSERT / review worktree / continue idle", "modes", { z: ["list"] });
def("cr_term", "CR", "terminal: INSERT", "modes", { z: ["term", "term2"], hide: true });
def("cr_insp", "CR", "inspector: review this worktree", "modes", { z: ["insp"], hide: true });
def("cr_ov", "CR", "overview: open in focus view", "modes", { z: ["ov"], hide: true });
def("cmd", ":", "command line", "modes");
def("search", "/", "search", "modes", { z: ["list", "ov"] });
def("next_match", "n", "next match", "search", { z: ["list", "ov"] }); def("prev_match", "N", "previous match", "search", { z: ["list", "ov"] });
def("help", "?", "key map", "modes");
def("zo", "z o", "open fold (show touched worktrees)", "fold", { z: ["list", "insp"], rep: true });
def("zc", "z c", "close fold", "fold", { z: ["list", "insp"], rep: true });
def("za", "z a", "toggle fold", "fold", { z: ["list", "insp"], rep: true });
def("zR", "z R", "open all folds", "fold", { z: ["list", "insp"] }); def("zM", "z M", "close all folds", "fold", { z: ["list", "insp"] });
def("next_input", "] q", "next session that needs you", "jump"); def("prev_input", "[ q", "previous session that needs you", "jump");
def("next_done", "] d", "next session whose turn it is (finished, not looked at yet)", "jump"); def("prev_done", "[ d", "previous session whose turn it is", "jump");
def("next_pr", "] p", "next PR that needs action (CI failing / changes requested, then approved and green)", "jump");
def("prev_pr", "[ p", "previous PR that needs action", "jump");
def("next_landed", "] l", "next landed worktree (work is in the target: can be cleaned up)", "jump"); def("prev_landed", "[ l", "previous landed worktree", "jump");
def("mark", "m {a-z}", "mark session", "marks", { z: ["list", "term", "insp"], rep: true });
def("goto_mark", "' {a-z}", "jump to marked session", "marks"); def("jump_back", "' '", "jump back", "marks");
def("tab_next", "g t", "next tab ({n}gt: tab n)", "tabs"); def("tab_prev", "g T", "previous tab", "tabs");
def("yes", "g y", "answer yes to a waiting permission prompt", "act", { z: ["list", "term", "insp"] });
def("no", "g n", "answer no to a waiting permission prompt", "act", { z: ["list", "term", "insp"] });
def("refresh", "g r", "refresh", "act");
def("repeat", ".", "repeat last action", "act"); def("undo", "u", "undo section move", "act", { z: ["list"] });
def("ov_sort", "o", "overview: cycle sort (state, name, repo, branch, time, touched, changes, PR, notes)", "overview", { z: ["ov"] });
def("ov_filter", "f", "overview: cycle filter (… changes, PR, CI failing, landed)", "overview", { z: ["ov"] });
def("ov_back", "q", "overview: back", "overview", { z: ["ov"] });
def("rv_next_file", "] f", "review: next file", "review", { z: ["review"] }); def("rv_prev_file", "[ f", "review: previous file", "review", { z: ["review"] });
def("rv_next_hunk", "] c", "review: next change (first changed line; continues into the next file)", "review", { z: ["review"] });
def("rv_prev_hunk", "[ c", "review: previous change (continues into the previous file)", "review", { z: ["review"] });
def("rv_note", "a", "review: add a note on this line (on the selected range after V)", "review", { z: ["review"] });
def("rv_visual", "V", "review: select a range of lines (j k extend, a notes it, ⎋ cancels)", "review", { z: ["review"] });
def("rv_reload", "r", "review: reload the diff", "review", { z: ["review"] });
def("edit", "e", "open the file in the editor at this line (review) / its first changed file (worktree)", "review", { z: ["review", "list", "insp", "ov"] });
def("rv_close", "q", "review: close", "review", { z: ["review"] });
const LEAD = (id: string, k: string, d: string, o: Opts = {}) => def(id, "Space " + k, d, "leader", o);
LEAD("find", "f", "find (palette)"); LEAD("new", "n", "new worktree"); LEAD("review", "r", "review", { rep: true });
LEAD("send", "s", "send notes", { rep: true }); LEAD("clean", "x", "clean up"); LEAD("pr", "p", "open PR", { rep: true });
LEAD("overview", "t", "toggle overview table"); LEAD("colorscheme", "c", "colorscheme"); LEAD("group", "g", "group by attention / repo");
LEAD("inspector", "i", "toggle inspector"); LEAD("close_tab", "q", "close tab"); LEAD("all", "a", "all sessions (history)"); LEAD("help", "?", "key map");

/** A DOM key event as a token: "j", "G", "C-w", "M-k", "Space", "CR", "Esc"; null for a bare modifier. */
export function tokenOf(e: { key: string; ctrlKey?: boolean; metaKey?: boolean; shiftKey?: boolean }): string | null {
  const k = e.key;
  if (["Shift", "Control", "Alt", "Meta", "CapsLock", "Dead", "Unidentified"].includes(k)) return null;
  if (e.metaKey) return "M-" + k.toLowerCase();
  if (e.ctrlKey) return "C-" + (k.length === 1 ? k.toLowerCase() : k);
  const named: Record<string, string> = { " ": "Space", Escape: "Esc", Enter: "CR", Backspace: "BS", ArrowDown: "Down", ArrowUp: "Up", ArrowLeft: "Left", ArrowRight: "Right" };
  if (k === "Enter" && e.shiftKey) return "S-CR";
  if (named[k]) return named[k]!;
  if (k === "Tab") return e.shiftKey ? "S-Tab" : "Tab";
  return k;
}

/** How a token is shown: ␣ ⏎ ⎋ ⌃w. */
export function disp(t: string): string {
  const m: Record<string, string> = { Space: "␣", CR: "⏎", "S-CR": "⇧⏎", Esc: "⎋", BS: "⌫", Tab: "⇥", Up: "↑", Down: "↓" };
  return m[t] ?? (t.startsWith("C-") ? "⌃" + t.slice(2) : t);
}

const tmatch = (dt: string, k: string) => dt === k || (dt === "{a-z}" && /^[a-z]$/.test(k));

export interface Pending { keys: string[]; count: string }
export const fresh = (): Pending => ({ keys: [], count: "" });

export function candidates(p: Pending, zone: Zone, defs: Def[] = DEFS): Def[] {
  return defs.filter((d) => d.z.includes(zone) && p.keys.every((k, i) => d.t[i] !== undefined && tmatch(d.t[i]!, k)));
}

export type Fed =
  | { type: "run"; def: Def; count: number | null; arg: string; p: Pending }
  | { type: "pending"; p: Pending }
  | { type: "none"; p: Pending };

/** Feeds one token of NORMAL mode. Digits make a count (1-9 first, then any digit); Esc clears. */
export function feed(p: Pending, t: string, zone: Zone, defs: Def[] = DEFS): Fed {
  if (t === "Esc") return { type: "none", p: fresh() };
  if (!p.keys.length && (/^[1-9]$/.test(t) || (p.count !== "" && /^\d$/.test(t)))) return { type: "pending", p: { keys: [], count: p.count + t } };
  const next: Pending = { keys: [...p.keys, t], count: p.count };
  const cs = candidates(next, zone, defs);
  if (!cs.length) return { type: "none", p: fresh() };
  const exact = cs.find((d) => d.t.length === next.keys.length);
  const longer = cs.some((d) => d.t.length > next.keys.length);
  if (exact && !longer) return { type: "run", def: exact, count: p.count === "" ? null : Number(p.count), arg: t, p: fresh() };
  return { type: "pending", p: next };
}

export interface WhichItem { k: string; n: number; leaf: string | null; group: string | null }
export interface Which { title: string; items: WhichItem[] }

/** What the which-key popup lists after the pending keys. */
export function whichKey(p: Pending, zone: Zone, defs: Def[] = DEFS): Which | null {
  const cs = candidates(p, zone, defs);
  if (!p.keys.length || !cs.length) return null;
  const n = p.keys.length;
  const map = new Map<string, WhichItem>();
  const pre = p.keys.join(" ");
  for (const d of cs) {
    if (d.t.length <= n) continue;
    const nx = d.t[n]!;
    const e = map.get(nx) ?? { k: nx, n: 0, leaf: null, group: GROUP_NAMES[pre + " " + nx] ?? null };
    e.n++;
    if (d.t.length === n + 1) e.leaf = d.desc;
    map.set(nx, e);
  }
  const title = (p.count !== "" ? p.count + " · " : "") + (GROUP_NAMES[pre] ?? "keys") + " · " + p.keys.map(disp).join(" ");
  return { title, items: [...map.values()].sort((a, b) => a.k.localeCompare(b.k)) };
}

/** The key map for the help overlay, grouped, with the zones each key works in. */
export function helpGroups(defs: Def[] = DEFS): Record<string, { keys: string; desc: string; z: string }[]> {
  const g: Record<string, { keys: string; desc: string; z: string }[]> = {};
  for (const d of defs) {
    if (d.hide) continue;
    (g[d.group] ??= []).push({ keys: d.t.map(disp).join(" "), desc: d.desc, z: d.z.length === ALLZ.length ? "all" : d.z.join(",") });
  }
  return g;
}
