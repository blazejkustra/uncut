import { asJson, type Project } from "../lib/core.ts";
import type { Random } from "../lib/random.ts";
import type { Draft, Generation } from "./families.ts";
import { FPS } from "./parts.ts";
import { randomProject } from "./world.ts";

type Json = Record<string, any>;
type Fields = Readonly<Record<string, string | undefined>>;

export const FEATURE_OF_INTERCHANGE: Readonly<Record<string, string>> = {
  "interchange.write": "interchange.fcpxml-out",
  "interchange.read": "interchange.fcpxml-in",
  "interchange.plan": "interchange.fcpxml-in",
};

const NAMES = ["A & B.mp4", "B#1.mov", 'Say "hi"', "Day <four>", "Zażółć 🚀", "two\r\n\nlines", "50%", "what?.mp4", "it's", "", "ÅNGSTRÖM  İ", "clip-2", "clip", "clip"];
const PATHS = ["/footage/My Trip/A & B.mp4", "/footage/B#1.mov", "/x/100%/what?.mov", "/x/Zażółć 🚀.mov", "/x/[a]{b}^`|\\.mov", "media/in the project.mp4", "/x/it's;(1),=+$.wav"];
const URLS = [
  "file:///x/one.mov",
  "file:///x/My%20Trip/two%23.mov",
  "file:///x/Za%C5%BC.mov",
  "file:///x/plain space.mov",
  "file://localhost/x/three.mov",
  "file:///x/a/../four.mov",
  "file:/x/five.mov",
  "FILE:///x/six.mov?query#part",
  "file:///x/bad%ZZ.mov",
  "file:///x/cut%F",
  "file:///x/not-utf8%FF.mov",
  "https://evil.example/one.mov",
  "six.mov",
  "",
  "  file:///x/spaces.mov  ",
  "file:///x/%2e%2e/seven.mov",
  "file:///C:/x/eight.mov",
  "file:\\\\\\x\\nine.mov",
];
const FRAME_LENGTHS = ["100/2500s", "1/25s", "1001/30000s", "1001/24000s", "1001/60000s", "100/3000s", "1/120s", "1/15s", "0.04s", "1/0s", "-1/30s", "s", undefined, "100/2997s"];
const KINDS = ["video", "image", "audio"] as const;

const escaped = (text: string) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/"/g, "&quot;").replace(/'/g, "&apos;");

/** Files as other editors write them, with what Uncut doesn't take among it. */
class FileWriter {
  private readonly rng: Random;
  private readonly base: number;
  private depth = 0;

  constructor(rng: Random) {
    this.rng = rng;
    this.base = rng.pick([24, 25, 30, 60, 2997 / 100]);
  }

  private time(low: number, high: number): string | undefined {
    const { rng } = this;
    const frames = rng.int(low, high);
    return rng.weighted<string | undefined>([
      [60, `${frames * 100}/${Math.round(this.base * 100)}s`],
      [15, `${Math.round(frames / this.base)}s`],
      [15, `${(frames / this.base).toFixed(3)}s`],
      [4, `${frames * 1001}/30000s`],
      [1, "1.2.3s"],
      [1, `${frames}`],
      [1, undefined],
    ]);
  }

  private element(name: string, fields: Fields, inside = ""): string {
    const { rng } = this;
    const quote = rng.chance(0.9) ? '"' : "'";
    const space = rng.chance(0.95) ? " " : "\n\t";
    const equals = rng.chance(0.97) ? "=" : " = ";
    const given = Object.entries(fields).filter((field): field is [string, string] => field[1] !== undefined);
    const written = given.map(([key, value]) => `${space}${key}${equals}${quote}${escaped(value)}${quote}`).join("");
    if (!inside && rng.chance(0.8)) return `<${name}${written}/>`;
    return `<${name}${written}>${inside}</${name}>`;
  }

  private ref = () => this.rng.pick(["a0", "a1", "a2", "a0", "a1", "a2", "a3", "a4", "a3", "a4", "gone", undefined]);
  private name = () => (this.rng.chance(0.85) ? this.rng.pick(NAMES) : undefined);

  private title(place: Fields): string {
    const { rng } = this;
    const style = rng.chance(0.9) ? this.element("text", {}, `<text-style ref="ts1">${escaped(rng.pick(NAMES))}</text-style><text-style>more</text-style>`) : "";
    return this.element("title", { ref: "t", name: this.name(), duration: this.time(0, 90), ...place }, style);
  }

