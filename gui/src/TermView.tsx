import { Terminal } from "@xterm/xterm";
import { useEffect, useRef, useState } from "react";
import { termTheme } from "./palettes";
import { base64ToBytes, textToBase64, type SlipwayClient, type PaneScreen } from "./protocol";

const FONT = '"CaskaydiaMono Nerd Font", "CaskaydiaCove Nerd Font", Menlo, monospace';
/** capture-pane output → what xterm shows: CRLF line ends, no trailing newline, cursor put back (ST-1). */
export function screenToTerminal(s: PaneScreen): string {
  const body = s.screen.replace(/\r?\n$/, "").replace(/\r?\n/g, "\r\n");
  return "\x1b[0m\x1b[2J\x1b[H" + body + "\x1b[0m" + `\x1b[${s.cursor_y + 1};${s.cursor_x + 1}H`;
}

export function TermView({ client, pane, fit, insert, theme, onClosed, onKey, onActivate }: {
  client: SlipwayClient; pane: string; fit: boolean; insert: boolean; theme: string;
  onClosed: () => void;
  /** First look at every key: true = the app took it (⌃q, ⌃\\ ⌃n, ⌘K), the session does not get it. */
  onKey: (e: KeyboardEvent) => boolean;
  /** The terminal was clicked: type into it. */
  onActivate: () => void;
}) {
  const wrap = useRef<HTMLDivElement>(null);
  const termRef = useRef<Terminal | null>(null);
  const sizeRef = useRef<{ cols: number; rows: number } | null>(null);
  const [status, setStatus] = useState<"loading" | "live" | "closed" | string>("loading");
  const fitRef = useRef(fit);
  fitRef.current = fit;
  const keyRef = useRef(onKey);
  keyRef.current = onKey;
  const insertRef = useRef(insert);
  insertRef.current = insert;

  /** Cell size at the current font, from the rendered screen. */
  const cell = (term: Terminal) => {
    const screen = term.element?.querySelector(".xterm-screen") as HTMLElement | null;
    if (!screen || !screen.offsetWidth) return null;
    return { w: screen.offsetWidth / term.cols, h: screen.offsetHeight / term.rows };
  };

  const settling = useRef(true);
  const layout = () => {
    const term = termRef.current, host = wrap.current;
    if (!term || !host || settling.current) return;
    const aw = host.clientWidth - 24, ah = host.clientHeight - 20;
    const c = cell(term);
    if (!c || aw <= 0 || ah <= 0) return;
    if (fitRef.current) {
      // Fit the pane to the window at the current font size (ST-4).
      const cols = Math.max(20, Math.floor(aw / c.w)), rows = Math.max(5, Math.floor(ah / c.h));
      if (cols !== term.cols || rows !== term.rows) {
        term.resize(cols, rows);
        void client.request({ method: "resize", params: { pane, cols, rows } }).catch(() => {});
      }
    } else {
      // Scale the font so the pane's own size fits the window.
      const size = (term.options.fontSize ?? 13) * Math.min(aw / (c.w * term.cols), ah / (c.h * term.rows));
      const next = Math.max(6, Math.min(22, Math.floor(size * 2) / 2));
      if (next !== term.options.fontSize) term.options.fontSize = next;
    }
  };

  useEffect(() => {
    let alive = true, ready = false;
    settling.current = true;
    const queue: Uint8Array[] = [];
    const term = new Terminal({
      cols: 80, rows: 24, fontFamily: FONT, fontSize: 13, theme: termTheme(theme), cursorBlink: true,
      scrollback: 0, allowProposedApi: true, convertEol: false,
      // Frames from the server start with CSI 8 t when the pane's size changed.
      windowOptions: { setWinSizeChars: true },
    });
    termRef.current = term;
    term.open(wrap.current!);
    const off = client.onEvent((e) => {
      if (e.pane !== pane) return;
      if (e.event === "output" && e.data) {
        const bytes = base64ToBytes(e.data);
        if (ready) term.write(bytes);
        else queue.push(bytes);
      } else if (e.event === "closed") {
        setStatus("closed");
        onClosed();
      }
    });
    // The app keeps ⌃q, ⌃[ and ⌃\ ⌃n (leave INSERT) and ⌘K; every other key goes to the session, Esc included.
    term.attachCustomKeyEventHandler((e) => {
      if (e.type === "keydown" && keyRef.current(e)) { e.preventDefault(); return false; }
      return true;
    });
    // The wheel scrolls the pane's own history in tmux (ST-6); the terminal
    // here has none, and would otherwise turn the wheel into ↑/↓ keys.
    let wheel = 0, wheelBusy = false;
    const flushWheel = () => {
      const c = cell(term);
      const lines = Math.trunc(wheel / Math.max(8, c?.h ?? 16));
      if (!lines || wheelBusy) return;
      wheel -= lines * Math.max(8, c?.h ?? 16);
      wheelBusy = true;
      void client.request({ method: "scroll", params: { pane, lines } })
        .catch(() => {})
        .finally(() => { wheelBusy = false; flushWheel(); });
    };
    term.attachCustomWheelEventHandler((e) => {
      wheel += e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
      flushWheel();
      return false;
    });
    const repaint = () => requestAnimationFrame(() => { try { term.refresh(0, term.rows - 1); } catch { /* disposed */ } });
    const resized = term.onResize(() => { layout(); repaint(); });
    const typed = term.onData((d) => void client.request({ method: "keys", params: { pane, data: textToBase64(d) } }).catch(() => {}));
    client.request<PaneScreen>({ method: "watch", params: { pane } })
      .then((scr) => {
        if (!alive) return;
        sizeRef.current = { cols: scr.cols, rows: scr.rows };
        term.resize(scr.cols, scr.rows);
        term.write(screenToTerminal(scr), () => {
          for (const q of queue.splice(0)) term.write(q);
          ready = true;
          settling.current = false;
          setStatus("live");
          layout();
          repaint();
          if (insertRef.current) term.focus();
        });
      })
      .catch((e: Error) => alive && setStatus(e.message));
    const ro = new ResizeObserver(() => layout());
    ro.observe(wrap.current!);
    void document.fonts?.ready.then(layout);
    return () => {
      alive = false;
      off();
      typed.dispose();
      resized.dispose();
      ro.disconnect();
      // Give the session's tmux window its own size back (ST-4).
      if (fitRef.current) void client.request({ method: "resize", params: { pane, cols: 0, rows: 0 } }).catch(() => {});
      void client.request({ method: "unwatch", params: { pane } }).catch(() => {});
      term.dispose();
      termRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [client, pane]);

  // INSERT mode types into the session; leaving it gives the keys back to the app.
  useEffect(() => {
    const term = termRef.current;
    if (!term) return;
    if (insert) term.focus(); else term.blur();
  }, [insert]);
  useEffect(() => { if (termRef.current) termRef.current.options.theme = termTheme(theme); }, [theme]);

  useEffect(() => {
    const term = termRef.current;
    if (!term) return;
    if (!fit) {
      void client.request({ method: "resize", params: { pane, cols: 0, rows: 0 } }).catch(() => {});
      if (sizeRef.current) term.resize(sizeRef.current.cols, sizeRef.current.rows);
    }
    layout();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fit]);

  return (
    <div className="term-wrap" onMouseDown={onActivate}>
      {status !== "live" && status !== "loading" && (
        <div className="placeholder" style={{ flex: "none", padding: 14 }}>
          {status === "closed" ? "The pane closed." : status}
        </div>
      )}
      <div className="term-host" ref={wrap} style={{ display: status === "closed" || (status !== "live" && status !== "loading") ? "none" : undefined }} />
    </div>
  );
}
