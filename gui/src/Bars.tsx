import { completions } from "./cmdline";
import { useCtl } from "./ctl";
import { KIND_IC } from "./format";
import { Icon } from "./icons";
import { disp } from "./keymap";
import { THEMES, AUTO } from "./palettes";

const ZN = { list: "sessions", term: "terminal", term2: "terminal 2", insp: "inspector", ov: "overview", review: "review" } as const;

export function TopBar() {
  const ctl = useCtl();
  const c = ctl.counts();
  const off = ctl.conn.status !== "online";
  return (
    <div className="top">
      <div className="logo"><Icon n="globe" />atlas</div>
      <div style={{ display: "flex", gap: 6 }}>
        <span className={"pill" + (c.input ? " hot" : "")}><Icon n="bell" c="sm" /><b>{c.input}</b> needs you</span>
        <span className="pill"><Icon n="msg" c="sm c-done" /><b>{c.done}</b> your turn</span>
        <span className="pill"><Icon n="loader" c="sm c-work" /><b>{c.working}</b> working</span>
      </div>
      {off && <span className="pill hot" title={ctl.conn.error}>{ctl.conn.status === "connecting" ? "connecting…" : "offline · retrying: " + (ctl.conn.error ?? "")}</span>}
      <div className="sp" />
      <div className="hints">
        <span><kbd>␣</kbd> menu</span><span><kbd>:</kbd> command</span><span><kbd>/</kbd> search</span><span><kbd>]q</kbd> next needs you</span><span><kbd>?</kbd> keys</span>
      </div>
    </div>
  );
}

export function Banners() {
  const ctl = useCtl();
  const msgs = (ctl.snap?.messages ?? []).filter((m) => !ctl.dismissed.has(m));
  return (
    <div className="banners">
      {msgs.map((m) => <div key={m} className="banner"><span>{m}</span><button onClick={() => { ctl.dismissed.add(m); ctl.emit(); }}>×</button></div>)}
    </div>
  );
}

export function StatusLine() {
  const ctl = useCtl();
  const { st } = ctl;
  const s = ctl.selVM();
  const c = ctl.counts();
  const rows = ctl.rows();
  const shown = ctl.shownTheme();
  return (
    <div className="statusl">
      <span className={"mode " + st.mode}>{st.mode}</span>
      <span className="sg"><Icon n="layout" c="sm" />{ZN[st.zone]}</span>
      {s && <><span className="sg"><Icon n={KIND_IC[s.kind][0]} c={"sm " + KIND_IC[s.kind][1]} /><b>{s.name}</b></span><span className="sg mono"><Icon n="branch" c="sm" />{s.branch}</span></>}
      <span className="sp" />
      <span className="sg"><Icon n="bell" c="sm c-input" />{c.input} <Icon n="msg" c="sm c-done" />{c.done} <Icon n="loader" c="sm c-work" />{c.working}</span>
      <span className="sg"><Icon n="palette" c="sm" />{THEMES[shown]?.label}{st.themePref === AUTO ? " (auto)" : ""}</span>
      <span className="sg mono" style={{ borderRight: 0 }}>{st.view === "overview" ? ctl.ov().length + " rows" : ctl.curIdx() + 1 + "/" + rows.length}</span>
    </div>
  );
}

export function CmdLine() {
  const ctl = useCtl();
  const { st } = ctl;
  const c = st.cmd;
  let left;
  if (c) left = <><span className="pfx">{c.pfx === "note" ? "note>" : c.pfx}</span><span>{c.text}</span><span className="caret" /></>;
  else if (st.msg) left = <span className={"msg " + st.msg.k}>{st.msg.t}</span>;
  else left = <span className="mut">{st.mode === "INSERT" ? "-- INSERT --  keys go to the session · ⌃q leaves · ⎋ is sent to the session" : "␣ menu · : command · / search · ? help"}</span>;
  const comp = c && c.pfx === ":" ? completions(c.base ?? c.text, ctl.ctx()).slice(0, 14) : [];
  return (
    <>
      <div className="cmdl">
        {left}
        <span className="showcmd">{st.pend.count !== "" && <kbd>{st.pend.count}</kbd>}{st.pend.keys.map((k, i) => <kbd key={i}>{disp(k)}</kbd>)}</span>
      </div>
      {comp.length > 0 && c && (
        <div className="comp">
          {comp.map((x, i) => <div key={x.v} className={i === c.ci ? "on" : ""}><span>{x.v}</span><span className="d">{x.d ?? ""}</span></div>)}
        </div>
      )}
    </>
  );
}

export function WhichKey() {
  const ctl = useCtl();
  const w = ctl.st.wk;
  if (!w || ctl.st.ov) return null;
  return (
    <div className="wk">
      <h4>{w.title}</h4>
      <div className="g">
        {w.items.map((e) => (
          <div className="e" key={e.k}>
            <kbd>{e.k === "{a-z}" ? "a-z" : disp(e.k)}</kbd>
            {e.leaf ? <span>{e.leaf}</span> : <span className="grpn">+{e.group ?? "more"} ({e.n})</span>}
          </div>
        ))}
      </div>
    </div>
  );
}

export function ToastView() {
  const t = useCtl().st.toast;
  if (!t) return null;
  return <div className="toast"><b>{t.title}</b><br /><span className="sub">{t.body}</span></div>;
}
