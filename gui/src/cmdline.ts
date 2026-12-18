// The : command line: commands with aliases, completion, history and the editing keys. No DOM.
export interface Cand { v: string; d?: string }

/** What completion needs to know about the world. */
export interface CmdCtx {
  sections: string[];
  sessions: { name: string; word: string }[];
  repos: string[];
  harnesses: string[];
  themes: { name: string; note: string }[];
}

export interface CmdMeta {
  name: string;
  d: string;
  /** Candidates for argument number `i` (0-based) given the arguments before it. */
  args?: (ctx: CmdCtx, i: number, before: string[]) => Cand[];
}

export const SORTS = ["state", "time", "name", "branch", "repo", "pr", "changes", "notes"];
export const FILTERS = ["all", "input", "done", "working", "idle", "changes", "pr", "ci-failing", "landed"];

export const CMDS: CmdMeta[] = [
  { name: "new", d: "new worktree + session: :new <branch> [repo] [harness]", args: (c, i) => (i === 0 ? [{ v: "<branch>" }] : i === 1 ? c.repos.map((v) => ({ v })) : i === 2 ? c.harnesses.map((v) => ({ v })) : []) },
  { name: "review", d: "review the worktree under the cursor" },
  { name: "clean", d: "clean up the worktree under the cursor; :clean landed lists every landed one", args: (_c, i) => (i === 0 ? [{ v: "landed", d: "all worktrees whose work has landed" }] : []) },
  { name: "send", d: "send review notes to the session" },
  { name: "pr", d: "open the pull request" },
  { name: "copynotes", d: "copy the worktree's notes" },
  { name: "start", d: "continue or start a session in the worktree", args: (c, i) => (i === 0 ? [{ v: "new", d: "a new conversation" }, ...c.harnesses.map((v) => ({ v }))] : []) },
  { name: "side", d: "side by side in tmux (nvim diffview)" },
  { name: "section", d: "move session to a section (- removes)", args: (c, i) => (i === 0 ? [...c.sections.map((v) => ({ v })), { v: "-", d: "remove from section" }, { v: "<name>" }] : []) },
  { name: "section-rename", d: "rename a section: :section-rename <from> <to>", args: (c, i) => (i === 0 ? c.sections.map((v) => ({ v })) : []) },
  { name: "section-delete", d: "delete a section", args: (c, i) => (i === 0 ? c.sections.map((v) => ({ v })) : []) },
  { name: "sort", d: "sort sessions / overview", args: (_c, i) => (i === 0 ? SORTS.map((v) => ({ v })) : []) },
  { name: "filter", d: "overview filter", args: (_c, i) => (i === 0 ? FILTERS.map((v) => ({ v })) : []) },
  { name: "group", d: "group the list by attention or repo", args: (_c, i) => (i === 0 ? [{ v: "attention" }, { v: "repo" }] : []) },
  { name: "colorscheme", d: "switch palette (auto follows the system)", args: (c, i) => (i === 0 ? [{ v: "auto", d: "follow the system appearance" }, ...c.themes.map((t) => ({ v: t.name, d: t.note }))] : []) },
  { name: "split", d: "horizontal split (optionally with another session)", args: (c, i) => (i === 0 ? c.sessions.map((s) => ({ v: s.name, d: s.word })) : []) },
  { name: "vsplit", d: "vertical split (optionally with another session)", args: (c, i) => (i === 0 ? c.sessions.map((s) => ({ v: s.name, d: s.word })) : []) }, { name: "only", d: "close other panes" },
  { name: "close", d: "close the tab (alias :q)" },
  { name: "quit", d: "quit" },
  { name: "go", d: "jump to a session by name", args: (c, i) => (i === 0 ? c.sessions.map((s) => ({ v: s.name, d: s.word })) : []) },
  { name: "mark", d: "pin the session to a letter", args: (_c, i) => (i === 0 ? "abcdefghij".split("").map((v) => ({ v })) : []) },
  { name: "overview", d: "toggle the overview table" },
  { name: "fit", d: "fit the pane to the window (on) or scale the font (off)", args: (_c, i) => (i === 0 ? [{ v: "on" }, { v: "off" }] : []) },
  { name: "refresh", d: "refresh now" },
  { name: "connect", d: "connection settings (remote host, slipway binary)" },
  { name: "all", d: "open the All sessions (history)" },
  { name: "help", d: "key map" },
];

