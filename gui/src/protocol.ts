// Wire protocol of the slipway server (spec A-2): one JSON object per line.
// The types mirror src/model.rs of the slipway crate; keep them in step.

export type State = "input" | "done" | "working" | "untracked";
export type How = "own" | "edited" | "seen";

export interface Pr {
  number: number;
  url: string;
  /** merged, closed, draft, approved, changes_requested, in_review */
  kind: string;
  /** passing, failing, pending, none */
  ci: string;
}

export interface Worktree {
  path: string;
  name: string;
  branch: string | null;
  how: How;
  changes: boolean;
  pr: Pr | null;
  notes: number;
  last_chat: number | null;
  last_harness: string | null;
  /** Its work is in the target (C-11): PR merged with all its commits, or branch contained in the target. */
  landed?: boolean;
  /** Lines added and removed against its review base; null until the server has them. */
  added?: number | null;
  removed?: number | null;
}

export interface Session {
  id: string;
  harness: string;
  state: State;
  title: string;
  since: number;
  cwd: string;
  pane: string | null;
  background: boolean;
  repo: string | null;
  worktrees: Worktree[];
  /** Its worktrees are shown (T-9); collapsed by default. */
  expanded?: boolean;
  /** Why it waits (input): the harness's message, e.g. the permission it asks for. */
  detail?: string;
  last_prompt?: string;
  /** Branch of its own worktree, also when that worktree has no changes. */
  branch?: string | null;
}

export interface Section {
  name: string;
  folded: boolean;
  sessions: Session[];
}

export interface Repo {
  name: string;
  root: string | null;
  folded: boolean;
  sessions: Session[];
  untracked: Session[];
  idle: Worktree[];
}

export interface Conversation {
  harness: string;
  id: string;
  title: string;
  modified: number;
  live: State | null;
}

export interface HistoryWorktree {
  path: string;
  name: string;
  live: boolean;
  folded: boolean;
  conversations: Conversation[];
  older: number;
}

export interface HistoryRepo {
  name: string;
  root: string;
  live: boolean;
  folded: boolean;
  worktrees: HistoryWorktree[];
}

export interface Snapshot {
  generated: number;
  default_harness: string;
  installed: string[];
  sections: Section[];
  repos: Repo[];
  all_sessions: HistoryRepo[] | null;
  all_sessions_folded: boolean;
  messages: string[];
}

export interface PaneScreen {
  pane: string;
  cols: number;
  rows: number;
  cursor_x: number;
  cursor_y: number;
  screen: string;
}

export interface DiffLine {
  kind: "+" | "-" | " ";
  old: number | null;
  new: number | null;
  text: string;
}
export interface Hunk {
  old_start: number;
  new_start: number;
  lines: DiffLine[];
}
export interface FileDiff {
  path: string;
  old_path: string | null;
  status: string;
  added: number;
  removed: number;
  hunks: Hunk[];
}
export interface Note {
  worktree: string;
  file: string;
  start: number;
  end: number;
  text: string;
}
export interface Review {
  worktree: string;
  base: string;
  target: string | null;
  files: FileDiff[];
  notes: Note[];
}

export interface CleanupItem {
  worktree: string;
  how: How;
  removable: boolean;
  reason: string;
}
export interface CleanupPlan {
  items: CleanupItem[];
  can_close_session: boolean;
  nothing: string | null;
}

/** Everything a client can ask: { method, params } as in `Call` of model.rs. */
export type Call =
  | { method: "snapshot" }
  | { method: "subscribe" }
  | { method: "refresh" }
  | { method: "fold"; params: { key: string; folded: boolean } }
  | { method: "jump"; params: { session: string; client: string | null } }
  | { method: "jump_pane"; params: { pane: string; client: string | null } }
  | { method: "resume"; params: { harness: string; id: string; cwd: string; client: string | null } }
  | {
      method: "start";
      params: { worktree: string; harness: string | null; new_conversation: boolean; client: string | null };
    }
  | {
      method: "new_worktree";
      params: { repo: string; branch: string; harness: string | null; client: string | null };
    }
  | { method: "review"; params: { worktree: string; owner: string | null } }
  | { method: "side_by_side"; params: { worktree: string; client: string | null } }
  | { method: "open_file"; params: { worktree: string; file: string; line: number; client: string | null } }
  | {
      method: "add_note";
      params: { owner: string; worktree: string; file: string; start: number; end: number; text: string };
    }
  | { method: "notes"; params: { owner: string } }
  | { method: "notes_message"; params: { owner: string; worktree: string | null } }
  | { method: "send_notes"; params: { session: string; force: boolean } }
  | { method: "cleanup_plan"; params: { session: string | null; worktree: string | null; repo?: string | null } }
  | { method: "cleanup_run"; params: { session: string | null; worktrees: string[]; close_session: boolean } }
  | { method: "section_new"; params: { name: string } }
  | { method: "section_rename"; params: { from: string; to: string } }
  | { method: "section_delete"; params: { name: string } }
  | { method: "section_move"; params: { session: string; section: string | null } }
  | { method: "watch"; params: { pane: string } }
  | { method: "unwatch"; params: { pane: string } }
  | { method: "keys"; params: { pane: string; data: string } }
  | { method: "resize"; params: { pane: string; cols: number; rows: number } }
  | { method: "scroll"; params: { pane: string; lines: number } }
  | { method: "stats" }
  | { method: "stop" };

