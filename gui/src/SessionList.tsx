import { useEffect, useRef, type ReactNode } from "react";
import { useCtl } from "./ctl";
import { CI_IC, dur, isPermissionPrompt, KIND_IC, PR_IC, PR_SHORT, prWord } from "./format";
import { Icon } from "./icons";
import { relNumber, type LRow, type SessionVM } from "./list";
import type { Worktree } from "./protocol";

/** Text with the search match marked. */
export function Hl({ text, q }: { text: string; q: string }): ReactNode {
  const i = q ? text.toLowerCase().indexOf(q.toLowerCase()) : -1;
  if (i < 0) return text;
  return <>{text.slice(0, i)}<mark>{text.slice(i, i + q.length)}</mark>{text.slice(i + q.length)}</>;
}

export function StateIcon({ vm, sm }: { vm: SessionVM; sm?: boolean }) {
  const [n, c] = KIND_IC[vm.kind];
  return <Icon n={n} c={(sm ? "sm " : "") + c} />;
}

export function PrChip({ w }: { w: Worktree }) {
  const p = w.pr;
  if (!p) return null;
  const k = PR_IC[p.kind];
  const ci = CI_IC[p.ci];
  return (
    <span className={"chip pr pr-" + p.kind} title={"PR #" + p.number + ": " + prWord(p)}>
      {k && <Icon n={k[0]} c={"sm " + k[1]} />}#{p.number}<span className={"prw " + (k?.[1] ?? "")}>{PR_SHORT[p.kind] ?? p.kind}</span>{ci && <Icon n={ci[0]} c={"sm " + ci[1]} />}
    </span>
  );
}

/** Changes: the +/- lines when the server knows them, else only the sign. */
export function ChangeChip({ w, long }: { w: Worktree; long?: boolean }) {
  if (!w.changes) return null;
  const has = w.added != null && w.removed != null;
  return (
    <span className="chip ch" title="uncommitted changes">
      <Icon n="diff" c="sm" />
      {has && <span className="mono">+{w.added} −{w.removed}</span>}
      {!has && long && "changes"}
    </span>
  );
}

export function NotesChip({ n }: { n: number }) {
  return n > 0 ? <span className="chip ch" title="pending notes"><Icon n="note" c="sm" />{n}</span> : null;
}

export function List() {
  const ctl = useCtl();
  const { st } = ctl;
  const rows = ctl.rows();
  const ci = ctl.curIdx();
  const q = st.search.q;
  const focus = st.zone === "list";
  const curEl = useRef<HTMLDivElement>(null);
  useEffect(() => { curEl.current?.scrollIntoView({ block: "nearest" }); }, [st.cur, rows.length]);

  const click = (k: string) => { st.zone = "list"; ctl.setCur(k, true); };
  return (
    <aside className={"pane list" + (focus ? " focus" : "")}>
      <div className="scroll">
        {rows.length === 0 && <div className="fold-line" style={{ padding: 16 }}>{ctl.snap ? "No sessions yet. ␣n starts a worktree." : "Waiting for the server…"}</div>}
        {rows.map((r, i) => (
          <Row key={r.k} r={r} i={i} cur={i === ci} rel={relNumber(i, ci)} q={q} elRef={i === ci ? curEl : undefined} click={() => click(r.k)} open={() => { click(r.k); ctl.openRow(); }} />
        ))}
      </div>
    </aside>
  );
}

