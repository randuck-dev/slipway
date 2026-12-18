/**
 * Slipway reporter for Pi (spec F-13, V2-10 ... V2-18).
 *
 * Pipes what this Pi session is doing to `slipway report` (JSON on stdin):
 *
 *   session_start    -> done        (started, waiting for you)
 *   agent_start      -> working
 *   ui_prompt_start  -> input       (until ui_prompt_end, then working again)
 *   agent_settled    -> done        (agent_end is not final: retries follow)
 *   session_shutdown -> ended
 *   edit / write     -> "edited"    (path of the file the tool wrote)
 *   bash             -> "commands"  (the shell command)
 *
 * Only runs in the interactive TUI, so `pi -p` in scripts is not reported.
 * Fire and forget: it never throws and never waits for slipway.
 */
import { spawn } from "node:child_process";
import { basename } from "node:path";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

type State = "working" | "input" | "done" | "ended";

interface Report {
  harness: "pi";
  session_id: string;
  state: State;
  cwd: string;
  pid: number;
  pane: string;
  transcript?: string;
  title?: string;
  detail?: string;
  prompt?: string;
  edited?: string[];
  commands?: string[];
}

/** Send one report to `slipway report` and forget about it. */
function send(report: Report): void {
  try {
    const child = spawn("slipway", ["report"], { stdio: ["pipe", "ignore", "ignore"], detached: true });
    child.on("error", () => {}); // slipway not installed: nothing to do
    child.stdin.on("error", () => {});
    child.stdin.end(JSON.stringify(report));
    child.unref();
  } catch {
    // never disturb Pi
  }
}

/** Pi's conversation id: the session file name without .jsonl (spec HI-3). */
function sessionId(ctx: any): string {
  try {
    const file: string | undefined = ctx.sessionManager.getSessionFile();
    if (file) return basename(file).replace(/\.jsonl$/, "");
    return ctx.sessionManager.getSessionId() ?? "";
  } catch {
    return "";
  }
}

function sessionName(ctx: any): string {
  try {
    return ctx.sessionManager.getSessionName() ?? "";
  } catch {
    return "";
  }
}

export default function (pi: ExtensionAPI) {
  let firstPrompt = "";
  let state: State = "done";

  /** Build and send a report for the current session. */
  const report = (ctx: any, next: State, extra: Partial<Report> = {}): void => {
    try {
      if (ctx.mode !== "tui") return; // interactive TUI only (V2-18)
      const id = sessionId(ctx);
      if (!id) return;
      state = next;
      send({
        harness: "pi",
        session_id: id,
        state: next,
        cwd: ctx.cwd ?? process.cwd(),
        pid: process.pid,
        pane: process.env.TMUX_PANE ?? "",
        transcript: ctx.sessionManager.getSessionFile() ?? "",
        title: sessionName(ctx) || firstPrompt,
        prompt: firstPrompt,
        ...extra,
      });
    } catch {
      // never disturb Pi
    }
  };

  const on = (name: string, handler: (event: any, ctx: any) => void): void => {
    pi.on(name as any, ((event: any, ctx: any) => {
      try {
        handler(event, ctx);
      } catch {
        // never disturb Pi
      }
      return undefined;
    }) as any);
  };

  on("session_start", (_e, ctx) => report(ctx, "done"));
  on("session_info_changed", (_e, ctx) => report(ctx, state));
  on("input", (e, ctx) => {
    if (!firstPrompt && typeof e.text === "string" && e.source !== "extension") {
      firstPrompt = e.text;
    }
    void ctx;
  });
  on("agent_start", (_e, ctx) => report(ctx, "working"));
  on("ui_prompt_start", (e, ctx) => report(ctx, "input", { detail: e.title ?? "" }));
  on("ui_prompt_end", (_e, ctx) => report(ctx, "working"));
  on("agent_settled", (_e, ctx) => report(ctx, "done"));
  on("session_shutdown", (_e, ctx) => report(ctx, "ended"));

  on("tool_result", (e, ctx) => {
    const input = e.input ?? {};
    if (e.toolName === "edit" || e.toolName === "write") {
      const path = input.path ?? input.file_path;
      if (typeof path === "string" && path) report(ctx, state, { edited: [path] });
    } else if (e.toolName === "bash") {
      if (typeof input.command === "string" && input.command) report(ctx, state, { commands: [input.command] });
    }
  });
}
