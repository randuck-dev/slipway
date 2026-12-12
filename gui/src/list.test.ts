import { describe, expect, test } from "bun:test";
import { buildList, countLanes, isLandedRow, laneOf, locate, nextIndex, nextPrTarget, ovRows, prTargets, relNumber, rowText, sortVMs, splitCandidates, type ListOpts } from "./list";
import { seenKey } from "./seen";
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

const pr = (kind: string, ci = "passing", number = 1) => ({ number, url: "u", kind, ci });
/** One repo with a session for each situation of the attention lanes. */
function laneSnapshot(): Snapshot {
  const own = (n: string, p: ReturnType<typeof pr> | null) => [wt("app." + n, { pr: p })];
  return {
    generated: NOW, default_harness: "claude", installed: ["claude"], sections: [],
    repos: [{
      name: "app", root: "/r/app", folded: false, untracked: [], idle: [wt("idle.landed", { pr: pr("merged", "passing", 9), landed: true }), wt("idle.plain")],
      sessions: [
        session("in", "Asks", "input"),
        session("fail", "Failing CI", "done", NOW - 10, { worktrees: own("fail", pr("in_review", "failing", 11)) }),
        session("chg", "Changes asked", "working", NOW - 10, { worktrees: own("chg", pr("changes_requested", "passing", 12)) }),
        session("new", "Just finished", "done", NOW - 20),
        session("looked", "Looked at", "done", NOW - 30),
        session("work", "Busy", "working"),
        session("ok", "Green", "done", NOW - 40, { worktrees: own("ok", pr("approved", "passing", 13)) }),
        session("merged", "Merged one", "done", NOW - 50, { worktrees: [wt("app.merged", { pr: pr("merged", "passing", 14), landed: true })] }),
        session("old", "Old", "done", NOW - 200000),
      ],
    }],
    all_sessions: null, all_sessions_folded: true, messages: [],
  };
}
const seenOpts = () => opts({ seen: new Set([seenKey({ id: "looked", since: NOW - 30 })]) });

describe("attention lanes with PR facts", () => {
  test("needs you, PR needs you, your turn, working, ready, done, parked", () => {
    const { rows } = buildList(laneSnapshot(), seenOpts());
    const g = rows.filter((r) => r.t === "group").map((r) => r.k);
    expect(g).toEqual(["g:need", "g:prneed", "g:turn", "g:work", "g:ready", "g:done", "g:park", "g:idle", "all"]);
    const under = (grp: string) => rows.filter((r) => r.t === "session" && r.parent === grp).map((r) => r.k.slice(8));
    expect(under("g:need")).toEqual(["in"]);
    expect(under("g:prneed")).toEqual(["fail"]);
    expect(under("g:turn")).toEqual(["new"]);
    expect(under("g:work").sort()).toEqual(["chg", "work"]); // a working session stays working, even with changes requested
    expect(under("g:ready").sort()).toEqual(["merged", "ok"]);
    expect(under("g:done")).toEqual(["looked"]);
    expect(under("g:park")).toEqual(["old"]);
  });
  test("a session that finished again is your turn again (seen is keyed by its time in state)", () => {
    const s = laneSnapshot();
    s.repos[0]!.sessions.find((x) => x.id === "looked")!.since = NOW - 5;
    const vm = buildList(s, seenOpts()).vms.find((v) => v.id === "looked")!;
    expect(vm.lane).toBe("turn");
  });
  test("lane of a session: input wins over its PR", () => {
    expect(laneOf({ state: "input" }, "input", pr("changes_requested"))).toBe("need");
    expect(laneOf({ state: "done" }, "done", pr("approved", "pending"))).toBe("turn"); // approved but CI still running: not ready yet
    expect(laneOf({ state: "done" }, "done", pr("approved", "none"))).toBe("ready");
    expect(laneOf({ state: "done" }, "park", pr("merged"), true)).toBe("ready"); // landed work waits for cleanup, even parked
    expect(laneOf({ state: "done" }, "done", pr("merged"))).toBe("turn"); // merged PR but not landed (commits not in it): no cleanup
    expect(laneOf({ state: "done" }, "done", null, true)).toBe("ready"); // merged without a PR counts too
  });
  test("the counts agree with the groups: your turn does not count parked or seen sessions", () => {
    const d = buildList(laneSnapshot(), seenOpts());
    expect(countLanes(d.vms)).toEqual({ input: 1, prneed: 1, turn: 1, working: 2, ready: 2 });
    const groupN = (k: string) => { const g = d.rows.find((r) => r.k === k); return g && g.t === "group" ? g.g.count : 0; };
    expect(groupN("g:turn")).toBe(1);
    expect(groupN("g:prneed")).toBe(1);
  });
  test("with nothing seen, finished sessions are all your turn (the old behaviour)", () => {
    const d = buildList(laneSnapshot(), opts());
    expect(d.vms.find((v) => v.id === "looked")!.lane).toBe("turn");
    expect(d.vms.find((v) => v.id === "looked")!.kind).toBe("done");
  });
  test("seen sessions show as done", () => {
    expect(buildList(laneSnapshot(), seenOpts()).vms.find((v) => v.id === "looked")!.kind).toBe("seen");
  });
});

