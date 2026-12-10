/** A short text for a request's result: a string as it is, a list of strings joined (as the TUI's summarize). */
export function summarize(v: unknown, fallback: string): string {
  if (typeof v === "string" && v) return v;
  if (Array.isArray(v)) {
    const parts = v.filter((x): x is string => typeof x === "string");
    return parts.length ? parts.join("; ") : fallback;
  }
  if (v && typeof v === "object") {
    const o = v as Record<string, unknown>;
    for (const k of ["message", "text"]) if (typeof o[k] === "string" && o[k]) return o[k] as string;
  }
  return fallback;
}

export const PR_GLYPH: Record<string, [string, string]> = {
  merged: ["◉", "iris"],
  closed: ["⊘", "love"],
  draft: ["◌", "muted"],
  approved: ["✔", "foam"],
  changes_requested: ["✖", "gold"],
  in_review: ["◐", "rose"],
};

export const CI_GLYPH: Record<string, [string, string]> = {
  passing: ["✓", "foam"],
  failing: ["✗", "love"],
  pending: ["…", "gold"],
  none: ["•", "muted"],
};