export interface Response {
  id: number;
  ok: boolean;
  result?: unknown;
  error?: string;
}

/** Pushed after subscribe. `output`/`closed` carry `pane`; `output` also base64 `data`. */
export interface SlipwayEvent {
  event: string;
  what: string[];
  pane?: string;
  data?: string;
}

// ---- base64 of bytes (keys and pane output travel as base64) ----

export function bytesToBase64(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(s);
}

export function base64ToBytes(b64: string): Uint8Array {
  const s = atob(b64);
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
}

/** What a terminal sends for typed text (xterm's onData gives a JS string). */
export function textToBase64(text: string): string {
  return bytesToBase64(new TextEncoder().encode(text));
}

// ---- the client ----

/** A line-based connection: the Tauri bridge, or a WebSocket in the dev relay. */
export interface Transport {
  send(line: string): void;
  onLine(cb: (line: string) => void): void;
  onClose(cb: (reason: string) => void): void;
  close(): void;
}

type Pending = {
  resolve: (v: unknown) => void;
  reject: (e: Error) => void;
  timer: ReturnType<typeof setTimeout>;
};

export class SlipwayClient {
  private nextId = 1;
  private pending = new Map<number, Pending>();
  private listeners = new Set<(e: SlipwayEvent) => void>();
  private closeListeners = new Set<(reason: string) => void>();
  closed = false;

  constructor(
    private transport: Transport,
    private timeoutMs = 20000,
  ) {
    transport.onLine((l) => this.onLine(l));
    transport.onClose((r) => this.finish(r));
  }

  /** Sends a call; resolves with the result, rejects with the server's error text. */
  request<T = unknown>(call: Call): Promise<T> {
    if (this.closed) return Promise.reject(new Error("not connected"));
    const id = this.nextId++;
    const line = JSON.stringify({ id, ...call });
    return new Promise<T>((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`no answer to ${call.method} within ${this.timeoutMs / 1000}s`));
      }, this.timeoutMs);
      this.pending.set(id, { resolve: resolve as (v: unknown) => void, reject, timer });
      try {
        this.transport.send(line);
      } catch (e) {
        clearTimeout(timer);
        this.pending.delete(id);
        reject(e instanceof Error ? e : new Error(String(e)));
      }
    });
  }

  /** Server events. Returns the unsubscribe function. */
  onEvent(cb: (e: SlipwayEvent) => void): () => void {
    this.listeners.add(cb);
    return () => this.listeners.delete(cb);
  }

  onClose(cb: (reason: string) => void): () => void {
    this.closeListeners.add(cb);
    return () => this.closeListeners.delete(cb);
  }

  close() {
    this.finish("disconnected");
    this.transport.close();
  }

  private onLine(line: string) {
    const text = line.trim();
    if (!text) return;
    let msg: Record<string, unknown>;
    try {
      msg = JSON.parse(text);
    } catch {
      return;
    }
    if (typeof msg.event === "string") {
      for (const l of [...this.listeners]) l(msg as unknown as SlipwayEvent);
      return;
    }
    if (typeof msg.id === "number") {
      const p = this.pending.get(msg.id);
      if (!p) return;
      this.pending.delete(msg.id);
      clearTimeout(p.timer);
      const r = msg as unknown as Response;
      if (r.ok) p.resolve(r.result ?? null);
      else p.reject(new Error(r.error ?? "request failed"));
    }
  }

  private finish(reason: string) {
    if (this.closed) return;
    this.closed = true;
    for (const [, p] of this.pending) {
      clearTimeout(p.timer);
      p.reject(new Error(reason));
    }
    this.pending.clear();
    for (const l of [...this.closeListeners]) l(reason);
  }
}
