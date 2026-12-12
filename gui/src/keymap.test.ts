import { describe, expect, test } from "bun:test";
import { DEFS, disp, feed, fresh, helpGroups, tokenOf, whichKey, type Pending, type Zone } from "./keymap";

/** Feeds a string of tokens (space separated); returns the last result. */
function run(seq: string, zone: Zone = "list", p: Pending = fresh()) {
  let r = feed(p, "Esc", zone);
  for (const t of seq.split(" ")) r = feed(r.p, t, zone);
  return r;
}

describe("dispatcher", () => {
  test("a single key runs at once", () => {
    const r = run("j");
    expect(r.type === "run" && r.def.id).toBe("down");
  });
  test("counts: 5j, 12G, 2gt", () => {
    const a = run("5 j"); expect(a.type === "run" && a.count).toBe(5);
    const b = run("1 2 G"); expect(b.type === "run" && [b.def.id, b.count]).toEqual(["last", 12]);
    const c = run("2 g t"); expect(c.type === "run" && [c.def.id, c.count]).toEqual(["tab_next", 2]);
  });
  test("0 is not a count start", () => {
    expect(run("0").type).toBe("none");
  });
  test("pending keys wait, then complete", () => {
    const p = run("g");
    expect(p.type).toBe("pending");
    expect(p.p.keys).toEqual(["g"]);
    const r = feed(p.p, "g", "list");
    expect(r.type === "run" && r.def.id).toBe("first");
  });
  test("an unknown continuation clears", () => {
    expect(run("g x").type).toBe("none");
    expect(run("g x").p).toEqual(fresh());
  });
  test("Esc clears pending keys and count", () => {
    const p = run("3 g");
    expect(feed(p.p, "Esc", "list").p).toEqual(fresh());
  });
  test("{a-z} takes any lower-case letter as the argument", () => {
    const r = run("m q");
    expect(r.type === "run" && [r.def.id, r.arg]).toEqual(["mark", "q"]);
    expect(run("m Q").type).toBe("none");
    const j = run("' b");
    expect(j.type === "run" && [j.def.id, j.arg]).toEqual(["goto_mark", "b"]);
    expect(run("' '").type === "run" && (run("' '") as { def: { id: string } }).def.id).toBe("jump_back");
  });
  test("keys depend on the zone", () => {
    expect(run("q", "ov").type === "run" && (run("q", "ov") as { def: { id: string } }).def.id).toBe("ov_back");
    expect((run("q", "review") as { def: { id: string } }).def.id).toBe("rv_close");
    expect(run("q", "list").type).toBe("none");
    expect((run("CR", "list") as { def: { id: string } }).def.id).toBe("cr_list");
    expect((run("CR", "term") as { def: { id: string } }).def.id).toBe("cr_term");
    expect(run("z o", "term").type).toBe("none");
  });
  test("window prefix and its leader alias both work", () => {
    expect((run("C-w v") as { def: { id: string } }).def.id).toBe("split_v");
    expect((run("Space w v") as { def: { id: string } }).def.id).toBe("split_v");
    expect((run("Space f") as { def: { id: string } }).def.id).toBe("find");
  });
  test("every def is reachable: no sequence is a prefix of another in the same zone", () => {
    for (const a of DEFS) for (const b of DEFS) {
      if (a === b || a.t.length >= b.t.length) continue;
      const shared = a.z.some((z) => b.z.includes(z));
      const prefix = a.t.every((t, i) => t === b.t[i] || (t === "{a-z}" && /^[a-z]$/.test(b.t[i]!)));
      expect(shared && prefix).toBe(false);
    }
  });
});

describe("PR and review keys", () => {
  const id = (seq: string, z: Zone = "list") => (run(seq, z) as { def: { id: string } }).def.id;
  test("]p [p ]l [l work everywhere", () => {
    for (const z of ["list", "term", "ov", "review", "insp"] as Zone[]) {
      expect([id("] p", z), id("[ p", z), id("] l", z), id("[ l", z)]).toEqual(["next_pr", "prev_pr", "next_landed", "prev_landed"]);
    }
  });
  test("e opens the editor from a review, a worktree row, the inspector and the overview", () => {
    for (const z of ["review", "list", "insp", "ov"] as Zone[]) expect(id("e", z)).toBe("edit");
    expect(run("e", "term").type).toBe("none");
  });
  test("V and r are review keys only", () => {
    expect(id("V", "review")).toBe("rv_visual");
    expect(id("r", "review")).toBe("rv_reload");
    expect(run("V", "list").type).toBe("none");
    expect(run("r", "list").type).toBe("none");
  });
});

describe("which-key", () => {
  test("lists what follows the leader", () => {
    const r = run("Space");
    expect(r.type).toBe("pending");
    const w = whichKey(r.p, "list")!;
    expect(w.title).toContain("leader");
    const keys = w.items.map((i) => i.k);
    for (const k of ["f", "n", "r", "s", "x", "p", "t", "c", "g", "i", "?", "w"]) expect(keys).toContain(k);
    expect(w.items.find((i) => i.k === "f")!.leaf).toBe("find (palette)");
    expect(w.items.find((i) => i.k === "w")!.leaf).toBeNull();
  });
  test("nothing pending, no popup", () => {
    expect(whichKey(fresh(), "list")).toBeNull();
  });
  test("a count shows in the title", () => {
    const w = whichKey(run("3 g").p, "list")!;
    expect(w.title.startsWith("3 · goto")).toBe(true);
  });
});

describe("tokens", () => {
  test("keys become tokens", () => {
    expect(tokenOf({ key: "j" })).toBe("j");
    expect(tokenOf({ key: "G", shiftKey: true })).toBe("G");
    expect(tokenOf({ key: "w", ctrlKey: true })).toBe("C-w");
    expect(tokenOf({ key: "K", metaKey: true })).toBe("M-k");
    expect(tokenOf({ key: " " })).toBe("Space");
    expect(tokenOf({ key: "Enter" })).toBe("CR");
    expect(tokenOf({ key: "Enter", shiftKey: true })).toBe("S-CR");
    expect(disp("S-CR")).toBe("⇧⏎");
    expect(tokenOf({ key: "Tab", shiftKey: true })).toBe("S-Tab");
    expect(tokenOf({ key: "Shift" })).toBeNull();
    expect(disp("Space")).toBe("␣");
    expect(disp("C-w")).toBe("⌃w");
  });
  test("the help lists every visible def once per group", () => {
    const g = helpGroups();
    expect(Object.keys(g)).toContain("leader");
    expect(g.leader!.some((e) => e.keys === "␣ f")).toBe(true);
    expect(Object.values(g).flat().some((e) => e.keys.includes("Down"))).toBe(false);
  });
});
