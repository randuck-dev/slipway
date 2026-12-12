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

export type Kind = "input" | "working" | "done" | "seen" | "park" | "untracked" | "background";

/** What the row shows: parked after a day of waiting for you, done and already looked at ("seen"), a background session without a pane. */
export function kindOf(s: Pick<Session, "state" | "since" | "background">, now: number, seen = false): Kind {
  if (s.state === "input") return "input";
  if (s.state === "untracked") return "untracked";
  if (s.state === "done" && now - s.since > STALE) return "park";
  if (s.state === "done" && seen) return "seen";
  if (s.background) return "background";
  return s.state;
}

export const KIND_WORD: Record<Kind, string> = {
  input: "needs you", working: "working", done: "your turn", seen: "done", park: "parked", untracked: "untracked", background: "background",
};

/** Icon and colour class per state: shape as well as colour. */
export const KIND_IC: Record<Kind, [IconName, string]> = {
  input: ["bell", "st-input"], working: ["loader", "st-working spin"], done: ["msg", "st-done"], seen: ["check", "st-seen"],
  park: ["moon", "st-park"], untracked: ["dashed", "st-untracked"], background: ["layers", "st-background"],
};

/** Icon, colour class and the long wording per PR kind: each kind has its own shape or colour. */
export const PR_IC: Record<string, [IconName, string, string]> = {
  in_review: ["pr_open", "c-work", "in review"], approved: ["pr_approved", "c-ok", "approved"],
  changes_requested: ["pr_changes", "c-err", "changes requested"], draft: ["pr_draft", "c-mut", "draft"],
  merged: ["pr_merged", "c-done", "merged (landed)"], closed: ["pr_closed", "c-mut", "closed"],
};
/** The short word after the PR number in a chip. */
export const PR_SHORT: Record<string, string> = {
  in_review: "review", approved: "approved", changes_requested: "changes", draft: "draft", merged: "landed", closed: "closed",
};

/** What a PR asks of you: act (CI failing, changes requested), ready (approved and not waiting on CI), landed (merged: can be cleaned). */
export type PrNeed = "act" | "ready" | "landed" | "none";
export function prNeed(p: Pr | null | undefined): PrNeed {
  if (!p) return "none";
  if (p.kind === "merged") return "landed";
  if (p.kind === "closed") return "none";
  if (p.kind === "changes_requested" || p.ci === "failing") return "act";
  if (p.kind === "approved" && p.ci !== "pending") return "ready";
  return "none";
}
/** Sort rank of a PR: what needs action first, no PR last. */
export function prRank(p: Pr | null | undefined): number {
  if (!p) return 9;
  const n = prNeed(p);
  if (n === "act") return 0;
  if (n === "ready") return 1;
  return ({ in_review: 2, draft: 3, merged: 4, closed: 5 } as Record<string, number>)[p.kind] ?? 6;
}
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
