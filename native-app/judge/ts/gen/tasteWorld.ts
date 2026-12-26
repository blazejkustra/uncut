import type { Core, Project } from "../lib/core.ts";
import type { Random } from "../lib/random.ts";
import { boxKeys, component, FPS, maybe, transitionInto, without } from "./parts.ts";
import { box, type Canvas, FONTS, look, solid, words } from "./tasteParts.ts";
import { repaired } from "./world.ts";

type Json = Record<string, any>;

const FILM = { frames: 20_000, fps: 30, width: 1920, height: 1080 };
const PICTURES: ReadonlyArray<Json> = [
  { id: "take", kind: "video", name: "Camera take", path: "media/take.mp4", probe: { ...FILM, hasAudio: true } },
  { id: "face", kind: "video", name: "Me", path: "media/me.mp4", probe: { ...FILM, width: 1080, height: 1350, hasAudio: true }, source: { module: "capture.camera" } },
  { id: "screen", kind: "video", name: "Screen", path: "media/screen.mp4", probe: { ...FILM, hasAudio: false } },
  { id: "bare", kind: "video", name: "webcam-raw", path: "media/bare.mp4" },
  { id: "photo", kind: "image", name: "camera.jpg", path: "media/photo.jpg", probe: { width: 4000, height: 3000 } },
];
const LONG_SOUNDS: ReadonlyArray<Json> = [
  { id: "lofi", name: "Lofi loop 75 BPM", path: "media/loop.mp3" },
  { id: "beat", name: "Drive", path: "media/drive-beat-128bpm.mp3" },
  { id: "song", name: "Renamed", path: "media\\old song.mp3" },
  { id: "slow", name: "Bed 94bpm", path: "media/bed.m4a" },
  { id: "edge", name: "Tune 95 BPM", path: "media/music.m4a" },
  { id: "plain", name: "Take Five", path: "media/take-five.mp3" },
  { id: "rain", name: "Rain", path: "media/rain.wav" },
  { id: "sweep", name: "Long riser", path: "media/sweep.wav" },
];
const VOICES: ReadonlyArray<Json> = [
  { id: "voice", name: "voice.wav", path: "media/voice.wav" },
  { id: "chat", name: "Interview 2", path: "media/chat.wav" },
  { id: "memo", name: "memo.m4a", path: "media/memo.m4a" },
];
const OTHER_EFFECTS: ReadonlyArray<Json> = [
  { id: "own-whoosh", name: "swoosh1", path: "media/a.wav" },
  { id: "own-click", name: "Click", path: "media/mouse-click.wav" },
  { id: "own-keys", name: "key presses", path: "media/pop_keys.wav" },
  { id: "own-boom", name: "Boom", path: "media/boom.wav" },
  { id: "own-riser", name: "Build up", path: "media/up.wav" },
  { id: "own-meme", name: "vine", path: "media/vine.mp3" },
  { id: "own-plain", name: "thing", path: "media/thing.wav" },
];
const TRACK_NAMES = ["Audio", "Sound effects", "SFX", "Music", "Voice", "VO", "Audio 2", "Bed", "Narration"] as const;
const LEVELS = [-30, -12, -9.5, -9, -6, -5.9, -3, 0, 2.5, 3, 3.1, 6, -58] as const;
const MOVES = ["fade", "rise", "slide-left", "pop", "word-by-word"] as const;

/** Copies as the app names them, among them numbered ones and paths of Windows. */
function bundledSounds(core: Core, rng: Random): Array<Json> {
  const sounds = core.library.SFX_SOUNDS;
  const kinds = ["whoosh", "riser", "impact", "ui", "meme", "crowd", "typing", "pop", "transition"];
  const chosen = [...rng.some(kinds, 0.5).map((kind) => rng.pick(sounds.filter((s) => s.category === kind))), rng.pick(sounds), rng.pick(sounds)];
  if (rng.chance(0.1)) chosen.push(sounds.find((s) => s.id === "dramatic-boom")!);
  const files = chosen.flatMap(({ file }) => {
    const copy = `media/${file.replace(".m4a", "")}-${rng.int(2, 12)}.m4a`;
    const path = rng.chance(0.1) ? `media\\${file}` : `media/${file}`;
    return rng.chance(0.4) ? [path, copy] : [path];
  });
  return [...new Set(files)].map((path, index) => ({ id: `fx-${index + 1}`, name: rng.chance(0.8) ? path.slice(6) : "Sound", path }));
}

