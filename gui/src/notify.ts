// Things outside the window: the dock badge and a system notification. Tauri only; no-ops in a browser.
import { inTauri } from "./transport";

async function invokeShell(cmd: string, args: Record<string, unknown>) {
  if (!inTauri()) return;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke(cmd, args);
  } catch { /* best effort: no badge or notification is not worth a message */ }
}

/** The number of sessions that need you, on the dock icon (0 clears it). */
export function setBadge(count: number) { void invokeShell("set_badge", { count }); }

/** A system notification, for a session that starts waiting while the window is not focused. */
export function notifyOs(title: string, body: string) { void invokeShell("notify", { title, body }); }
