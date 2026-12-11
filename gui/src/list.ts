// The session list of the GUI (G-2, G-6): groups, rows, sorting, the overview table. Pure: a snapshot in, rows out.
import { baseName, cleanTitle, kindOf, KIND_WORD, STALE, type Kind } from "./format";
import type { Conversation, HistoryWorktree, Session, Snapshot, Worktree } from "./protocol";

export interface SessionVM {
  s: Session;
  id: string;
  name: string;
  branch: string;
  repo: string | null;
  /** The repo argument for new worktrees: its root, else its name. */
  repoArg: string | null;
  /** The session's own worktree (made up from its cwd when the server lists none). */
  own: Worktree;
  touched: Worktree[];
  section: string | null;
  kind: Kind;
  open: boolean;
}

export type GroupKind = "section" | "need" | "work" | "turn" | "park" | "repo" | "idle" | "untracked" | "all";
export interface Group {
  key: string;
  label: string;
  kind: GroupKind;
  attn: boolean;
  count: number;
  folded: boolean;
  /** Folds on the server (sections, repos, all); the other groups fold in the GUI. */
  server: boolean;
  repoArg: string | null;
}

export type LRow =
  | { k: string; t: "group"; parent: null; g: Group }
  | { k: string; t: "session"; parent: string; vm: SessionVM }
  | { k: string; t: "wt"; parent: string; vm: SessionVM; w: Worktree }
  | { k: string; t: "idle"; parent: string; w: Worktree; repo: string | null }
  | { k: string; t: "hrepo"; parent: string; name: string; root: string; live: boolean; folded: boolean }
  | { k: string; t: "hwt"; parent: string; wt: HistoryWorktree; folded: boolean; root: string }
  | { k: string; t: "conv"; parent: string; conv: Conversation; cwd: string }
  | { k: string; t: "older"; parent: string; count: number };

export type SortMode = "default" | "name" | "branch" | "time";
export interface ListOpts {
  group: "attention" | "repo";
  sort: SortMode;
  /** Folds of the GUI's own groups (attention groups, idle, untracked). */
  gfold: Record<string, boolean>;
  now: number;
  /** Sessions that exist only as a pane for now (just created), shown until the server reports them. */
  extra?: Session[];
  /** Fold changes sent but not yet seen in a snapshot. */
  foldOver?: Record<string, boolean>;
}

const DEFAULT_FOLDED: Partial<Record<GroupKind, boolean>> = { idle: true };

const repoArgOf = (snap: Snapshot, name: string | null): string | null =>
  name == null ? null : (snap.repos.find((r) => r.name === name)?.root ?? name);

function makeVM(snap: Snapshot, s: Session, section: string | null, o: ListOpts): SessionVM {
  const ownW = s.worktrees.find((w) => w.how === "own");
  const branch = s.branch ?? ownW?.branch ?? baseName(s.cwd);
  const own: Worktree = ownW ?? {
    path: s.cwd, name: baseName(s.cwd), branch, how: "own", changes: false, pr: null, notes: 0, last_chat: null, last_harness: null,
  };
  const key = "session:" + s.id;
  return {
    s, id: s.id, name: cleanTitle(s.title) || (s.state === "untracked" ? "(untracked " + s.harness + ")" : "(untitled)"), branch,
    repo: s.repo, repoArg: repoArgOf(snap, s.repo), own, touched: s.worktrees.filter((w) => w.how !== "own"),
    section, kind: kindOf(s, o.now), open: o.foldOver && key in o.foldOver ? !o.foldOver[key]! : !!s.expanded,
  };
}

/** Every session of the snapshot (sections, repos, untracked panes) plus the made-up ones. */
export function allSessions(snap: Snapshot, o: ListOpts): SessionVM[] {
  const out: SessionVM[] = [];
  for (const sec of snap.sections) for (const s of sec.sessions) out.push(makeVM(snap, s, sec.name, o));
  for (const r of snap.repos) {
    for (const s of r.sessions) out.push(makeVM(snap, s, null, o));
    for (const s of r.untracked) out.push(makeVM(snap, s, null, o));
  }
  for (const s of o.extra ?? []) if (!out.some((v) => v.id === s.id)) out.push(makeVM(snap, s, null, o));
  return out;
}

export function sortVMs(items: SessionVM[], mode: SortMode): SessionVM[] {
  const a = items.slice();
  if (mode === "name") a.sort((x, y) => x.name.localeCompare(y.name));
  else if (mode === "branch") a.sort((x, y) => x.branch.localeCompare(y.branch) || x.name.localeCompare(y.name));
  else if (mode === "time") a.sort((x, y) => y.s.since - x.s.since);
  else a.sort((x, y) => Number(y.s.state === "input") - Number(x.s.state === "input") || y.s.since - x.s.since);
  return a;
}

export interface ListData {
  rows: LRow[];
  vms: SessionVM[];
  idle: { w: Worktree; repo: string; repoArg: string | null }[];
}

