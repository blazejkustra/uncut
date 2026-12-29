import type { Project } from "../lib/core.ts";
import type { Random } from "../lib/random.ts";
import type { Draft, Generation } from "./families.ts";

type Json = Record<string, any>;

const PLAIN_WORDS = [
  ..."whoosh swoosh woosh swish swipe click tap button pop bubble boom impact hit riser ding chime bell notification success win glitch".split(" "),
  ..."typing keyboard applause clapping laugh sparkle error wrong camera shutter toggle switch deep fast long loop 01 2 v3 lofi ambient piano".split(" "),
];
const OTHER_WORDS = ["Kraków", "ŻÓŁĆ", "Café", "ﬁnal", "日本", "Straße", "½", "😀", "naïve", "Über", "İstanbul", "ᴬ"];
const SEPARATORS = [" ", " ", " ", "-", "_", "  ", ", ", "/"];
const PEOPLE = ["Kinoton", "Some Artist", "José", "x_y-z", ""];

export const FEATURE_OF_LIBRARY: Readonly<Record<string, string>> = {
  "library.search": "rpc.library.search",
  "library.bundled": "sounds.online",
  "library.files": "rpc.library.folders",
  "library.credits": "arrange.credits",
  "library.words": "sounds.online",
};

class SoundWriter {
  private readonly rng: Random;
  private readonly names: ReadonlyArray<string>;

  constructor(rng: Random, names: ReadonlyArray<string>) {
    this.rng = rng;
    this.names = names;
  }

  /** A word as people type it: held letters, missing ones, capitals. */
  word(): string {
    const { rng } = this;
    const word = rng.pick(rng.chance(0.9) ? PLAIN_WORDS : OTHER_WORDS);
    return rng.weighted([
      [70, word],
      [10, word.toUpperCase()],
      [8, word.slice(0, Math.max(1, word.length - rng.int(1, 3))).toWellFormed()],
      [12, word.replace(/[aeiou]/, (letter) => letter.repeat(rng.int(2, 5)))],
    ]);
  }

  name(): string {
    const { rng } = this;
    const name = rng.pick(this.names);
    return rng.weighted([
      [50, name],
      [15, name.toUpperCase()],
      [15, name.replaceAll(" ", rng.pick(["", "-", "  "]))],
      [20, name.replace(/[aeiou]/, (letter) => letter.repeat(rng.int(2, 5)))],
    ]);
  }

  title(): string {
    const { rng } = this;
    const words = Array.from({ length: rng.int(1, 4) }, () => (rng.chance(0.15) ? this.name() : this.word()));
    return words.reduce((title, word) => title + rng.pick(SEPARATORS) + word).toWellFormed();
  }

  query(): string {
    const { rng } = this;
    return rng.weighted([
      [40, () => this.word()],
      [35, () => this.name()],
      [20, () => `${this.word()} ${this.word()}`],
      [5, () => rng.pick(["", " ", "!!", "zzqx", "\u3000pop\ufeff"])],
    ])();
  }

  queries = () => Array.from({ length: 5 }, () => this.query());

  sound(): Json {
    const { rng } = this;
    return {
      title: this.title(),
      tags: Array.from({ length: rng.int(0, 5) }, () => (rng.chance(0.1) ? this.name() : this.word())),
      ...(rng.chance(0.8) ? { license: rng.pick(["cc0", "by"]) } : {}),
      ...(rng.chance(0.8) ? { seconds: rng.pick([0.1, 0.15, 0.8, 4, 4.01, 10, 12, 15, 30, 31, 60, 228]) } : {}),
    };
  }

  file(): Json {
    const { rng } = this;
    const name = this.title().replaceAll("/", " ").replace(/^\./, "") || "sound";
    const extension = rng.pick(["wav", "mp3", "aiff"]);
    const folders = Array.from({ length: rng.int(0, 2) }, () => this.title().replaceAll("/", " "));
    return { name, path: [...folders, `${name}.${extension}`].join("/"), extension };
  }

  media(at: number): Json {
    const { rng } = this;
    const id = rng.pick(["openverse:b1", "openverse:b2", "freesound:7", "sfx:pop", `openverse:n${at}`]);
    const license = rng.pick(["cc0", "by", "by", "by-nc"]);
    const licenseVersion = license === "cc0" ? "1.0" : rng.pick(["3.0", "4.0"]);
    const credited = {
      module: rng.pick(["library.openverse", "library.openverse", "library.freesound", "library.bundled", "generate.openai"]),
      libraryId: id,
      title: this.title(),
      creator: rng.pick(PEOPLE),
      ...(rng.chance(0.5) ? { creatorUrl: "https://freesound.org/people/Kinoton" } : {}),
      landingUrl: `https://freesound.org/people/x/sounds/${at}/`,
      ...(rng.chance(0.5) ? { provider: "freesound" } : {}),
      license,
      licenseVersion,
      licenseUrl: license === "cc0" ? "https://creativecommons.org/publicdomain/zero/1.0/" : `https://creativecommons.org/licenses/by/${licenseVersion}/`,
      attribution: "A line.",
    };
    const own = { module: "library.folder", libraryId: "folder:1", title: "Own", origin: "/Sounds/own.wav", folder: "Sounds" };
    const source = rng.weighted<Json | undefined>([
      [75, credited],
      [10, own],
      [15, undefined],
    ]);
    return { id: `m-${at}`, kind: "audio", name: `Sound ${at}`, path: `media/${at}.mp3`, ...(source ? { source } : {}) };
  }

  project(): Project {
    return {
      format: "uncut/0",
      name: "Credits",
      canvas: { width: 1920, height: 1080, fps: 30 },
      media: Array.from({ length: this.rng.int(0, 7) }, (_, at) => this.media(at)),
      tracks: [],
    } as unknown as Project;
  }
}

export function* libraryDrafts({ core, seed }: Generation, rng: Random): Generator<Draft> {
  const names = core.library.SOUND_ALIASES.flatMap((alias) => [alias.name, ...alias.variants]);
  const writer = new SoundWriter(rng, names);
  const categories = core.library.SFX_CATEGORIES.map(({ id }) => id);
  const kind = rng.pick(["sfx", "music"]);
  const sounds = Array.from({ length: rng.int(0, 14) }, () => writer.sound());
  const files = Array.from({ length: rng.int(0, 14) }, () => writer.file());
  const times = Array.from({ length: 6 }, () => rng.decimal(0, rng.pick([12, 700]), 3));
  const limits = Array.from({ length: 4 }, () => ({
    source: rng.pick(["openverse", "freesound"]),
    scope: rng.pick(["minute", "day"]),
    left: rng.pick([-5, 0, 1, 42_000, 89_000, 89_001, 90_000, 300_000, 5_399_000, 5_400_000, 50_400_000]),
  }));
  const question = (fn: string, input: Json): Draft => ({ id: `${fn}.${seed}`, fn, input, tolerance: "exact" });
  yield question("library.search", { queries: writer.queries(), kind, sounds });
  yield question("library.bundled", { queries: writer.queries(), category: rng.chance(0.3) ? rng.pick(categories) : null });
  yield question("library.files", { queries: writer.queries(), files });
  yield question("library.credits", { project: writer.project() });
  yield question("library.words", { seconds: times, limits });
}
