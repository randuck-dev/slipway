import { useEffect, useRef } from "react";
import { useCtl } from "./ctl";
import { CI_IC, dur, KIND_IC, KIND_WORD, PR_IC, PR_SHORT } from "./format";
import { Icon } from "./icons";
import { relNumber, type OvRow, type OvSortKey } from "./list";
import { Hl } from "./SessionList";

const COLS: [OvSortKey, string][] = [
  ["state", "State"], ["name", "Session / worktree"], ["repo", "Repo"], ["branch", "Branch"], ["harness", "Harness"],
  ["touched", "Touched"], ["ch", "Changes"], ["pr", "PR"], ["notes", "Notes"], ["since", "In state"],
];
const dash = <span className="mut">—</span>;

function Cells({ x }: { x: OvRow }) {
  const ctl = useCtl();
  const [icn, icc, word] = x.state === "idle" ? (["dashed", "st-untracked", "idle"] as const) : [KIND_IC[x.state][0], KIND_IC[x.state][1], KIND_WORD[x.state]] as const;
  const own = x.vm?.own ?? x.w!;
  const p = own.pr;
  const pk = p ? PR_IC[p.kind] : null;
  const ci = p ? CI_IC[p.ci] : null;
  const q = ctl.st.search.q;
  const has = own.added != null && own.removed != null;
  return (
    <>
      <td><Icon n={icn} c={icc} /> {word}</td>
      <td><b><Hl text={x.name} q={q} /></b></td>
      <td className="mut">{x.repo}</td>
      <td className="mono sub">{x.branch}</td>
      <td className="mut">{x.harness}</td>
      <td>{x.touched ? <><Icon n="folder" c="sm" /> {x.touched}</> : dash}</td>
      <td>{x.ch ? <><Icon n="diff" c="sm c-input" />{has && <span className="mono"> +{own.added} −{own.removed}</span>}</> : dash}</td>
      <td>{p ? <>{pk && <Icon n={pk[0]} c={"sm " + pk[1]} />} #{p.number} <span className={pk?.[1]}>{PR_SHORT[p.kind] ?? p.kind}</span> {ci && <Icon n={ci[0]} c={"sm " + ci[1]} />}</> : dash}</td>
      <td>{x.notes ? <><Icon n="note" c="sm c-input" /> {x.notes}</> : dash}</td>
      <td className="mut">{x.k === "i" && !x.w?.last_chat ? dash : dur(x.since)}</td>
    </>
  );
}

export function Overview() {
  const ctl = useCtl();
  const { st } = ctl;
  const rows = ctl.ov();
  const cur = useRef<HTMLTableRowElement>(null);
  useEffect(() => { cur.current?.scrollIntoView({ block: "nearest" }); }, [st.ocur, rows.length]);
  return (
    <section className={"ovp pane" + (st.zone === "ov" ? " focus" : "")}>
      <div className="ovbar">
        <b style={{ fontSize: 15 }}>Overview</b>
        <span className="mut">sort <b className="sub">{st.osort[0]}{st.osort[1] > 0 ? " ▴" : " ▾"}</b> · filter <b className="sub">{st.ofilter}</b> · <kbd>o</kbd> cycle sort <kbd>f</kbd> cycle filter <kbd>:sort</kbd> <kbd>:filter</kbd> by name <kbd>⏎</kbd> open <kbd>q</kbd> back</span>
      </div>
      <div className="tw">
        <table>
          <thead><tr><th />{COLS.map(([k, label]) => <th key={k} className={st.osort[0] === k ? "sorted" : ""} onClick={() => ctl.sortOvBy(k)}>{label}</th>)}</tr></thead>
          <tbody>
            {rows.map((x, i) => (
              <tr key={x.k + x.id} ref={i === st.ocur ? cur : undefined} className={i === st.ocur ? "cur" : ""} onClick={() => { st.zone = "ov"; st.ocur = i; ctl.emit(); }} onDoubleClick={() => { st.ocur = i; ctl.openOvRow(); }}>
                <td className="g">{relNumber(i, st.ocur)}</td><Cells x={x} />
              </tr>
            ))}
          </tbody>
        </table>
        {rows.length === 0 && <div className="fold-line" style={{ padding: 16 }}>Nothing matches the filter.</div>}
      </div>
    </section>
  );
}
