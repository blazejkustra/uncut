import { execFileSync, spawn } from "node:child_process";
import { chmodSync, cpSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";

import { driverAt, prepareDataDir } from "./app-native.ts";
import { REFERENCE, TYPESCRIPT_APP } from "./paths.ts";
import { usageDuring, type Usage } from "./tools.ts";

const USAGE = `UNCUT_NATIVE_APP=<release build> node play-words.ts [--runs 3]
What it costs to play a talk with captions while its transcript, the mixer and the meters are open, in both apps.`;
const APP = process.env.UNCUT_NATIVE_APP;
/** Longer takes are written down phrase by phrase, which the stand-in for whisper-cli can't do. */
const TAKE_SECONDS = 10;
const TAKES = 4;
const SECONDS = TAKE_SECONDS * TAKES;
const WORD_MS = 400;
const SETTLE_MS = 15_000;
const SPACE = 49;
const HOME = 115;
const MODEL = "ggml-large-v3-turbo-q5_0.bin";
const WHISPER = `#!/bin/sh
here="$(dirname "$0")"
while [ $# -gt 0 ]; do
  if [ "$1" = "-of" ]; then cp "$here/answer.json" "$2.json"; fi
  shift
done
`;

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

interface Node {
  readonly name: string;
  readonly role: string;
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

interface State {
  readonly playing: boolean;
  readonly frame: number;
  readonly words: { readonly count: number } | null;
}

function writeWhisper(folder: string) {
  const texts = ["the", "harbour", "is", "quiet", "before", "dawn", "and", "boats", "leave", "early"];
  const words = Array.from({ length: (TAKE_SECONDS * 1000) / WORD_MS }, (_, index) => ({
    text: ` ${texts[index % texts.length]}${index}${index % 10 === 9 ? "." : ""}`,
    offsets: { from: index * WORD_MS, to: index * WORD_MS + 350 },
    p: 0.9,
  }));
  const sentences = Array.from({ length: Math.ceil(words.length / 10) }, (_, index) => words.slice(index * 10, index * 10 + 10));
  const transcription = sentences.map((tokens) => ({
    offsets: { from: tokens[0]!.offsets.from, to: tokens.at(-1)!.offsets.to },
    text: tokens.map((token) => token.text).join(""),
    tokens,
  }));
  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, "answer.json"), JSON.stringify({ result: { language: "en" }, transcription }));
  writeFileSync(join(folder, "whisper-cli"), WHISPER);
  chmodSync(join(folder, "whisper-cli"), 0o755);
}

function writeProject(project: string) {
  const media = join(project, "media");
  mkdirSync(media, { recursive: true });
  const ffmpeg = (...args: ReadonlyArray<string>) =>
    execFileSync("ffmpeg", ["-v", "error", "-y", "-threads", "2", "-filter_threads", "2", ...args], { stdio: "inherit" });
  const picture = `testsrc2=s=1920x1080:r=30:d=${TAKE_SECONDS}`;
  const voice = `sine=f=300:r=48000:d=${TAKE_SECONDS},volume=enable='gte(mod(t,0.4),0.35)':volume=0`;
  const encoded = ["-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"];
  ffmpeg("-f", "lavfi", "-i", picture, "-f", "lavfi", "-i", voice, ...encoded, join(media, "talk.mp4"));
  ffmpeg("-f", "lavfi", "-i", `sine=f=440:r=48000:d=${SECONDS}`, join(media, "song.wav"));
  const duration = TAKE_SECONDS * 30;
  const takes = Array.from({ length: TAKES }, (_, at) => ({ media: "talk", in: 0, duration, link: `l${at}` }));
  const probe = { frames: duration, fps: 30, width: 1920, height: 1080, hasAudio: true };
  const tracks = [
    {
      id: "main",
      kind: "video",
      role: "main",
      name: "Footage",
      items: takes.map((take, at) => ({ ...take, id: `talk-${at}`, type: "clip", mute: true })),
    },
    {
      id: "voice",
      kind: "audio",
      name: "Voice",
      items: takes.map((take, at) => ({ ...take, id: `voice-${at}`, type: "audio", start: at * duration })),
    },
    {
      id: "music",
      kind: "audio",
      name: "Music",
      mixer: { effects: [{ module: "audio.duck", params: { under: ["voice"] } }] },
      items: [{ id: "music-1", type: "audio", media: "song", in: 0, start: 0, duration: SECONDS * 30, gainDb: -12 }],
    },
  ];
  const saved = {
    format: "uncut/0",
    name: "Talk",
    canvas: { width: 1920, height: 1080, fps: 30 },
    textLooks: 1,
    media: [
      { id: "talk", kind: "video", name: "talk.mp4", path: "media/talk.mp4", probe },
      { id: "song", kind: "audio", name: "song.wav", path: "media/song.wav", probe: { frames: SECONDS * 30, fps: 30, hasAudio: true } },
    ],
    tracks,
  };
  writeFileSync(join(project, "project.json"), JSON.stringify(saved, null, 2));
}

