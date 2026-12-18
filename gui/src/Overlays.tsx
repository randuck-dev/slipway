import { useEffect, useRef, useState } from "react";
import { CMDS } from "./cmdline";
import { useCtl } from "./ctl";
import { baseName } from "./format";
import { Icon, type IconName } from "./icons";
import { helpGroups } from "./keymap";
import { AUTO, THEMES } from "./palettes";
import { themeItems, type Overlay } from "./store";

const FIND_ICON: Record<string, IconName> = { session: "msg", folder: "folder", term: "term" };

function Scrim({ children }: { children: React.ReactNode }) {
  return <div className="scrim">{children}</div>;
}

function Palette({ icon, head, rows, i, foot }: { icon: IconName; head: React.ReactNode; rows: { g: string; node: React.ReactNode }[]; i: number; foot?: React.ReactNode }) {
  const on = useRef<HTMLDivElement>(null);
  useEffect(() => { on.current?.scrollIntoView({ block: "nearest" }); }, [i, rows.length]);
  let last = "";
  return (
    <Scrim>
      <div className="pal">
        <div className="q"><Icon n={icon} />{head}</div>
        <div className="res">
          {rows.length === 0 && <div className="mut" style={{ padding: 12 }}>Nothing matches.</div>}
          {rows.map((r, n) => {
            const ph = r.g !== last ? <div className="ph" key={"g" + n}>{r.g}</div> : null;
            last = r.g;
            return <div key={n} style={{ display: "contents" }}>{ph}<div ref={n === i ? on : undefined} className={"it" + (n === i ? " on" : "")}>{r.node}</div></div>;
          })}
        </div>
        <div className="foot">{foot ?? <><span><kbd>⌃n</kbd><kbd>⌃p</kbd> move</span><span><kbd>⏎</kbd> select</span><span><kbd>⎋</kbd> close</span></>}</div>
      </div>
    </Scrim>
  );
}

