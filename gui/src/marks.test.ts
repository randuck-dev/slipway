import { describe, expect, test } from "bun:test";
import { marksOf, parseMarks, renameMarks, setMark, validMark } from "./marks";

describe("marks", () => {
  test("only a-z", () => {
    expect(validMark("a")).toBe(true);
    expect(validMark("A")).toBe(false);
    expect(validMark("ab")).toBe(false);
    expect(setMark({}, "1", "s1")).toEqual({});
  });
  test("a letter holds one session; a session may hold several letters", () => {
    let m = setMark({}, "a", "s1");
    m = setMark(m, "b", "s1");
    expect(marksOf(m, "s1")).toEqual(["a", "b"]);
    m = setMark(m, "a", "s2");
    expect(m).toEqual({ a: "s2", b: "s1" });
  });
  test("marks follow a renamed session", () => {
    expect(renameMarks({ a: "pane:%3", b: "x" }, "pane:%3", "real")).toEqual({ a: "real", b: "x" });
  });
  test("stored text is validated", () => {
    expect(parseMarks('{"a":"s1","B":"s2","c":3}')).toEqual({ a: "s1" });
    expect(parseMarks("not json")).toEqual({});
    expect(parseMarks(null)).toEqual({});
  });
});
