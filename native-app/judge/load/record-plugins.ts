import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

import { OUTPUT, REFERENCE } from "./paths.ts";
import { recordedConnection, type Entry, type Json } from "./recorded-connection.ts";
import { startReferenceServer } from "./reference-server.ts";

const JUDGE = resolve(import.meta.dirname, "../protocol");
const PACK = "judge.lower-thirds";
const HOUSE = "judge.house";
const SINGER = "judge.singer";
const SONG = { generator: "generate.singer.song", prompt: "La la la" };

type Rpc = Awaited<ReturnType<typeof recordedConnection>>;

const pack = (name: string) => ({ source: join(JUDGE, "packs", name) });

async function allow(rpc: Rpc, id: string) {
  const shown = (await rpc.call("plugins.list")).find((plugin: Json) => plugin.id === id);
  await rpc.call("plugins.approve", { id, dir: shown.dir, capabilities: shown.capabilities, ...(shown.skillsHash && { skills: shown.skillsHash }) });
}

async function recordPlugins(rpc: Rpc, root: string) {
  await rpc.call("plugins.contributions");
  await rpc.call("plugins.catalog");
  await rpc.call("plugins.check");
  await rpc.call("plugins.approve", { id: "nobody", dir: "/", capabilities: [] });
  await rpc.call("plugins.approve", { id: HOUSE, dir: join(JUDGE, "plugins/house-rules"), capabilities: ["network"] });
  await rpc.call("plugins.approve", { id: HOUSE, dir: join(JUDGE, "elsewhere"), capabilities: ["project:read", "network"] });
  await rpc.call("plugins.revoke", { id: HOUSE });
  await rpc.call("plugins.revoke", { id: "whisper.transcribe" });

  for (const name of ["lower-thirds", "broken", "newer", "like-whisper", "nowhere"]) await rpc.call("plugins.install", pack(name));
  await rpc.call("plugins.install", { source: "" });
  await rpc.call("plugins.install", { source: "ftp://example.com/plugin" });
  await rpc.call("plugins.contributions");
  await allow(rpc, PACK);
  await rpc.call("plugins.contributions");
  await rpc.call("plugins.disable", { id: PACK });
  await rpc.call("plugins.revoke", { id: PACK });
  await rpc.call("plugins.contributions");
  await rpc.call("plugins.uninstall", { id: PACK });
  await rpc.call("plugins.uninstall", { id: PACK });
  await rpc.call("plugins.uninstall", { id: HOUSE });
  await rpc.call("plugins.uninstall", { id: "whisper.transcribe" });
  await rpc.call("plugins.enable", { id: "nobody" });
  await rpc.call("plugins.disable", { id: "nobody" });

  await rpc.call("plugins.enable", { id: "typegpu.effects" });
  await allow(rpc, "typegpu.effects");
  await rpc.call("plugins.contributions");
  await rpc.call("plugins.disable", { id: "typegpu.effects" });

  await rpc.call("plugins.addComponent", { id: "nobody.nothing" });
  await rpc.call("project.create", { parentDir: root, name: "Film", canvas: { width: 1280, height: 720, fps: 30 } });
  await rpc.call("plugins.check");
  await allow(rpc, HOUSE);
  await rpc.call("plugins.check");
}

async function recordGenerating(rpc: Rpc) {
  const jobs = rpc.stream("generate.jobs");
  await rpc.call("keys.list");
  await rpc.call("generate.list");
  await rpc.call("keys.set", { provider: "openai", key: "  " });
  await rpc.call("keys.set", { provider: "openai", key: "two words" });
  await rpc.call("keys.set", { provider: "openai", key: "sk-not-a-key-0123456789" });
  await rpc.call("generate.list");
  await rpc.call("keys.remove", { provider: "openai" });
  await rpc.call("keys.remove", { provider: "openai" });

  await rpc.call("plugins.install", pack("singer"));
  await rpc.call("generate.list");
  await allow(rpc, SINGER);
  await rpc.call("generate.list");
  await rpc.call("generate.choices", { generator: SONG.generator, option: "mood" });
  await rpc.call("generate.choices", { generator: SONG.generator, option: "choir" });
  await rpc.call("generate.choices", { generator: "generate.elevenlabs.voiceover", option: "voice" });
  await rpc.call("generate.choices", { generator: "generate.nobody", option: "voice" });

  const refused = [
    SONG,
    { ...SONG, prompt: "a prompt that is too long for this one" },
    { ...SONG, seconds: 20 },
    { ...SONG, options: { mood: "sad" } },
    { ...SONG, options: { choir: "yes" } },
    { ...SONG, options: { tempo: "fast" } },
    { ...SONG, kind: "image" },
    { generator: "generate.nobody", prompt: "x" },
    { generator: "generate.gpt-image", prompt: "x" },
    { generator: "generate.gpt-image", prompt: "x", size: "1x1" },
    { generator: "generate.gpt-image", prompt: "x", kind: "video" },
    { generator: "generate.gpt-image", prompt: "x", options: { mood: "sad" } },
    { generator: "generate.veo", prompt: "x", seconds: 5 },
    { generator: "generate.veo", prompt: "x", size: "1:1" },
    { generator: "generate.sound", prompt: "x", seconds: 60 },
    { generator: "generate.sound", prompt: " " },
    { generator: "generate.svg", prompt: "x", size: "huge" },
    { generator: "generate.svg", prompt: "x".repeat(4001) },
  ];
  for (const request of refused) await rpc.call("generate.start", request);

  const { jobId } = await rpc.call("generate.start", { generator: "generate.svg", prompt: "A yellow sun on navy", kind: "image", size: "640x360", name: "sun", placeAt: 30 });
  await rpc.eventOf(jobs, (all) => all.some((job: Json) => job.id === jobId && job.phase === "done"));
  await rpc.call("project.get");
  await rpc.call("generate.cancel", { jobId });
  await rpc.call("generate.cancel", { jobId: "unknown" });
  await rpc.call("project.close");
  await rpc.call("generate.start", { generator: "generate.svg", prompt: "x" });
}

const withoutPaths = (log: ReadonlyArray<Entry>, root: string) =>
  log
    .map((entry) =>
      JSON.stringify(entry)
        .replaceAll(join(root, "data"), "<data>")
        .replaceAll(root, "<work>")
        .replaceAll(JUDGE, "<judge>")
        .replaceAll(join(REFERENCE, "plugins"), "<bundled>"),
    )
    .join("\n");

mkdirSync(join(OUTPUT, "rpc"), { recursive: true });
const root = realpathSync(mkdtempSync(join(tmpdir(), "uncut-rpc-")));
try {
  writeFileSync(join(root, "plan.json"), "[]");
  const server = await startReferenceServer(root, "data", {
    UNCUT_PLUGINS_DIR: join(JUDGE, "plugins"),
    UNCUT_CLAUDE: join(REFERENCE, "test/helpers/fake-claude.ts"),
    FAKE_PLAN: join(root, "plan.json"),
  });
  const log: Array<Entry> = [];
  const rpc = await recordedConnection("first", server.ready.port, server.ready.token, log);
  await rpc.call("plugins.list");
  await recordPlugins(rpc, root);
  await recordGenerating(rpc);
  rpc.close();
  await server.stop();
  writeFileSync(join(OUTPUT, "rpc", "plugins.jsonl"), `${withoutPaths(log, root)}\n`);
  console.log(`${log.length} lines, methods ${new Set(log.flatMap((entry) => (entry.request ? [entry.request.method] : []))).size}`);
} finally {
  rmSync(root, { recursive: true, force: true });
}
process.exit(0);
