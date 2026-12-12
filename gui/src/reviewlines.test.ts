import { describe, expect, test } from "bun:test";
import type { FileDiff, Note } from "./protocol";
import { editorLine, firstChange, firstCodeLine, flatLines, hunkFrom, hunkStarts, noteLine, notesAt, rangeOf, startLine, stepChange } from "./reviewlines";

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

const second: FileDiff = {
  path: "src/b.rs", old_path: null, status: "M", added: 1, removed: 0,
  hunks: [{ old_start: 5, new_start: 5, lines: [{ kind: " ", old: 5, new: 5, text: "x" }, { kind: " ", old: 6, new: 6, text: "y" }, { kind: "+", old: null, new: 7, text: "z" }] }],
};
const binary: FileDiff = { path: "img.png", old_path: null, status: "M", added: 0, removed: 0, hunks: [] };

describe("changes (]c / [c)", () => {
  test("the first changed line, not the header or context", () => {
    const l = flatLines(file);
    expect(firstChange(l)).toBe(2);
    expect(startLine(l)).toBe(2);
    expect(hunkStarts(l)).toEqual([2, 5]);
    expect(startLine(flatLines(second))).toBe(3);
    expect(startLine([])).toBe(0);
  });
  test("steps inside a file, then into the next file", () => {
    const fs = [file, binary, second];
    expect(stepChange(fs, 0, 2, 1)).toEqual({ fi: 0, li: 5, crossed: false });
    expect(stepChange(fs, 0, 5, 1)).toEqual({ fi: 2, li: 3, crossed: true }); // skips the file without hunks
    expect(stepChange(fs, 2, 3, 1)).toBeNull();
  });
  test("backwards: into the previous file's last hunk", () => {
    const fs = [file, second];
    expect(stepChange(fs, 1, 3, -1)).toEqual({ fi: 0, li: 5, crossed: true });
    expect(stepChange(fs, 0, 5, -1)).toEqual({ fi: 0, li: 2, crossed: false });
    expect(stepChange(fs, 0, 2, -1)).toBeNull();
  });
  test("from a header or context line it still finds the next change", () => {
    const fs = [file];
    expect(stepChange(fs, 0, 0, 1)).toEqual({ fi: 0, li: 2, crossed: false });
    expect(stepChange(fs, 0, 1, 1)).toEqual({ fi: 0, li: 2, crossed: false });
  });
  test("a note on a header goes to the hunk's first changed line", () => {
    const l = flatLines(file);
    expect(noteLine(l, 0)).toBe(2);
    expect(noteLine(l, 4)).toBe(5);
    expect(noteLine(l, 3)).toBe(3);
    expect(noteLine([], 0)).toBeNull();
  });
  test("the editor line: the new side, for removed lines the next new line", () => {
    const l = flatLines(file);
    expect(editorLine(l, 3)).toBe(2);
    expect(editorLine(l, 2)).toBe(2);
    expect(editorLine(l, 0)).toBe(1);
    expect(editorLine(l, 5)).toBe(20);
    expect(editorLine([], 0)).toBe(1);
  });
  test("a visual range covers the lowest to the highest line number", () => {
    const l = flatLines(file);
    expect(rangeOf(l, 1, 3)).toEqual({ start: 1, end: 2 });
    expect(rangeOf(l, 3, 1)).toEqual({ start: 1, end: 2 });
    expect(rangeOf(l, 0, 0)).toBeNull();
  });
});
