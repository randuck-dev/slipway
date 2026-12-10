// Rows of the tree, built from a snapshot (spec T-1 … T-3, T-7). A port of
// src/tui/rows.rs: same order, same keys, same filter.
import type { Conversation, HistoryWorktree, Session, Snapshot, Worktree } from "./protocol";

export type Kind =
  | { type: "section"; name: string; folded: boolean; count: number }
  | { type: "repo"; name: string; folded: boolean; count: number }
  | { type: "session"; session: Session }
  | { type: "untracked"; session: Session }
  /** Under a session (owner = its id) or idle (owner null). */
  | { type: "worktree"; wt: Worktree; owner: string | null }
  | { type: "all"; folded: boolean }
  | { type: "all_repo"; name: string; live: boolean; folded: boolean }
  | { type: "all_worktree"; wt: HistoryWorktree; folded: boolean }
  | { type: "conversation"; conv: Conversation; cwd: string }
  | { type: "older"; count: number };

export interface Row {
  /** Stable across refreshes; for folding rows also the key of the fold call. */
  key: string;
  /** Key of the row this one hangs under. */
  parent: string | null;
  depth: number;
  kind: Kind;
  /** Repo argument for new worktrees: its root, else its name. */
  repo: string | null;
}

export function rowFold(r: Row): { key: string; folded: boolean } | null {
  switch (r.kind.type) {
    case "section":
    case "repo":
    case "all":
    case "all_repo":
    case "all_worktree":
      return { key: r.key, folded: r.kind.folded };
    case "session":
      // A session folds its worktrees (T-9), when it has any.
      return r.kind.session.worktrees.length ? { key: r.key, folded: !r.kind.session.expanded } : null;
    default:
      return null;
  }
}

export function rowWorktreePath(r: Row): string | null {
  if (r.kind.type === "worktree") return r.kind.wt.path;
  if (r.kind.type === "all_worktree") return r.kind.wt.path;
  return null;
}

function repoArg(snap: Snapshot, name: string): string {
  return snap.repos.find((r) => r.name === name)?.root ?? name;
}