const sound = (media: Json): Json => ({ kind: "audio", probe: { frames: 20_000, hasAudio: true }, ...media });

class TasteBuilder {
  private readonly core: Core;
  private readonly rng: Random;
  private readonly canvas: Canvas;
  private readonly fps: number;
  private readonly effects: ReadonlyArray<Json>;
  private readonly margin: number;
  private readonly usualStyle: Json;
  private readonly usualMove: string | undefined;
  /** Frames at which something changes on screen. */
  private readonly moments: Array<number> = [0];
  private readonly linked: Array<Json> = [];
  private end = 1;
  private count = 0;

  constructor(core: Core, rng: Random) {
    this.core = core;
    this.rng = rng;
    const [width, height] = rng.pick([
      [1080, 1350],
      [1080, 1350],
      [1080, 1335],
      [1080, 1370],
      [1920, 1080],
      [1920, 1080],
      [1080, 1920],
      [640, 360],
      [3840, 2160],
    ] as const);
    this.fps = rng.chance(0.6) ? 30 : rng.pick(FPS);
    this.canvas = { width, height, fps: this.fps };
    this.effects = [...bundledSounds(core, rng), ...rng.some(OTHER_EFFECTS, 0.4)].map(sound);
    this.margin = rng.chance(0.8) ? Math.round(Math.min(width, height) / 15) : rng.pick([0, 30, 200]);
    this.usualStyle = rng.chance(0.3) ? { font: rng.pick(FONTS) } : {};
    this.usualMove = maybe(rng, 0.3, () => rng.pick(MOVES));
  }

  project(): Json {
    const { rng } = this;
    const main = this.main();
    const over = Array.from({ length: rng.int(0, 2) }, (_, index) => this.overlays(`over-${index + 1}`));
    const titles = Array.from({ length: rng.weighted([[3, 1], [4, 2], [3, 3], [1, 0]] as const) }, (_, index) => this.titles(`titles-${index + 1}`));
    const captions = maybe(rng, 0.2, () => this.captions());
    const sounds = this.sounds();
    const tracks = [...titles, ...(captions ? [captions] : []), ...over, main, ...sounds].map((track) => this.withSwitches(track));
    const media = [...PICTURES, ...[...LONG_SOUNDS, ...VOICES].map(sound), ...this.effects];
    const used = new Set(tracks.flatMap((track) => track.items.flatMap((item: Json) => [item.media, item.source])));
    return without({
      format: "uncut/0",
      name: "Taste",
      canvas: this.canvas,
      theme: maybe(rng, 0.4, () => this.theme()),
      media: structuredClone(media.filter(({ id }) => used.has(id))),
      tracks,
      checks: maybe(rng, 0.15, () => without({ disabled: maybe(rng, 0.8, () => rng.some(this.core.checks.CHECK_IDS, 0.1)), note: maybe(rng, 0.3, () => "kept") })),
    });
  }

  private theme(): Json {
    const { rng } = this;
    const ownMargin = this.margin !== Math.round(Math.min(this.canvas.width, this.canvas.height) / 15);
    const fonts = without({
      display: maybe(rng, 0.6, () => rng.pick(["Missing Sans", "Inter", "JetBrains Mono"])),
      sans: maybe(rng, 0.3, () => rng.pick(["Inter", "DM Sans", ""])),
      mono: maybe(rng, 0.2, () => "Fira Code"),
      odd: maybe(rng, 0.1, () => "a;b"),
    });
    return without({ colors: { bg: "#000000" }, fonts: maybe(rng, 0.7, () => fonts), margin: ownMargin ? this.margin : undefined });
  }

