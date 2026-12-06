// Clone a voice by recording it, on the packaged app with Chromium's fake microphone (no real
// device, no prompt): Record is the first source, with an editable text to read (Another text
// cycles the built-in ones; a text too long for 15 s can't be recorded) and no start, length,
// transcript or language fields. The picked microphone stays picked when the form is closed and
// opened again. Record, Stop, playback, then name and consent, Clone voice: the recording goes to
// the app's data folder (nothing in the project), needs no Whisper (the text is its transcript),
// and the clone gets as far as Reverb's model files, which a stub server refuses (the clone itself
// and the edited text as its transcript are covered on the server in reverb-voice.test.ts). A
// cloned voice is listed in the Voice picker and removed from there after a confirmation. A
// microphone macOS refused says how to fix it and opens System Settings.
// Screenshots: test-output/voice-record.png, voice-picker.png, voice-record-denied.png.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { createServer, type Server } from "node:http";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { Page } from "puppeteer-core";

import { DEFAULT_NAME, SCRIPT, SCRIPTS } from "../../apps/web/src/panels/generate/voiceTake.ts";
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
const value = (page: Page, selector: string) => page.$eval(selector, (el) => (el as HTMLInputElement).value);
const disabled = (page: Page, selector: string) => page.$eval(selector, (el) => (el as HTMLButtonElement).disabled);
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

async function openOfflineVoiceover(page: Page) {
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
}

async function openVoiceClone(page: Page) {
  await openOfflineVoiceover(page);
  await page.click("[data-testid=voice-clone-open]");
  await waitFor(page, "[data-testid=voice-clone]");
}

