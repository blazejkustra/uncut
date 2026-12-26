import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import type { Page } from "puppeteer-core";

import type { AppUnderTest, ExportOutcome, ExportRequest, LaunchTimes, RunningApp } from "./app.ts";
import { runExport, type Client } from "./export-job.ts";
import { REFERENCE, TYPESCRIPT_APP } from "./paths.ts";
import { windowSeen } from "./tools.ts";

type AppHelper = typeof import("../../../test/helpers/app.ts");
type ServerHelper = typeof import("../../../test/helpers/server.ts");

process.chdir(REFERENCE);
const helper = async <T>(name: string) => (await import(pathToFileURL(join(REFERENCE, "test/helpers", name)).href)) as T;
const { launchApp, waitForWelcome, freePort, appEnv, lockReleased } = await helper<AppHelper>("app.ts");
const { connect } = await helper<ServerHelper>("server.ts");
const puppeteer = createRequire(join(REFERENCE, "package.json"))("puppeteer-core") as typeof import("puppeteer-core").default;

const PLAY_TIMEOUT_MS = 5 * 60_000;
const DISPLAY_SWITCHES = ["--force-device-scale-factor=2", "--force-color-profile=srgb", "--force-prefers-no-reduced-motion"];
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** Runs in the page: milliseconds from the action until `isDone` holds and that state is painted. */
async function untilPainted(page: Page, action: string, isDone: string) {
  return page.evaluate(
    async (action, isDone) => {
      const done = new Function(`return (${isDone})`) as () => boolean;
      const nextFrame = () => new Promise((resolve) => requestAnimationFrame(resolve));
      const started = performance.now();
      new Function(action)();
      while (!done()) {
        if (performance.now() - started > 60_000) throw new Error(`nothing happened within 60 s: ${isDone}`);
        await nextFrame();
      }
      await nextFrame();
      return performance.now() - started;
    },
    action,
    isDone,
  );
}

const pressKey = (key: string, code: string, command = false) =>
  `(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key: "${key}", code: "${code}", metaKey: ${command}, bubbles: true, cancelable: true }))`;

const PICTURE_SHOWN = `(() => {
  const frame = document.querySelector("[data-testid=preview-frame]");
  if (!frame || Number(frame.dataset.gpuLayers ?? 0) === 0) return false;
  const videos = [...frame.querySelectorAll(".pv-box > video")];
  return videos.length > 0 && videos.some((video) => video.readyState >= 2);
})()`;

const itemCount = (page: Page) => page.$$eval("[data-testid=timeline-item]", (items) => items.length);

async function openRecent(page: Page, dir: string) {
  const row = `document.querySelector('[data-testid=recent][title=${JSON.stringify(dir)}]')`;
  await page.waitForFunction(`!!${row} && !${row}.disabled`);
  return untilPainted(page, `${row}.click()`, PICTURE_SHOWN);
}

async function playThrough(page: Page) {
  const playing = "document.querySelector('[data-testid=preview-frame]').dataset.playing === 'true'";
  await page.keyboard.press("Home");
  await wait(1500);
  await page.keyboard.press("Space");
  await page.waitForFunction(playing, { polling: 100 });
  await page.waitForFunction(`!(${playing})`, { polling: 1000, timeout: PLAY_TIMEOUT_MS });
}

async function placePlayhead(page: Page, frame: number) {
  await page.keyboard.press("Home");
  for (let i = 0; i < frame; i++) await page.keyboard.press("ArrowRight");
  await page.waitForFunction((wanted) => document.querySelector<HTMLElement>("[data-testid=preview-frame]")?.dataset.frame === String(wanted), {}, frame);
}

async function engineClient(page: Page) {
  const { url, token } = await page.evaluate(() =>
    (window as unknown as { uncut: { getServerConnection: () => Promise<{ url: string; token: string }> } }).uncut.getServerConnection(),
  );
  return connect(Number(new URL(url).port), token);
}

async function exportVideo(client: Client, request: ExportRequest): Promise<ExportOutcome> {
  const started = performance.now();
  const job = await runExport(client, request);
  return {
    wallSeconds: (performance.now() - started) / 1000,
    warnings: job.warnings ?? [],
    ...(job.encoder ? { encoder: job.encoder } : {}),
    ...(job.codec ? { codec: job.codec } : {}),
  };
}

