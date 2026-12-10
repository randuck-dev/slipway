import { useEffect } from "react";
import type { ActionDef, ActionId } from "./actions";

export function ContextMenu(p: { x: number; y: number; items: ActionDef[]; onPick: (id: ActionId) => void; onClose: () => void }) {
  useEffect(() => {
    const close = () => p.onClose();
    window.addEventListener("mousedown", close);
    window.addEventListener("blur", close);
    return () => { window.removeEventListener("mousedown", close); window.removeEventListener("blur", close); };
  }, [p]);
  const x = Math.min(p.x, window.innerWidth - 240);
  const y = Math.min(p.y, window.innerHeight - 30 - p.items.length * 28);
  return (
    <div className="menu" style={{ left: x, top: y }} onMouseDown={(e) => e.stopPropagation()}>
      {p.items.map((a) => (
        <div key={a.id} className="mi" onClick={() => p.onPick(a.id)}>
          <span>{a.label}</span><kbd>{a.key}</kbd>
        </div>
      ))}
    </div>
  );
}
