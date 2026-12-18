// Palettes (REVIEW.md section 6): the same semantic slots in each. Signal (dark) and Paper (light)
// follow the system appearance; `:colorscheme` overrides and the choice is remembered.

export const SLOTS = ["bg", "surface", "overlay", "line", "text", "sub", "mut", "input", "done", "work", "park", "err", "ok", "accent"] as const;
export type Slot = (typeof SLOTS)[number];
export type Vars = Record<Slot, string>;

export interface Theme {
  label: string;
  note: string;
  dark: boolean;
  v: Vars;
}

export const THEMES: Record<string, Theme> = {
  rosepine: {
    label: "Rosé Pine",
    note: "current; your tmux theme",
    dark: true,
    v: { "bg": "#191724", "surface": "#1f1d2e", "overlay": "#26233a", "line": "#403d52", "text": "#e0def4", "sub": "#908caa", "mut": "#6e6a86", "input": "#f6c177", "done": "#c4a7e7", "work": "#9ccfd8", "park": "#6e6a86", "err": "#eb6f92", "ok": "#9ccfd8", "accent": "#c4a7e7" },
  },
  graphite: {
    label: "Graphite",
    note: "neutral dark; amber is the only warm colour",
    dark: true,
    v: { "bg": "#121417", "surface": "#181b20", "overlay": "#20242b", "line": "#343b46", "text": "#dde3ec", "sub": "#a3adbb", "mut": "#8691a1", "input": "#ffb347", "done": "#7aa7ff", "work": "#4fd1b0", "park": "#8691a1", "err": "#ff6b7a", "ok": "#5fd38d", "accent": "#8ab4ff" },
  },
  signal: {
    label: "Signal",
    note: "high contrast, colour-blind safe (Okabe-Ito based)",
    dark: true,
    v: { "bg": "#0b0c0f", "surface": "#111318", "overlay": "#1a1d24", "line": "#3a3f4b", "text": "#f2f4f8", "sub": "#b9c1cf", "mut": "#98a2b3", "input": "#ffb000", "done": "#56b4e9", "work": "#2fd6a1", "park": "#98a2b3", "err": "#ff6a4d", "ok": "#2fd6a1", "accent": "#56b4e9" },
  },
  paper: {
    label: "Paper",
    note: "light, for daylight",
    dark: false,
    v: { "bg": "#f7f5f0", "surface": "#efece5", "overlay": "#e4e0d6", "line": "#c9c3b4", "text": "#24232b", "sub": "#53505c", "mut": "#5f5c68", "input": "#8f4b00", "done": "#2a5cb5", "work": "#00695f", "park": "#5f5c68", "err": "#b0103c", "ok": "#17723a", "accent": "#5b3fc4" },
  },
};

/** Order in pickers: the two chosen palettes first. */
export const THEME_NAMES = ["signal", "paper", "graphite", "rosepine"];
export const AUTO = "auto";
export const STORE_KEY = "slipway.theme";

/** "auto" follows the system appearance: Signal in the dark, Paper in the light. */
export function resolveTheme(pref: string, prefersDark: boolean): string {
  if (pref !== AUTO && THEMES[pref]) return pref;
  return prefersDark ? "signal" : "paper";
}

/** What is stored (or typed) to a valid preference; anything unknown is "auto". */
export function parsePref(raw: string | null | undefined): string {
  const v = (raw ?? "").trim().toLowerCase().replace(/[\s_-]/g, "");
  if (THEMES[v]) return v;
  return AUTO;
}

export function loadPref(): string {
  try { return parsePref(localStorage.getItem(STORE_KEY)); } catch { return AUTO; }
}
export function savePref(p: string) {
  try { localStorage.setItem(STORE_KEY, p); } catch { /* private mode */ }
}
export const systemDark = (): boolean => typeof matchMedia === "function" && matchMedia("(prefers-color-scheme: dark)").matches;

/** Sets the CSS custom properties of a theme on an element. */
export function applyTheme(name: string, el: HTMLElement = document.documentElement) {
  const t = THEMES[name] ?? THEMES.signal!;
  for (const k of SLOTS) el.style.setProperty("--" + k, t.v[k]);
  el.style.colorScheme = t.dark ? "dark" : "light";
}

/** The terminal's colours from a palette: panes keep the harness's own colours, mapped onto these slots. */
export function termTheme(name: string) {
  const t = THEMES[name] ?? THEMES.signal!;
  const v = t.v;
  return {
    background: v.bg, foreground: v.text, cursor: v.accent, cursorAccent: v.bg, selectionBackground: v.line,
    black: t.dark ? v.overlay : v.text, red: v.err, green: v.ok, yellow: v.input, blue: v.done, magenta: v.accent, cyan: v.work, white: t.dark ? v.text : v.mut,
    brightBlack: v.mut, brightRed: v.err, brightGreen: v.ok, brightYellow: v.input, brightBlue: v.done, brightMagenta: v.accent, brightCyan: v.work, brightWhite: v.text,
  };
}
