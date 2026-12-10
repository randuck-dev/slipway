import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { actionForKey, actionsFor, type ActionId } from "./actions";
import { ConfirmDialog, CleanupDialog, HelpDialog, PickDialog, PromptDialog, SettingsDialog } from "./Dialogs";
import { ContextMenu } from "./ContextMenu";
import { summarize } from "./format";
import { AtlasClient, type CleanupPlan, type Snapshot } from "./protocol";
import { ReviewView } from "./ReviewView";
import { buildRows, findSession, locate, notesOwner, rowFold, rowWorktreePath, type Row } from "./rows";
import { Tree } from "./Sidebar";
import { TermView } from "./TermView";
import { loadSettings, openTransport, openUrl, saveSettings, type Settings } from "./transport";

type View =
  | { mode: "none" }
  | { mode: "term"; pane: string; label: string; key: string }
  | { mode: "text"; title: string; text: string; key: string }
  | { mode: "review"; worktree: string; owner: string; name: string };

type Dialog =
  | { t: "prompt"; title: string; label: string; initial?: string; submit: string;
      harnesses?: { options: string[]; allowDefault: boolean; initial: string } | null;
      onSubmit: (v: string, harness: string | null) => void }
  | { t: "confirm"; text: string; yes: string; danger?: boolean; onYes: () => void }
  | { t: "pick"; title: string; items: string[]; onPick: (i: number) => void }
  | { t: "cleanup"; plan: CleanupPlan; session: string | null }
  | { t: "settings" }
  | { t: "help" };

type Conn = { status: "connecting" | "online" | "offline"; error?: string };
type Msg = { kind: "info" | "warn"; text: string };