function Settings() {
  const ctl = useCtl();
  const [remote, setRemote] = useState(ctl.settings.remote);
  const [bin, setBin] = useState(ctl.settings.slipwayBin);
  useEffect(() => {
    const esc = (e: KeyboardEvent) => { if (e.key === "Escape") ctl.closeOv(); };
    window.addEventListener("keydown", esc);
    return () => window.removeEventListener("keydown", esc);
  }, [ctl]);
  return (
    <Scrim>
      <div className="pal" style={{ width: 520 }}>
        <div className="q"><Icon n="globe" /><b>Connection</b><span className="mut">⎋ cancels</span></div>
        <div className="form">
          <label>Remote host (ssh name; empty = this machine)</label>
          <input type="text" autoFocus spellCheck={false} placeholder="buildbox" value={remote} onChange={(e) => setRemote(e.target.value)} />
          <label>slipway binary (empty = find it; on a remote host, its path there)</label>
          <input type="text" spellCheck={false} placeholder="~/projects/slipway/target/release/slipway" value={bin} onChange={(e) => setBin(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Enter") ctl.saveSettings({ remote: remote.trim(), slipwayBin: bin.trim() }); }} />
          <div className="acts"><button onClick={() => ctl.closeOv()}>Cancel</button><button className="primary" onClick={() => ctl.saveSettings({ remote: remote.trim(), slipwayBin: bin.trim() })}>Save and reconnect</button></div>
        </div>
      </div>
    </Scrim>
  );
}

export function Overlays() {
  const ctl = useCtl();
  const o: Overlay | null = ctl.st.ov;
  if (!o) return null;
  switch (o.kind) {
    case "help": {
      const g = helpGroups();
      return (
        <Scrim>
          <div className="pal" style={{ width: 920 }}>
            <div className="q"><Icon n="book" /><b>Key map</b><span className="mut">q or ⎋ closes · j k scrolls</span></div>
            <div className="helpg">
              {Object.keys(g).map((n) => <div key={n}><h5>{n}</h5>{g[n]!.map((k, i) => <div className="e" key={i}><kbd>{k.keys}</kbd><span className="sub">{k.desc}</span></div>)}</div>)}
              <div><h5>INSERT mode</h5>
                <div className="e"><kbd>⌃q</kbd><span className="sub">back to the list, cursor on the session (beside a review: back to the review)</span></div>
                <div className="e"><kbd>⌃\ ⌃n</kbd><span className="sub">NORMAL mode inside the terminal (j k scroll the pane); ⌃[ does the same</span></div>
                <div className="e"><kbd>⎋</kbd><span className="sub">goes to the session (not the app)</span></div>
              </div>
              <div><h5>command line ( : )</h5>{CMDS.map((c) => <div className="e" key={c.name}><kbd>:{c.name}</kbd><span className="sub">{c.d}</span></div>)}</div>
            </div>
          </div>
        </Scrim>
      );
    }
    case "settings": return <Settings />;
    case "confirm":
      return (
        <Scrim><div className="pal" style={{ width: 520 }}>
          <div className="q"><Icon n="bell" c="c-input" /><b>Confirm</b></div>
          <div className="form"><p className="sub">{o.text}</p></div>
          <div className="foot"><span><kbd>y</kbd> {o.yes}</span><span><kbd>n</kbd> cancel</span></div>
        </div></Scrim>
      );
    case "clean":
      return (
        <Scrim><div className="pal">
          <div className="q"><Icon n="trash" /><b>Clean up</b><span className="mut">{o.owners ? o.plan.items.length + (o.plan.items.length === 1 ? " worktree" : " worktrees") + " whose work has landed" : "worktrees whose work has landed"}</span></div>
          <div className="res">
            {o.plan.items.map((x, i) => (
              <div key={x.worktree} className={"it" + (i === o.i ? " on" : "")} title={x.worktree}>
                <Icon n={x.removable ? (o.sel[i] ? "check" : "dashed") : "x"} c={x.removable ? (o.sel[i] ? "c-ok" : "c-mut") : "c-err"} />
                <span>{baseName(x.worktree)}</span><span className="hint">{x.how} · {x.reason}</span>
              </div>
            ))}
            {(o.session || o.owners) && o.plan.can_close_session && <div className="it"><Icon n={o.close ? "check" : "dashed"} c={o.close ? "c-ok" : "c-mut"} /><span>close the session first</span><span className="hint"><kbd>c</kbd> toggles</span></div>}
          </div>
          <div className="foot"><span><kbd>j</kbd><kbd>k</kbd> move</span><span><kbd>␣</kbd> toggle</span><span><kbd>⏎</kbd> clean up selected</span><span><kbd>⎋</kbd> cancel</span></div>
        </div></Scrim>
      );
    case "pick":
      return <Palette icon="folder" head={<b>{o.title}</b>} i={o.i} rows={o.items.map((x) => ({ g: "Choose", node: <><span>{x.label}</span><span className="hint">{x.hint}</span></> }))}
        foot={<><span><kbd>j</kbd><kbd>k</kbd> move</span><span><kbd>⏎</kbd> select</span><span><kbd>⎋</kbd> cancel</span></>} />;
    case "theme": {
      const names = themeItems();
      return <Palette icon="palette" head={<><b>Colorscheme</b><span className="mut">live preview · j k to move</span></>} i={o.i}
        rows={names.map((n) => {
          const t = n === AUTO ? null : THEMES[n]!;
          return { g: "Colorschemes", node: <><Icon n="palette" c={n === o.orig ? "c-ok" : "c-mut"} /><span>{t ? t.label : "Auto"}</span>
            {t ? <span className="sw">{[t.v.bg, t.v.input, t.v.done, t.v.work, t.v.err].map((c, i) => <i key={i} style={{ background: c }} />)}</span>
              : <span className="sw">{[THEMES.signal!.v.bg, THEMES.paper!.v.bg].map((c, i) => <i key={i} style={{ background: c }} />)}</span>}
            <span className="hint">{t ? t.note : "follows the system: Signal dark, Paper light"}</span></> };
        })} />;
    }
    case "find": {
      const items = ctl.findItems(o.q);
      return <Palette icon="search" head={<span className="typed">{o.q}<span className="caret" /></span>} i={Math.min(o.i, Math.max(0, items.length - 1))}
        rows={items.map((it) => ({ g: it.g, node: <><Icon n={FIND_ICON[it.icon] ?? "term"} c="c-mut" /><span>{it.label}</span><span className="hint">{it.hint}</span></> }))}
        foot={<><span><kbd>⌃n</kbd><kbd>⌃p</kbd> move</span><span><kbd>⏎</kbd> go to it</span><span><kbd>⇧⏎</kbd> go and type (continue an idle worktree)</span><span><kbd>⎋</kbd> close</span></>} />;
    }
  }
}
