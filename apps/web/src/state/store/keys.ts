import type { MenuCommand } from "../bridge.ts";
import { actions } from "./actions.ts";
import { online, state } from "./core.ts";
import { justClosedProject } from "./actions/project.ts";
import { environmentsUsable, flagOn } from "../../settings/labs.ts";
import { openNativeNotice } from "../nativeApp.ts";
import { panels } from "../../editor/layout.ts";
import { linkImportReady, openLinkImport } from "../../panels/library/linkImport.ts";
import { slip, slipOpen } from "../../timeline/slip/slipView.ts";

export function runCommand(command: MenuCommand) {
  // The way to another environment works while this one is away.
  // D245: behind the Labs flag (the menu item is disabled too), except to leave an active remote.
  if (command.type === "open-environments") return void (environmentsUsable(flagOn("environments"), state.environment.kind) && actions.openEnvironments());
  // #76 (D256): the editor's layout is local UI too (only with a project open).
  if (command.type === "toggle-panel") return void (state.snapshot && panels.toggle(command.panel));
  if (command.type === "focus-mode") return void (state.snapshot && panels.focus());
  // Settings and the shortcuts sheet are local UI: they open while the server is away too.
  if (command.type === "open-settings") return actions.openSettings();
  if (command.type === "shortcuts") return actions.openShortcuts();
  if (command.type === "native-app") return openNativeNotice();
  // Everything below talks to the server; while it's away the buttons are disabled too.
  if (!online()) return;
  if (command.type === "open-setup") return actions.openSetup();
  if (command.type === "export") return actions.openExport();
  // #94 (D263, D280): File › Import from Link… opens Media's dialog (its plugin installed and allowed, a project open).
  if (command.type === "import-link") return void (state.snapshot && linkImportReady(state.plugins) && openLinkImport());
  switch (command.type) {
    case "new-project":
      // Over the editor if one is open; the current project only closes once the new one exists.
      return actions.showNewProject();
    case "open-project":
      return void actions.openWithDialog();
    case "open-recent":
      return void actions.openProject(command.dir);
    case "close-project":
      if (state.newProjectOpen) return actions.hideNewProject();
      return void actions.closeProject();
    case "undo":
    case "redo":
      return undoOrRedo(command.type);
  }
}

const TEXT_INPUT_TYPES = new Set(["text", "search", "number", "email", "url", "tel", "password"]);

export const isTextEntry = (el: EventTarget | null) =>
  el instanceof HTMLTextAreaElement || (el instanceof HTMLInputElement && TEXT_INPUT_TYPES.has(el.type)) || (el instanceof HTMLElement && el.isContentEditable);

// In a text field ⌘Z undoes typing; in the slip view, its last move; elsewhere the last project change.
function undoOrRedo(kind: "undo" | "redo") {
  if (isTextEntry(document.activeElement)) document.execCommand(kind);
  else if (slipOpen()) slip[kind]();
  else void actions[kind]();
}

// The menu shows these shortcuts but doesn't register them (registerAccelerator: false), so
// the keys arrive here and there is one code path for them.
export function onKeyDown(event: KeyboardEvent) {
  if (!event.metaKey || event.altKey || event.ctrlKey) return;
  const key = event.key.toLowerCase();
  // D243: with no project ⌘W is the menu's native Close (the window, and the app). A ⌘W held
  // down, or pressed again, just as a project closes would reach it: kept here, so closing a
  // project never quits Uncut.
  if (key === "w" && !event.shiftKey && !state.snapshot && (event.repeat || justClosedProject())) return void event.preventDefault();
  const command: MenuCommand | undefined =
    key === "z"
      ? { type: event.shiftKey ? "redo" : "undo" }
      : event.shiftKey
        ? layoutCommand(key)
        : key === ","
          ? { type: "open-settings" }
          : key === "n"
            ? { type: "new-project" }
            : key === "e" && state.snapshot
              ? { type: "export" }
              : key === "o"
                ? { type: "open-project" }
                : key === "w" && state.snapshot
                  ? { type: "close-project" }
                  : undefined;
  if (!command) return;
  event.preventDefault();
  runCommand(command);
}

/** #76 (D256): ⇧⌘L, ⇧⌘I, ⇧⌘T hide or show the left panel, the right panel, the timeline; ⇧⌘F is focus mode. */
function layoutCommand(key: string): MenuCommand | undefined {
  if (!state.snapshot) return undefined;
  if (key === "l") return { type: "toggle-panel", panel: "lib" };
  if (key === "i") return { type: "toggle-panel", panel: "side" };
  if (key === "t") return { type: "toggle-panel", panel: "bottom" };
  if (key === "f") return { type: "focus-mode" };
  return undefined;
}
