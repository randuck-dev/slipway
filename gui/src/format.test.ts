import { describe, expect, test } from "bun:test";
import { cleanTitle, dur, isPermissionPrompt, kindOf, summarize } from "./format";
import { idleId } from "./notes";

describe("format", () => {
  test("summaries read strings, lists and objects", () => {
    expect(summarize("done", "x")).toBe("done");
    expect(summarize(["a", "b"], "x")).toBe("a; b");
    expect(summarize({ message: "m" }, "x")).toBe("m");
    expect(summarize(null, "x")).toBe("x");
  });
  test("durations use one unit, with days", () => {
    expect([dur(5), dur(125), dur(7300), dur(-4), dur(86400 * 6)]).toEqual(["5s", "2m", "2h", "0s", "6d"]);
  });
  test("start suffix is stripped", () => {
    expect(cleanTitle("model-updates-585861")).toBe("model-updates");
    expect(cleanTitle("fix-it")).toBe("fix-it");
  });
  test("kind: parked after a day, input always wins", () => {
    const s = { state: "done" as const, since: 0, background: false };
    expect(kindOf(s, 100)).toBe("done");
    expect(kindOf(s, 90000)).toBe("park");
    expect(kindOf({ ...s, state: "input", background: true }, 90000)).toBe("input");
    expect(kindOf({ ...s, state: "working", background: true }, 5)).toBe("background");
  });
  test("permission prompts are recognised, other waits are not", () => {
    expect(isPermissionPrompt("Claude needs your permission to use Bash")).toBe(true);
    expect(isPermissionPrompt("Claude needs your permission")).toBe(true);
    expect(isPermissionPrompt("Claude is waiting for your input")).toBe(false);
    expect(isPermissionPrompt("Which approach do you prefer?")).toBe(false);
  });
  test("idle id is FNV-1a of the path (as notes::idle_id)", () => {
    expect(idleId("")).toBe("wt-cbf29ce484222325");
    expect(idleId("a")).toBe("wt-af63dc4c8601ec8c");
  });
});
