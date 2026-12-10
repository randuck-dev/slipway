import { useEffect, useRef } from "react";
import { CI_GLYPH, PR_GLYPH } from "./format";
import type { Session, Worktree } from "./protocol";
import { fmtDur, rowFold, type Row } from "./rows";

function Glyph({ s }: { s: Session }) {
  switch (s.state) {
    case "input": return <span className="glyph c-gold" title="needs input">●</span>;
    case "done": return <span className="glyph c-iris" title="done">◆</span>;
    case "working": return <span className="glyph" title="working"><i className="spinner" /></span>;
    default: return <span className="glyph c-muted" title="untracked">◇</span>;
  }
}

function WorktreeLine({ wt }: { wt: Worktree }) {
  const pr = wt.pr;
  const [pg, pc] = pr ? (PR_GLYPH[pr.kind] ?? ["◌", "muted"]) : ["", "muted"];
  const [cg, cc] = pr ? (CI_GLYPH[pr.ci] ?? ["•", "muted"]) : ["", "muted"];
  return (
    <>
      <span className={"glyph c-" + pc} title={pr?.kind}>{pr ? pg : ""}</span>
      <span className="grow">
        <span className="title">{wt.name}</span>
        {wt.changes && <span className="c-gold" title="uncommitted changes">±</span>}
      </span>
      {pr && <span className="tag">#{pr.number}</span>}
      {pr && <span className={"c-" + cc} title={"CI " + pr.ci}>{cg}</span>}
      {wt.notes > 0 && <span className="c-gold" title="pending notes">✎{wt.notes}</span>}
    </>
  );
}

function Content({ row, now, defaultHarness }: { row: Row; now: number; defaultHarness: string }) {
  const k = row.kind;
  const sessionLine = (s: Session) => (
    <>
      <Glyph s={s} />
      <span className="grow">
        <span className="title">{s.title || (s.state === "untracked" ? "(untracked " + s.harness + ")" : "(untitled)")}</span>
        {s.harness !== defaultHarness && <span className="tag">{s.harness}</span>}
        {s.background && <span className="tag">bg</span>}
        {!s.expanded && s.worktrees.length > 0 && (
          <span className="count" title="worktrees: → or the arrow opens them">{s.worktrees.length} wt</span>
        )}
      </span>
      <span className="time">{fmtDur(now - s.since)}</span>
    </>
  );
  switch (k.type) {
    case "section":
    case "repo":
      return <><span className="grow"><span className="title">{k.name}</span><span className="count">{k.count}</span></span></>;
    case "session": return sessionLine(k.session);
    case "untracked": return sessionLine(k.session);
    case "worktree": return <WorktreeLine wt={k.wt} />;
    case "all": return <span className="grow"><span className="title">All sessions</span></span>;
    case "all_repo": return <span className="grow"><span className="title">{k.name}</span>{k.live && <span className="c-foam">●</span>}</span>;
    case "all_worktree": return <span className="grow"><span className="title">{k.wt.name}</span>{k.wt.live && <span className="c-foam">●</span>}</span>;
    case "conversation":
      return (
        <>
          <span className={"glyph " + (k.conv.live ? "c-foam" : "c-muted")}>{k.conv.live ? "●" : "○"}</span>
          <span className="grow"><span className="title">{k.conv.title}</span>{k.conv.harness !== defaultHarness && <span className="tag">{k.conv.harness}</span>}</span>
          <span className="time">{fmtDur(now - k.conv.modified)}</span>
        </>
      );
    case "older": return <span className="grow muted">… {k.count} older</span>;
  }
}

export function Tree(p: {
  rows: Row[];
  cursor: number;
  viewedKey: string | null;
  now: number;
  defaultHarness: string;
  onSelect: (i: number) => void;
  onActivate: (i: number) => void;
  onToggle: (i: number) => void;
  onMenu: (i: number, x: number, y: number) => void;
  onKeyDown: (e: React.KeyboardEvent) => void;
  treeRef: React.RefObject<HTMLDivElement | null>;
}) {
  const cur = useRef<HTMLDivElement>(null);
  useEffect(() => { cur.current?.scrollIntoView({ block: "nearest" }); }, [p.cursor, p.rows]);
  return (
    <div className="tree" tabIndex={0} ref={p.treeRef} onKeyDown={p.onKeyDown}>
      {p.rows.map((row, i) => {
        const fold = rowFold(row);
        const header = row.kind.type === "section" || row.kind.type === "repo" || row.kind.type === "all";
        const cls = ["row", header ? "header" : "", row.kind.type === "worktree" ? "wt" : "",
          row.kind.type === "conversation" || row.kind.type === "untracked" ? "dim" : "",
          i === p.cursor ? "cursor" : "", row.key === p.viewedKey ? "viewed" : ""].join(" ");
        return (
          <div key={row.key} ref={i === p.cursor ? cur : undefined} className={cls} style={{ paddingLeft: 4 + row.depth * 14 }}
            onClick={() => p.onSelect(i)} onDoubleClick={() => p.onActivate(i)}
            onContextMenu={(e) => { e.preventDefault(); p.onMenu(i, e.clientX, e.clientY); }}>
            <span className="chev" onClick={fold ? (e) => { e.stopPropagation(); p.onToggle(i); } : undefined}>
              {fold ? (fold.folded ? "▸" : "▾") : ""}
            </span>
            <Content row={row} now={p.now} defaultHarness={p.defaultHarness} />
          </div>
        );
      })}
    </div>
  );
}
