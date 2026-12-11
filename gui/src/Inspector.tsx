import { useEffect } from "react";
import { useCtl } from "./ctl";
import { Icon } from "./icons";
import { ChangeChip, NotesChip, PrChip } from "./SessionList";
import type { Worktree } from "./protocol";

function WCard({ w, i }: { w: Worktree; i: number }) {
  const ctl = useCtl();
  const cur = ctl.st.zone === "insp" && ctl.st.icur === i;
  return (
    <div className={"wcard" + (cur ? " cur" : "")} onClick={() => { ctl.st.zone = "insp"; ctl.st.icur = i; ctl.emit(); }}>
      <div className="r1"><Icon n="folder" c="c-mut" /><b>{w.name}</b><span className="tag">{w.how}</span></div>
      <div className="r2">
        <span className="mono"><Icon n="branch" c="sm" /> {w.branch ?? "detached"}</span>
        {w.changes ? <ChangeChip w={w} long /> : <span>clean</span>}
        <PrChip w={w} /><NotesChip n={w.notes} />
      </div>
      <div className="hint"><span><kbd>⏎</kbd> review</span><span><kbd>␣x</kbd> clean</span></div>
    </div>
  );
}

export function Inspector() {
  const ctl = useCtl();
  const s = ctl.selVM();
  const sid = s?.id ?? "";
  useEffect(() => { if (sid) void ctl.loadNotes(sid); }, [sid, ctl.notesTick]); // eslint-disable-line react-hooks/exhaustive-deps
  const focus = ctl.st.zone === "insp";
  if (!s) return <aside className={"pane insp" + (focus ? " focus" : "")} />;
  const notes = ctl.notes[sid] ?? [];
  return (
    <aside className={"pane insp" + (focus ? " focus" : "")}>
      <div className="scroll">
        <div className="isec"><Icon n="folder" c="sm" /> Own worktree</div>
        <WCard w={s.own} i={0} />
        <div className="isec"><Icon n="folder" c="sm" /> Touched worktrees · {s.touched.length}</div>
        {!s.touched.length && <div className="fold-line">stayed in its own worktree</div>}
        {s.touched.length > 0 && !s.open && (
          <div className="fold-line"><Icon n="right" c="sm" /><span>{s.touched.slice(0, 3).map((w) => w.name).join(", ")}{s.touched.length > 3 ? " +" + (s.touched.length - 3) : ""}</span> <kbd>zo</kbd> to open</div>
        )}
        {s.open && s.touched.map((w, i) => <WCard key={w.path} w={w} i={i + 1} />)}
        <div className="isec"><Icon n="note" c="sm" /> Notes · {notes.length}</div>
        {notes.length ? <>
          {notes.map((q, i) => <div className="note" key={i}><div className="w">{q.worktree.split("/").pop()} · {q.file}:{q.end}</div>{q.text}</div>)}
          <div className="fold-line"><kbd>␣s</kbd> send to session</div></>
          : <div className="fold-line">none · <kbd>a</kbd> in a review adds one</div>}
        <div className="isec"><Icon n="term" c="sm" /> Session</div>
        <dl className="kv">
          <dt>harness</dt><dd>{s.s.harness}</dd>
          <dt>pane</dt><dd className="mono">{s.s.pane ?? "none"}</dd>
          <dt>cwd</dt><dd className="mono wrap">{s.s.cwd.replace(/^\/Users\/[^/]+/, "~")}</dd>
          {s.s.last_prompt ? <><dt>prompt</dt><dd className="wrap">{s.s.last_prompt}</dd></> : null}
          {s.s.state === "input" && s.s.detail ? <><dt>waits</dt><dd className="wrap c-input">{s.s.detail}</dd></> : null}
        </dl>
      </div>
    </aside>
  );
}
