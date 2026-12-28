import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { isNativeTag, latestReleaseUrl, makeNativeNotice, runsNativeApp } from "../../apps/desktop/src/nativeApp.ts";
import type { NativeAppState } from "../../apps/desktop/src/ipc.ts";
import { UPDATE_OWNER, UPDATE_REPO } from "../../apps/desktop/src/updater/policy.ts";

const GITHUB = { provider: "github", owner: UPDATE_OWNER, repo: UPDATE_REPO } as const;

const latestIs = (tag: string) => async () => Response.json({ tag_name: tag });
const offline = async () => Promise.reject(new TypeError("fetch failed"));
const signInPage = async () => new Response("<html>Sign in to this Wi-Fi</html>");
const refused = async () => new Response("Too many requests", { status: 429 });

/** One start of the app over a data folder. */
async function start(dataDir: string, request: typeof fetch, macos = "15.2") {
  const sent: NativeAppState[] = [];
  const notice = makeNativeNotice({ dataDir, macos, onChange: (state) => sent.push(state) });
  await notice.check(GITHUB, request);
  return { notice, sent, state: notice.state() };
}

const inFolder = (work: (dataDir: string) => Promise<void>) => async () => {
  const dataDir = mkdtempSync(join(tmpdir(), "uncut-native-app-"));
  try {
    await work(dataDir);
  } finally {
    rmSync(dataDir, { recursive: true, force: true });
  }
};

test("the native app is out from tag v0.1.0 on, never with a 0.0.x or a nightly", () => {
  for (const tag of ["v0.1.0", "v0.1.12", "v0.2.0", "v1.0.0"]) assert.equal(isNativeTag(tag), true, tag);
  for (const tag of ["v0.0.10", "v0.0.99", "v0.1.0-nightly.20270101.3", "native", "", null]) assert.equal(isNativeTag(tag), false, String(tag));
});

test("the question goes to the address the updater reads its latest release from", () => {
  assert.equal(latestReleaseUrl(GITHUB), "https://github.com/blazejkustra/uncut/releases/latest");
});

test(
  "nothing before it is published or while the answer is missing; then it asks on every start until answered",
  inFolder(async (dataDir) => {
    for (const request of [latestIs("v0.0.10"), offline, signInPage, refused]) {
      const { state, sent } = await start(dataDir, request);
      assert.deepEqual([state.isOut, state.asks, sent.length], [false, false, 0]);
    }
    for (const _start of [1, 2]) {
      const { state, sent } = await start(dataDir, latestIs("v0.1.0"));
      assert.deepEqual([state.isOut, state.asks], [true, true]);
      assert.equal(sent.at(-1)?.asks, true);
    }
  }),
);

test(
  "after an answer it never opens by itself again, but stays reachable, also offline",
  inFolder(async (dataDir) => {
    const first = await start(dataDir, latestIs("v0.1.0"));
    first.notice.answer();
    assert.deepEqual([first.sent.at(-1)?.isOut, first.sent.at(-1)?.asks], [true, false]);
    for (const request of [latestIs("v0.1.0"), latestIs("v0.2.0"), offline]) {
      const { state } = await start(dataDir, request);
      assert.deepEqual([state.isOut, state.asks], [true, false]);
    }
  }),
);

test(
  "a release taken back hides it again",
  inFolder(async (dataDir) => {
    await start(dataDir, latestIs("v0.1.0"));
    const { state, sent } = await start(dataDir, latestIs("v0.0.10"));
    assert.deepEqual([state.isOut, state.asks, sent.at(-1)?.isOut], [false, false, false]);
  }),
);

test("the native app needs macOS 14", () => {
  assert.deepEqual(["13.7.4", "14.0", "15.2", "27.2"].map(runsNativeApp), [false, true, true, true]);
});
