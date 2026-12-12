// A file's diff as one list of lines, so the review can have a line cursor (j/k, ]c, a).
import type { FileDiff, Note } from "./protocol";

export interface RLine {
  /** "h" hunk header, else the diff marker. */
  kind: "h" | "+" | "-" | " ";
  text: string;
  old: number | null;
  new: number | null;
  /** The line number a note attaches to: new side; a removed line attaches to where it was (R-4). */
  no: number | null;
  hunk: number;
}

export function flatLines(f: FileDiff | undefined): RLine[] {
  const out: RLine[] = [];
  f?.hunks.forEach((h, hi) => {
    out.push({ kind: "h", text: "@@ -" + h.old_start + " +" + h.new_start + " @@", old: null, new: null, no: null, hunk: hi });
    for (const l of h.lines) out.push({ kind: l.kind, text: l.text, old: l.old, new: l.new, no: l.new ?? l.old, hunk: hi });
  });
  return out;
}

/** Index of the next (dir 1) or previous (dir -1) hunk header from `li`; stays when there is none. */
export function hunkFrom(lines: RLine[], li: number, dir: 1 | -1): number {
  for (let i = li + dir; i >= 0 && i < lines.length; i += dir) if (lines[i]!.kind === "h") return i;
  return li;
}

/** The first line of a file's diff that is not a header. */
export const firstCodeLine = (lines: RLine[]): number => Math.max(0, lines.findIndex((l) => l.kind !== "h"));

export function notesAt(notes: Note[], worktree: string, file: string, l: RLine): Note[] {
  return l.no === null ? [] : notes.filter((n) => n.worktree === worktree && n.file === file && n.end === l.no);
}

/** Index of the first changed line (+ or -) at or after `from`; null when the file has none. */
export function firstChange(lines: RLine[], from = 0): number | null {
  for (let i = Math.max(0, from); i < lines.length; i++) if (lines[i]!.kind === "+" || lines[i]!.kind === "-") return i;
  return null;
}

/** Where the cursor lands for a file: its first changed line, else its first code line. */
export const startLine = (lines: RLine[]): number => firstChange(lines) ?? firstCodeLine(lines);

/** The first changed line of each hunk (the stops of ]c and [c); a hunk without a change stops on its first code line. */
export function hunkStarts(lines: RLine[]): number[] {
  const out: number[] = [];
  let cur = -1, found = false;
  lines.forEach((l, i) => {
    if (l.kind === "h") { cur = l.hunk; found = false; return; }
    if (l.hunk !== cur) return;
    if (!found && (l.kind === "+" || l.kind === "-")) { out.push(i); found = true; }
  });
  // a hunk without a change: its first code line
  lines.forEach((l, i) => {
    if (l.kind === "h" && !out.some((o) => lines[o]!.hunk === l.hunk) && i + 1 < lines.length && lines[i + 1]!.hunk === l.hunk) out.push(i + 1);
  });
  return out.sort((x, y) => x - y);
}

export interface ChangeStep { fi: number; li: number; /** crossed into another file */ crossed: boolean }

/**
 * ]c / [c over all files: the first changed line of the next (dir 1) or previous (dir -1) hunk, continuing into the
 * next or previous file. null at the very last / first change.
 */
export function stepChange(files: FileDiff[], fi: number, li: number, dir: 1 | -1): ChangeStep | null {
  const here = hunkStarts(flatLines(files[fi]));
  const inFile = dir > 0 ? here.find((i) => i > li) : [...here].reverse().find((i) => i < li);
  if (inFile !== undefined) return { fi, li: inFile, crossed: false };
  for (let f = fi + dir; f >= 0 && f < files.length; f += dir) {
    const s = hunkStarts(flatLines(files[f]));
    if (s.length) return { fi: f, li: dir > 0 ? s[0]! : s[s.length - 1]!, crossed: true };
  }
  return null;
}

/** The line a note on `li` attaches to: a header means the first changed line of its hunk; null when nothing there takes a note. */
export function noteLine(lines: RLine[], li: number): number | null {
  const l = lines[li];
  if (!l) return null;
  if (l.kind !== "h") return l.no === null ? null : li;
  return hunkStarts(lines).find((i) => i > li && lines[i]!.hunk === l.hunk) ?? null;
}

/** The new-side line number for opening the file in an editor at `li` (a removed line: the next new line, else the previous one). */
export function editorLine(lines: RLine[], li: number): number {
  const at = lines[li];
  if (at && at.kind === "h") { const c = lines.findIndex((l, i) => i > li && l.hunk === at.hunk && l.new !== null); if (c >= 0) return lines[c]!.new!; }
  for (let i = li; i < lines.length; i++) if (lines[i]!.new !== null && lines[i]!.hunk === (at?.hunk ?? 0)) return lines[i]!.new!;
  for (let i = Math.min(li, lines.length - 1); i >= 0; i--) if (lines[i]!.new !== null) return lines[i]!.new!;
  return 1;
}

/** The note range of a visual selection from `anchor` to `li`: the lowest and highest line number on it. */
export function rangeOf(lines: RLine[], anchor: number, li: number): { start: number; end: number } | null {
  const lo = Math.min(anchor, li), hi = Math.max(anchor, li);
  const nos = lines.slice(lo, hi + 1).map((l) => l.no).filter((n): n is number => n !== null);
  return nos.length ? { start: Math.min(...nos), end: Math.max(...nos) } : null;
}
