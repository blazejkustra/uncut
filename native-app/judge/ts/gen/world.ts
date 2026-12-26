import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import type { Core, Problem, Project } from "../lib/core.ts";
import { asJson } from "../lib/core.ts";
import type { Random } from "../lib/random.ts";
import * as parts from "./parts.ts";

type Json = Record<string, any>;
const { maybe, without } = parts;

export function exampleProjects(core: Core): Array<Project> {
  const folder = join(core.root, "spec/examples");
  const names = readdirSync(folder)
    .filter((name) => name.endsWith(".uncut"))
    .sort();
  return names.map((name) => JSON.parse(readFileSync(join(folder, name, "project.json"), "utf8")) as Project);
}

class Builder {
  readonly links: Array<{ link: string; media: string; start: number; item: Json }> = [];
  private readonly rng: Random;
  private count = 0;
  private readonly sequences: Array<Json> = [];

  constructor(rng: Random) {
    this.rng = rng;
  }

  project(): Json {
    const { rng } = this;
    if (rng.chance(0.4)) this.addSequences();
    const main = this.mainTrack("main", rng.int(1, 7), true);
    const tracks = [...this.freeTracks(), main, this.linkedSounds(), ...this.soundTracks()].map((track) => this.withSwitches(track));
    return without({
      format: "uncut/0",
      name: "World",
      canvas: this.canvas(),
      theme: maybe(rng, 0.3, () => ({ colors: { bg: "#000000", fg: "#ffffff" }, margin: 60 })),
      textLooks: maybe(rng, 0.5, () => 1),
      media: structuredClone(parts.MEDIA),
      tracks,
      sequences: this.sequences.length ? this.sequences : undefined,
      sections: maybe(rng, 0.4, () => this.sections()),
      scenes: maybe(rng, 0.2, () => [{ id: "scene-1", name: "Intro", start: 0, end: 20 }]),
      markers: maybe(rng, 0.2, () => [{ frame: rng.int(0, 40), label: "beat" }]),
      reviewNotes: maybe(rng, 0.4, () => this.reviewNotes()),
      master: maybe(rng, 0.4, () => without({ gainDb: rng.pick([-60, -6, 0, 3.5]), effects: maybe(rng, 0.3, () => [{ module: "audio.limiter" }]) })),
      motionBlur: maybe(rng, 0.2, () => ({ on: true, samples: 4 })),
    });
  }

  private canvas() {
    const { rng } = this;
    const [width, height] = rng.pick([
      [1920, 1080],
      [1080, 1920],
      [3840, 2160],
      [1080, 1080],
      [640, 360],
    ] as const);
    return without({ width, height, fps: rng.chance(0.4) ? 30 : rng.pick(parts.FPS), background: maybe(rng, 0.2, () => "#101010") });
  }

  private id(kind: string) {
    this.count++;
    return `${kind}-${this.count}`;
  }

  private mainTrack(id: string, length: number, withSequences: boolean): Json {
    const items: Array<Json> = [];
    let at = 0;
    for (let index = 0; index < length; index++) {
      const item = this.mainItem(withSequences);
      if (this.rng.chance(0.2)) item.gap = this.rng.int(0, 60);
      if (index && this.rng.chance(0.45)) item.transitionIn = parts.transitionInto(this.rng);
      at += item.gap ?? 0;
      if (item.link) this.links.push({ link: item.link, media: item.media, start: at, item });
      at += item.duration;
      items.push(item);
    }
    return { id, kind: "video", role: "main", name: "Main", items };
  }

  private mainItem(withSequences: boolean): Json {
    const { rng } = this;
    return rng.weighted<() => Json>([
      [60, () => this.clip()],
      [10, () => this.text()],
      [10, () => this.component()],
      [10, () => this.graphic()],
      [withSequences && this.sequences.length ? 20 : 0, () => this.sequenceItem()],
    ])();
  }

  private common(id: string, duration: number): Json {
    const { rng } = this;
    return without({
      id,
      duration,
      name: maybe(rng, 0.15, () => "Named"),
      locked: maybe(rng, 0.06, () => true),
      group: maybe(rng, 0.08, () => "pair"),
      animation: maybe(rng, 0.35, () => parts.animation(rng, duration)),
      transform: maybe(rng, 0.45, () => parts.transform(rng)),
    });
  }

