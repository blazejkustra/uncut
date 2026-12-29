// The notice about the native Uncut in the packaged app, and its updater next to the native release:
// that release's feed still names this version. A server on this Mac answers for GitHub.
// Screenshots: test-output/native-app-*.png.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync } from "node:fs";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

import { launchApp, lockApps, unlockApps, type LaunchedApp, waitForWelcome } from "../helpers/app.ts";

const APP = resolve("dist/mac-arm64/Uncut.app/Contents/MacOS/Uncut");
const skip = existsSync(APP) ? false : `packaged app not built: run pnpm dist to create ${APP}`;
const VERSION = (JSON.parse(readFileSync("apps/desktop/package.json", "utf8")) as { version: string }).version;
const FEED = `version: ${VERSION}\nfiles:\n  - url: Uncut-${VERSION}-arm64-mac.zip\n    sha512: AAAA\n    size: 1\n`;
const UP_TO_DATE = `[updater] up to date (${VERSION}; the feed has ${VERSION})`;
const NOTICE = "[data-testid=native-notice]";
const LINE = "[data-testid=native-line]";
const DOWNLOAD = "https://github.com/blazejkustra/uncut/releases/latest/download/Uncut-arm64.dmg";

let root: string, server: Server, address: string;
let latest = "v0.0.10";
let asked = 0;
let app: LaunchedApp | undefined;

async function start(data: string, macos = "15.2") {
  await app?.close();
  const before = asked;
  app = await launchApp({
    command: APP,
    env: { UNCUT_DATA_DIR: join(root, data), UNCUT_UPDATE_FEED: address, UNCUT_UPDATE_FIRST_CHECK_MS: "200", UNCUT_TEST_DIALOG: "[]", UNCUT_TEST_MACOS: macos },
  });
  await waitForWelcome(app.page);
  for (const end = Date.now() + 10_000; !app.output().includes(UP_TO_DATE) && Date.now() < end;) await new Promise((r) => setTimeout(r, 50));
  assert.ok(app.output().includes(UP_TO_DATE), app.output());
  assert.equal(asked, before + 1, "one question to GitHub per start");
  await new Promise((r) => setTimeout(r, 500));
  return app;
}
const shows = async (selector: string) => (await app!.page.$(selector)) !== null;
const shot = (name: string) => app!.page.screenshot({ path: `test-output/native-app-${name}.png` });

before(async () => {
  if (skip) return;
  await lockApps();
  mkdirSync("test-output", { recursive: true });
  root = realpathSync(mkdtempSync(join(tmpdir(), "uncut-native-app-")));
  server = createServer((request, response) => {
    if (request.url?.startsWith("/latest-mac.yml")) return void response.writeHead(200).end(FEED);
    if (request.url !== "/releases/latest") return void response.writeHead(404).end();
    asked += 1;
    response.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ tag_name: latest }));
  });
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
  address = `http://127.0.0.1:${(server.address() as AddressInfo).port}/`;
});
after(async () => {
  if (skip) return;
  await app?.close();
  unlockApps();
  server.closeAllConnections();
  server.close();
  rmSync(root, { recursive: true, force: true });
});

test("the notice waits for the native release, asks once, stays reachable, and offers no download on macOS 13", { skip, timeout: 120_000 }, async () => {
  await start("mac");
  assert.deepEqual([await shows(NOTICE), await shows(LINE)], [false, false]);
  await shot("not-published");

  latest = "v0.1.0";
  const { page } = await start("mac");
  await page.waitForSelector(NOTICE);
  await shot("notice");
  await page.click("[data-testid=native-notice-keep]");
  await page.waitForSelector(NOTICE, { hidden: true });
  await page.waitForSelector(LINE);
  await shot("welcome-line");

  const again = await start("mac");
  assert.deepEqual([await shows(NOTICE), await shows(LINE)], [false, true]);
  assert.equal(await shows("[data-testid=update-toast]"), false);
  await again.page.click(LINE);
  await again.page.waitForSelector(NOTICE);
  await again.page.click("[data-testid=native-notice-get]");
  await again.page.waitForSelector(NOTICE, { hidden: true });
  assert.ok(again.output().includes(`[test] open ${DOWNLOAD}`));

  const old = await start("old-mac", "13.7.4");
  await old.page.waitForSelector("[data-testid=native-notice-macos]");
  assert.equal(await shows("[data-testid=native-notice-get]"), false);
  await shot("macos-13");
  assert.deepEqual(old.errors, []);
});
