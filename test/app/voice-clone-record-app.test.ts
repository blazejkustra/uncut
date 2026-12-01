// Clone a voice by recording it, on the packaged app with Chromium's fake microphone (no real
// device, no prompt): Record is the first source, with the script to read and "My voice" as the
// name, and no start, length, transcript or language fields. Record, Stop, playback, consent, Clone
// voice: the recording goes to the app's data folder (nothing in the project), is cut and needs no
// Whisper (the script is its transcript), and the clone gets as far as Reverb's model files, which
// a stub server refuses (the packaged app always runs the real Reverb runner; the clone itself is
// covered on the server in reverb-voice.test.ts). A microphone macOS refused says how to fix it
// and opens System Settings.
// Screenshots: test-output/voice-record.png, voice-record-denied.png.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { createServer, type Server } from "node:http";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { Page } from "puppeteer-core";

import { DEFAULT_NAME, SCRIPT } from "../../apps/web/src/panels/generate/voiceTake.ts";
import { launchApp, lockApps, unlockApps, type LaunchedApp, waitForWelcome } from "../helpers/app.ts";
import { until } from "../helpers/wait.ts";

const APP = resolve("dist/mac-arm64/Uncut.app/Contents/MacOS/Uncut");
const skip = existsSync(APP) ? false : `packaged app not built: run pnpm dist to create ${APP}`;

let root = "";
let stub: Server;
let stubPort = 0;
const apps = new Set<LaunchedApp>();
const waitFor = (page: Page, selector: string, timeout = 15000) => page.waitForSelector(selector, { timeout });
const text = (page: Page, selector: string) => page.$eval(selector, (el) => ((el as HTMLElement).innerText ?? "").trim());
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const asked: Array<string> = [];

before(async () => {
  if (skip) return;
  await lockApps();
  mkdirSync("test-output", { recursive: true });
  root = realpathSync(mkdtempSync(join(tmpdir(), "uncut-voice-record-app-")));
  stub = createServer((req, res) => {
    asked.push(req.url ?? "");
    res.writeHead(404).end();
  });
  await new Promise<void>((r) => stub.listen(0, "127.0.0.1", r));
  stubPort = (stub.address() as { port: number }).port;
});
after(async () => {
  for (const app of apps) await app.close();
  stub?.close();
  unlockApps();
  if (root) rmSync(root, { recursive: true, force: true });
});

async function openVoiceClone(page: Page) {
  await waitForWelcome(page);
  await page.click("[data-testid=new-project]");
  await waitFor(page, "[data-testid=new-project-form]");
  await page.click("[data-testid=choose-folder]");
  await page.waitForFunction(() => document.querySelector<HTMLElement>("[data-testid=parent-dir]")!.title !== "");
  await page.click("[data-testid=create]");
  await waitFor(page, "[data-testid=editor]");
  await page.click("[data-testid=rail-generate]");
  await waitFor(page, "[data-testid=generate-type-audio]");
  await page.click("[data-testid=generate-type-audio]");
  await waitFor(page, "[data-testid=generator][data-id='generate.reverb.voiceover']");
  await page.click("[data-testid=generator][data-id='generate.reverb.voiceover']");
  await waitFor(page, "[data-testid=voice-clone-open]:not([disabled])");
  await page.click("[data-testid=voice-clone-open]");
  await waitFor(page, "[data-testid=voice-clone]");
}

const projectsOf = (name: string) => {
  mkdirSync(join(root, name, "projects"), { recursive: true });
  return join(root, name, "projects");
};

const launch = (name: string, env: NodeJS.ProcessEnv = {}) =>
  launchApp({
    command: APP,
    env: {
      UNCUT_DATA_DIR: join(root, name),
      UNCUT_PLUGINS_DIR: join(root, "no-user-plugins"),
      UNCUT_TEST_DIALOG: JSON.stringify([projectsOf(name)]),
      UNCUT_REVERB_MODEL_URL: `http://127.0.0.1:${stubPort}`,
      UNCUT_WHISPER_MODEL_URL: "http://127.0.0.1:9",
      ...env,
    },
  });

