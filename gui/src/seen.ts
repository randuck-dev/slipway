// "Seen" finished sessions: a session that finished and was shown in the main pane for a moment is no longer
// "your turn" (it moves to the quiet Done group). Keyed by id + the time it entered its state, so a new
// finish counts again. Persisted in localStorage; entries expire.
import type { Session } from "./protocol";

export type SeenMap = Record<string, number>;

/** How long a finished session must be on screen to count as seen. */
export const SEEN_AFTER_MS = 3000;
const KEEP_S = 14 * 86400;
const KEY = "slipway.seen";

export const seenKey = (s: Pick<Session, "id" | "since">): string => s.id + ":" + s.since;

type Store = Pick<Storage, "getItem" | "setItem">;

export function pruneSeen(m: SeenMap, now: number): SeenMap {
  return Object.fromEntries(Object.entries(m).filter(([, t]) => now - t < KEEP_S));
}

export function loadSeen(now: number, store: Store | null = safeStore()): SeenMap {
  try {
    const v = JSON.parse(store?.getItem(KEY) ?? "{}");
    if (!v || typeof v !== "object" || Array.isArray(v)) return {};
    const ok: SeenMap = {};
    for (const [k, t] of Object.entries(v)) if (typeof t === "number") ok[k] = t;
    return pruneSeen(ok, now);
  } catch {
    return {};
  }
}

export function saveSeen(m: SeenMap, store: Store | null = safeStore()) {
  try { store?.setItem(KEY, JSON.stringify(m)); } catch { /* private mode */ }
}

function safeStore(): Store | null {
  try { return localStorage; } catch { return null; }
}
