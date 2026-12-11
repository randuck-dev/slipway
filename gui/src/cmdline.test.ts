import { describe, expect, test } from "bun:test";
import { completions, editKey, parseLine, resolveCmd, startCmdState, type CmdCtx } from "./cmdline";

const ctx: CmdCtx = {
  sections: ["Focus", "Later"],
  sessions: [{ name: "fix-login", word: "working" }, { name: "docs", word: "your turn" }],
  repos: ["app", "hub"],
  harnesses: ["claude", "pi"],
  themes: [{ name: "signal", note: "dark" }, { name: "paper", note: "light" }],
};

describe("commands", () => {
  test("names, aliases and unique prefixes", () => {
    expect(resolveCmd("new")?.name).toBe("new");
    expect(resolveCmd("q")?.name).toBe("close");
    expect(resolveCmd("colo")?.name).toBe("colorscheme");
    expect(resolveCmd("rev")?.name).toBe("review");
    expect(resolveCmd("over")?.name).toBe("overview");
    expect(resolveCmd("s")).toBeNull(); // sort, send, section, split, start, side...
    expect(resolveCmd("nope")).toBeNull();
  });
  test("a line splits into command and arguments", () => {
    const p = parseLine("  new   feature-x  app ");
    expect(p.cmd?.name).toBe("new");
    expect(p.args).toEqual(["feature-x", "app"]);
    expect(parseLine("zzz").cmd).toBeNull();
    expect(parseLine("").word).toBe("");
  });
});

describe("completion", () => {
  test("command names by prefix", () => {
    expect(completions("co", ctx).map((c) => c.v)).toEqual(["copynotes", "colorscheme", "connect"]);
  });
  test("palette names and auto", () => {
    expect(completions("colorscheme ", ctx).map((c) => c.v)).toEqual(["auto", "signal", "paper"]);
    expect(completions("colo p", ctx).map((c) => c.v)).toEqual(["paper"]);
  });
  test(":new completes repos at the second argument and harnesses at the third", () => {
    expect(completions("new feat ", ctx).map((c) => c.v)).toEqual(["app", "hub"]);
    expect(completions("new feat app c", ctx).map((c) => c.v)).toEqual(["claude"]);
  });
  test(":section offers the real sections", () => {
    expect(completions("section ", ctx).map((c) => c.v)).toEqual(["Focus", "Later", "-", "<name>"]);
    expect(completions("section F", ctx).map((c) => c.v)).toEqual(["Focus", "<name>"]);
  });
  test("sort and group", () => {
    expect(completions("sort t", ctx).map((c) => c.v)).toEqual(["time"]);
    expect(completions("group ", ctx).map((c) => c.v)).toEqual(["attention", "repo"]);
  });
});

describe("editing", () => {
  const e = (t: string, c = startCmdState(":"), hist: string[] = []) => editKey(c, t, ctx, hist);
  test("typing, backspace, clear, word delete", () => {
    let c = startCmdState(":");
    for (const t of "new x".split("").map((ch) => (ch === " " ? "Space" : ch))) c = e(t, c).c;
    expect(c.text).toBe("new x");
    expect(e("BS", c).c.text).toBe("new ");
    expect(e("C-w", c).c.text).toBe("new");
    expect(e("C-u", c).c.text).toBe("");
  });
  test("backspace on an empty line leaves it", () => {
    expect(e("BS").exit).toBe(true);
  });
  test("Tab cycles completions from the text typed, S-Tab goes back", () => {
    let c = startCmdState(":", "colorscheme ");
    c = e("Tab", c).c; expect(c.text).toBe("colorscheme auto");
    c = e("Tab", c).c; expect(c.text).toBe("colorscheme signal");
    c = e("S-Tab", c).c; expect(c.text).toBe("colorscheme auto");
    c = e("x", c).c; expect(c.base).toBeNull();
  });
  test("history with up and down", () => {
    const hist = ["sort name", "group repo"];
    let c = e("Up", startCmdState(":"), hist).c; expect(c.text).toBe("sort name");
    c = e("Up", c, hist).c; expect(c.text).toBe("group repo");
    c = e("Up", c, hist).c; expect(c.text).toBe("group repo");
    c = e("Down", c, hist).c; c = e("Down", c, hist).c; expect(c.text).toBe("");
  });
  test("search lines do not complete", () => {
    const c = e("Tab", startCmdState("/", "co")).c;
    expect(c.text).toBe("co");
  });
});
