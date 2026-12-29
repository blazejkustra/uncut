// The notice about the native Uncut in the renderer: what the shell says about it, and whether the
// user opened the notice again (Welcome's line, the menu).
import { useSyncExternalStore } from "react";

import { bridge, type NativeAppState } from "./bridge.ts";

interface View extends NativeAppState {
  readonly reopened: boolean;
}

let view: View = { isOut: false, asks: false, macos: "", runsHere: false, reopened: false };
const listeners = new Set<() => void>();
const setView = (patch: Partial<View>) => {
  view = { ...view, ...patch };
  for (const l of listeners) l();
};
const subscribe = (l: () => void) => (listeners.add(l), () => void listeners.delete(l));
export const useNativeApp = () => useSyncExternalStore(subscribe, () => view);

let started = false;
/** Once, in the app window. */
export function startNativeApp() {
  if (started) return;
  started = true;
  bridge.onNativeApp?.(setView);
  void bridge.nativeApp?.().then(setView, () => {});
}

export const openNativeNotice = () => setView({ reopened: true });

export function answerNativeNotice(answer: "get" | "keep") {
  setView({ asks: false, reopened: false });
  void bridge.answerNativeApp?.(answer);
}
