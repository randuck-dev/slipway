import { describe, expect, test } from "bun:test";
import type { FileDiff, Note } from "./protocol";
import { firstCodeLine, flatLines, hunkFrom, notesAt } from "./reviewlines";

const file: FileDiff = {
  path: "src/a.rs", old_path: null, status: "M", added: 2, removed: 1,
  hunks: [
    { old_start: 1, new_start: 1, lines: [{ kind: " ", old: 1, new: 1, text: "a" }, { kind: "-", old: 2, new: null, text: "b" }, { kind: "+", old: null, new: 2, text: "B" }] },
    { old_start: 20, new_start: 20, lines: [{ kind: "+", old: null, new: 20, text: "c" }] },
  ],
};

describe("review lines", () => {
  test("hunk headers and lines in one list", () => {
    const l = flatLines(file);
    expect(l.map((x) => x.kind)).toEqual(["h", " ", "-", "+", "h", "+"]);
    expect(l[0]!.text).toBe("@@ -1 +1 @@");
    expect(l[2]!.no).toBe(2); // a removed line attaches to where it was
    expect(l[3]!.no).toBe(2);
    expect(flatLines(undefined)).toEqual([]);
  });
  test("]c and [c stay put at the ends", () => {
    const l = flatLines(file);
    expect(hunkFrom(l, 0, 1)).toBe(4);
    expect(hunkFrom(l, 4, 1)).toBe(4);
    expect(hunkFrom(l, 5, -1)).toBe(4);
    expect(hunkFrom(l, 4, -1)).toBe(0);
    expect(hunkFrom(l, 0, -1)).toBe(0);
  });
  test("the cursor starts on code, not a header", () => {
    expect(firstCodeLine(flatLines(file))).toBe(1);
    expect(firstCodeLine([])).toBe(0);
  });
  test("notes sit under the line they end on", () => {
    const notes: Note[] = [{ worktree: "/w", file: "src/a.rs", start: 2, end: 2, text: "x" }, { worktree: "/w", file: "other", start: 2, end: 2, text: "y" }];
    const l = flatLines(file);
    expect(notesAt(notes, "/w", "src/a.rs", l[3]!).map((n) => n.text)).toEqual(["x"]);
    expect(notesAt(notes, "/w", "src/a.rs", l[0]!)).toEqual([]);
  });
});
