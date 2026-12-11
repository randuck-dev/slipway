import { describe, expect, test } from "bun:test";
import { parsePref, resolveTheme, SLOTS, termTheme, THEME_NAMES, THEMES } from "./palettes";

describe("palettes", () => {
  test("auto follows the system: Signal in the dark, Paper in the light", () => {
    expect(resolveTheme("auto", true)).toBe("signal");
    expect(resolveTheme("auto", false)).toBe("paper");
  });
  test("a chosen palette wins over the system", () => {
    expect(resolveTheme("graphite", false)).toBe("graphite");
    expect(resolveTheme("rosepine", true)).toBe("rosepine");
    expect(resolveTheme("bogus", false)).toBe("paper");
  });
  test("stored or typed preferences are normalised", () => {
    expect(parsePref("Rosé")).toBe("auto");
    expect(parsePref("Rose Pine")).toBe("rosepine");
    expect(parsePref("SIGNAL")).toBe("signal");
    expect(parsePref(null)).toBe("auto");
    expect(parsePref("auto")).toBe("auto");
  });
  test("all four palettes define every slot", () => {
    expect(THEME_NAMES.sort()).toEqual(Object.keys(THEMES).sort());
    for (const t of Object.values(THEMES)) for (const s of SLOTS) expect(t.v[s]).toMatch(/^#[0-9a-f]{6}$/i);
  });
  test("terminal colours come from the palette", () => {
    expect(termTheme("paper").background).toBe(THEMES.paper!.v.bg);
    expect(termTheme("signal").yellow).toBe(THEMES.signal!.v.input);
  });
});
