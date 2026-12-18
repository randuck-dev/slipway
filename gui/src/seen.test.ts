import { describe, expect, test } from "bun:test";
import { loadSeen, pruneSeen, saveSeen, seenKey } from "./seen";

const mem = () => {
  const m = new Map<string, string>();
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v) };
};

describe("seen sessions", () => {
  test("keyed by id and the time it entered its state", () => {
    expect(seenKey({ id: "s1", since: 10 })).toBe("s1:10");
    expect(seenKey({ id: "s1", since: 11 })).not.toBe(seenKey({ id: "s1", since: 10 }));
  });
  test("round trip through the store; old entries expire", () => {
    const st = mem();
    saveSeen({ "a:1": 1000, "b:2": 1000 + 20 * 86400 }, st);
    const m = loadSeen(1000 + 21 * 86400, st);
    expect(Object.keys(m)).toEqual(["b:2"]);
    expect(pruneSeen({ x: 5 }, 5 + 15 * 86400)).toEqual({});
  });
  test("garbage in the store is ignored", () => {
    const st = mem();
    st.setItem("slipway.seen", "[1,2");
    expect(loadSeen(0, st)).toEqual({});
    st.setItem("slipway.seen", '["x"]');
    expect(loadSeen(0, st)).toEqual({});
    st.setItem("slipway.seen", '{"a:1":"no","b:2":3}');
    expect(loadSeen(0, st)).toEqual({ "b:2": 3 });
  });
});
