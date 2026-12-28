// IPC between the desktop shell and the renderer. Payload types live in @uncut/contracts'
// neighbour, apps/web/src/state/bridge.ts, which is the renderer's view of the same bridge.
export const SERVER_CONNECTION_CHANNEL = "uncut:server-connection";
export const SERVER_EXIT_CHANNEL = "uncut:server-exit";
export const APP_INFO_CHANNEL = "uncut:app-info";
// Sync, read once by the preload: whether the preview plays to no output device (test background runs).
export const SILENT_AUDIO_CHANNEL = "uncut:silent-audio";
export const CHOOSE_FOLDER_CHANNEL = "uncut:choose-folder";
export const SHOW_IN_FOLDER_CHANNEL = "uncut:show-in-folder";
export const APP_STATE_CHANNEL = "uncut:app-state";
export const MENU_COMMAND_CHANNEL = "uncut:menu-command";
export const COPY_TEXT_CHANNEL = "uncut:copy-text";
export const CLIPBOARD_PATHS_CHANNEL = "uncut:clipboard-paths";
export const CHOOSE_MEDIA_CHANNEL = "uncut:choose-media";
export const CHOOSE_SAVE_PATH_CHANNEL = "uncut:choose-save-path";
// Environments (Phase 9, D106).
export const ENVIRONMENTS_CHANNEL = "uncut:environments";
export const ENVIRONMENT_ADD_CHANNEL = "uncut:environment-add";
export const ENVIRONMENT_TEST_CHANNEL = "uncut:environment-test";
export const ENVIRONMENT_RENAME_CHANNEL = "uncut:environment-rename";
export const ENVIRONMENT_REMOVE_CHANNEL = "uncut:environment-remove";
export const ENVIRONMENT_SWITCH_CHANNEL = "uncut:environment-switch";
export const ENVIRONMENT_STATUS_CHANNEL = "uncut:environment-status";
export const DOWNLOAD_EXPORT_CHANNEL = "uncut:download-export";
// U12 (D178): the shell asks before the window closes or the app quits; the renderer answers.
export const CLOSE_REQUEST_CHANNEL = "uncut:close-request";
export const CLOSE_ANSWER_CHANNEL = "uncut:close-answer";
export type CloseAnswer = "close" | "stay" | "asking";

// Outside agents over MCP (Settings › App).
export const MCP_STATE_CHANNEL = "uncut:mcp-state";
export const MCP_SET_CHANNEL = "uncut:mcp-set";
export const MCP_RENEW_TOKEN_CHANNEL = "uncut:mcp-renew-token";

export interface McpState {
  readonly enabled: boolean;
  readonly listening: boolean;
  readonly url: string;
  readonly token: string;
  readonly problem?: string;
}

// "brand" (D198): a file or a folder of logos and font files for a brand kit.
export type FolderPurpose = "parent" | "project" | "plugin" | "brand" | "sounds";

export interface AppInfo {
  readonly homeDir: string;
  // Where "New project" suggests saving: ~/Movies if it exists, else home.
  readonly defaultParentDir: string;
}

/** What the renderer tells the shell so the menu and ⌘W match the screen. */
export interface AppState {
  readonly projectOpen: boolean;
  readonly recents: ReadonlyArray<{ readonly name: string; readonly dir: string }>;
  /** D245: Environments can be opened (the Labs flag is on, or a remote is active). */
  readonly environments: boolean;
  /** #76 (D256): which parts of the editor show (the View menu's checkmarks). */
  readonly panels?: { readonly lib: boolean; readonly side: boolean; readonly bottom: boolean; readonly focus: boolean };
  /** #94 (D263, D280): File › Import from Link… shows (its plugin is installed and allowed). */
  readonly importLink?: boolean;
  /** The open project's folder, so opening it again elsewhere brings this window forward. */
  readonly projectDir?: string;
}

/** Several projects at once: the page asks before it opens a project; true when another window has it (now in front). */
export const PROJECT_WINDOW_CHANNEL = "uncut:project-window";

export interface EnvironmentInfo {
  readonly id: string;
  readonly name: string;
  readonly kind: "local" | "remote";
  readonly url?: string;
}

export type EnvironmentTest = { readonly ok: true; readonly version: string; readonly hostname: string } | { readonly ok: false; readonly message: string };

