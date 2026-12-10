import type { Transport } from "./protocol";

export interface Settings {
  remote: string;
  atlasBin: string;
}

export function loadSettings(): Settings {
  try {
    const s = JSON.parse(localStorage.getItem("atlas.settings") ?? "{}");
    return { remote: String(s.remote ?? ""), atlasBin: String(s.atlasBin ?? "") };
  } catch {
    return { remote: "", atlasBin: "" };
  }
}

export function saveSettings(s: Settings) {
  localStorage.setItem("atlas.settings", JSON.stringify(s));
}

export const inTauri = (): boolean => "__TAURI_INTERNALS__" in window;

/** Through the Rust shell: commands connect/send/disconnect and events atlas-line/atlas-closed. */
async function tauriTransport(s: Settings): Promise<Transport> {
  const { invoke } = await import("@tauri-apps/api/core");
  const { listen } = await import("@tauri-apps/api/event");
  const lineCbs: ((l: string) => void)[] = [];
  const closeCbs: ((r: string) => void)[] = [];
  const stderr: string[] = [];
  const unlisten = [
    await listen<string>("atlas-line", (e) => lineCbs.forEach((cb) => cb(e.payload))),
    await listen<string>("atlas-stderr", (e) => {
      stderr.push(e.payload);
      if (stderr.length > 5) stderr.shift();
    }),
    await listen<string>("atlas-closed", (e) => {
      const why = stderr.length ? `${e.payload}: ${stderr.join(" ")}` : e.payload;
      closeCbs.forEach((cb) => cb(why));
    }),
  ];
  let generation: number;
  try {
    generation = await invoke<number>("connect", { remote: s.remote || null, atlasBin: s.atlasBin || null });
  } catch (e) {
    unlisten.forEach((u) => u());
    throw new Error(String(e));
  }
  return {
    send: (line) => void invoke("send", { line }).catch((e) => closeCbs.forEach((cb) => cb(String(e)))),
    onLine: (cb) => void lineCbs.push(cb),
    onClose: (cb) => void closeCbs.push(cb),
    close: () => {
      unlisten.forEach((u) => u());
      // Only this connection: a newer one may already be running.
      void invoke("disconnect", { generation });
    },
  };
}

/** Dev only: a WebSocket to scripts/dev-relay.ts, which runs `atlas connect`. */
function wsTransport(): Promise<Transport> {
  const port = localStorage.getItem("atlas.relayPort") ?? "7421";
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(`ws://127.0.0.1:${port}`);
    const lineCbs: ((l: string) => void)[] = [];
    const closeCbs: ((r: string) => void)[] = [];
    ws.onmessage = (e) => String(e.data).split("\n").forEach((l) => l && lineCbs.forEach((cb) => cb(l)));
    ws.onclose = () => closeCbs.forEach((cb) => cb("connection closed"));
    ws.onerror = () => reject(new Error(`no dev relay on 127.0.0.1:${port} (bun run relay)`));
    ws.onopen = () =>
      resolve({
        send: (l) => ws.send(l),
        onLine: (cb) => void lineCbs.push(cb),
        onClose: (cb) => void closeCbs.push(cb),
        close: () => ws.close(),
      });
  });
}

export function openTransport(s: Settings): Promise<Transport> {
  return inTauri() ? tauriTransport(s) : wsTransport();
}

export async function openUrl(url: string) {
  if (inTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("open_url", { url });
  } else {
    window.open(url, "_blank", "noopener");
  }
}