test("Clone a voice: record the script, and the clone starts from the recording", { skip, timeout: 180000 }, async () => {
  const app = await launch("data");
  apps.add(app);
  const { page } = app;
  try {
    await openVoiceClone(page);
    assert.equal(await page.$eval("[data-testid=voice-clone-source]", (el) => (el as HTMLSelectElement).value), "record");
    assert.equal(await page.$eval("[data-testid=voice-clone-source] option", (el) => (el as HTMLOptionElement).textContent), "Record my voice");
    assert.equal(await text(page, "[data-testid=voice-record-script]"), SCRIPT);
    assert.equal(await page.$eval("[data-testid=voice-clone-name]", (el) => (el as HTMLInputElement).value), DEFAULT_NAME);
    for (const field of ["start", "seconds", "transcript", "language"])
      assert.equal(await page.$(`[data-testid=voice-clone-${field}]`), null, `no ${field} field for a recording`);
    assert.equal(await page.$eval("[data-testid=voice-clone-run]", (b) => (b as HTMLButtonElement).disabled), true, "nothing to clone yet");

    await page.click("[data-testid=voice-record-start]");
    await waitFor(page, "[data-testid=voice-record-timer]");
    await until(async () => Number(await page.$eval("[data-testid=voice-record-level]", (el) => (el as HTMLElement).dataset.peak)) > 0, "the meter moves");
    await sleep(4500);
    assert.match(await text(page, "[data-testid=voice-record-timer]"), /^0:0[3-5] \/ 0:15$/);
    await page.click("[data-testid=voice-record-stop]");
    await waitFor(page, "[data-testid=voice-record-playback]");
    await until(
      () => page.$eval("[data-testid=voice-record-playback]", (a) => (a as HTMLAudioElement).readyState > 0 && !(a as HTMLAudioElement).error),
      "the take plays back",
    );
    assert.match(await text(page, "[data-testid=voice-record-length]"), /^\d\.\d s recorded$/);
    assert.ok(await page.$("[data-testid=voice-record-again]"));
    assert.equal(await page.$eval("[data-testid=voice-clone-run]", (b) => (b as HTMLButtonElement).disabled), true, "consent first");
    await page.click("[data-testid=voice-clone-consent] input");
    assert.match(await text(page, "[data-testid=voice-clone-consent]"), /This is my own voice/);
    await page.screenshot({ path: "test-output/voice-record.png" });

    await page.click("[data-testid=voice-clone-run]");
    await waitFor(page, "[data-testid=voice-clone-error]", 60000);
    const error = await text(page, "[data-testid=voice-clone-error]");
    assert.doesNotMatch(error, /Whisper|sent to the server|seconds of sound/, error);
    assert.ok(
      asked.some((url) => url.endsWith(".safetensors")),
      `the clone asked for Reverb's model files: ${error}`,
    );
    const recording = join(root, "data", "voice-takes", "Recording.webm");
    assert.ok(statSync(recording).size > 1000, "the recording is in the app's data folder");
    const projects = projectsOf("data");
    const project = readdirSync(projects).find((f) => f.endsWith(".uncut"))!;
    assert.equal(existsSync(join(projects, project, "media", "uploads")), false, "nothing went into the project");
    assert.deepEqual(app.errors, []);
  } catch (error) {
    await page.screenshot({ path: "test-output/voice-record-failure.png" }).catch(() => {});
    throw Object.assign(error as Error, { message: `${(error as Error).message}\n--- app output ---\n${app.output().slice(-4000)}` });
  }
});

test("Clone a voice: a microphone macOS refused says how to fix it and opens System Settings", { skip, timeout: 120000 }, async () => {
  const app = await launch("data-denied", { UNCUT_TEST_MEDIA_ACCESS: JSON.stringify({ microphone: "denied", camera: "granted", screen: "granted" }) });
  apps.add(app);
  const { page } = app;
  try {
    await openVoiceClone(page);
    await waitFor(page, '[data-testid=voice-clone] [data-testid=capture-access][data-kind="microphone"][data-state="denied"]');
    assert.match(await text(page, "[data-testid=voice-clone]"), /isn't allowed to use the microphone\. Turn Uncut on in System Settings/);
    assert.equal(await page.$("[data-testid=voice-record-start]"), null);
    await page.$eval("[data-testid=voice-clone]", (el) => el.scrollIntoView({ block: "center" }));
    await page.screenshot({ path: "test-output/voice-record-denied.png" });
    await page.click("[data-testid=capture-open-settings-microphone]");
    await until(() => /Privacy_Microphone/.test(app.output()), "System Settings opened at Microphone");
  } catch (error) {
    await page.screenshot({ path: "test-output/voice-record-denied-failure.png" }).catch(() => {});
    throw Object.assign(error as Error, { message: `${(error as Error).message}\n--- app output ---\n${app.output().slice(-4000)}` });
  }
});