  private id(kind: string) {
    this.count++;
    return `${kind}-${this.count}`;
  }

  private seconds = (low: number, high: number) => Math.max(1, Math.round(this.rng.decimal(low, high) * this.fps));

  private animation(duration: number, share: number): Json | undefined {
    const { rng } = this;
    const move = () => ({ module: `move.${this.usualMove && rng.chance(0.97) ? this.usualMove : rng.pick(MOVES)}`, duration: rng.int(1, Math.max(1, Math.min(20, Math.floor(duration / 2)))) });
    const slots = without({ in: maybe(rng, this.usualMove ? 0.98 : share, move), out: maybe(rng, share / 2, move) });
    return Object.keys(slots).length ? slots : undefined;
  }

  private common(id: string, duration: number): Json {
    const { rng } = this;
    return without({ id, duration, name: maybe(rng, 0.1, () => rng.pick(["Hook", "Logo landing", "everyone leaving"])), locked: maybe(rng, 0.05, () => true) });
  }

  private main(): Json {
    const { rng } = this;
    if (rng.chance(0.06)) return { id: "main", kind: "video", role: "main", name: "Main", items: [] };
    const fast = rng.chance(0.4);
    const camera = rng.pick(["take", "face", "bare"]);
    const framing = maybe(rng, 0.6, () => ({ x: 0, y: 0, w: this.canvas.width, h: this.canvas.height, fit: "cover" }));
    const items: Array<Json> = [];
    let at = 0;
    for (let index = 0; index < rng.int(1, fast ? 9 : 4); index++) {
      const duration = fast ? this.seconds(0.4, 2.2) : this.seconds(1, 7);
      const item = this.mainItem(duration, camera, framing);
      if (rng.chance(index ? 0.15 : 0.08)) item.gap = rng.pick([1, Math.round(this.fps / 5) - 1, Math.round(this.fps / 5), 30]);
      if (index && rng.chance(0.25)) item.transitionIn = this.transition();
      if (!index && rng.chance(0.15)) item.animation = { in: { module: rng.pick(["move.fade", "move.rise"]), duration: rng.int(2, 10) } };
      at += item.gap ?? 0;
      this.moments.push(at);
      if (["take", "face"].includes(item.media) && item.type === "clip" && rng.chance(0.3)) this.link(item, at);
      at += duration;
      items.push(item);
    }
    this.end = at;
    return { id: "main", kind: "video", role: "main", name: rng.chance(0.9) ? "Main" : "Interview", items };
  }

  private transition(): Json {
    const { rng } = this;
    const second = Math.round(this.fps);
    if (rng.chance(0.6)) return { ...transitionInto(rng), duration: rng.pick([6, 12, second]) };
    return { module: rng.pick(["transition.crossfade", "transition.crossfade", "transition.blur", "transition.dip-to-black"]), duration: second + rng.pick([-1, 0, 1, 2, 10]) };
  }

  private link(item: Json, start: number) {
    const link = `link-${this.linked.length + 1}`;
    item.link = link;
    this.linked.push(
      without({ id: this.id("own"), type: "audio", media: this.rng.chance(0.9) ? item.media : "voice", start, duration: item.duration, in: item.in, speed: item.speed, link }),
    );
  }

  private mainItem(duration: number, camera: string, framing: Json | undefined): Json {
    const { rng } = this;
    return rng.weighted<() => Json>([
      [70, () => this.clip(duration, camera, framing)],
      [6, () => ({ ...this.common(this.id("solid"), duration), type: "component", ...solid(rng) })],
      [6, () => ({ ...this.common(this.id("part"), duration), type: "component", ...component(rng), media: undefined, in: undefined })],
      [6, () => this.graphic(duration)],
      [6, () => ({ ...this.text(duration), start: undefined })],
    ])();
  }

