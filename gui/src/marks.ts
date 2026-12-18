// Marks (m{a-z} / '{a-z}): a letter pins a session; kept in localStorage.
export type Marks = Record<string, string>;
const KEY = "slipway.marks";

export const validMark = (l: string | undefined | null): l is string => /^[a-z]$/.test(l ?? "");

export function setMark(marks: Marks, letter: string, id: string): Marks {
  if (!validMark(letter)) return marks;
  const next: Marks = {};
  for (const [k, v] of Object.entries(marks)) if (k !== letter) next[k] = v;
  next[letter] = id;
  return next;
}

export function marksOf(marks: Marks, id: string): string[] {
  return Object.keys(marks).filter((k) => marks[k] === id).sort();
}

/** After a session got a new id (a pane that became a reported session): its marks follow. */
export function renameMarks(marks: Marks, from: string, to: string): Marks {
  const next: Marks = {};
  for (const [k, v] of Object.entries(marks)) next[k] = v === from ? to : v;
  return next;
}

export function parseMarks(raw: string | null | undefined): Marks {
  try {
    const o = JSON.parse(raw ?? "{}");
    const out: Marks = {};
    if (o && typeof o === "object") for (const [k, v] of Object.entries(o)) if (validMark(k) && typeof v === "string") out[k] = v;
    return out;
  } catch {
    return {};
  }
}

export const loadMarks = (): Marks => { try { return parseMarks(localStorage.getItem(KEY)); } catch { return {}; } };
export const saveMarks = (m: Marks) => { try { localStorage.setItem(KEY, JSON.stringify(m)); } catch { /* private mode */ } };