export type MenuCommand =
  | {
      readonly type:
        | "new-project"
        | "open-project"
        | "close-project"
        | "undo"
        | "redo"
        | "open-setup"
        | "open-settings"
        | "shortcuts"
        | "export"
        | "open-environments"
        | "import-link";
    }
  | { readonly type: "open-recent"; readonly dir: string }
  // #76 (D256): View › hide or show a part of the editor, focus mode.
  | { readonly type: "toggle-panel"; readonly panel: "lib" | "side" | "bottom" }
  | { readonly type: "focus-mode" }
  | { readonly type: "native-app" };

// Recording on this Mac (D114): permission states, asking, System Settings, screen and window sources.
export const MEDIA_ACCESS_CHANNEL = "uncut:media-access";
export const ASK_MEDIA_ACCESS_CHANNEL = "uncut:ask-media-access";
export const OPEN_PRIVACY_SETTINGS_CHANNEL = "uncut:open-privacy-settings";
export const CAPTURE_SOURCES_CHANNEL = "uncut:capture-sources";
// D209: the window's size for the welcome card or the editor.
export const WINDOW_MODE_CHANNEL = "uncut:window-mode";
// D209: the floating mini recorder (state from the app window, its buttons back to it).
export const MINI_RECORDER_CHANNEL = "uncut:mini-recorder";
export const MINI_RECORDER_STATE_CHANNEL = "uncut:mini-recorder-state";
export const MINI_RECORDER_ACTION_CHANNEL = "uncut:mini-recorder-action";

/** What the mini recorder shows; null closes it. */
export interface MiniRecorderState {
  readonly name: string;
  readonly phase: "countdown" | "recording" | "paused" | "saving";
  /** Seconds recorded so far (pauses left out), at the moment `at` (Date.now()). */
  readonly seconds: number;
  readonly at: number;
  readonly count?: number | undefined;
}
/** "ready": the mini window is listening (D267: a take now starts at once, so its state can come before the window does). */
export type MiniRecorderAction = "stop" | "pause" | "resume" | "cancel" | "ready";
export const CHOOSE_DISPLAY_SOURCE_CHANNEL = "uncut:choose-display-source";
// D210: whether this Mac can record its own sound.
export const SYSTEM_AUDIO_CHANNEL = "uncut:system-audio";

export type MediaAccessKind = "microphone" | "camera" | "screen";
export type MediaAccess = "not-determined" | "granted" | "denied" | "restricted" | "unknown";

/** A screen or window to record; a stand-in (tests) has an id starting "standin:". */
export interface CaptureSource {
  readonly id: string;
  readonly name: string;
  readonly kind: "screen" | "window";
  /** A small picture of it (a data: URL), "" when there's none. */
  readonly thumbnail: string;
  /** A window's app icon (a data: URL), the fallback when its picture is empty (D209). */
  readonly icon?: string;
}

// #102 (D276): auto-update. Main checks and downloads; the renderer shows the toasts, reports
// whether an export, a recording or an agent turn is running, and asks to restart.
export const UPDATE_STATUS_CHANNEL = "uncut:update-status";
export const UPDATE_BUSY_CHANNEL = "uncut:update-busy";
export const UPDATE_INSTALL_CHANNEL = "uncut:update-install";
export const UPDATE_CHECK_CHANNEL = "uncut:update-check";

/**
 * What the updater is doing. `manual`: the user asked (Uncut › Check for Updates…), so checking,
 * up to date and the download's progress show; an automatic check shows only "downloaded". A
 * failed check is never shown (logged only): it's "idle" again.
 */
export type UpdateStatus =
  | { readonly kind: "idle" }
  | { readonly kind: "checking"; readonly manual: boolean }
  | { readonly kind: "none"; readonly manual: boolean; readonly version: string }
  | { readonly kind: "downloading"; readonly manual: boolean; readonly version: string; readonly percent: number }
  | { readonly kind: "downloaded"; readonly version: string };

// The notice about the native Uncut: main knows whether it is published and answered.
export const NATIVE_APP_CHANNEL = "uncut:native-app";
export const NATIVE_APP_ANSWER_CHANNEL = "uncut:native-app-answer";
export interface NativeAppState {
  /** Published, as far as this Mac knows: Welcome's line and the menu item show. */
  readonly isOut: boolean;
  /** The notice opens by itself: found published in this run, never answered. */
  readonly asks: boolean;
  readonly macos: string;
  readonly runsHere: boolean;
}
export type NativeAppAnswer = "get" | "keep";
/** Restart to update's answer: "busy" while an export, a recording or an agent turn runs. */
export type UpdateInstallResult = "installing" | "busy" | "not-ready";
