import { useEffect, useMemo } from "react";
import { Banners, CmdLine, StatusLine, ToastView, TopBar, WhichKey } from "./Bars";
import { CtlContext, useCtl } from "./ctl";
import { Inspector } from "./Inspector";
import { tokenOf } from "./keymap";
import { List } from "./SessionList";
import { Main } from "./MainPane";
import { Overlays } from "./Overlays";
import { Overview } from "./Overview";
import { Controller } from "./store";

function Shell() {
  const ctl = useCtl();
  const { st } = ctl;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = tokenOf(e);
      if (t === null) return;
      const target = e.target as HTMLElement | null;
      const inXterm = !!target?.closest?.(".xterm");
      if (!inXterm && target?.matches?.("input, textarea, select")) return; // the connection form
      if (st.mode === "INSERT" && inXterm) return; // the session gets it; xterm's key hook calls ctl.termKey
      if (t.startsWith("M-") && t !== "M-k") return; // ⌘R, ⌘W, … stay with the window
      if (ctl.handleKey(t, e)) { e.preventDefault(); e.stopPropagation(); }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [ctl, st]);

  const overview = st.view === "overview";
  const cls = "body" + (overview ? " overview" : st.inspOn ? "" : " noinsp");
  return (
    <div className="app">
      <TopBar />
      <Banners />
      <div className={cls}>
        {overview ? <Overview /> : <><List /><Main />{st.inspOn && <Inspector />}</>}
      </div>
      <StatusLine />
      <CmdLine />
      <WhichKey />
      <Overlays />
      <ToastView />
    </div>
  );
}

export function App() {
  const ctl = useMemo(() => new Controller(), []);
  useEffect(() => { ctl.start(); return () => ctl.stop(); }, [ctl]);
  return <CtlContext.Provider value={ctl}><Shell /></CtlContext.Provider>;
}
