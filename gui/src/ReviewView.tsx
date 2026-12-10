import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import type { AtlasClient, DiffLine, FileDiff, Note, Review } from "./protocol";

interface Sel { file: string; start: number; end: number; anchor: number }

/** The line number a note attaches to: new side; a removed line attaches to where it was (R-4). */
export const lineNo = (l: DiffLine): number | null => l.new ?? l.old;

export function ReviewView(p: { client: AtlasClient; worktree: string; owner: string; refreshKey: number; onError: (m: string) => void }) {
  const [rev, setRev] = useState<Review | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [file, setFile] = useState(0);
  const [sel, setSel] = useState<Sel | null>(null);
  const [adding, setAdding] = useState(false);
  const [text, setText] = useState("");
  const [notes, setNotes] = useState<Note[]>([]);
  const diffRef = useRef<HTMLDivElement>(null);

  const load = () => {
    setErr(null);
    p.client.request<Review>({ method: "review", params: { worktree: p.worktree, owner: p.owner } })
      .then((r) => { setRev(r); setNotes(Array.isArray(r.notes) ? r.notes : []); setFile((f) => Math.min(f, Math.max(0, (r.files?.length ?? 1) - 1))); })
      .catch((e: Error) => setErr(e.message));
  };
  useEffect(load, [p.client, p.worktree, p.owner]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { // notes changed elsewhere (sent, added): reload only the notes
    if (p.refreshKey) p.client.request<Note[]>({ method: "notes", params: { owner: p.owner } })
      .then((n) => setNotes(n.filter((x) => x.worktree === p.worktree))).catch(() => {});
  }, [p.refreshKey]); // eslint-disable-line react-hooks/exhaustive-deps

  const files: FileDiff[] = useMemo(() => (Array.isArray(rev?.files) ? rev!.files : []), [rev]);
  const cur = files[file];
  useEffect(() => { diffRef.current?.scrollTo(0, 0); setSel(null); setAdding(false); }, [file]);

  const pick = (f: string, n: number, shift: boolean) => {
    setAdding(false);
    setSel((s) => (shift && s && s.file === f ? { file: f, anchor: s.anchor, start: Math.min(s.anchor, n), end: Math.max(s.anchor, n) } : { file: f, anchor: n, start: n, end: n }));
  };
  const save = () => {
    if (!sel || !text.trim()) return;
    const note: Note = { worktree: p.worktree, file: sel.file, start: sel.start, end: sel.end, text: text.trim() };
    p.client.request({ method: "add_note", params: { owner: p.owner, ...note } })
      .then(() => { setNotes((n) => [...n, note]); setAdding(false); setText(""); setSel(null); })
      .catch((e: Error) => p.onError(e.message));
  };

  if (err) return <div className="placeholder"><div><div className="big">Review failed</div>{err}</div></div>;
  if (!rev) return <div className="placeholder">loading the diff…</div>;
  if (files.length === 0) return <div className="placeholder"><div><div className="big">Nothing to review</div>Base {rev.base.slice(0, 10)}{rev.target ? " · " + rev.target : ""}</div></div>;

  const inSel = (l: DiffLine) => !!sel && !!cur && sel.file === cur.path && lineNo(l) !== null && lineNo(l)! >= sel.start && lineNo(l)! <= sel.end;
  const range = (s: Sel) => (s.start === s.end ? "line " + s.end : "lines " + s.start + "–" + s.end);
  return (
    <div className="review">
      <div className="files">
        {files.map((f, i) => (
          <div key={f.path} className={"file" + (i === file ? " sel" : "")} onClick={() => setFile(i)} title={f.path}>
            <span className={"st " + (f.status === "A" ? "c-foam" : f.status === "D" ? "c-love" : "c-gold")}>{f.status}</span>
            <span className="p">{f.path}</span>
            <span className="pm"><span className="c-foam">+{f.added}</span> <span className="c-love">-{f.removed}</span></span>
            {notes.some((n) => n.file === f.path) && <span className="c-gold">✎</span>}
          </div>
        ))}
      </div>
      <div className="diff" ref={diffRef}>
        {cur && <div className="diff-file">{cur.old_path && cur.old_path !== cur.path ? cur.old_path + " → " : ""}{cur.path}</div>}
        {cur?.hunks.map((h, hi) => (
          <Fragment key={hi}>
            <div className="hunk-head">@@ -{h.old_start} +{h.new_start} @@</div>
            {h.lines.map((l, li) => {
              const n = lineNo(l);
              const here = notes.filter((x) => x.file === cur.path && n !== null && x.end === n);
              return (
                <Fragment key={li}>
                  <div className={"dl " + (l.kind === "+" ? "add" : l.kind === "-" ? "del" : "") + (inSel(l) ? " sel" : "")}>
                    <span className="no" title="click to select, shift-click for a range" onClick={(e) => n !== null && pick(cur.path, n, e.shiftKey)}>{l.old ?? ""}</span>
                    <span className="no" onClick={(e) => n !== null && pick(cur.path, n, e.shiftKey)}>{l.new ?? ""}</span>
                    <span className="sign">{l.kind === " " ? "" : l.kind}</span>
                    <span className="tx">{l.text}</span>
                  </div>
                  {here.map((nt, ni) => (
                    <div className="note" key={ni}><span className="where">{nt.start === nt.end ? "line " + nt.end : "lines " + nt.start + "–" + nt.end}</span>{nt.text}</div>
                  ))}
                  {sel && sel.file === cur.path && sel.end === n && (
                    adding ? (
                      <div className="noteform">
                        <textarea autoFocus value={text} placeholder={"Note on " + range(sel)}
                          onChange={(e) => setText(e.target.value)}
                          onKeyDown={(e) => { if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) save(); if (e.key === "Escape") { e.stopPropagation(); setAdding(false); } }} />
                        <div className="acts"><button className="btn primary" onClick={save} disabled={!text.trim()}>Add note</button>
                          <button className="btn" onClick={() => setAdding(false)}>Cancel</button><span>⌘⏎ to add</span></div>
                      </div>
                    ) : (
                      <div className="noteform"><div className="acts">
                        <button className="btn" onClick={() => setAdding(true)}>+ Note on {range(sel)}</button>
                        <button className="btn icon" onClick={() => setSel(null)}>×</button></div></div>
                    )
                  )}
                </Fragment>
              );
            })}
          </Fragment>
        ))}
        {cur && cur.hunks.length === 0 && <div className="empty-note">No textual changes ({cur.status}).</div>}
      </div>
    </div>
  );
}