describe("]p and ]l targets", () => {
  const rows = () => buildList(laneSnapshot(), seenOpts()).rows;
  const keyAt = (i: number | null) => (i === null ? null : rows()[i]!.k);
  test("PRs with CI failing or changes requested first, then approved and green; list order inside", () => {
    const r = rows();
    expect(prTargets(r).map((i) => r[i]!.k)).toEqual(["session:fail", "session:chg", "session:ok"]);
  });
  test("]p cycles that order and wraps; [p goes back", () => {
    const r = rows();
    const at = (k: string) => r.findIndex((x) => x.k === k);
    expect(keyAt(nextPrTarget(r, at("session:fail"), 1))).toBe("session:chg");
    expect(keyAt(nextPrTarget(r, at("session:ok"), 1))).toBe("session:fail");
    expect(keyAt(nextPrTarget(r, at("session:fail"), -1))).toBe("session:ok");
    expect(keyAt(nextPrTarget(r, at("session:in"), 1))).toBe("session:fail"); // from anywhere: the first one
    expect(keyAt(nextPrTarget(r, at("session:in"), -1))).toBe("session:ok");
  });
  test("no PR needs action: nothing to jump to", () => {
    const { rows: r } = buildList(snapshot(), opts());
    expect(nextPrTarget(r, 0, 1)).toBeNull();
  });
  test("landed rows: sessions and idle worktrees the server says have landed", () => {
    const r = rows().filter(isLandedRow).map((x) => x.k);
    expect(r).toEqual(["session:merged"]);
    const open = buildList(laneSnapshot(), { ...seenOpts(), gfold: { "g:idle": false } }).rows.filter(isLandedRow).map((x) => x.k);
    expect(open).toEqual(["session:merged", "idle:/w/idle.landed"]);
  });
});

describe("second pane candidates", () => {
  test("the alternate session first, then open tabs, then the rest; only sessions with a pane", () => {
    const s = laneSnapshot();
    s.repos[0]!.sessions.find((x) => x.id === "work")!.pane = null;
    const vms = buildList(s, opts()).vms;
    const ids = splitCandidates(vms, "in", ["new"], "ok").map((v) => v.id);
    expect(ids.slice(0, 2)).toEqual(["ok", "new"]);
    expect(ids).not.toContain("in");
    expect(ids).not.toContain("work");
  });
});

describe("overview: sort and filter by PR, changes, notes", () => {
  const data = () => buildList(laneSnapshot(), seenOpts());
  test("filters: has a PR, CI failing, landed", () => {
    expect(ovRows(data(), NOW, "pr", ["name", 1]).map((x) => x.name)).toEqual(["Changes asked", "Failing CI", "Green", "Merged one", "idle.landed"]);
    expect(ovRows(data(), NOW, "ci-failing", ["name", 1]).map((x) => x.name)).toEqual(["Failing CI"]);
    expect(ovRows(data(), NOW, "landed", ["name", 1]).map((x) => x.name)).toEqual(["Merged one", "idle.landed"]);
  });
  test("the done filter includes seen and parked ones", () => {
    const n = ovRows(data(), NOW, "done", ["state", 1]).map((x) => x.id);
    expect(n).toContain("looked");
    expect(n).toContain("old");
  });
  test("sort by pr puts what needs action first and no PR last", () => {
    const r = ovRows(data(), NOW, "all", ["pr", 1]);
    expect(r[0]!.prk?.number).toBeLessThanOrEqual(12);
    expect(r[r.length - 1]!.prk).toBeNull();
    expect(r.slice(0, 3).every((x) => x.prk)).toBe(true);
  });
  test("sort by changes and notes: most first when descending", () => {
    const s = laneSnapshot();
    s.repos[0]!.sessions[0]!.worktrees = [wt("app.in", { changes: true, notes: 3 })];
    const d = buildList(s, seenOpts());
    expect(ovRows(d, NOW, "all", ["notes", -1])[0]!.name).toBe("Asks");
    expect(ovRows(d, NOW, "all", ["ch", -1])[0]!.name).toBe("Asks");
  });
  test("the search text of a row includes its PR word", () => {
    const { rows } = buildList(laneSnapshot(), seenOpts());
    expect(rowText(rows.find((r) => r.k === "session:ok")!)).toContain("approved");
    expect(rowText(rows.find((r) => r.k === "session:merged")!)).toContain("landed");
  });
});
