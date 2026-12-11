import { useEffect, useState } from "react";
import { useCtl } from "./ctl";
import { KIND_WORD, dur } from "./format";
import { Icon } from "./icons";
import { type SessionVM } from "./list";
import { ChangeChip, PrChip, StateIcon } from "./SessionList";
import { ReviewView } from "./ReviewView";
import { TermView } from "./TermView";

function useDebounced<T>(v: T, ms: number): T {
  const [d, setD] = useState(v);
  useEffect(() => { const t = setTimeout(() => setD(v), ms); return () => clearTimeout(t); }, [v, ms]);
  return d;
}

function Tabs() {
  const ctl = useCtl();
  const { st } = ctl;
  const sel = ctl.selVM();
  const tabs = st.tabs.map((id) => ctl.vm(id)).filter((v): v is SessionVM => !!v);
  const preview = sel && !st.tabs.includes(sel.id);
  return (
    <div className="tabs">
      {tabs.map((v, i) => (
        <div key={v.id} className={"tab" + (v.id === st.sel ? " on" : "")} onClick={() => ctl.tabGo(i)}>
          <span className="nn">{i + 1}</span><StateIcon vm={v} /><span className="l">{v.name}</span>
          {ctl.marksOfSession(v.id).map((m) => <span key={m} className="mk">{m}</span>)}
        </div>
      ))}
      {preview && <div className="tab on prev"><span className="nn">•</span><StateIcon vm={sel} /><span className="l">{sel.name}</span></div>}
      <span className="sp" />
      <span className="mut tabnote">{st.split ? "split: " + (st.split === "v" ? "vertical" : "horizontal") : "gt next tab"}</span>
    </div>
  );
}

function TermBox({ zone, vm }: { zone: "term" | "term2"; vm: SessionVM }) {
  const ctl = useCtl();
  const { st } = ctl;
  const focus = st.zone === zone;
  const ins = focus && st.mode === "INSERT";
  const pane = vm.s.pane;
  const shown = useDebounced(pane, 150);
  return (
    <div className={"term" + (focus ? " focus" : "") + (ins ? " ins" : "")} data-z={zone}>
      <div className="th">
        <StateIcon vm={vm} sm /><b style={{ color: "var(--text)" }}>{vm.name}</b>
        <span>{vm.s.harness} · <Icon n="branch" c="sm" /> {vm.branch}</span>
        <span className="mono" style={{ marginLeft: "auto" }}>{pane ?? "no pane"}</span>
      </div>
      {pane && shown === pane && ctl.client ? (
        <TermView key={pane} client={ctl.client} pane={pane} fit={st.fit} insert={ins} theme={ctl.shownTheme()}
          onClosed={() => {}} onKey={(e) => ctl.termKey(e)}
          onActivate={() => { st.zone = zone; if (st.mode !== "INSERT") ctl.enterInsert(); else ctl.emit(); }} />
      ) : (
        <div className="empty" style={{ padding: 20 }}>
          <div>
            {!pane && <div className="big">{vm.s.background ? "Background session" : "No pane"}</div>}
            {!pane && (vm.s.background
              ? <>It has no pane. Attach through its harness: <code>{vm.s.harness} attach {vm.id}</code></>
              : "This session has no pane to show.")}
          </div>
        </div>
      )}
    </div>
  );
}

function Info({ title, lines }: { title: string; lines: string[] }) {
  return <div className="empty"><div><Icon n="dashed" c="st-untracked" /><div className="big">{title}</div>{lines.map((l, i) => <div key={i}>{l}</div>)}</div></div>;
}

export function Main() {
  const ctl = useCtl();
  const { st } = ctl;
  const sel = ctl.selVM();
  const row = ctl.curRow();
  const rv = st.review;
  const base = "pane main" + (st.zone === "review" ? " focus" : "");

  let body;
  if (rv) body = <ReviewView />;
  else if (st.zone === "list" && row?.t === "idle") {
    body = <div className="empty"><div><Icon n="dashed" c="st-untracked" /><div className="big">{row.w.name}</div>
      <div>idle worktree{row.w.last_chat ? " · last chat " + dur(ctl.now - row.w.last_chat) + " ago" : ""}</div>
      <div style={{ marginTop: 10 }}><kbd>⏎</kbd> continue &nbsp;<kbd>␣r</kbd> review &nbsp;<kbd>␣x</kbd> clean up</div></div></div>;
  } else if (st.zone === "list" && row?.t === "conv") {
    body = <Info title={row.conv.title || "(untitled)"} lines={[row.conv.harness + " conversation" + (row.conv.live ? " (live)" : ""), row.conv.live ? "⏎ shows it" : "⏎ resumes it"]} />;
  } else if (st.zone === "list" && (row?.t === "hwt" || row?.t === "hrepo")) {
    body = <Info title={row.t === "hwt" ? row.wt.name : row.name} lines={["history · zo opens, zc closes, ␣x cleans up a worktree"]} />;
  } else if (!sel) {
    body = <div className="empty"><div><div className="big">No session</div>move with j / k</div></div>;
  } else {
    const o = st.split ? ctl.split2VM() : null;
    body = (
      <div className="terms" style={st.split === "s" ? { gridTemplateRows: "1fr 1fr" } : { gridTemplateColumns: o ? "1fr 1fr" : "1fr" }}>
        <TermBox key="t1" zone="term" vm={sel} />
        {o && <TermBox key="t2" zone="term2" vm={o} />}
      </div>
    );
  }

  return (
    <section className={base}>
      <Tabs />
      {rv ? (
        <div className="shead"><Icon n="diff" c="c-input" /><div><h2>Review · {rv.name}</h2>
          <div className="meta"><span className="mono">{rv.data ? rv.data.files.length + " files" : "…"}</span>{rv.data && <span className="mut">against {rv.data.base.slice(0, 10)}{rv.data.target ? " · " + rv.data.target : ""}</span>}<span>{rv.notes.length} notes</span></div></div>
          <span className="sp" /><span className="mut hints2"><kbd>␣s</kbd> send notes <kbd>q</kbd> close</span></div>
      ) : sel ? (
        <div className="shead"><StateIcon vm={sel} /><div><h2>{sel.name}</h2>
          <div className="meta"><span className="mono"><Icon n="branch" c="sm" /> {sel.branch}</span>
            {sel.own.changes ? <ChangeChip w={sel.own} long /> : <span className="mut">clean</span>}<PrChip w={sel.own} />
            <span>{sel.s.state === "untracked" ? KIND_WORD[sel.kind] : KIND_WORD[sel.kind] + " for " + dur(ctl.now - sel.s.since)}</span><span>{sel.s.harness}</span></div></div>
          <span className="sp" /><span className="mut hints2"><kbd>␣r</kbd> review <kbd>␣s</kbd> send <kbd>␣p</kbd> PR <kbd>␣x</kbd> clean</span></div>
      ) : null}
      {body}
    </section>
  );
}