async function replaceScript(page: Page, words: string) {
  await page.$eval("[data-testid=voice-record-script]", (el) => (el as HTMLTextAreaElement).select());
  await page.keyboard.press("Backspace");
  await page.type("[data-testid=voice-record-script]", words);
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

const failWith = async (app: LaunchedApp, shot: string, error: unknown) => {
  await app.page.screenshot({ path: `test-output/${shot}` }).catch(() => {});
  return Object.assign(error as Error, { message: `${(error as Error).message}\n--- app output ---\n${app.output().slice(-4000)}` });
};

test("Clone a voice: edit the text, record it on the picked microphone, and the clone starts from the recording", { skip, timeout: 180000 }, async () => {
  const app = await launch("data");
  apps.add(app);
  const { page } = app;
  try {
    await openOfflineVoiceover(page);
    assert.equal(
      await page.$eval("[data-testid=generate-place]", (el) => (el as HTMLInputElement).checked),
      true,
      "a voiceover goes on the timeline by default",
    );
    await page.click("[data-testid=voice-clone-open]");
    await waitFor(page, "[data-testid=voice-clone]");
    assert.equal(await page.$eval("[data-testid=voice-clone-source-record]", (el) => el.getAttribute("aria-checked")), "true");
    assert.equal(await value(page, "[data-testid=voice-record-script]"), SCRIPT);
    await page.click("[data-testid=voice-record-next-script]");
    assert.equal(await value(page, "[data-testid=voice-record-script]"), SCRIPTS[1]);
    for (const field of ["start", "seconds", "transcript", "language", "name", "run"])
      assert.equal(await page.$(`[data-testid=voice-clone-${field}]`), null, `no ${field} field before there's a recording`);
    assert.match(await text(page, "[data-testid=voice-record-limit]"), /^3 to 15 seconds\. Reverb copies a voice best from a short, clean sample/);

    await replaceScript(page, `${SCRIPT} ${SCRIPT}`);
    assert.match(await text(page, "[data-testid=voice-record-estimate]"), /Shorten it to fit in 15 s/);
    assert.equal(await disabled(page, "[data-testid=voice-record-start]"), true, "a text too long to read in 15 s can't be recorded");
    await replaceScript(page, "Hello, this is my own voice, reading a few words I wrote myself.");
    assert.match(await text(page, "[data-testid=voice-record-estimate]"), /^About \d+ s to read/);

    await until(async () => (await page.$$("[data-testid=voice-record-mic] option")).length > 0, "the microphones are listed");
    const mics = await page.$$eval("[data-testid=voice-record-mic] option", (os) => os.map((o) => (o as HTMLOptionElement).value));
    assert.ok(!mics.includes("default"), `real devices only: ${mics.join(", ")}`);
    const initial = await value(page, "[data-testid=voice-record-mic]");
    const chosen = mics.find((m) => m !== initial);
    assert.ok(chosen, `a second microphone to pick: ${mics.join(", ")}`);
    await page.select("[data-testid=voice-record-mic]", chosen);
    await page.click("[data-testid=voice-clone-close]");
    await page.click("[data-testid=voice-clone-open]");
    await waitFor(page, "[data-testid=voice-record-mic]");
    await sleep(500);
    assert.equal(await value(page, "[data-testid=voice-record-mic]"), chosen, "the picked microphone stays picked");
    await replaceScript(page, "Hello, this is my own voice, reading a few words I wrote myself.");

    await page.click("[data-testid=voice-record-start]");
    await waitFor(page, "[data-testid=voice-record-timer]");
    await until(async () => Number(await page.$eval("[data-testid=voice-record-level]", (el) => (el as HTMLElement).dataset.peak)) > 0, "the meter moves");
    await sleep(4500);
    assert.match(await text(page, "[data-testid=voice-record-timer]"), /^0:0[3-5] \/ 0:15$/);
    await page.click("[data-testid=voice-record-stop]");
    await waitFor(page, "[data-testid=voice-record-play]");
    await until(
      () => page.$eval("[data-testid=voice-record-playback]", (a) => (a as HTMLAudioElement).readyState > 0 && !(a as HTMLAudioElement).error),
      "the take plays back",
    );
    assert.match(await text(page, "[data-testid=voice-record-length]"), /^0:00 \/ \d\.\d s$/);
    assert.ok(await page.$("[data-testid=voice-record-again]"));
    assert.equal(await value(page, "[data-testid=voice-clone-name]"), DEFAULT_NAME);
    assert.equal(await disabled(page, "[data-testid=voice-clone-run]"), true, "consent first");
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
    throw await failWith(app, "voice-record-failure.png", error);
  }
});

const seededVoice = (id: string, name: string) => ({
  id,
  name,
  language: "en",
  transcript: "Hello there.",
  frames: 230,
  codes: [],
  createdAt: "2026-12-01T10:00:00.000Z",
  consent: { text: "I have the right to use this voice", at: "2026-12-01T10:00:00.000Z" },
});

test("Clone a voice: cloned voices are in the Voice picker, picked there and removed after a confirmation", { skip, timeout: 120000 }, async () => {
  const voices = join(root, "data-voices", "voices");
  mkdirSync(voices, { recursive: true });
  writeFileSync(join(voices, "voice-anna0001.json"), JSON.stringify(seededVoice("voice-anna0001", "Anna")));
  writeFileSync(join(voices, "voice-bart0002.json"), JSON.stringify(seededVoice("voice-bart0002", "Bart")));
  const app = await launch("data-voices");
  apps.add(app);
  const { page } = app;
  try {
    await openOfflineVoiceover(page);
    await page.click("[data-testid=voice-picker]");
    await waitFor(page, "[data-testid=voice-menu]");
    const own = await page.$$eval(".voice-own [data-testid=voice-option]", (os) => os.map((o) => (o as HTMLElement).dataset.id));
    assert.deepEqual(own, ["voice-anna0001", "voice-bart0002"]);
    assert.match(await text(page, ".voice-own [data-id=voice-anna0001]"), /Anna\s+9\.2 s sample/);
    await page.click("[data-testid=voice-option][data-id=voice-anna0001]");
    assert.equal(await page.$("[data-testid=voice-menu]"), null, "picking closes the list");
    assert.equal(await page.$eval("[data-testid=voice-picker]", (el) => (el as HTMLElement).dataset.value), "voice-anna0001");
    assert.match(await text(page, "[data-testid=voice-picker]"), /^Anna\s+Yours/);

    await page.click("[data-testid=voice-picker]");
    await page.click("[data-testid=voice-remove][data-id=voice-anna0001]");
    await waitFor(page, "[data-testid=voice-remove-confirm][data-id=voice-anna0001]");
    assert.match(await text(page, "[data-testid=voice-remove-confirm]"), /^Remove Anna\?/);
    await page.$eval("[data-testid=voice-picker]", (el) => el.closest(".voice-picker")!.scrollIntoView({ block: "start" }));
    await page.screenshot({ path: "test-output/voice-picker.png" });
    await page.click("[data-testid=voice-remove-no]");
    assert.ok(await page.$("[data-testid=voice-option][data-id=voice-anna0001]"), "Keep keeps it");
    assert.ok(existsSync(join(voices, "voice-anna0001.json")));

    await page.click("[data-testid=voice-remove][data-id=voice-anna0001]");
    await page.click("[data-testid=voice-remove-yes]");
    await until(async () => !(await page.$("[data-testid=voice-option][data-id=voice-anna0001]")), "Anna is gone from the list");
    assert.equal(existsSync(join(voices, "voice-anna0001.json")), false, "and from this Mac");
    await until(
      async () => (await page.$eval("[data-testid=voice-picker]", (el) => (el as HTMLElement).dataset.value)) === "en_male_narrator_1",
      "the voice in use falls back to the narrator",
    );
    assert.ok(await page.$("[data-testid=voice-option][data-id=voice-bart0002]"), "Bart stays");
    await page.keyboard.press("Escape");
    assert.equal(await page.$("[data-testid=voice-menu]"), null, "Escape closes the list");
    assert.deepEqual(app.errors, []);
  } catch (error) {
    throw await failWith(app, "voice-picker-failure.png", error);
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
    throw await failWith(app, "voice-record-denied-failure.png", error);
  }
});
