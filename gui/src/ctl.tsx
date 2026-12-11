import { createContext, useContext, useSyncExternalStore } from "react";
import type { Controller } from "./store";

export const CtlContext = createContext<Controller | null>(null);

/** The controller; the component re-renders whenever its state changes. */
export function useCtl(): Controller {
  const c = useContext(CtlContext);
  if (!c) throw new Error("no controller");
  useSyncExternalStore(c.subscribe, c.getVersion);
  return c;
}
