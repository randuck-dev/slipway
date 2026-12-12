import { completions } from "./cmdline";
import { useCtl } from "./ctl";
import { Icon } from "./icons";
import { disp } from "./keymap";

const ZN = { list: "sessions", term: "terminal", term2: "terminal 2", insp: "inspector", ov: "overview", review: "review" } as const;

export function Banners() {
  const ctl = useCtl();
  const msgs = (ctl.snap?.messages ?? []).filter((m) => !ctl.dismissed.has(m));
  return (
    <div className="banners">
      {msgs.map((m) => <div key={m} className="banner"><span>{m}</span><button onClick={() => { ctl.dismissed.add(m); ctl.emit(); }}>×</button></div>)}
    </div>
  );
}

/** The one place for the state counts and the connection (the top bar is gone); the header line carries the session's own facts. */
export function StatusLine() {
  const ctl = useCtl();
  const { st } = ctl;
  const c = ctl.counts();
  const rows = ctl.rows();
  const off = ctl.conn.status !== "online";
  return (
    <div className="statusl">
      <span className={"mode " + st.mode}>{st.mode}</span>
      <span className="sg"><Icon n="layout" c="sm" />{ZN[st.zone]}</span>
      {off && <span className="sg c-input" title={ctl.conn.error}><Icon n="bell" c="sm c-input" />{ctl.conn.status === "connecting" ? "connecting…" : "offline · retrying" + (ctl.conn.error ? ": " + ctl.conn.error : "")}</span>}
      <span className="sp" />
      <span className="sg counts">
        <span title="need you (]q)" className={c.input ? "c-input" : ""}><Icon n="bell" c="sm c-input" />{c.input}</span>
        <span title="PR needs you: CI failing or changes requested (]p)" className={c.prneed ? "c-err" : ""}><Icon n="pr_changes" c="sm c-err" />{c.prneed}</span>
        <span title="your turn: finished, not looked at yet (]d)"><Icon n="msg" c="sm c-done" />{c.turn}</span>
        <span title="working"><Icon n="loader" c="sm c-work" />{c.working}</span>
        <span title="ready: PR approved and green, or landed"><Icon n="pr_approved" c="sm c-ok" />{c.ready}</span>
      </span>
      <span className="sg mono" style={{ borderRight: 0 }}>{st.view === "overview" ? ctl.ov().length + " rows" : ctl.curIdx() + 1 + "/" + rows.length}</span>
    </div>
  );
}

export function CmdLine() {
  const ctl = useCtl();
  const { st } = ctl;
  const c = st.cmd;
  let left;
  if (c) left = <><span className="pfx">{c.pfx === "note" ? "note>" : c.pfx}</span><span className="typed">{c.text}<span className="caret" /></span></>;
  else if (st.msg) left = <span className={"msg " + st.msg.k}>{st.msg.t}</span>;
  else if (st.review?.anchor != null) left = <span className="msg ok">-- VISUAL --  j k extend the range · a notes it · ⎋ cancels</span>;
  else left = <span className="mut">{st.mode === "INSERT" ? "-- INSERT --  keys go to the session · ⌃q back to the list · ⌃\\ ⌃n normal here · ⎋ goes to the session" : "␣ menu · : command · / search · ? help"}</span>;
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
