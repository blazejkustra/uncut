// The native Uncut that replaces this app: whether it is published, whether this Mac can run it, and
// whether the user has answered the notice about it. No electron import (unit-tested).
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import * as path from "node:path";

import type { NativeAppState } from "./ipc.ts";
import type { Feed } from "./updater/policy.ts";

export const NATIVE_DOWNLOAD_URL = "https://github.com/blazejkustra/uncut/releases/latest/download/Uncut-arm64.dmg";
const MIN_NATIVE_MACOS = 14;
const ANSWER_WITHIN_MS = 5000;

/** The page electron-updater asks for the latest published release (JSON when asked for it). */
export const latestReleaseUrl = (feed: Feed) =>
  feed.provider === "github" ? `https://github.com/${feed.owner}/${feed.repo}/releases/latest` : new URL("releases/latest", feed.url).href;

/** The native app starts at 0.1.0; every 0.0.x is this one. */
export function isNativeTag(tag: unknown) {
  const version = /^v(\d+)\.(\d+)\.\d+$/.exec(String(tag));
  return version !== null && (Number(version[1]) > 0 || Number(version[2]) > 0);
}

export const runsNativeApp = (macos: string) => Number(macos.split(".")[0]) >= MIN_NATIVE_MACOS;

/** Undefined when GitHub gave no usable answer (offline, an error page). */
async function isNativeOut(feed: Feed, request: typeof fetch): Promise<boolean | undefined> {
  try {
    const response = await request(latestReleaseUrl(feed), { headers: { Accept: "application/json" }, signal: AbortSignal.timeout(ANSWER_WITHIN_MS) });
    if (!response.ok) return undefined;
    const { tag_name: tag } = (await response.json()) as { tag_name?: unknown };
    return typeof tag === "string" ? isNativeTag(tag) : undefined;
  } catch {
    return undefined;
  }
}

interface Kept {
  readonly isOut: boolean;
  readonly answered: boolean;
}

function readKept(file: string): Kept {
  try {
    const kept = JSON.parse(readFileSync(file, "utf8")) as Partial<Kept> | null;
    return { isOut: kept?.isOut === true, answered: kept?.answered === true };
  } catch {
    return { isOut: false, answered: false };
  }
}

export function makeNativeNotice(options: { readonly dataDir: string; readonly macos: string; readonly onChange: (state: NativeAppState) => void }) {
  const file = path.join(options.dataDir, "native-app.json");
  let kept = readKept(file);
  let asks = false;

  const state = (): NativeAppState => ({ isOut: kept.isOut, asks, macos: options.macos, runsHere: runsNativeApp(options.macos) });
  const keep = (next: Kept) => {
    kept = next;
    try {
      mkdirSync(options.dataDir, { recursive: true });
      writeFileSync(file, JSON.stringify(kept));
    } catch (error) {
      console.log(`[native app] not remembered: ${(error as Error).message}`);
    }
    options.onChange(state());
  };

  return {
    state,
    /** Once per start. Without an answer the notice waits for the next start; what was known stays. */
    check: async (feed: Feed, request: typeof fetch) => {
      const isOut = await isNativeOut(feed, request);
      if (isOut === undefined) return;
      asks = isOut && !kept.answered;
      if (asks || isOut !== kept.isOut) keep({ ...kept, isOut });
    },
    answer: () => {
      asks = false;
      keep({ ...kept, answered: true });
    },
  };
}
export type NativeNotice = ReturnType<typeof makeNativeNotice>;