export function buildList(snap: Snapshot, o: ListOpts): ListData {
  const vms = allSessions(snap, o);
  const rows: LRow[] = [];
  const idle = snap.repos.flatMap((r) => r.idle.map((w) => ({ w, repo: r.name, repoArg: r.root ?? r.name })));
  const fold = (g: Group, key: string, server: boolean, serverFolded: boolean): boolean => {
    if (server) return key in (o.foldOver ?? {}) ? !!o.foldOver![key] : serverFolded;
    return key in o.gfold ? !!o.gfold[key] : !!DEFAULT_FOLDED[g.kind];
  };
  const push = (g: Omit<Group, "folded" | "server"> & { server: boolean; serverFolded?: boolean }, items: () => void) => {
    const key = g.server ? g.key : g.key;
    const folded = fold({ ...g, folded: false } as Group, key, g.server, g.serverFolded ?? false);
    const { serverFolded: _unused, ...rest } = g;
    void _unused;
    rows.push({ k: g.key, t: "group", parent: null, g: { ...rest, folded } });
    if (!folded) items();
  };
  const sess = (vm: SessionVM, parent: string) => {
    const key = "session:" + vm.id;
    rows.push({ k: key, t: "session", parent, vm });
    if (vm.open) for (const w of vm.touched) rows.push({ k: "wt:" + vm.id + ":" + w.path, t: "wt", parent: key, vm, w });
  };

  for (const sec of snap.sections) {
    const items = sortVMs(vms.filter((v) => v.section === sec.name), o.sort);
    push({ key: "section:" + sec.name, label: sec.name, kind: "section", attn: false, count: items.length, server: true, serverFolded: sec.folded, repoArg: null },
      () => items.forEach((v) => sess(v, "section:" + sec.name)));
  }

  const rest = vms.filter((v) => v.section === null && v.s.state !== "untracked");
  const untracked = vms.filter((v) => v.s.state === "untracked");
  if (o.group === "attention") {
    const mk = (key: string, kind: GroupKind, label: string, items: SessionVM[], attn = false) => {
      if (!items.length) return;
      push({ key: "g:" + key, label, kind, attn, count: items.length, server: false, repoArg: null },
        () => sortVMs(items, o.sort).forEach((v) => sess(v, "g:" + key)));
    };
    mk("need", "need", "Needs you", rest.filter((v) => v.s.state === "input"), true);
    mk("work", "work", "Working", rest.filter((v) => v.s.state === "working"));
    mk("turn", "turn", "Your turn", rest.filter((v) => v.s.state === "done" && o.now - v.s.since <= STALE));
    mk("park", "park", "Parked > 1 day", rest.filter((v) => v.s.state === "done" && o.now - v.s.since > STALE));
    mk("untracked", "untracked", "Untracked panes", untracked);
    if (idle.length) {
      push({ key: "g:idle", label: "Idle worktrees", kind: "idle", attn: false, count: idle.length, server: false, repoArg: null },
        () => idle.forEach((i) => rows.push({ k: "idle:" + i.w.path, t: "idle", parent: "g:idle", w: i.w, repo: i.repoArg })));
    }
  } else {
    for (const r of snap.repos) {
      const arg = r.root ?? r.name;
      const mine = rest.filter((v) => v.repo === r.name);
      const un = untracked.filter((v) => r.untracked.some((u) => u.id === v.id));
      const count = mine.length + un.length + r.idle.length;
      push({ key: "repo:" + arg, label: r.name, kind: "repo", attn: false, count, server: true, serverFolded: r.folded, repoArg: arg }, () => {
        sortVMs(mine, o.sort).forEach((v) => sess(v, "repo:" + arg));
        for (const u of un) rows.push({ k: "untracked:" + u.id, t: "session", parent: "repo:" + arg, vm: u });
        for (const w of r.idle) rows.push({ k: "idle:" + w.path, t: "idle", parent: "repo:" + arg, w, repo: arg });
      });
    }
    // Sessions whose repo is not among the snapshot's repos stay reachable.
    const known = new Set(snap.repos.map((r) => r.name));
    const orphans = rest.filter((v) => !v.repo || !known.has(v.repo));
    if (orphans.length) {
      push({ key: "g:other", label: "Other", kind: "repo", attn: false, count: orphans.length, server: false, repoArg: null },
        () => sortVMs(orphans, o.sort).forEach((v) => sess(v, "g:other")));
    }
  }

  const allFolded = "all" in (o.foldOver ?? {}) ? !!o.foldOver!.all : snap.all_sessions_folded;
  rows.push({ k: "all", t: "group", parent: null, g: { key: "all", label: "All sessions", kind: "all", attn: false, count: 0, folded: allFolded, server: true, repoArg: null } });
  if (snap.all_sessions && !allFolded) {
    for (const repo of snap.all_sessions) {
      const key = "all:" + repo.root;
      rows.push({ k: key, t: "hrepo", parent: "all", name: repo.name, root: repo.root, live: repo.live, folded: repo.folded });
      if (repo.folded) continue;
      for (const w of repo.worktrees) {
        const wkey = key + ":" + w.path;
        rows.push({ k: wkey, t: "hwt", parent: key, wt: w, folded: w.folded, root: repo.root });
        if (w.folded) continue;
        for (const c of w.conversations) rows.push({ k: "conv:" + c.harness + ":" + c.id, t: "conv", parent: wkey, conv: c, cwd: w.path });
        if (w.older > 0) rows.push({ k: "older:" + w.path, t: "older", parent: wkey, count: w.older });
      }
    }
  }
  return { rows, vms, idle };
}