export function buildRows(snap: Snapshot, filterText: string): Row[] {
  const filter = filterText.trim().toLowerCase();
  const filtering = filter !== "";
  const hit = (t: string) => t.toLowerCase().includes(filter);
  const rows: Row[] = [];
  const push = (key: string, parent: string | null, depth: number, kind: Kind, repo: string | null) =>
    rows.push({ key, parent, depth, kind, repo });

  const sessionHit = (s: Session) =>
    hit(s.title) ||
    hit(s.harness) ||
    (s.repo != null && hit(s.repo)) ||
    s.worktrees.some((w) => hit(w.name) || (w.branch != null && hit(w.branch)));
  const visible = (ss: Session[], groupHit: boolean) =>
    ss.filter((s) => !filtering || groupHit || sessionHit(s));

  const session = (s: Session, parent: string, depth: number, repo: string | null) => {
    const key = `session:${s.id}`;
    push(key, parent, depth, { type: "session", session: s }, repo);
    // Worktrees only when opened (T-9), or when the filter is looking for one.
    const filtered = filtering && s.worktrees.some((w) => hit(w.name));
    if (!s.expanded && !filtered) return;
    for (const wt of s.worktrees) {
      push(`wt:${s.id}:${wt.path}`, key, depth + 1, { type: "worktree", wt, owner: s.id }, repo);
    }
  };

  for (const sec of snap.sections) {
    const groupHit = filtering && hit(sec.name);
    const vis = visible(sec.sessions, groupHit);
    if (filtering && !groupHit && vis.length === 0) continue;
    const key = `section:${sec.name}`;
    push(key, null, 0, { type: "section", name: sec.name, folded: sec.folded, count: sec.sessions.length }, null);
    if (sec.folded && !filtering) continue;
    for (const s of vis) session(s, key, 1, s.repo != null ? repoArg(snap, s.repo) : null);
  }

  for (const repo of snap.repos) {
    const arg = repo.root ?? repo.name;
    const groupHit = filtering && hit(repo.name);
    const sessions = visible(repo.sessions, groupHit);
    const untracked = visible(repo.untracked, groupHit);
    const idle = repo.idle.filter((w) => !filtering || groupHit || hit(w.name));
    if (filtering && !groupHit && !sessions.length && !untracked.length && !idle.length) continue;
    const key = `repo:${arg}`;
    const count = repo.sessions.length + repo.untracked.length + repo.idle.length;
    push(key, null, 0, { type: "repo", name: repo.name, folded: repo.folded, count }, arg);
    if (repo.folded && !filtering) continue;
    for (const s of sessions) session(s, key, 1, arg);
    for (const s of untracked) push(`untracked:${s.id}`, key, 1, { type: "untracked", session: s }, arg);
    for (const w of idle) push(`idle:${w.path}`, key, 1, { type: "worktree", wt: w, owner: null }, arg);
  }

  push("all", null, 0, { type: "all", folded: snap.all_sessions_folded }, null);
  if (snap.all_sessions && !(snap.all_sessions_folded && !filtering)) {
    for (const repo of snap.all_sessions) {
      const rhit = filtering && hit(repo.name);
      const wts = repo.worktrees.filter(
        (w) => !filtering || rhit || hit(w.name) || w.conversations.some((c) => hit(c.title)),
      );
      if (filtering && !rhit && wts.length === 0) continue;
      const key = `all:${repo.root}`;
      push(key, "all", 1, { type: "all_repo", name: repo.name, live: repo.live, folded: repo.folded }, repo.root);
      if (repo.folded && !filtering) continue;
      for (const w of wts) {
        const wkey = `all:${repo.root}:${w.path}`;
        const whit = filtering && hit(w.name);
        push(wkey, key, 2, { type: "all_worktree", wt: w, folded: w.folded }, repo.root);
        if (w.folded && !filtering) continue;
        for (const c of w.conversations) {
          if (filtering && !rhit && !whit && !hit(c.title)) continue;
          push(`conv:${c.harness}:${c.id}`, wkey, 3, { type: "conversation", conv: c, cwd: w.path }, repo.root);
        }
        if (w.older > 0 && !filtering) {
          push(`older:${w.path}`, wkey, 3, { type: "older", count: w.older }, null);
        }
      }
    }
  }
  return rows;
}

/** Where the cursor goes after the rows changed (T-7): same key, else its parent, else the same index. */
export function locate(
  rows: Row[],
  anchor: { key: string; parent: string | null } | null,
  oldIndex: number,
): number {
  if (anchor) {
    const i = rows.findIndex((r) => r.key === anchor.key);
    if (i >= 0) return i;
    if (anchor.parent != null) {
      const p = rows.findIndex((r) => r.key === anchor.parent);
      if (p >= 0) return p;
    }
  }
  return Math.max(0, Math.min(oldIndex, rows.length - 1));
}

/** Seconds as the time in state (T-2): s, m or h. */
export function fmtDur(secs: number): string {
  const s = Math.max(0, Math.floor(secs));
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  return `${Math.floor(s / 3600)}h`;
}

/** Owner id of notes on an idle worktree (R-5): "wt-" and the FNV-1a 64 hash of its path, as src/notes.rs. */
export function idleId(path: string): string {
  let h = 0xcbf29ce484222325n;
  for (const b of new TextEncoder().encode(path)) {
    h ^= BigInt(b);
    h = (h * 0x100000001b3n) & 0xffffffffffffffffn;
  }
  return `wt-${h.toString(16).padStart(16, "0")}`;
}

export function notesOwner(owner: string | null, path: string): string {
  return owner ?? idleId(path);
}

/** A session anywhere in the snapshot, by id. */
export function findSession(snap: Snapshot, id: string): Session | null {
  for (const s of snap.sections) for (const x of s.sessions) if (x.id === id) return x;
  for (const r of snap.repos) for (const x of [...r.sessions, ...r.untracked]) if (x.id === id) return x;
  return null;
}
