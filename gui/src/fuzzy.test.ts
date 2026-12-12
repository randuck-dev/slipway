import { describe, expect, test } from "bun:test";
import { fuzzyScore } from "./fuzzy";

describe("fuzzy matching", () => {
  test("all words match in any order", () => {
    expect(fuzzyScore("fix round", "Fix tax rounding")).not.toBeNull();
    expect(fuzzyScore("rounding fix", "Fix tax rounding")).not.toBeNull();
    expect(fuzzyScore("fix login", "Fix tax rounding")).toBeNull();
  });
  test("a subsequence matches, but ranks below a substring", () => {
    const sub = fuzzyScore("ftr", "Fix tax rounding")!;
    expect(sub).not.toBeNull();
    expect(fuzzyScore("tax", "Fix tax rounding")!).toBeGreaterThan(sub);
    expect(fuzzyScore("xyz", "Fix tax rounding")).toBeNull();
  });
  test("a word start beats the middle of a word", () => {
    expect(fuzzyScore("round", "tax rounding")!).toBeGreaterThan(fuzzyScore("ound", "tax rounding")!);
  });
  test("an empty query matches everything", () => {
    expect(fuzzyScore("  ", "anything")).toBe(0);
  });
  test("case does not matter", () => {
    expect(fuzzyScore("FIX", "fix tax")).not.toBeNull();
  });
});