/** The text the search looks at for a row. */
export function rowText(r: LRow): string {
  switch (r.t) {
    case "group": return r.g.label;
    case "session": return r.vm.name + " " + r.vm.branch + " " + r.vm.s.harness + " " + KIND_WORD[r.vm.kind];
    case "wt": return r.w.name + " " + (r.w.branch ?? "");
    case "idle": return r.w.name + " " + (r.w.branch ?? "");
    case "hrepo": return r.name;
    case "hwt": return r.wt.name;
    case "conv": return r.conv.title;
    case "older": return "older";
  }
}

/** Where the cursor goes after the rows changed (T-7): same key, else its parent, else the same index. */
export function locate(rows: { k: string; parent: string | null }[], key: string | null, parent: string | null, oldIndex: number): number {
  if (key) {
    const i = rows.findIndex((r) => r.k === key);
    if (i >= 0) return i;
    if (parent != null) {
      const p = rows.findIndex((r) => r.k === parent);
      if (p >= 0) return p;
    }
  }
  return Math.max(0, Math.min(oldIndex, rows.length - 1));
}

/** Relative line number of a row for the gutter: the cursor row shows its absolute number. */
export const relNumber = (i: number, cur: number): number => (i === cur ? i + 1 : Math.abs(i - cur));

/** Next / previous row index with a predicate, wrapping around. */
export function nextIndex(n: number, cur: number, dir: 1 | -1, pred: (i: number) => boolean): number | null {
  for (let step = 1; step <= n; step++) {
    const i = (((cur + dir * step) % n) + n) % n;
    if (pred(i)) return i;
  }
  return null;
}

// ---- the overview table ----

export interface OvRow {
  k: "s" | "i";
  id: string;
  vm?: SessionVM;
  w?: Worktree;
  state: Kind | "idle";
  name: string;
  repo: string;
  branch: string;
  harness: string;
  touched: number;
  ch: number;
  pr: number;
  notes: number;
  since: number;
}
export type OvSortKey = "state" | "name" | "repo" | "branch" | "harness" | "touched" | "ch" | "pr" | "notes" | "since";
export type OvFilter = "all" | "input" | "done" | "working" | "idle" | "changes";
export const OV_FILTERS: OvFilter[] = ["all", "input", "done", "working", "idle", "changes"];
export const OV_SORTS: OvSortKey[] = ["state", "name", "repo", "branch", "since", "touched"];

const OV_ORDER: Record<string, number> = { input: 0, done: 1, park: 2, working: 3, background: 3, idle: 4, untracked: 5 };
const PR_ORDER: Record<string, number> = { changes_requested: 1, in_review: 2, approved: 3, draft: 4, merged: 5, closed: 6 };

export function ovRows(data: ListData, now: number, filter: OvFilter, sort: [OvSortKey, 1 | -1]): OvRow[] {
  const A: OvRow[] = data.vms.map((vm): OvRow => ({
    k: "s", id: vm.id, vm, state: vm.kind, name: vm.name, repo: vm.repo ?? "", branch: vm.branch, harness: vm.s.harness,
    touched: vm.touched.length, ch: vm.own.changes || vm.touched.some((w) => w.changes) ? 1 : 0,
    pr: vm.own.pr ? PR_ORDER[vm.own.pr.kind] ?? 9 : 0, notes: vm.own.notes + vm.touched.reduce((n, w) => n + w.notes, 0), since: now - vm.s.since,
  })).concat(data.idle.map((i): OvRow => ({
    k: "i", id: i.w.path, w: i.w, state: "idle", name: i.w.name, repo: i.repo, branch: i.w.branch ?? "", harness: i.w.last_harness ?? "",
    touched: 0, ch: i.w.changes ? 1 : 0, pr: i.w.pr ? PR_ORDER[i.w.pr.kind] ?? 9 : 0, notes: i.w.notes, since: now - (i.w.last_chat ?? now),
  })));
  const keep = (x: OvRow) => filter === "all" || (filter === "changes" ? !!x.ch : filter === "done" ? x.state === "done" || x.state === "park" : x.state === filter);
  const [key, dir] = sort;
  return A.filter(keep).sort((a, b) => {
    const va = key === "state" ? OV_ORDER[a.state]! : a[key], vb = key === "state" ? OV_ORDER[b.state]! : b[key];
    return (va > vb ? 1 : va < vb ? -1 : a.since - b.since) * dir;
  });
}
