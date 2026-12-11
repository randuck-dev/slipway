import type { IconName } from "./icons";
import type { Pr, Session } from "./protocol";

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

/** Seconds as the time in state: s, m, h or d. */
export function dur(secs: number): string {
  const s = Math.max(0, Math.floor(secs));
  if (s < 60) return s + "s";
  if (s < 3600) return Math.floor(s / 60) + "m";
  if (s < 86400) return Math.floor(s / 3600) + "h";
  return Math.floor(s / 86400) + "d";
}

/** The start suffix (`-<6 hex>`) is an implementation detail of `harness start`. */
export function cleanTitle(t: string): string {
  return t.replace(/-[0-9a-f]{6}$/, "");
}

export function baseName(p: string): string {
  return p.split("/").filter(Boolean).pop() ?? p;
}

/** Done for more than a day (parked). */
export const STALE = 86400;

export type Kind = "input" | "working" | "done" | "park" | "untracked" | "background";

/** What the row shows: parked after a day of waiting for you, a background session without a pane. */
export function kindOf(s: Pick<Session, "state" | "since" | "background">, now: number): Kind {
  if (s.state === "input") return "input";
  if (s.state === "untracked") return "untracked";
  if (s.state === "done" && now - s.since > STALE) return "park";
  if (s.background) return "background";
  return s.state;
}

export const KIND_WORD: Record<Kind, string> = {
  input: "needs you", working: "working", done: "your turn", park: "parked", untracked: "untracked", background: "background",
};

/** Icon and colour class per state: shape as well as colour. */
export const KIND_IC: Record<Kind, [IconName, string]> = {
  input: ["bell", "st-input"], working: ["loader", "st-working spin"], done: ["msg", "st-done"],
  park: ["moon", "st-park"], untracked: ["dashed", "st-untracked"], background: ["layers", "st-background"],
};

export const PR_IC: Record<string, [IconName, string, string]> = {
  in_review: ["pr_open", "c-ok", "open"], approved: ["pr_open", "c-ok", "approved"],
  changes_requested: ["pr_open", "c-err", "changes requested"], draft: ["pr_draft", "c-mut", "draft"],
  merged: ["pr_merged", "c-done", "merged"], closed: ["pr_closed", "c-err", "closed"],
};
export const CI_IC: Record<string, [IconName, string]> = {
  passing: ["ci_pass", "c-ok"], failing: ["ci_fail", "c-err"], pending: ["ci_wait", "c-input"],
};

export function prWord(p: Pr): string {
  return (PR_IC[p.kind]?.[2] ?? p.kind) + (CI_IC[p.ci] ? ", CI " + p.ci : "");
}

/** Does the harness's message look like a permission prompt (Claude Code: "Claude needs your permission to use Bash")? */
export function isPermissionPrompt(detail: string): boolean {
  return /needs your permission|permission to (use|run|edit|write|read|access)|wants to (run|use|edit|write)|do you want to (proceed|make this edit|create)/i.test(detail);
}