export function App() {
  const [settings, setSettings] = useState<Settings>(loadSettings);
  const [client, setClient] = useState<AtlasClient | null>(null);
  const [conn, setConn] = useState<Conn>({ status: "connecting" });
  const [snap, setSnap] = useState<Snapshot | null>(null);
  const [filter, setFilter] = useState("");
  const [cursor, setCursor] = useState<{ key: string; parent: string | null; index: number }>({ key: "", parent: null, index: 0 });
  const [view, setView] = useState<View>({ mode: "none" });
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; row: number } | null>(null);
  const [msg, setMsg] = useState<Msg | null>(null);
  // Fill the window with the session by default; the choice is remembered.
  const [fit, setFitState] = useState(() => localStorage.getItem("atlas.fit") !== "0");
  const setFit = (f: boolean) => { localStorage.setItem("atlas.fit", f ? "1" : "0"); setFitState(f); };
  const [now, setNow] = useState(() => Math.floor(Date.now() / 1000));
  const [notesTick, setNotesTick] = useState(0);
  const [width, setWidth] = useState(() => Number(localStorage.getItem("atlas.sidebarWidth")) || 340);
  const [drag, setDrag] = useState(false);
  const treeRef = useRef<HTMLDivElement>(null);
  const filterRef = useRef<HTMLInputElement>(null);
  const msgTimer = useRef<ReturnType<typeof setTimeout>>(undefined);

  const say = useCallback((kind: Msg["kind"], text: string) => {
    setMsg({ kind, text });
    clearTimeout(msgTimer.current);
    msgTimer.current = setTimeout(() => setMsg(null), kind === "warn" ? 9000 : 4000);
  }, []);

  // ---- connection and snapshot (G-4: refetch only when the server says something changed) ----
  const fetching = useRef({ busy: false, dirty: false });
  const refetch = useCallback((c: AtlasClient) => {
    const f = fetching.current;
    if (f.busy) { f.dirty = true; return; }
    f.busy = true;
    c.request<Snapshot>({ method: "snapshot" })
      .then((s) => setSnap(s))
      .catch((e: Error) => say("warn", e.message))
      .finally(() => { f.busy = false; if (f.dirty) { f.dirty = false; refetch(c); } });
  }, [say]);

  // A lost connection (a server restart, an upgrade, A-7) is retried by itself.
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    let dead = false, c: AtlasClient | null = null;
    const again = () => setTimeout(() => { if (!dead) setRetry((n) => n + 1); }, 1500);
    setConn({ status: "connecting" });
    openTransport(settings)
      .then(async (t) => {
        if (dead) return t.close();
        c = new AtlasClient(t);
        c.onClose((r) => { if (!dead) { setConn({ status: "offline", error: r }); setClient(null); again(); } });
        c.onEvent((e) => {
          if (e.event !== "changed") return;
          refetch(c!);
          if (e.what.includes("notes")) setNotesTick((n) => n + 1);
        });
        await c.request({ method: "subscribe" });
        setClient(c);
        setConn({ status: "online" });
        refetch(c);
      })
      .catch((e: Error) => { if (!dead) { setConn({ status: "offline", error: e.message }); again(); } });
    return () => { dead = true; c?.close(); setClient(null); };
  }, [settings, refetch, retry]);

  useEffect(() => { const t = setInterval(() => setNow(Math.floor(Date.now() / 1000)), 15000); return () => clearInterval(t); }, []);

  // ---- rows and cursor ----
  const rows = useMemo(() => (snap ? buildRows(snap, filter) : []), [snap, filter]);
  const idx = locate(rows, cursor.key ? cursor : null, cursor.index);
  const row: Row | undefined = rows[idx];
  useEffect(() => {
    if (row && row.key !== cursor.key) setCursor({ key: row.key, parent: row.parent, index: idx });
    else if (row && idx !== cursor.index) setCursor((c) => ({ ...c, index: idx }));
  }, [row, idx, cursor.key, cursor.index]);
  const select = (i: number) => { const r = rows[i]; if (r) setCursor({ key: r.key, parent: r.parent, index: i }); };

  const call = useCallback(async <T,>(c: Parameters<AtlasClient["request"]>[0]): Promise<T | undefined> => {
    if (!client) { say("warn", "not connected"); return undefined; }
    try { return (await client.request<T>(c)) as T; }
    catch (e) { say("warn", (e as Error).message); return undefined; }
  }, [client, say]);

  const refresh = () => { if (client) refetch(client); };

  // ---- viewing ----
  // Every ⏎ on a session moves focus into its terminal, also when it's already shown (VW-3).
  const [focusTick, setFocusTick] = useState(0);
  const showPane = (pane: string, label: string, key: string) => {
    setView({ mode: "term", pane, label, key });
    setFocusTick((n) => n + 1);
  };
  const showSession = (s: { id: string; pane: string | null; background: boolean; harness: string; title: string }, key: string) => {
    if (s.pane) showPane(s.pane, s.title || s.id, key);
    else setView({ mode: "text", key, title: s.title || s.id, text: s.background
      ? "A background session has no pane. Attach through its harness, e.g. " + s.harness + " attach " + s.id + "."
      : "This session has no pane to show." });
  };
  const viewedKey = view.mode === "term" || view.mode === "text" ? view.key : view.mode === "review" ? "review" : null;

  // ---- actions (the same calls as the TUI, src/tui/actions.rs) ----
  const setFold = async (r: Row, folded: boolean) => { if (await call({ method: "fold", params: { key: r.key, folded } }) !== undefined) refresh(); };

  const askHarness = (title: string, then: (h: string) => void) => {
    const installed = snap?.installed ?? [];
    if (installed.length <= 1) return then(installed[0] ?? snap?.default_harness ?? "claude");
    const items = [snap!.default_harness, ...installed.filter((h) => h !== snap!.default_harness)];
    setDialog({ t: "pick", title, items, onPick: (i) => { setDialog(null); then(items[i]!); } });
  };

  const newWorktree = (r: Row, ask: boolean) => {
    if (!r.repo || !snap) return say("warn", "n: no repo here");
    const installed = snap.installed;
    const repo = r.repo;
    setDialog({
      t: "prompt", title: "New worktree", label: "Branch name", submit: "Create",
      harnesses: installed.length > 1 ? { options: installed, allowDefault: !ask, initial: ask ? snap.default_harness : "" } : null,
      onSubmit: async (branch, harness) => {
        setDialog(null);
        say("info", "creating " + branch + " …");
        const a = await call<{ pane?: string } | null>({ method: "new_worktree", params: { repo, branch, harness, client: null } });
        refresh();
        if (a === undefined) return;
        say("info", "created " + branch);
        if (a?.pane) showPane(a.pane, branch, "pane:" + a.pane);
      },
    });
  };

  const startWorktree = async (path: string, harness: string | null) => {
    const a = await call({ method: "start", params: { worktree: path, harness, new_conversation: harness !== null, client: null } });
    if (a !== undefined) say("info", summarize(a, "started"));
    refresh();
  };

  const sendNotes = async (sessionId: string, force: boolean) => {
    if (!client) return;
    try {
      await client.request({ method: "send_notes", params: { session: sessionId, force } });
      say("info", "notes sent");
      refresh();
    } catch (e) {
      const m = (e as Error).message;
      if (!force && m.includes("session is")) setDialog({ t: "confirm", text: m + ". Send anyway?", yes: "Send anyway", onYes: () => { setDialog(null); void sendNotes(sessionId, true); } });
      else say("warn", m);
    }
  };

  const cleanup = async (r: Row) => {
    const k = r.kind;
    const [session, worktree] = k.type === "session" ? [k.session.id, null] : k.type === "worktree" && k.owner === null ? [null, k.wt.path] : [null, null];
    if (!session && !worktree) return;
    const plan = await call<CleanupPlan>({ method: "cleanup_plan", params: { session, worktree } });
    if (!plan) return;
    if (plan.nothing) return say("info", plan.nothing);
    setDialog({ t: "cleanup", plan, session });
  };

  const sectionPrompt = (title: string, initial: string, submit: (name: string) => void) =>
    setDialog({ t: "prompt", title, label: "Name", initial, submit: "OK", onSubmit: (v) => { setDialog(null); submit(v); } });

  const act = async (id: ActionId, r: Row | undefined) => {
    setMenu(null);
    if (id === "new_section") return sectionPrompt("New section", "", async (name) => { await call({ method: "section_new", params: { name } }); refresh(); });
    if (!r) return;
    const k = r.kind;
    const path = rowWorktreePath(r);
    switch (id) {
      case "fold": { const f = rowFold(r); if (f) await setFold(r, !f.folded); return; }
      case "open":
        if (k.type === "session" || k.type === "untracked") return showSession(k.session, r.key);
        if (k.type === "worktree") return setView({ mode: "review", worktree: k.wt.path, owner: notesOwner(k.owner, k.wt.path), name: k.wt.name });
        if (k.type === "conversation") {
          if (k.conv.live) { const s = snap && findSession(snap, k.conv.id); if (s) return showSession(s, "session:" + s.id); return say("warn", "that session has no row here"); }
          const a = await call<{ pane?: string } | null>({ method: "resume", params: { harness: k.conv.harness, id: k.conv.id, cwd: k.cwd, client: null } });
          refresh();
          if (a?.pane) showPane(a.pane, k.conv.title, "pane:" + a.pane);
          return;
        }
        if (rowFold(r)) return act("fold", r);
        return;
      case "new": return newWorktree(r, false);
      case "new_ask": return newWorktree(r, true);
      case "start": if (path && (k.type === "all_worktree" || (k.type === "worktree" && k.owner === null))) await startWorktree(path, null); return;
      case "start_new":
        if (path && (k.type === "all_worktree" || (k.type === "worktree" && k.owner === null))) askHarness("Harness", (h) => void startWorktree(path, h));
        return;
      case "side_by_side": if (path) { const a = await call({ method: "side_by_side", params: { worktree: path, client: null } }); if (a !== undefined) say("info", "opened side by side in tmux"); } return;
      case "open_pr": if (k.type === "worktree") { if (k.wt.pr) await openUrl(k.wt.pr.url).catch((e) => say("warn", String(e))); else say("warn", "no PR for this worktree"); } return;
      case "copy_notes":
        if (k.type === "worktree") {
          const v = await call<unknown>({ method: "notes_message", params: { owner: notesOwner(k.owner, k.wt.path), worktree: k.wt.path } });
          const text = summarize(v, "");
          if (!text) return say("warn", "no notes on this worktree");
          try { await navigator.clipboard.writeText(text); say("info", "notes copied"); } catch (e) { say("warn", "cannot copy: " + String(e)); }
        }
        return;
      case "send_notes": if (k.type === "session") await sendNotes(k.session.id, false); return;
      case "move":
        if (k.type !== "session" || !snap) return say("warn", "m: only on a session");
        { const names = snap.sections.map((s) => s.name); const items = [...names, "new section…", "no section"]; const sid = k.session.id;
          setDialog({ t: "pick", title: "Move to section", items, onPick: (i) => {
            setDialog(null);
            const move = async (section: string | null) => { await call({ method: "section_move", params: { session: sid, section } }); refresh(); };
            if (i < names.length) void move(names[i]!);
            else if (i === names.length) sectionPrompt("New section", "", async (name) => { if (await call({ method: "section_new", params: { name } }) !== undefined) await move(name); });
            else void move(null);
          } }); }
        return;
      case "rename": if (k.type === "section") { const from = k.name; sectionPrompt("Rename section", from, async (to) => { await call({ method: "section_rename", params: { from, to } }); refresh(); }); } return;
      case "delete": if (k.type === "section") { const name = k.name; setDialog({ t: "confirm", text: 'Delete section "' + name + '"? Its sessions go back to their repos.', yes: "Delete", danger: true, onYes: async () => { setDialog(null); await call({ method: "section_delete", params: { name } }); refresh(); } }); } return;
      case "cleanup": return cleanup(r);
    }
  };

  const runCleanup = async (d: Extract<Dialog, { t: "cleanup" }>, worktrees: string[], closeSession: boolean) => {
    setDialog(null);
    const a = await call({ method: "cleanup_run", params: { session: d.session, worktrees, close_session: closeSession } });
    if (a !== undefined) say("info", summarize(a, "cleaned up"));
    if (closeSession) setView((v) => (v.mode === "term" || v.mode === "text" ? { mode: "none" } : v));
    refresh();
  };

  // ---- keys (T-6), with the tree focused ----
  const onTreeKey = (e: React.KeyboardEvent) => {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    const k = e.key;
    const go = (d: number) => select(Math.max(0, Math.min(rows.length - 1, idx + d)));
    if (k === "j" || k === "ArrowDown") go(1);
    else if (k === "k" || k === "ArrowUp") go(-1);
    else if (k === "g") select(0);
    else if (k === "G") select(rows.length - 1);
    else if (k === "Enter") void act("open", row);
    else if ((k === "h" || k === "ArrowLeft") && row) {
      const f = rowFold(row);
      if (f && !f.folded) void setFold(row, true);
      else if (row.parent) { const p = rows.findIndex((r) => r.key === row.parent); if (p >= 0) select(p); }
    } else if ((k === "l" || k === "ArrowRight") && row) { const f = rowFold(row); if (f?.folded) void setFold(row, false); }
    else if (k === "r") { void call({ method: "refresh" }).then(refresh); }
    else if (k === "/") filterRef.current?.focus();
    else if (k === "?") setDialog({ t: "help" });
    else if (k === "Escape" && filter) setFilter("");
    else { const a = actionForKey(k); if (!a) return; if (!actionsFor(row).some((x) => x.id === a)) return; void act(a, row); }
    e.preventDefault();
  };
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement;
      if (e.key === "Escape" && view.mode === "review" && !dialog && t.tagName !== "TEXTAREA" && t.tagName !== "INPUT") { setView({ mode: "none" }); treeRef.current?.focus(); }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [view.mode, dialog]);

  const startDrag = (e: React.MouseEvent) => {
    e.preventDefault();
    setDrag(true);
    const move = (ev: MouseEvent) => setWidth(Math.max(240, Math.min(ev.clientX, window.innerWidth - 400)));
    const up = () => { setDrag(false); window.removeEventListener("mousemove", move); window.removeEventListener("mouseup", up); };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };
  useEffect(() => { localStorage.setItem("atlas.sidebarWidth", String(width)); }, [width]);

  const saveAndReconnect = (s: Settings) => { saveSettings(s); setSettings(s); setDialog(null); };

  const hint = row ? actionsFor(row).filter((a) => a.id !== "new_ask" && a.id !== "new_section").slice(0, 6) : [];
  const messages = snap?.messages ?? [];
  const closeDialog = () => { setDialog(null); treeRef.current?.focus(); };

  return (
    <div className="app">
      <div className="sidebar" style={{ width }}>
        <div className="toolbar">
          <input ref={filterRef} className="filter" placeholder="filter  ( / )" value={filter} spellCheck={false}
            onChange={(e) => setFilter(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Escape") { setFilter(""); treeRef.current?.focus(); } else if (e.key === "Enter") treeRef.current?.focus(); }} />
          <button className="btn icon" title="New worktree (n)" disabled={!row?.repo} onClick={() => act("new", row)}>＋</button>
          <button className="btn icon" title="Refresh (r)" onClick={() => void call({ method: "refresh" }).then(refresh)}>↻</button>
          <button className="btn icon" title="Connection settings" onClick={() => setDialog({ t: "settings" })}>⚙</button>
        </div>
        <div className="hint">{hint.map((a, i) => <span key={a.id}>{i ? "  " : ""}<b>{a.key}</b> {a.label.toLowerCase()}</span>)}</div>
        {snap ? (
          <Tree rows={rows} cursor={idx} viewedKey={viewedKey} now={now} defaultHarness={snap.default_harness} treeRef={treeRef}
            onSelect={select} onToggle={(i) => rows[i] && void act("fold", rows[i])}
            onActivate={(i) => rows[i] && void act("open", rows[i])}
            onMenu={(i, x, y) => { select(i); setMenu({ x, y, row: i }); }} onKeyDown={onTreeKey} />
        ) : (
          <div className="placeholder">{conn.status === "offline" ? "not connected" : "connecting…"}</div>
        )}
        <div className="status">
          <span className={"dot " + conn.status} title={conn.status} />
          <span className={"msg " + (msg?.kind ?? (conn.status === "offline" ? "warn" : ""))} title={msg?.text ?? messages.join("\n")}>
            {msg?.text ?? (conn.status === "offline" ? conn.error ?? "offline" : messages.join(" · ") || (settings.remote ? "remote: " + settings.remote : "local"))}
          </span>
          {conn.status === "offline" && <button className="btn" onClick={() => setSettings({ ...settings })}>Reconnect</button>}
        </div>
      </div>
      <div className={"splitter" + (drag ? " drag" : "")} onMouseDown={startDrag} />
      <div className="main">
        <MainPane view={view} client={client} fit={fit} setFit={setFit} notesTick={notesTick} say={say}
          close={() => { setView({ mode: "none" }); treeRef.current?.focus(); }}
          leave={() => treeRef.current?.focus()} focusTick={focusTick} />
      </div>
      {menu && rows[menu.row] && <ContextMenu x={menu.x} y={menu.y} items={actionsFor(rows[menu.row])} onPick={(id) => void act(id, rows[menu.row])} onClose={() => setMenu(null)} />}
      {dialog?.t === "prompt" && <PromptDialog {...dialog} onClose={closeDialog} />}
      {dialog?.t === "confirm" && <ConfirmDialog {...dialog} onClose={closeDialog} />}
      {dialog?.t === "pick" && <PickDialog {...dialog} onClose={closeDialog} />}
      {dialog?.t === "cleanup" && <CleanupDialog plan={dialog.plan} hasSession={!!dialog.session} onRun={(w, c) => void runCleanup(dialog, w, c)} onClose={closeDialog} />}
      {dialog?.t === "settings" && <SettingsDialog settings={settings} onSave={saveAndReconnect} onClose={closeDialog} />}
      {dialog?.t === "help" && <HelpDialog onClose={closeDialog} />}
    </div>
  );
}

function MainPane(p: { view: View; client: AtlasClient | null; fit: boolean; setFit: (f: boolean) => void; notesTick: number; say: (k: "info" | "warn", t: string) => void; close: () => void; leave: () => void; focusTick: number }) {
  const v = p.view;
  if (v.mode === "none" || !p.client) {
    return <div className="placeholder"><div><div className="big">atlas</div>⏎ on a session shows it here. ⏎ on a worktree opens its review.</div></div>;
  }
  if (v.mode === "text") {
    return <><div className="main-head"><span className="name">{v.title}</span></div><div className="placeholder">{v.text}</div></>;
  }
  if (v.mode === "review") {
    return (
      <>
        <div className="main-head"><span className="name">Review</span><span>{v.name}</span><span className="sp" />
          <div className="tools"><button className="btn" onClick={p.close}>Close (Esc)</button></div></div>
        <ReviewView client={p.client} worktree={v.worktree} owner={v.owner} refreshKey={p.notesTick} onError={(m) => p.say("warn", m)} />
      </>
    );
  }
  return (
    <>
      <div className="main-head"><span className="name">{v.label}</span><span className="muted">{v.pane}</span><span className="sp" />
        <div className="tools">
          <span className="subtle" title="Back to the sidebar">⌃q sidebar</span>
          <label className="subtle" title="Resize the pane to this window instead of scaling the font"><input type="checkbox" checked={p.fit} onChange={(e) => p.setFit(e.target.checked)} /> fit pane to window</label>
        </div></div>
      <TermView key={v.pane} client={p.client} pane={v.pane} fit={p.fit} onClosed={() => {}} onLeave={p.leave} focusTick={p.focusTick} />
    </>
  );
}