  private clip(duration: number, camera: string, framing: Json | undefined): Json {
    const { rng } = this;
    const media = rng.chance(0.6) ? camera : rng.pick(["take", "screen", "photo", "face"]);
    const odd = maybe(rng, 0.2, () => this.oddFraming(framing));
    return without({
      ...this.common(this.id("clip"), duration),
      type: "clip",
      media,
      in: maybe(rng, 0.7, () => rng.int(0, 2000)),
      speed: media === "photo" ? undefined : maybe(rng, 0.12, () => rng.pick([1, 1.5, 2, 1.004, 3])),
      transform: odd ?? (rng.chance(0.15) ? box(rng, this.canvas) : framing && { ...framing }),
      keys: maybe(rng, 0.06, () => boxKeys(rng, duration)),
      mute: maybe(rng, 0.25, () => true),
    });
  }

  private oddFraming(framing: Json | undefined): Json {
    const { rng } = this;
    const base = framing ?? {};
    return rng.pick<() => Json>([
      () => ({ ...base, scale: rng.pick([1.001, 1.006, 1.2, 0.8]) }),
      () => ({ ...base, x: rng.pick([1, 2, 3, -40]) }),
      () => ({ ...base, y: rng.pick([2, 2.5, 60]) }),
      () => ({ ...base, fit: "contain" }),
    ])();
  }

  private graphic(duration: number): Json {
    const { rng } = this;
    return without({
      ...this.common(this.id("graphic"), duration),
      type: "graphic",
      src: rng.pick(["graphics/intro.html", "graphics/chart.html", "graphics/end.html"]),
      transform: maybe(rng, 0.4, () => box(rng, this.canvas)),
    });
  }

  private text(duration: number): Json {
    const { rng } = this;
    return without({
      ...this.common(this.id("text"), duration),
      type: "text",
      text: words(rng),
      ...look(rng, this.canvas, this.margin, this.usualStyle),
      animation: this.animation(duration, 0.4),
    });
  }

  /** Free items one after another, from somewhere near the start to a little past the end. */
  private row(length: number, make: () => Json): Array<Json> {
    const { rng } = this;
    const items: Array<Json> = [];
    let at = rng.chance(0.4) ? 0 : rng.int(0, Math.ceil(this.end / 2));
    for (let index = 0; index < length; index++) {
      const item = make();
      const start = rng.chance(0.15) ? Math.max(at, this.end - this.seconds(0.5, 3)) : at;
      items.push({ ...item, start });
      this.moments.push(start, start + item.duration);
      at = start + item.duration + (rng.chance(0.4) ? 0 : rng.int(0, Math.ceil(this.fps * 2)));
    }
    if (rng.chance(0.4)) items.at(-1)!.duration = Math.max(1, this.end - items.at(-1)!.start);
    return items;
  }

  private titles(id: string): Json {
    return { id, kind: "text", name: "Titles", items: this.row(this.rng.int(1, 5), () => this.text(this.seconds(0.8, 5))) };
  }

  private overlays(id: string): Json {
    const { rng } = this;
    const make = rng.weighted<() => Json>([
      [3, () => this.graphic(this.seconds(1, 4))],
      [2, () => ({ ...this.common(this.id("solid"), this.seconds(1, 4)), type: "component", ...solid(rng) })],
      [2, () => without({ ...this.common(this.id("part"), this.seconds(1, 4)), type: "component", component: "component.end-card", props: { title: "Uncut" } })],
      [3, () => this.clip(this.seconds(1, 4), "face", undefined)],
    ]);
    return { id, kind: "video", name: "Video 2", items: this.row(rng.int(1, 3), make) };
  }

  private captions(): Json {
    const { rng } = this;
    const source = rng.pick(["take", "face", "memo"]);
    const spoken = [
      { text: "So", start: 0.2, end: 0.5 },
      { text: "this", start: 0.6, end: 1 },
    ];
    return { id: "subtitles", kind: "text", name: "Subtitles", items: [{ id: "captions", type: "captions", source, start: 0, duration: Math.max(1, this.end), words: spoken }] };
  }

  private level = () => this.rng.pick(LEVELS);