  private clip(): Json {
    const { rng } = this;
    const media = rng.pick(parts.PICTURES);
    const duration = rng.int(12, 160);
    const still = media === "photo" || media === "logo";
    const ramped = !still && rng.chance(0.15);
    const reversed = !still && media !== "raw" && rng.chance(0.12);
    const looped = !ramped && !reversed && rng.chance(0.12);
    const held = !ramped && !reversed && !looped && rng.chance(0.12);
    const speed = maybe(rng, still ? 0 : 0.35, () => rng.pick([0.5, 0.8, 1.25, 1.5, 2, 3]));
    return without({
      ...this.common(this.id("clip"), duration),
      type: "clip",
      media,
      in: looped || held ? this.inPastTheEnd(media, duration) : maybe(rng, 0.75, () => rng.int(0, Math.max(0, parts.lengthOf(media) - duration * 2))),
      speed,
      speedKeys: ramped ? parts.speedKeys(rng, duration) : undefined,
      reverse: reversed || undefined,
      loop: looped || undefined,
      hold: held || undefined,
      keys: maybe(rng, 0.4, () => parts.boxKeys(rng, duration)),
      effects: maybe(rng, 0.25, () => parts.clipEffects(rng)),
      ...this.sound(duration),
      mute: maybe(rng, 0.1, () => true),
      link: maybe(rng, still || ramped ? 0 : 0.45, () => this.id("link")),
    });
  }

  private inPastTheEnd(media: string, duration: number): number {
    const { rng } = this;
    return Math.max(0, parts.lengthOf(media) - (rng.chance(0.7) ? rng.int(1, duration) : rng.int(duration, duration * 3)));
  }

  private fades(duration: number): Json {
    const { rng } = this;
    const fadeIn = rng.int(0, Math.floor(duration / 2));
    if (rng.chance(0.15)) return { fadeIn, fadeOut: duration - fadeIn };
    return without({ fadeIn: maybe(rng, 0.3, () => fadeIn), fadeOut: maybe(rng, 0.3, () => rng.int(0, Math.floor(duration / 2))) });
  }

  private sound(duration: number): Json {
    const { rng } = this;
    return without({
      gainDb: maybe(rng, 0.3, () => rng.pick([-60, -12, -3.5, 0, 6])),
      gainKeys: maybe(rng, 0.3, () => parts.gainKeys(rng, duration)),
      ...this.fades(duration),
    });
  }

  private text(): Json {
    const { rng } = this;
    const duration = rng.int(5, 120);
    return without({
      ...this.common(this.id("text"), duration),
      type: "text",
      text: rng.pick(parts.TEXTS),
      style: maybe(rng, 0.6, () => parts.textStyle(rng)),
      keys: maybe(rng, 0.25, () => parts.boxKeys(rng, duration)),
      animation: maybe(rng, 0.7, () => parts.animation(rng, duration)),
    });
  }

  private component(): Json {
    const { rng } = this;
    const duration = rng.int(5, 120);
    return without({
      ...this.common(this.id("part"), duration),
      type: "component",
      ...parts.component(rng),
      keys: maybe(rng, 0.3, () => parts.boxKeys(rng, duration)),
    });
  }

  private graphic(): Json {
    const { rng } = this;
    const duration = rng.int(5, 120);
    return without({
      ...this.common(this.id("graphic"), duration),
      type: "graphic",
      src: "graphics/intro.html",
      in: maybe(rng, 0.5, () => rng.int(0, 80)),
      skips: maybe(rng, 0.5, () => parts.skips(rng, duration)),
    });
  }

  private sequenceItem(): Json {
    const { rng } = this;
    const sequence = rng.pick(this.sequences);
    const length = playedLength(sequence);
    const from = rng.chance(0.5) ? 0 : rng.int(0, Math.floor(length / 3));
    return without({
      id: this.id("nested"),
      type: "sequence",
      sequence: sequence.id,
      in: from || undefined,
      duration: rng.chance(0.4) ? length - from : rng.int(1, length - from),
    });
  }

  private addSequences() {
    const { rng } = this;
    for (let index = 0; index < rng.int(1, 2); index++) {
      const id = `seq-${index + 1}`;
      const main = this.mainTrack(`${id}-main`, rng.int(1, 3), index > 0);
      const extra = rng.chance(0.6)
        ? [this.freeTrack(`${id}-over`, "video", "Over", () => this.overlay()), this.freeTrack(`${id}-sound`, "audio", "Sound", () => this.soundItem())]
        : [];
      this.sequences.push({ id, name: `Part ${index + 1}`, tracks: [...extra.slice(0, 1), main, ...extra.slice(1)] });
    }
    this.links.length = 0;
  }

  private overlay(): Json {
    return this.rng.weighted<() => Json>([
      [4, () => this.clip()],
      [3, () => this.component()],
      [2, () => this.graphic()],
    ])();
  }