  private connected(): string {
    const { rng } = this;
    if (this.depth > 1) return "";
    const lane = rng.chance(0.93) ? String(rng.pick([1, 1, 1, 2, 3, -1, -1, -2, 0, 1.5, "x", ""])) : undefined;
    return this.clip({ lane, offset: this.time(0, 900) });
  }

  private inside(): string {
    const { rng } = this;
    this.depth++;
    const parts = Array.from({ length: rng.pick([0, 0, 0, 1, 2]) }, () => this.connected());
    this.depth--;
    if (rng.chance(0.3)) parts.unshift(this.element("adjust-volume", { amount: rng.pick(["-6dB", "3dB", "0dB", "+3dB", "-3.5dB", "1.2.3dB", "loud"]) }));
    if (rng.chance(0.1)) parts.push("<!-- a <note> -->");
    if (rng.chance(0.1)) parts.push(this.element("marker", { start: "0s", value: "x > y" }));
    return parts.join(rng.chance(0.5) ? "\n" : "");
  }

  private clip(place: Fields): string {
    const { rng } = this;
    const fields = { name: this.name(), start: this.time(0, 600), duration: this.time(rng.chance(0.1) ? 0 : 1, 200), ...place };
    const asset = { ref: this.ref(), ...fields };
    return rng.weighted<() => string>([
      [50, () => this.element("asset-clip", asset, this.inside())],
      [10, () => this.element("video", asset, this.inside())],
      [5, () => this.element("audio", asset, this.inside())],
      [12, () => this.element("clip", fields, `${this.element(rng.pick(["video", "audio", "gap"]), { ref: this.ref(), offset: "0s", start: this.time(0, 50) })}${this.inside()}`)],
      [13, () => this.title(place)],
      [10, () => this.element(rng.pick(["ref-clip", "sync-clip", "mc-clip", "auditions", "spine"]), fields, this.inside())],
    ])();
  }

  private spine(): string {
    const { rng } = this;
    const start = rng.chance(0.8) ? 0 : 90_000;
    let at = start;
    const parts = Array.from({ length: rng.pick([0, 3, 6, 9, 12]) }, () => {
      const offset = rng.chance(0.85) ? `${at}/25s` : this.time(0, 500);
      at += rng.int(1, 200);
      return rng.weighted<() => string>([
        [85, () => this.clip({ offset })],
        [12, () => this.element("gap", { name: "Gap", offset, start: rng.pick(["0s", "3600s"]), duration: this.time(1, 90) }, this.inside())],
        [18, () => this.element("transition", { name: "Cross Dissolve", offset, duration: this.time(0, 30) })],
      ])();
    });
    const sequence = { format: rng.pick(["f", "f", "f", "f", "f", "f", "gone", undefined]), tcStart: start ? "3600s" : rng.pick(["0s", undefined]), name: this.name() };
    return this.element("sequence", sequence, `${rng.chance(0.1) ? "<note>hi</note>" : ""}${this.element("spine", {}, `${parts.join("\n")} `)}`);
  }

  private asset(at: number): string {
    const { rng } = this;
    const src = rng.pick(rng.chance(0.7) ? URLS.slice(0, 5) : URLS);
    const fields = { id: rng.chance(0.97) ? `a${at}` : undefined, name: this.name(), start: rng.chance(0.7) ? "0s" : this.time(0, 400), duration: "100s" };
    return rng.chance(0.4) ? this.element("asset", { ...fields, src }) : this.element("asset", fields, this.element("media-rep", { kind: "original-media", src }));
  }

  file(): string {
    const { rng } = this;
    const size = rng.pick([
      ["1920", "1080"],
      ["1080", "1920"],
      ["720.5", "3"],
      ["0", "10"],
      [undefined, "1080"],
      ["wide", "1080"],
    ]);
    const format = this.element("format", { id: rng.chance(0.95) ? "f" : undefined, frameDuration: rng.pick(FRAME_LENGTHS), width: size[0], height: size[1] });
    const resources = this.element("resources", {}, [format, ...Array.from({ length: 5 }, (_, at) => this.asset(at)), this.element("effect", { id: "t" })].join("\n"));
    const project = rng.chance(0.92) ? this.element("project", { name: this.name() }, this.spine()) : this.spine();
    const head = rng.pick(['<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE fcpxml>\n', "", '<!DOCTYPE fcpxml [<!ENTITY mine SYSTEM "file:///etc/passwd">]>', "\ufeff"]);
    const parts = rng.chance(0.97) ? [resources, this.element("library", {}, this.element("event", {}, project))] : [this.element("library", {}, project)];
    return head + this.element(rng.chance(0.98) ? "fcpxml" : "xmeml", { version: "1.10" }, parts.join("\n"));
  }
}

