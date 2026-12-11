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
