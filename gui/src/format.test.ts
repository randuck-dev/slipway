import { expect, test } from "bun:test";
import { summarize } from "./format";

test("summaries read strings, lists and objects", () => {
  expect(summarize("done", "x")).toBe("done");
  expect(summarize(["a", "b"], "x")).toBe("a; b");
  expect(summarize({ message: "m" }, "x")).toBe("m");
  expect(summarize(null, "x")).toBe("x");
});