function Row({ r, cur, rel, q, elRef, click, open }: { r: LRow; i: number; cur: boolean; rel: number; q: string; elRef?: React.RefObject<HTMLDivElement | null>; click: () => void; open: () => void }) {
  const ctl = useCtl();
  const c = cur ? " cur" : "";
  const gut = <span className="gut">{rel}</span>;
  const common = { ref: elRef, onClick: click, onDoubleClick: open, "data-k": r.k } as const;
  switch (r.t) {
    case "group": {
      const g = r.g;
      return (
        <div {...common} className={"grp" + (g.attn ? " attn" : "") + c}>
          <span className="gut" style={{ paddingTop: 0 }}>{rel}</span>
          <span className="ch"><Icon n={g.folded ? "right" : "down"} c="sm" />{g.label}{g.kind !== "all" && <span className="n">{g.count}</span>}</span>
        </div>
      );
    }
    case "session": {
      const vm = r.vm, s = vm.s;
      const marks = ctl.marksOfSession(vm.id);
      const perm = s.state === "input" && isPermissionPrompt(s.detail ?? "");
      return (
        <div {...common} className={"row s-" + s.state + (vm.kind === "park" ? " park" : "") + c}>
          {gut}
          <span className="si"><StateIcon vm={vm} /></span>
          <div>
            <div className="t1">
              <span className="name"><Hl text={vm.name} q={q} /></span>
              {s.harness !== ctl.snap?.default_harness && <span className="tag">{s.harness}</span>}
              {s.background && <span className="tag">bg</span>}
              {marks.map((m) => <span key={m} className="mk">{m}</span>)}
            </div>
            <div className="t2">
              <span className="mono"><Icon n="branch" c="sm" /> <Hl text={vm.branch} q={q} /></span>
              <ChangeChip w={vm.own} />
              <PrChip w={vm.own} />
              {vm.touched.length > 0 && <span className="chip"><Icon n={vm.open ? "down" : "right"} c="sm" /><Icon n="folder" c="sm" />{vm.touched.length}</span>}
              <NotesChip n={vm.own.notes} />
            </div>
            {s.state === "input" && (
              <div className="detail">
                {s.detail || "waiting for input"}
                <div className="k">
                  {perm && <><span><kbd>gy</kbd> yes</span><span><kbd>gn</kbd> no</span></>}
                  <span><kbd>⏎</kbd> open</span>
                </div>
              </div>
            )}
          </div>
          <span className="time">{s.state === "untracked" ? "" : dur(ctl.now - s.since)}</span>
        </div>
      );
    }
    case "wt": {
      const w = r.w;
      return (
        <div {...common} className={"row wrow" + c}>
          {gut}
          <span className="si" style={{ paddingLeft: 14 }}><Icon n="folder" c="sm c-mut" /></span>
          <div>
            <div className="t1"><span className="name"><Hl text={w.name} q={q} /></span><span className="mono mut" style={{ fontSize: 11 }}><Icon n="branch" c="sm" /> {w.branch ?? ""}</span></div>
            <div className="t2"><ChangeChip w={w} /><PrChip w={w} /><NotesChip n={w.notes} /></div>
          </div>
          <span className="time">{w.how}</span>
        </div>
      );
    }
    case "idle": {
      const w = r.w;
      return (
        <div {...common} className={"row idle" + c}>
          {gut}
          <span className="si"><Icon n="dashed" c="st-untracked" /></span>
          <div>
            <div className="t1"><span className="name"><Hl text={w.name} q={q} /></span></div>
            <div className="t2"><span className="mono"><Icon n="branch" c="sm" /> {w.branch ?? "detached"}</span><ChangeChip w={w} /><PrChip w={w} /><NotesChip n={w.notes} /></div>
          </div>
          <span className="time">{w.last_chat ? dur(ctl.now - w.last_chat) : ""}</span>
        </div>
      );
    }
    case "hrepo":
      return <div {...common} className={"row hist" + c}>{gut}<span className="si"><Icon n={r.folded ? "right" : "down"} c="sm" /></span><div><div className="t1"><span className="name">{r.name}</span>{r.live && <span className="tag">live</span>}</div></div><span /></div>;
    case "hwt":
      return <div {...common} className={"row hist" + c}>{gut}<span className="si" style={{ paddingLeft: 14 }}><Icon n={r.folded ? "right" : "down"} c="sm" /></span><div><div className="t1"><span className="name">{r.wt.name}</span>{r.wt.live && <span className="tag">live</span>}</div></div><span /></div>;
    case "conv":
      return (
        <div {...common} className={"row hist" + c}>
          {gut}
          <span className="si" style={{ paddingLeft: 28 }}><Icon n="msg" c={"sm " + (r.conv.live ? "st-working" : "c-mut")} /></span>
          <div><div className="t1"><span className="name">{r.conv.title || "(untitled)"}</span>{r.conv.harness !== ctl.snap?.default_harness && <span className="tag">{r.conv.harness}</span>}</div></div>
          <span className="time">{dur(ctl.now - r.conv.modified)}</span>
        </div>
      );
    case "older":
      return <div {...common} className={"row hist" + c}>{gut}<span /><div className="mut" style={{ paddingLeft: 28 }}>… {r.count} older</div><span /></div>;
  }
}