const TOKENS = ["<", ">", "&", "&amp;", "&#x41;", "&#960;", "&mine;", "&AMP;", "<!--", "-->", "<?", "?>", "]]>", "<![CDATA[x]]>", "\u00a0", "/", "</spine>", "<a>", "<a/>", '"', "'", "=", " b", "\0"];

function spoiled(rng: Random, text: string): string {
  let spoiled = text;
  for (let count = rng.int(1, 3); count > 0; count--) {
    const at = rng.int(0, spoiled.length);
    const end = Math.min(spoiled.length, at + rng.pick([0, 0, 1, 3, 12, 80]));
    const piece = rng.chance(0.7) ? rng.pick(TOKENS) : spoiled.slice(at, end).repeat(2);
    spoiled = spoiled.slice(0, at) + piece + spoiled.slice(end);
  }
  return spoiled.toWellFormed();
}

/** Names, places and levels as people have them. */
function dressed(rng: Random, project: Json): Json {
  const items = [project, ...(project.sequences ?? [])].flatMap((played: Json) => played.tracks).flatMap((track: Json) => track.items);
  project.name = rng.pick(NAMES) || "World";
  project.canvas.fps = rng.pick(FPS);
  for (const media of project.media) {
    if (rng.chance(0.5)) media.name = rng.pick(NAMES);
    if (rng.chance(0.5)) media.path = rng.pick(PATHS);
  }
  for (const item of items) {
    if (rng.chance(0.3)) item.name = rng.pick(NAMES);
    if (item.type === "text" && rng.chance(0.4)) item.text = rng.pick(NAMES);
    if (item.transitionIn && rng.chance(0.4)) item.transitionIn = { module: "transition.crossfade", duration: rng.int(1, 40) };
    if (rng.chance(0.4)) for (const field of ["effects", "keys", "transform", "speed", "speedKeys", "animation", "loop", "reverse"]) delete item[field];
    if (item.effects?.length && rng.chance(0.3)) item.effects = item.effects.map((effect: Json) => ({ ...effect, bypass: true }));
  }
  for (const track of project.tracks) if (track.role !== "main" && rng.chance(0.15)) track.hidden = true;
  return project;
}

export function* interchangeDrafts({ core, examples, seed }: Generation, rng: Random): Generator<Draft> {
  const define = `@interchange-${seed}`;
  const project = dressed(rng, structuredClone(randomProject(core, rng, examples)) as Json) as unknown as Project;
  const question = (fn: string, name: string, input: Json, covers?: ReadonlyArray<string>): Draft => ({
    id: `${fn}.${seed}.${name}`,
    fn,
    input,
    tolerance: "exact",
    ...(covers ? { covers } : {}),
  });
  yield { define, project };
  yield question("interchange.write", "fcpxml", { project: define, format: "fcpxml" });
  yield question("interchange.write", "edl", { project: define, format: "edl" }, ["interchange.edl"]);
  const written = core.interchange.writeFcpxml(core.nesting.flattenSequences(project), ({ path }) => path).text;
  const foreign = new FileWriter(rng).file();
  yield question("interchange.read", "own", { text: written });
  yield question("interchange.read", "foreign", { text: foreign });
  yield question("interchange.read", "spoiled", { text: spoiled(rng, rng.chance(0.3) ? written : foreign) });
  const text = rng.chance(0.4) ? written : foreign;
  const file = core.interchange.readFcpxml(text);
  const paths = "problem" in file ? [] : [...new Set(file.clips.flatMap(({ path }) => path ?? []))];
  const media = paths.filter(() => rng.chance(0.9)).map((path, at) => ({ path, id: `m-${at}`, kind: rng.pick(KINDS) }));
  const main = { id: rng.pick(["main", "i-clip", "t-text-1"]), kind: "video", role: "main", name: "Main", items: [] };
  const empty = { ...project, tracks: [main], sequences: undefined };
  yield question("interchange.plan", "random", { project: rng.chance(0.97) ? asJson(empty) : define, text, media });
}