  private soundItem(): Json {
    const { rng } = this;
    const media = rng.pick(parts.SOUNDS);
    const duration = rng.int(20, 300);
    const looped = rng.chance(0.3);
    return without({
      id: this.id("sound"),
      type: "audio",
      media,
      duration,
      in: looped ? this.inPastTheEnd(media, duration) : maybe(rng, 0.6, () => rng.int(0, 200)),
      speed: maybe(rng, 0.2, () => rng.pick([0.5, 1.5, 2])),
      loop: looped || undefined,
      mute: maybe(rng, 0.08, () => true),
      ...this.sound(duration),
    });
  }

  private captions(): Json {
    const { rng } = this;
    return without({
      id: this.id("captions"),
      type: "captions",
      source: rng.pick(["cam", "phone", "voice"]),
      duration: rng.int(20, 600),
      transform: maybe(rng, 0.4, () => parts.transform(rng)),
      ...parts.captionFields(rng),
    });
  }

  private freeTrack(id: string, kind: string, name: string, make: () => Json, length = this.rng.int(1, 4)): Json {
    const items: Array<Json> = [];
    let at = 0;
    for (let index = 0; index < length; index++) {
      const item = make();
      at += this.rng.chance(0.4) ? 0 : this.rng.int(0, 60);
      delete item.link;
      items.push({ ...item, start: at });
      at += item.duration;
    }
    return { id, kind, name, items: this.rng.chance(0.15) ? items.reverse() : items };
  }

  private freeTracks(): Array<Json> {
    return this.rng.some(
      [
        this.freeTrack("titles", "text", "Titles", () => this.text()),
        this.freeTrack("subtitles", "text", "Subtitles", () => this.captions(), 1),
        this.freeTrack("over", "video", "Video 2", () => this.overlay()),
      ],
      0.75,
    );
  }

  private linkedSounds(): Json {
    const { rng } = this;
    const items = this.links.map(({ link, media, start, item }) => {
      const lead = rng.chance(0.3) ? Math.min(start, rng.int(0, 10)) : 0;
      const tail = rng.chance(0.3) ? rng.int(-5, 5) : 0;
      const sound = parts.MEDIA.find((m) => m.id === media)?.probe?.hasAudio ? media : "voice";
      const speed = item.speed;
      const legacy = rng.chance(0.15);
      const duration = Math.max(1, item.duration + lead + tail);
      const inStep = Math.max(0, (item.in ?? 0) - Math.round(lead * (speed ?? 1)));
      if (legacy) delete item.link;
      return without({
        id: this.id("sound"),
        type: "audio",
        media: sound,
        start: start - lead,
        in: rng.chance(0.25) ? this.nearAnEdge(sound, Math.ceil(duration * (speed ?? 1))) : inStep,
        speed,
        duration,
        ...(legacy ? { linkedTo: item.id } : { link }),
        ...this.sound(item.duration),
      });
    });
    return { id: "a1", kind: "audio", name: "Clip sound", items };
  }

  /** A slipped sound with little or no media to spare for its clip's transitions. */
  private nearAnEdge(media: string, used: number): number {
    const { rng } = this;
    return rng.chance(0.5) ? rng.int(0, 12) : Math.max(0, parts.lengthOf(media) - used - rng.int(0, 12));
  }

  private soundTracks(): Array<Json> {
    const { rng } = this;
    const voice = this.freeTrack("a2", "audio", "Voice", () => this.soundItem());
    const music = this.freeTrack("a3", "audio", "Music", () => this.soundItem());
    if (rng.chance(0.6)) {
      const under = rng.pick([["a2"], ["main"], ["a1", "a2"], ["a3"], ["a2", "a2"]]);
      music.mixer = {
        effects: [
          {
            module: "audio.duck",
            params: without({
              under,
              amountDb: maybe(rng, 0.6, () => rng.pick([-40, -6, 0])),
              attackMs: maybe(rng, 0.4, () => rng.pick([0, 400])),
              releaseMs: maybe(rng, 0.4, () => rng.pick([0, 1500])),
              thresholdDb: maybe(rng, 0.4, () => rng.pick([-50, -30])),
            }),
          },
        ],
      };
      if (rng.chance(0.1)) music.mixer.effects[0].bypass = true;
    }
    return rng.some([voice, music], 0.8).filter((track) => track !== music || !music.mixer || rng.chance(0.95));
  }

  private withSwitches(track: Json): Json {
    const { rng } = this;
    const mixer = without({
      ...track.mixer,
      gainDb: maybe(rng, 0.3, () => rng.pick([-60, -8, -2.5, 4])),
      pan: maybe(rng, 0.3, () => rng.pick([-1, -0.4, 0, 0.25, 1])),
      mute: maybe(rng, 0.12, () => true),
      solo: maybe(rng, 0.1, () => true),
    });
    return without({
      ...track,
      hidden: maybe(rng, 0.12, () => true),
      locked: maybe(rng, 0.07, () => true),
      mixer: Object.keys(mixer).length ? mixer : undefined,
    });
  }

