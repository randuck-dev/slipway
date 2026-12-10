import { describe, expect, test } from "bun:test";
import { actionsFor } from "./actions";
import type { Session, Snapshot, Worktree } from "./protocol";
import { buildRows, fmtDur, idleId, locate } from "./rows";

const session = (id: string, title: string, state: Session["state"]): Session => ({
  id, harness: "claude", state, title, since: 100, cwd: "/w", pane: "%1", background: false, repo: "app", worktrees: [], expanded: true,
});
const wt = (name: string): Worktree => ({
  path: `/w/${name}`, name, branch: name, how: "own", changes: true, pr: null, notes: 0, last_chat: null, last_harness: null,
});
function snapshot(): Snapshot {
  const s1 = session("s1", "Fix login", "input");
  s1.worktrees = [wt("app.login")];
  return {
    generated: 0, default_harness: "claude", installed: ["claude"],
    sections: [{ name: "Focus", folded: false, sessions: [session("s3", "Docs", "done")] }],
    repos: [{ name: "app", root: "/r/app", folded: false, sessions: [s1, session("s2", "Refactor", "working")], untracked: [session("u1", "", "untracked")], idle: [wt("app.old")] }],
    all_sessions: null, all_sessions_folded: true, messages: [],
  };
}
const keys = (rows: { key: string }[]) => rows.map((r) => r.key);

describe("rows", () => {
  test("order is sections, repos, all", () => {
    const rows = buildRows(snapshot(), "");
    expect(keys(rows)).toEqual([
      "section:Focus", "session:s3", "repo:/r/app", "session:s1", "wt:s1:/w/app.login",
      "session:s2", "untracked:u1", "idle:/w/app.old", "all",
    ]);
    expect(rows[3]!.parent).toBe("repo:/r/app");
    expect(rows[1]!.repo).toBe("/r/app");
  });
  test("folded groups hide children", () => {
    const s = snapshot();
    s.sections[0]!.folded = true;
    s.repos[0]!.folded = true;
    expect(keys(buildRows(s, ""))).toEqual(["section:Focus", "repo:/r/app", "all"]);
  });
  test("filter is case-insensitive and keeps headers", () => {
    expect(keys(buildRows(snapshot(), "REFAC"))).toEqual(["repo:/r/app", "session:s2", "all"]);
    expect(keys(buildRows(snapshot(), "old"))).toEqual(["repo:/r/app", "idle:/w/app.old", "all"]);
  });
  test("all sessions show history when open", () => {
    const s = snapshot();
    s.all_sessions_folded = false;
    s.all_sessions = [{ name: "app", root: "/r/app", live: true, folded: false, worktrees: [
      { path: "/r/app", name: "app", live: true, folded: false, older: 2, conversations: [{ harness: "claude", id: "c1", title: "Old chat", modified: 1, live: null }] },
    ] }];
    expect(keys(buildRows(s, "")).slice(-4)).toEqual(["all:/r/app", "all:/r/app:/r/app", "conv:claude:c1", "older:/r/app"]);
  });
  test("cursor stays on its row by key, else its header, else the index", () => {
    const before = buildRows(snapshot(), "");
    const anchor = { key: before[5]!.key, parent: before[5]!.parent };
    const s = snapshot();
    s.sections[0]!.sessions = [];
    const after = buildRows(s, "");
    expect(after[locate(after, anchor, 5)]!.key).toBe("session:s2");
    const s2 = snapshot();
    s2.repos[0]!.sessions = s2.repos[0]!.sessions.filter((x) => x.id !== "s2");
    const after2 = buildRows(s2, "");
    expect(after2[locate(after2, anchor, 5)]!.key).toBe("repo:/r/app");
    expect(locate(after2, null, 99)).toBe(after2.length - 1);
    expect(locate([], null, 3)).toBe(0);
  });
  test("durations use one unit", () => {
    expect([fmtDur(5), fmtDur(125), fmtDur(7300), fmtDur(-4)]).toEqual(["5s", "2m", "2h", "0s"]);
  });
  test("idle id is FNV-1a of the path (as notes::idle_id)", () => {
    expect(idleId("")).toBe("wt-cbf29ce484222325");
    expect(idleId("a")).toBe("wt-af63dc4c8601ec8c");
  });
  test("actions follow the row", () => {
    const rows = buildRows(snapshot(), "");
    const ids = (i: number) => actionsFor(rows[i]).map((a) => a.id);
    expect(ids(1)).toContain("send_notes");
    expect(ids(7)).toContain("start");
    expect(ids(4)).not.toContain("start");
  });
});