export const ALIAS: Record<string, string> = {
  q: "close", "q!": "close", qa: "quit", colo: "colorscheme", sp: "split", vs: "vsplit", ov: "overview", b: "go", h: "help", rev: "review",
  on: "only", e: "refresh", settings: "connect",
};

/** A command by exact name, alias or unique prefix. */
export function resolveCmd(n: string): CmdMeta | null {
  const name = ALIAS[n] ?? n;
  const ex = CMDS.find((c) => c.name === name);
  if (ex) return ex;
  const p = CMDS.filter((c) => c.name.startsWith(name));
  return name && p.length === 1 ? p[0]! : null;
}

export interface Parsed { cmd: CmdMeta | null; word: string; args: string[] }
export function parseLine(line: string): Parsed {
  const parts = line.trim().split(/\s+/).filter(Boolean);
  const word = parts[0] ?? "";
  return { cmd: word ? resolveCmd(word) : null, word, args: parts.slice(1) };
}

export function completions(text: string, ctx: CmdCtx): Cand[] {
  const parts = text.split(" ");
  const last = parts[parts.length - 1]!;
  if (parts.length === 1) return CMDS.filter((c) => c.name.startsWith(last)).map((c) => ({ v: c.name, d: c.d }));
  const c = resolveCmd(parts[0]!);
  if (!c?.args) return [];
  const before = parts.slice(1, -1);
  return c.args(ctx, parts.length - 2, before).filter((a) => a.v.toLowerCase().startsWith(last.toLowerCase()) || a.v.startsWith("<"));
}

export type Prefix = ":" | "/" | "note";
export interface CmdState {
  pfx: Prefix;
  text: string;
  /** The text completion started from, while cycling. */
  base: string | null;
  ci: number;
  /** History position, -1 = none. */
  h: number;
}
export const startCmdState = (pfx: Prefix, text = ""): CmdState => ({ pfx, text, base: null, ci: -1, h: -1 });

const clamp = (v: number, a: number, b: number) => Math.max(a, Math.min(b, v));

/** One editing key. `exit` when backspace on an empty line leaves the line, as in vim. */
export function editKey(c: CmdState, t: string, ctx: CmdCtx, hist: string[]): { c: CmdState; exit?: boolean } {
  const reset = (text: string): CmdState => ({ ...c, text, base: null, ci: -1 });
  if (t === "BS") return c.text ? { c: reset(c.text.slice(0, -1)) } : { c, exit: true };
  if (t === "C-u") return { c: reset("") };
  if (t === "C-w") return { c: reset(c.text.replace(/\s*\S+\s*$/, "")) };
  if (c.pfx === ":" && (t === "Tab" || t === "C-n" || t === "S-Tab" || t === "C-p")) {
    const base = c.base ?? c.text;
    const cs = completions(base, ctx);
    if (!cs.length) return { c };
    const ci = (c.ci + (t === "Tab" || t === "C-n" ? 1 : -1) + cs.length) % cs.length;
    const w = base.split(" ");
    w[w.length - 1] = cs[ci]!.v;
    return { c: { ...c, base, ci, text: w.join(" ") } };
  }
  if (c.pfx === ":" && (t === "Up" || t === "Down")) {
    const h = clamp(c.h + (t === "Up" ? 1 : -1), -1, hist.length - 1);
    return { c: { ...c, h, text: h < 0 ? "" : hist[h]!, base: null, ci: -1 } };
  }
  if (t === "Space") return { c: reset(c.text + " ") };
  if (t.length === 1) return { c: reset(c.text + t) };
  return { c };
}