/** App data as after onboarding, with these projects under Recent. */
function prepareDataDir(dataDir: string, projects: ReadonlyArray<string>) {
  mkdirSync(dataDir, { recursive: true });
  writeFileSync(join(dataDir, "settings.json"), JSON.stringify({ onboarded: true }));
  const recents = projects.map((dir) => ({ dir, name: dir.slice(dir.lastIndexOf("/") + 1, -".uncut".length), openedAt: new Date().toISOString() }));
  writeFileSync(join(dataDir, "recents.json"), JSON.stringify(recents));
}

async function launch(dataDir: string, projects: ReadonlyArray<string>): Promise<RunningApp> {
  prepareDataDir(dataDir, projects);
  const app = await launchApp({ command: TYPESCRIPT_APP, env: { UNCUT_DATA_DIR: dataDir, UNCUT_PROXIES: process.env.UNCUT_LOAD_PROXIES ?? "off" } });
  const { page } = app;
  await waitForWelcome(page);
  let client: Client | undefined;
  const engine = async () => (client ??= await engineClient(page));
  return {
    pid: app.proc.pid!,
    openProject: (dir) => openRecent(page, dir),
    playThrough: () => playThrough(page),
    placePlayhead: (frame) => placePlayhead(page, frame),
    splitAtPlayhead: async () => {
      const wanted = (await itemCount(page)) + 1;
      return untilPainted(page, pressKey("s", "KeyS"), `document.querySelectorAll("[data-testid=timeline-item]").length === ${wanted}`);
    },
    undo: async () => {
      const wanted = (await itemCount(page)) - 1;
      return untilPainted(page, pressKey("z", "KeyZ", true), `document.querySelectorAll("[data-testid=timeline-item]").length === ${wanted}`);
    },
    timedCall: async (method, payload) => {
      const calls = await engine();
      const started = performance.now();
      await calls.ok(method, payload);
      return performance.now() - started;
    },
    exportVideo: async (request) => exportVideo(await engine(), request),
    letGo: async () => {
      client?.close();
      client = undefined;
      await app.browser.disconnect();
    },
    close: async () => {
      client?.close();
      await app.close();
    },
  };
}

async function paintTimes(port: number) {
  const browser = await puppeteer.connect({ browserURL: `http://127.0.0.1:${port}`, defaultViewport: null });
  const page = (await browser.pages()).find((candidate) => candidate.url().endsWith("index.html"))!;
  await waitForWelcome(page);
  const times = await page.evaluate(
    () =>
      new Promise<{ first: number; last: number }>((resolve) => {
        const first = performance.getEntriesByName("first-contentful-paint")[0]!.startTime;
        new PerformanceObserver((list) =>
          resolve({ first: performance.timeOrigin + first, last: performance.timeOrigin + list.getEntries().at(-1)!.startTime }),
        ).observe({
          type: "largest-contentful-paint",
          buffered: true,
        });
      }),
  );
  await browser.disconnect();
  return times;
}

async function timeLaunch(dataDir: string): Promise<LaunchTimes> {
  prepareDataDir(dataDir, []);
  const port = await freePort();
  const env = appEnv({
    ...process.env,
    UNCUT_TEST_BACKGROUND: "1",
    UNCUT_TEST_MEDIA: "fake",
    UNCUT_TELEMETRY: "off",
    UNCUT_TOOLS_DIR: "",
    UNCUT_DATA_DIR: dataDir,
    UNCUT_CDP: String(port),
  });
  const startedAt = Date.now();
  const child = spawn(TYPESCRIPT_APP, DISPLAY_SWITCHES, { env, stdio: "ignore" });
  const exited = new Promise((resolve) => child.once("exit", resolve));
  try {
    const windowAt = await windowSeen(child.pid!);
    await wait(1500);
    const paint = await paintTimes(port);
    return { windowMs: windowAt - startedAt, firstPaintMs: paint.first - startedAt, lastPaintMs: paint.last - startedAt };
  } finally {
    child.kill();
    await exited;
    await lockReleased(join(dataDir, "electron"));
  }
}

export const typescriptApp: AppUnderTest = { launch, timeLaunch };