async function launchNative(folder: string, project: string) {
  const data = join(folder, "data");
  prepareDataDir(data, []);
  mkdirSync(join(data, "models"), { recursive: true });
  writeFileSync(join(data, "models", MODEL), "a model");
  const socket = join(data, "driver");
  const env = { ...process.env, HOME: folder, PATH: `${join(folder, "tools")}:${process.env.PATH}`, UNCUT_KEYS: "memory", UNCUT_SHELL_ENV: "off" };
  const child = spawn(APP!, [project, "--data", data, "--driver", socket, "--size", "1440x900"], { env, stdio: ["ignore", "inherit", "inherit"] });
  const exited = new Promise<void>((resolve) => child.once("exit", () => resolve()));
  process.once("exit", () => child.kill("SIGKILL"));
  const { ask, close } = await driverAt(socket);
  await ask({ do: "waitIdle" });
  const state = () => ask<State>({ do: "state" });
  const find = async (name: string) => {
    for (const end = Date.now() + 20_000; Date.now() < end; await wait(100)) {
      const nodes = await ask<ReadonlyArray<Node>>({ do: "tree" });
      const node = nodes.findLast((node) => node.name === name);
      if (node) return node;
    }
    const names = (await ask<ReadonlyArray<Node>>({ do: "tree" })).map((node) => node.name).filter(Boolean);
    throw new Error(`nothing is called ${name}, only ${names.slice(0, 40).join(", ")}`);
  };
  const press = async (name: string) => {
    const node = await find(name);
    const at = { x: node.x + node.width / 2, y: node.y + node.height / 2 };
    for (const kind of ["move", "down", "up"]) await ask({ do: "pointer", kind, ...at, clicks: 1 });
    await ask({ do: "waitIdle" });
  };
  const until = async (what: string, isSo: (state: State) => boolean) => {
    for (const end = Date.now() + 20_000; Date.now() < end; await wait(100)) if (isSo(await state())) return;
    const { toast, words, analyses } = (await state()) as State & Record<string, unknown>;
    throw new Error(`never ${what}: ${JSON.stringify({ toast, words, analyses })}`);
  };
  const quit = async () => {
    await ask({ do: "quit" }).catch(() => undefined);
    close();
    const isGone = await Promise.race([exited.then(() => true), wait(10_000).then(() => false)]);
    if (!isGone) child.kill("SIGKILL");
  };
  return { pid: child.pid!, ask, state, press, until, quit };
}

/** Has the words written down and captions made of them, both kept in the project for both apps. */
async function prepare(folder: string, project: string) {
  const app = await launchNative(folder, project);
  await app.press("Transcript");
  await app.press("Transcribe talk.mp4");
  await app.until("the words", (state) => (state.words?.count ?? 0) > 90);
  await app.press("Make captions");
  await app.press("Make captions");
  await wait(2000);
  await app.quit();
}