  private sections(): Array<Json> {
    const { rng } = this;
    const start = rng.int(0, 120);
    const end = start + rng.int(1, 120);
    const second = { id: "section-2", start: end + 5, end: end + 40, state: "redo", note: "too slow" };
    return [{ id: "section-1", start, end, state: "locked" }, ...(rng.chance(0.4) ? [second] : [])];
  }

  private reviewNotes(): Array<Json> {
    const { rng } = this;
    return [1, 2, 3].map((n) =>
      without({ id: `note-${n}`, frame: n * 10, text: "Too dark", author: maybe(rng, 0.5, () => "Kim"), resolved: maybe(rng, 0.4, () => true) }),
    );
  }
}

export function playedLength(timeline: Json): number {
  const ends = (timeline.tracks as Array<Json>).map((track) => {
    if (track.role !== "main") return Math.max(0, ...track.items.filter((i: Json) => i.type !== "captions").map((i: Json) => i.start + i.duration));
    return track.items.reduce((sum: number, i: Json) => sum + (i.gap ?? 0) + i.duration, 0);
  });
  return Math.max(1, ...ends);
}

function enrichExample(rng: Random, project: Json): Json {
  for (const track of project.tracks) {
    if (rng.chance(0.15)) track.hidden = true;
    for (const item of track.items) {
      if (!item.media || item.type === "component") continue;
      if (rng.chance(0.4)) item.speed = rng.pick([0.5, 0.8, 1.5, 2]);
      if (rng.chance(0.4)) item.in = (item.in ?? 0) + rng.int(0, 90);
      if (rng.chance(0.5) && item.type === "clip") item.keys = parts.boxKeys(rng, item.duration);
      if (rng.chance(0.3)) item.gainKeys = parts.gainKeys(rng, item.duration);
    }
  }
  if (rng.chance(0.4)) project.sections = [{ id: "section-1", start: 0, end: rng.int(60, 300), state: "locked" }];
  return project;
}

const TRANSITION_CODES = /^(transition-|sequence-transition)/;

function repairItem(track: Json, item: Json, { code }: Problem) {
  if (TRANSITION_CODES.test(code)) {
    const next = track.items[track.items.indexOf(item) + 1];
    delete item.transitionIn;
    if (code === "sequence-transition" && next) delete next.transitionIn;
  } else if (code === "animation-too-long") delete item.animation;
  else if (code === "key-range") {
    delete item.keys;
    delete item.gainKeys;
  } else if (code === "fade-too-long") delete item.fadeOut;
  else if (code === "speed-ramp" || (code === "media-range" && (item.speedKeys || item.in))) {
    delete item.speedKeys;
    delete item.reverse;
    delete item.in;
  } else track.items.splice(track.items.indexOf(item), 1);
}

function repair(project: Json, problem: Problem) {
  const inSequence = /^\/sequences\/([^/]+)(\/.*)$/.exec(problem.path);
  const tracks: Array<Json> = inSequence ? project.sequences.find((s: Json) => s.id === inSequence[1]).tracks : project.tracks;
  const path = inSequence ? inSequence[2]! : problem.path;
  const [, trackId, itemId] = /^\/tracks\/([^/]+)(?:\/items\/([^/]+))?/.exec(path) ?? [];
  const track = tracks.find((t) => t.id === trackId);
  const item = track?.items.find((i: Json) => i.id === itemId);
  if (track && item) repairItem(track, item, problem);
  else if (track) delete track.mixer;
  else for (const field of ["scenes", "markers", "sections"]) delete project[field];
}

export function repaired(core: Core, project: Json): Project | undefined {
  for (let round = 0; round < 60; round++) {
    const [problem] = core.validation.validateProject(project, core.modules);
    if (!problem) return asJson(project) as Project;
    if (problem.code === "schema" || problem.code === "params") throw new Error(`The generator wrote ${problem.path}: ${problem.message}`);
    repair(project, problem);
  }
  return undefined;
}

export function randomProject(core: Core, rng: Random, examples: ReadonlyArray<Project>): Project {
  let valid: Project | undefined;
  while (!valid) valid = repaired(core, draftProject(rng, examples));
  return valid;
}

const draftProject = (rng: Random, examples: ReadonlyArray<Project>): Json =>
  rng.chance(0.15) ? enrichExample(rng, structuredClone(rng.pick(examples)) as Json) : new Builder(rng).project();
