import { Fragment, useEffect, useRef } from "react";
import { useCtl } from "./ctl";
import { Icon } from "./icons";
import { flatLines, notesAt, startLine } from "./reviewlines";

/** The review (R-1 …): files on the left, the diff with a line cursor on the right; keys come from the key map. */
export function ReviewView() {
  const ctl = useCtl();
  const rv = ctl.st.review;
  const cur = useRef<HTMLDivElement>(null);
  useEffect(() => { cur.current?.scrollIntoView({ block: "nearest" }); }, [rv?.li, rv?.fi, rv?.data]);
  if (!rv) return null;
  if (rv.error) return <div className="empty"><div><div className="big">Review failed</div>{rv.error}</div></div>;
  if (!rv.data) return <div className="empty"><div>loading the diff…</div></div>;
  const files = rv.data.files;
  if (!files.length) return <div className="empty"><div><div className="big">Nothing to review</div>against {rv.data.base.slice(0, 10)}{rv.data.target ? " · " + rv.data.target : ""} · q closes</div></div>;
  const f = files[rv.fi]!;
  const lines = flatLines(f);
  const focus = ctl.st.zone === "review";
  return (
    <div className={"rv" + (focus ? " focus" : "")}>
      <div className="rfiles">
        <div className="mut" style={{ padding: "4px 8px 8px" }}><Icon n="folder" c="sm" /> {rv.name}</div>
        {files.map((x, i) => (
          <div key={x.path} className={"rfile" + (i === rv.fi ? " on" : "")} title={x.path} onClick={() => { rv.fi = i; rv.li = startLine(flatLines(files[i])); rv.anchor = null; ctl.emit(); }}>
            <Icon n="diff" c={"sm " + (x.status === "A" ? "c-ok" : x.status === "D" ? "c-err" : "c-input")} />
            <span className="p">{x.path}</span>
            <span className="pm"><span className="c-ok">+{x.added}</span> <span className="c-err">−{x.removed}</span></span>
            {rv.notes.some((n) => n.file === x.path) && <Icon n="note" c="sm c-input" />}
          </div>
        ))}
        <div className="mut keyhelp">
          <kbd>j</kbd><kbd>k</kbd> line &nbsp;<kbd>]c</kbd><kbd>[c</kbd> change<br />
          <kbd>]f</kbd><kbd>[f</kbd> file &nbsp;<kbd>a</kbd> note<br />
          <kbd>V</kbd> range &nbsp;<kbd>e</kbd> editor<br />
          <kbd>r</kbd> reload &nbsp;<kbd>⌃w v</kbd> terminal<br />
          <kbd>q</kbd> back
        </div>
      </div>
      <div className="rdiff">
        <div className="rfilehead">{f.old_path && f.old_path !== f.path ? f.old_path + " → " : ""}{f.path}</div>
        {lines.length === 0 && <div className="empty-note">No textual changes ({f.status}).</div>}
        {lines.map((l, i) => {
          const here = notesAt(rv.notes, rv.worktree, f.path, l);
          return (
            <Fragment key={i}>
              <div ref={i === rv.li ? cur : undefined} className={"dl " + (l.kind === "+" ? "add" : l.kind === "-" ? "del" : l.kind === "h" ? "h" : "") + (i === rv.li ? " cur" : "") + (rv.anchor !== null && i >= Math.min(rv.anchor, rv.li) && i <= Math.max(rv.anchor, rv.li) ? " vis" : "")}
                onClick={() => { ctl.st.zone = "review"; rv.li = i; ctl.emit(); }}>
                <span className="no">{l.kind === "h" ? "" : (l.new ?? l.old ?? "")}</span>
                <span className="sub">{l.kind === "h" || l.kind === " " ? "" : l.kind}</span>
                <span>{l.text}</span>
              </div>
              {here.map((n, ni) => <div className="dnote" key={ni}><Icon n="note" c="sm c-input" /> {n.start !== n.end && <span className="mut">L{n.start}–{n.end} </span>}{n.text}</div>)}
            </Fragment>
          );
        })}
      </div>
    </div>
  );
}