async function playNative(folder: string, project: string): Promise<Usage> {
  const app = await launchNative(folder, project);
  await app.press("Transcript");
  await app.until("the words", (state) => (state.words?.count ?? 0) > 90);
  await app.press("Mixer");
  await wait(SETTLE_MS);
  await app.ask({ do: "key", code: HOME });
  await wait(1500);
  const { usage } = await usageDuring(app.pid, async () => {
    await app.ask({ do: "key", code: SPACE });
    if (!(await app.state()).playing) throw new Error("it doesn't play");
    console.log(`played: ${JSON.stringify(await app.ask({ do: "watchPlay" }))}`);
  });
  await app.ask({ do: "screenshot", path: join(tmpdir(), "uncut-play-words-native.png"), now: true });
  await app.quit();
  return usage;
}

type AppHelper = typeof import("../../../test/helpers/app.ts");

async function playTypescript(folder: string, project: string): Promise<Usage> {
  process.chdir(REFERENCE);
  const { launchApp, waitForWelcome } = (await import(join(REFERENCE, "test/helpers/app.ts"))) as AppHelper;
  const data = join(folder, "data-typescript");
  prepareDataDir(data, [project]);
  writeFileSync(join(data, "settings.json"), JSON.stringify({ onboarded: true }));
  const env = { UNCUT_DATA_DIR: data, UNCUT_PROXIES: "off" };
  const app = await launchApp({ command: TYPESCRIPT_APP, env });
  const { page } = app;
  await waitForWelcome(page);
  const recent = `document.querySelector('[data-testid=recent]')`;
  await page.waitForFunction(`!!${recent} && !${recent}.disabled`);
  await page.click("[data-testid=recent]");
  await page.waitForSelector("[data-testid=rail-transcript]");
  await page.click("[data-testid=rail-transcript]");
  await page.waitForFunction(`document.querySelector("[data-testid=transcript-panel]")?.innerText.includes("harbour")`);
  await page.click("[data-testid=bottom-mixer]");
  await page.waitForSelector("[data-testid=mixer-meter]");
  console.log(`its window: ${await page.evaluate("`${innerWidth} x ${innerHeight}`")}`);
  await wait(SETTLE_MS);
  const isPlaying = "document.querySelector('[data-testid=preview-frame]').dataset.playing === 'true'";
  await page.keyboard.press("Home");
  await wait(1500);
  const { usage } = await usageDuring(app.proc.pid!, async () => {
    await page.keyboard.press("Space");
    await page.waitForFunction(isPlaying, { polling: 100 });
    await page.waitForFunction(`!(${isPlaying})`, { polling: 1000, timeout: 180_000 });
  });
  await page.screenshot({ path: join(tmpdir(), "uncut-play-words-typescript.png") });
  await app.close();
  return usage;
}

const { values } = parseArgs({ options: { runs: { type: "string", default: "3" } } });
if (!APP) throw new Error(USAGE);
const folder = realpathSync(mkdtempSync(join(tmpdir(), "uncut-words-")));
try {
  writeWhisper(join(folder, "tools"));
  const made = join(folder, "Talk.uncut");
  writeProject(made);
  await prepare(folder, made);
  const results: Record<string, Array<number>> = { native: [], typescript: [] };
  for (let run = 0; run < Number(values.runs); run++) {
    for (const [name, play] of [["native", playNative], ["typescript", playTypescript]] as const) {
      const project = join(folder, `${name}-${run}`, "Talk.uncut");
      cpSync(made, project, { recursive: true });
      const { cpuPercent, gpuPercent, peakFootprintMb } = await play(folder, project);
      results[name]!.push(cpuPercent);
      console.log(`${name}: ${JSON.stringify({ cpuPercent, gpuPercent, peakFootprintMb })}`);
    }
  }
  for (const [name, all] of Object.entries(results)) console.log(`${name}, middle: ${all.toSorted((a, b) => a - b)[all.length >> 1]} % of a core`);
} finally {
  rmSync(folder, { recursive: true, force: true });
}
process.exit(0);
