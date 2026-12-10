import { Fragment, useEffect, useRef, useState, type ReactNode } from "react";
import type { CleanupPlan } from "./protocol";
import type { Settings } from "./transport";

export function Modal({ title, children, onClose }: { title: string; children: ReactNode; onClose: () => void }) {
  useEffect(() => {
    const esc = (e: KeyboardEvent) => { if (e.key === "Escape") onClose(); };
    window.addEventListener("keydown", esc);
    return () => window.removeEventListener("keydown", esc);
  }, [onClose]);
  return (
    <div className="overlay" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="dialog" role="dialog">
        <h3>{title}</h3>
        {children}
      </div>
    </div>
  );
}

export function PromptDialog(p: {
  title: string;
  label: string;
  initial?: string;
  /** When given, a harness select: "" means the server's default. */
  harnesses?: { options: string[]; allowDefault: boolean; initial: string } | null;
  submit: string;
  onSubmit: (value: string, harness: string | null) => void;
  onClose: () => void;
}) {
  const [value, setValue] = useState(p.initial ?? "");
  const [harness, setHarness] = useState(p.harnesses?.initial ?? "");
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => { ref.current?.select(); }, []);
  const go = () => value.trim() && p.onSubmit(value.trim(), harness || null);
  return (
    <Modal title={p.title} onClose={p.onClose}>
      <div className="field">
        <label>{p.label}</label>
        <input ref={ref} type="text" value={value} autoFocus spellCheck={false} onChange={(e) => setValue(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && go()} />
      </div>
      {p.harnesses && (
        <div className="field">
          <label>Harness</label>
          <select value={harness} onChange={(e) => setHarness(e.target.value)}>
            {p.harnesses.allowDefault && <option value="">(default)</option>}
            {p.harnesses.options.map((h) => <option key={h} value={h}>{h}</option>)}
          </select>
        </div>
      )}
      <div className="acts">
        <button className="btn" onClick={p.onClose}>Cancel</button>
        <button className="btn primary" onClick={go} disabled={!value.trim()}>{p.submit}</button>
      </div>
    </Modal>
  );
}

export function ConfirmDialog(p: { text: string; yes: string; danger?: boolean; onYes: () => void; onClose: () => void }) {
  const yes = useRef<HTMLButtonElement>(null);
  useEffect(() => { yes.current?.focus(); }, []);
  return (
    <Modal title="Confirm" onClose={p.onClose}>
      <p>{p.text}</p>
      <div className="acts">
        <button className="btn" onClick={p.onClose}>Cancel</button>
        <button ref={yes} className={"btn " + (p.danger ? "danger" : "primary")} onClick={p.onYes}>{p.yes}</button>
      </div>
    </Modal>
  );
}

export function PickDialog(p: { title: string; items: string[]; onPick: (i: number) => void; onClose: () => void }) {
  const [sel, setSel] = useState(0);
  return (
    <Modal title={p.title} onClose={p.onClose}>
      <div className="list" tabIndex={0} autoFocus ref={(el) => el?.focus()}
        onKeyDown={(e) => {
          if (e.key === "j" || e.key === "ArrowDown") setSel((s) => Math.min(s + 1, p.items.length - 1));
          else if (e.key === "k" || e.key === "ArrowUp") setSel((s) => Math.max(s - 1, 0));
          else if (e.key === "Enter") p.onPick(sel);
          else return;
          e.preventDefault();
        }}>
        {p.items.map((it, i) => (
          <div key={i} className={"item" + (i === sel ? " sel" : "")} onMouseEnter={() => setSel(i)} onClick={() => p.onPick(i)}>{it}</div>
        ))}
      </div>
    </Modal>
  );
}

export function CleanupDialog(p: {
  plan: CleanupPlan;
  hasSession: boolean;
  onRun: (worktrees: string[], closeSession: boolean) => void;
  onClose: () => void;
}) {
  const [on, setOn] = useState<Set<string>>(() => new Set(p.plan.items.filter((i) => i.removable).map((i) => i.worktree)));
  const [close, setClose] = useState(p.plan.can_close_session);
  const base = (path: string) => path.split("/").filter(Boolean).pop() ?? path;
  return (
    <Modal title="Clean up" onClose={p.onClose}>
      <div className="list">
        {p.plan.items.map((it) => (
          <label key={it.worktree} className={"item" + (it.removable ? "" : " off")} style={{ cursor: it.removable ? "pointer" : "default" }}>
            <input type="checkbox" disabled={!it.removable} checked={on.has(it.worktree)}
              onChange={(e) => setOn((s) => { const n = new Set(s); if (e.target.checked) n.add(it.worktree); else n.delete(it.worktree); return n; })} />
            <span title={it.worktree}>{base(it.worktree)}</span>
            <span className="why">{it.how} · {it.reason}</span>
          </label>
        ))}
      </div>
      {p.hasSession && p.plan.can_close_session && (
        <div className="field" style={{ marginTop: 10, flexDirection: "row", alignItems: "center", gap: 8 }}>
          <input id="closesess" type="checkbox" checked={close} onChange={(e) => setClose(e.target.checked)} />
          <label htmlFor="closesess">Close the session first</label>
        </div>
      )}
      <div className="acts">
        <button className="btn" onClick={p.onClose}>Cancel</button>
        <button className="btn danger" disabled={on.size === 0 && !(close && p.hasSession)} onClick={() => p.onRun([...on], close && p.hasSession)}>
          Clean up
        </button>
      </div>
    </Modal>
  );
}

export function SettingsDialog(p: { settings: Settings; onSave: (s: Settings) => void; onClose: () => void }) {
  const [remote, setRemote] = useState(p.settings.remote);
  const [bin, setBin] = useState(p.settings.atlasBin);
  return (
    <Modal title="Connection" onClose={p.onClose}>
      <div className="field">
        <label>Remote host (ssh name; empty = this machine)</label>
        <input type="text" value={remote} autoFocus spellCheck={false} placeholder="buildbox" onChange={(e) => setRemote(e.target.value)} />
      </div>
      <div className="field">
        <label>atlas binary (empty = find it; on a remote host, its path there)</label>
        <input type="text" value={bin} spellCheck={false} placeholder="~/projects/atlas-rs/target/release/atlas" onChange={(e) => setBin(e.target.value)} />
      </div>
      <div className="acts">
        <button className="btn" onClick={p.onClose}>Cancel</button>
        <button className="btn primary" onClick={() => p.onSave({ remote: remote.trim(), atlasBin: bin.trim() })}>Save and reconnect</button>
      </div>
    </Modal>
  );
}

export function HelpDialog({ onClose }: { onClose: () => void }) {
  const keys: [string, string][] = [
    ["j k ↑ ↓", "move"], ["h l ← →", "fold / unfold"], ["⏎", "show session, review worktree, fold, resume"],
    ["n / N", "new worktree (N asks the harness)"], ["c / C", "continue or start / start new"], ["v", "side by side (nvim diffview)"],
    ["o", "open PR"], ["y", "copy notes"], ["s", "send notes to the session"], ["m", "move session to a section"],
    ["S R d", "new / rename / delete section"], ["X", "clean up"], ["r", "refresh"], ["/", "filter"], ["Esc", "leave the review, clear the filter"],
    ["?", "this help"],
  ];
  return (
    <Modal title="Keys (with the tree focused)" onClose={onClose}>
      <div className="kv">{keys.map(([k, d]) => (<Fragment key={k}><b>{k}</b><span>{d}</span></Fragment>))}</div>
      <div className="acts"><button className="btn" onClick={onClose}>Close</button></div>
    </Modal>
  );
}