  private sounds(): Array<Json> {
    const { rng } = this;
    const own = this.linked.length ? [{ id: "own", kind: "audio", name: "Clip sound", items: this.linked }] : [];
    const music = rng.chance(0.65) ? [this.music()] : [];
    const voice = rng.chance(0.3) ? [this.voice()] : [];
    const effects = rng.chance(0.65) ? Array.from({ length: rng.int(1, 2) }, (_, index) => this.effectTrack(`effects-${index + 1}`)) : [];
    return [...own, ...voice, ...music, ...effects];
  }

  private music(): Json {
    const { rng } = this;
    const whole = rng.chance(0.7);
    const start = whole ? 0 : rng.int(0, Math.ceil(this.end / 2));
    const duration = whole ? Math.max(1, this.end + rng.pick([-1, 0, 0, 0, 5])) : this.seconds(0.2, 20);
    const item = without({
      id: this.id("music"),
      type: "audio",
      media: rng.pick(LONG_SOUNDS).id,
      start,
      duration,
      gainDb: maybe(rng, 0.5, this.level),
      fadeIn: maybe(rng, 0.5, () => rng.int(0, Math.floor(duration / 3))),
      fadeOut: maybe(rng, 0.5, () => rng.int(0, Math.floor(duration / 3))),
      gainKeys: maybe(rng, 0.2, () => [{ frame: 0, db: rng.pick([-60, -40, -39, 0]) }, { frame: duration, db: rng.pick([-60, -40, 0]) }]),
      locked: maybe(rng, 0.05, () => true),
    });
    const duck = maybe(rng, 0.25, () => without({ module: "audio.duck", params: { under: ["main"] }, bypass: maybe(rng, 0.3, () => true) }));
    return without({ id: "music", kind: "audio", name: rng.pick(["Music", "Audio", "Music", "Bed"]), mixer: duck && { effects: [duck] }, items: [item] });
  }

  private voice(): Json {
    const { rng } = this;
    const items = this.row(rng.int(1, 3), () => ({ id: this.id("speech"), type: "audio", media: rng.pick(VOICES).id, duration: this.seconds(1, 5) }));
    return { id: "voices", kind: "audio", name: rng.pick(TRACK_NAMES), items };
  }

  private effectTrack(id: string): Json {
    const { rng } = this;
    const few = rng.some(this.effects, 0.4);
    const choice = few.length ? few : this.effects;
    const items: Array<Json> = [];
    let free = 0;
    for (const moment of this.effectPlaces()) {
      const start = Math.max(free, moment);
      const duration = rng.chance(0.1) ? this.seconds(2, 8) : this.seconds(0.05, 1.2);
      items.push(without({ id: this.id("effect"), type: "audio", media: rng.pick(choice).id, start, duration, gainDb: maybe(rng, 0.7, this.level), locked: maybe(rng, 0.05, () => true) }));
      free = start + duration;
    }
    return { id, kind: "audio", name: rng.pick(TRACK_NAMES), items };
  }

  /** Many near something that changes, by a few frames, and some anywhere. */
  private effectPlaces(): Array<number> {
    const { rng } = this;
    const near = () => rng.pick(this.moments) + rng.pick([-4, -3, -2, 0, 0, 1, 5, 6, 7, 12]);
    const places = Array.from({ length: rng.int(1, 9) }, () => Math.max(0, rng.chance(0.75) ? near() : rng.int(0, this.end)));
    return places.sort((a, b) => a - b);
  }

  private withSwitches(track: Json): Json {
    const { rng } = this;
    const mixer = without({
      ...track.mixer,
      gainDb: maybe(rng, 0.15, this.level),
      mute: maybe(rng, 0.05, () => true),
      solo: maybe(rng, 0.03, () => true),
    });
    return without({
      ...track,
      hidden: maybe(rng, 0.05, () => true),
      locked: maybe(rng, 0.06, () => true),
      mixer: Object.keys(mixer).length ? mixer : undefined,
    });
  }
}

/** A project that sits close to the bounds of the taste checks. */
export function tasteProject(core: Core, rng: Random): Project {
  let valid: Project | undefined;
  while (!valid) valid = repaired(core, JSON.parse(JSON.stringify(new TasteBuilder(core, rng).project())));
  return valid;
}
