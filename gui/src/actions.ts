// What can be done on each kind of row (spec T-6, G-3): one list feeds the
// buttons, the context menu and the key bindings.
import { type Row, rowFold } from "./rows";

export type ActionId =
  | "open"
  | "fold"
  | "new"
  | "new_ask"
  | "start"
  | "start_new"
  | "side_by_side"
  | "open_pr"
  | "copy_notes"
  | "send_notes"
  | "move"
  | "new_section"
  | "rename"
  | "delete"
  | "cleanup";

export interface ActionDef {
  id: ActionId;
  label: string;
  key: string;
}

const A = (id: ActionId, label: string, key: string): ActionDef => ({ id, label, key });

export function actionsFor(row: Row | undefined): ActionDef[] {
  if (!row) return [A("new_section", "New section", "S")];
  const k = row.kind;
  const out: ActionDef[] = [];
  const fold = rowFold(row);
  switch (k.type) {
    case "section":
      out.push(A("fold", fold?.folded ? "Unfold" : "Fold", "⏎"), A("rename", "Rename", "R"), A("delete", "Delete", "d"));
      break;
    case "repo":
      out.push(A("fold", fold?.folded ? "Unfold" : "Fold", "⏎"), A("new", "New worktree", "n"), A("new_ask", "New worktree with harness…", "N"));
      break;
    case "session":
      out.push(
        A("open", "Show", "⏎"),
        A("new", "New worktree", "n"),
        A("new_ask", "New worktree with harness…", "N"),
        A("send_notes", "Send notes", "s"),
        A("move", "Move to section…", "m"),
        A("cleanup", "Clean up", "X"),
      );
      break;
    case "untracked":
      out.push(A("open", "Show", "⏎"), A("new", "New worktree", "n"));
      break;
    case "worktree":
      out.push(A("open", "Review", "⏎"), A("side_by_side", "Side by side", "v"), A("new", "New worktree", "n"));
      if (k.wt.pr) out.push(A("open_pr", "Open PR", "o"));
      out.push(A("copy_notes", "Copy notes", "y"));
      if (k.owner == null) out.push(A("start", "Continue / start", "c"), A("start_new", "Start new…", "C"), A("cleanup", "Clean up", "X"));
      break;
    case "all":
    case "all_repo":
      out.push(A("fold", fold?.folded ? "Unfold" : "Fold", "⏎"), A("new", "New worktree", "n"));
      break;
    case "all_worktree":
      out.push(A("fold", fold?.folded ? "Unfold" : "Fold", "⏎"), A("start", "Continue / start", "c"), A("start_new", "Start new…", "C"), A("new", "New worktree", "n"));
      break;
    case "conversation":
      out.push(A("open", k.conv.live ? "Show" : "Resume", "⏎"));
      break;
    case "older":
      break;
  }
  out.push(A("new_section", "New section", "S"));
  return out;
}

/** Keyboard shortcut → action (the TUI's keys). */
export function actionForKey(key: string): ActionId | null {
  const map: Record<string, ActionId> = {
    n: "new",
    N: "new_ask",
    c: "start",
    C: "start_new",
    v: "side_by_side",
    o: "open_pr",
    y: "copy_notes",
    s: "send_notes",
    m: "move",
    S: "new_section",
    R: "rename",
    d: "delete",
    X: "cleanup",
  };
  return map[key] ?? null;
}
