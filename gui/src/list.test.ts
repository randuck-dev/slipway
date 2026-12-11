import { describe, expect, test } from "bun:test";
import { buildList, locate, nextIndex, ovRows, relNumber, rowText, sortVMs, type ListOpts } from "./list";
import type { Session, Snapshot, Worktree } from "./protocol";

const NOW = 1_000_000;
const session = (id: string, title: string, state: Session["state"], since = NOW - 100, extra: Partial<Session> = {}): Session => ({
  id, harness: "claude", state, title, since, cwd: "/w/" + id, pane: "%1", background: false, repo: "app", worktrees: [], expanded: false,
  detail: "", last_prompt: "", branch: null, ...extra,
});
const wt = (name: string, extra: Partial<Worktree> = {}): Worktree => ({
  path: "/w/" + name, name, branch: name, how: "own", changes: true, pr: null, notes: 0, last_chat: null, last_harness: null, ...extra,
});
function snapshot(): Snapshot {
  const s1 = session("s1", "Fix login-aabbcc", "input", NOW - 50, { worktrees: [wt("app.login"), wt("other", { how: "edited" })] });
  return {
    generated: NOW, default_harness: "claude", installed: ["claude"],
    sections: [{ name: "Focus", folded: false, sessions: [session("s3", "Docs", "done")] }],
    repos: [{
      name: "app", root: "/r/app", folded: false,
      sessions: [s1, session("s2", "Refactor", "working"), session("s4", "Old", "done", NOW - 200000)],
      untracked: [session("u1", "", "untracked")], idle: [wt("app.old", { last_chat: NOW - 5000, last_harness: "claude" })],
    }],
    all_sessions: null, all_sessions_folded: true, messages: [],
  };
}
const opts = (o: Partial<ListOpts> = {}): ListOpts => ({ group: "attention", sort: "default", gfold: {}, now: NOW, ...o });
const keys = (rows: { k: string }[]) => rows.map((r) => r.k);

describe("attention grouping", () => {
  test("sections first, then needs you / working / your turn / parked, untracked, idle (folded), all", () => {
    const { rows } = buildList(snapshot(), opts());
    expect(keys(rows)).toEqual([
      "section:Focus", "session:s3", "g:need", "session:s1", "g:work", "session:s2", "g:park", "session:s4", "g:untracked", "session:u1", "g:idle", "all",
    ]);
  });
  test("a session done for over a day is parked, not your turn", () => {
    const { rows } = buildList(snapshot(), opts());
    expect(rows.find((r) => r.k === "g:turn")).toBeUndefined();
    const park = rows.find((r) => r.k === "g:park");
    expect(park && park.t === "group" && park.g.label).toBe("Parked > 1 day");
  });
  test("idle worktrees are folded until opened", () => {
    const open = buildList(snapshot(), opts({ gfold: { "g:idle": false } })).rows;
    expect(keys(open)).toContain("idle:/w/app.old");
    expect(keys(buildList(snapshot(), opts()).rows)).not.toContain("idle:/w/app.old");
  });
  test("a folded group hides its sessions", () => {
    const { rows } = buildList(snapshot(), opts({ gfold: { "g:need": true } }));
    expect(keys(rows)).not.toContain("session:s1");
    expect(keys(rows)).toContain("g:need");
  });
  test("server folds (sections) and optimistic overrides", () => {
    const s = snapshot();
    s.sections[0]!.folded = true;
    expect(keys(buildList(s, opts()).rows)).not.toContain("session:s3");
    expect(keys(buildList(s, opts({ foldOver: { "section:Focus": false } })).rows)).toContain("session:s3");
  });
});

describe("session worktrees (T-9)", () => {
  test("collapsed until opened; then the touched ones show", () => {
    expect(keys(buildList(snapshot(), opts()).rows)).not.toContain("wt:s1:/w/other");
    const s = snapshot();
    s.repos[0]!.sessions[0]!.expanded = true;
    expect(keys(buildList(s, opts()).rows)).toContain("wt:s1:/w/other");
    expect(keys(buildList(snapshot(), opts({ foldOver: { "session:s1": false } })).rows)).toContain("wt:s1:/w/other");
  });
  test("the own worktree is made up when the server lists none; branch comes from the session", () => {
    const s = snapshot();
    s.repos[0]!.sessions[1]!.branch = "feature/x";
    const vm = buildList(s, opts()).vms.find((v) => v.id === "s2")!;
    expect(vm.own.path).toBe("/w/s2");
    expect(vm.branch).toBe("feature/x");
    expect(vm.own.changes).toBe(false);
    expect(vm.touched).toEqual([]);
    const s1 = buildList(s, opts()).vms.find((v) => v.id === "s1")!;
    expect(s1.own.name).toBe("app.login");
    expect(s1.touched.map((w) => w.name)).toEqual(["other"]);
    expect(s1.name).toBe("Fix login");
  });
});

describe("repo grouping", () => {
  test("repo, its sessions, untracked panes and idle worktrees", () => {
    const { rows } = buildList(snapshot(), opts({ group: "repo" }));
    expect(keys(rows)).toEqual([
      "section:Focus", "session:s3", "repo:/r/app", "session:s1", "session:s2", "session:s4", "untracked:u1", "idle:/w/app.old", "all",
    ]);
  });
  test("a folded repo hides everything under it", () => {
    const s = snapshot();
    s.repos[0]!.folded = true;
    expect(keys(buildList(s, opts({ group: "repo" })).rows)).toEqual(["section:Focus", "session:s3", "repo:/r/app", "all"]);
  });
});

describe("history", () => {
  test("All sessions shows repos, worktrees and conversations when open", () => {
    const s = snapshot();
    s.all_sessions_folded = false;
    s.all_sessions = [{ name: "app", root: "/r/app", live: true, folded: false, worktrees: [
      { path: "/r/app", name: "app", live: true, folded: false, older: 2, conversations: [{ harness: "claude", id: "c1", title: "Old chat", modified: 1, live: null }] },
    ] }];
    expect(keys(buildList(s, opts()).rows).slice(-5)).toEqual(["all", "all:/r/app", "all:/r/app:/r/app", "conv:claude:c1", "older:/r/app"]);
  });
});

describe("sorting and cursor", () => {
  test("default: needs you first, then the newest state change", () => {
    const vms = buildList(snapshot(), opts()).vms.filter((v) => v.repo === "app" && v.s.state !== "untracked" && v.id !== "s3");
    expect(sortVMs(vms, "default").map((v) => v.id)).toEqual(["s1", "s2", "s4"]);
    expect(sortVMs(vms, "name").map((v) => v.name)).toEqual(["Fix login", "Old", "Refactor"]);
    expect(sortVMs(vms, "time")[0]!.id).toBe("s1");
  });
  test("cursor stays on its row by key, else its header, else the index", () => {
    const before = buildList(snapshot(), opts()).rows;
    const i = before.findIndex((r) => r.k === "session:s2");
    const s = snapshot();
    s.repos[0]!.sessions = s.repos[0]!.sessions.filter((x) => x.id !== "s1");
    const after = buildList(s, opts()).rows;
    expect(after[locate(after, "session:s2", "g:work", i)]!.k).toBe("session:s2");
    s.repos[0]!.sessions = s.repos[0]!.sessions.filter((x) => x.id !== "s2");
    const after2 = buildList(s, opts()).rows;
    expect(after2[locate(after2, "session:s2", "g:park", i)]!.k).toBe("g:park");
    expect(locate([], null, null, 3)).toBe(0);
  });
  test("relative numbers: the cursor row shows its own number", () => {
    expect([0, 1, 2, 3, 4].map((i) => relNumber(i, 2))).toEqual([2, 1, 3, 1, 2]);
  });
  test("next index wraps and can find nothing", () => {
    expect(nextIndex(5, 3, 1, (i) => i === 1)).toBe(1);
    expect(nextIndex(5, 3, -1, (i) => i === 4)).toBe(4);
    expect(nextIndex(5, 3, 1, () => false)).toBeNull();
  });
  test("search text covers name, branch, harness and state", () => {
    const { rows } = buildList(snapshot(), opts());
    expect(rowText(rows.find((r) => r.k === "session:s1")!)).toContain("needs you");
  });
});

describe("overview", () => {
  const data = () => buildList(snapshot(), opts());
  test("sessions and idle worktrees, needs you first", () => {
    const r = ovRows(data(), NOW, "all", ["state", 1]);
    expect(r[0]!.name).toBe("Fix login");
    expect(r.map((x) => x.state)).toContain("idle");
    expect(r.length).toBe(6);
  });
  test("filters", () => {
    expect(ovRows(data(), NOW, "idle", ["state", 1]).map((x) => x.name)).toEqual(["app.old"]);
    expect(ovRows(data(), NOW, "done", ["state", 1]).map((x) => x.name).sort()).toEqual(["Docs", "Old"]);
    expect(ovRows(data(), NOW, "input", ["state", 1]).length).toBe(1);
    expect(ovRows(data(), NOW, "changes", ["state", 1]).every((x) => x.ch === 1)).toBe(true);
  });
  test("sort by name, descending", () => {
    const r = ovRows(data(), NOW, "all", ["name", -1]);
    expect(r[0]!.name >= r[1]!.name).toBe(true);
  });
});
