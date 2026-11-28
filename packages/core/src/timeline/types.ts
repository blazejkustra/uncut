// Types for the Uncut project format (spec/schema/project.schema.json), edit ops
// (spec/schema/edit-ops.schema.json) and module manifests (spec/schema/module.schema.json).
// Written by hand and kept pragmatic: one Item shape with every per-type field optional rather
// than a union per item type. The schemas stay the source of truth; the validator enforces them.
// Format types are readonly (they describe data); the edit engine works on a Mutable copy.

export type Id = string;
export type ModuleId = string;
/** Frames from a start, at the canvas fps. */
export type Frame = number;

export type Mutable<T> = T extends ReadonlyArray<infer U> ? Array<Mutable<U>> : T extends object ? { -readonly [K in keyof T]: Mutable<T[K]> } : T;

/** The canvas frame rates (D209): the NTSC ones are stored as 23.976, 29.97 and 59.94. */
export const CANVAS_FPS = [23.976, 24, 25, 29.97, 30, 50, 59.94, 60] as const;
export type CanvasFps = (typeof CANVAS_FPS)[number];

export interface Canvas {
  readonly width: number;
  readonly height: number;
  readonly fps: CanvasFps;
  readonly background?: string;
}

export interface ModuleUse {
  readonly module: ModuleId;
  readonly params?: { readonly [key: string]: unknown };
  readonly bypass?: boolean;
}

export interface TimedModule {
  readonly module: ModuleId;
  readonly duration: Frame;
  readonly params?: { readonly [key: string]: unknown };
}

/** A video's colour tags as ffprobe names them (transfer "arib-std-b67" is HLG, "smpte2084" PQ). */
export interface MediaColour {
  readonly transfer?: string;
  readonly primaries?: string;
  readonly matrix?: string;
  readonly bitDepth?: number;
}

export interface MediaProbe {
  readonly frames?: number;
  readonly fps?: number;
  readonly width?: number;
  readonly height?: number;
  readonly hasAudio?: boolean;
  readonly colour?: MediaColour;
}

export interface Media {
  readonly id: Id;
  readonly kind: "video" | "image" | "audio";
  readonly name: string;
  readonly path: string;
  readonly source?: { readonly module: ModuleId; readonly [key: string]: unknown };
  readonly probe?: MediaProbe;
}

/** A user LUT (a .cube file) kept in the project: `size`³ RGB triples as little-endian 16-bit words in base64. */
export interface ProjectLut {
  readonly id: Id;
  readonly name: string;
  readonly size: number;
  readonly data: string;
}

export interface Transform {
  readonly x?: number;
  readonly y?: number;
  readonly w?: number;
  readonly h?: number;
  readonly scale?: number;
  readonly rotate?: number;
  readonly opacity?: number;
  readonly fit?: "contain" | "cover" | "fill";
  /** Clips: corner radius of the box in canvas pixels (D75). */
  readonly radius?: number;
}

export interface TextStyle {
  readonly preset?: ModuleId;
  readonly font?: string;
  readonly size?: number;
  readonly weight?: number;
  readonly tracking?: number;
  readonly lineHeight?: number;
  readonly color?: string;
  readonly align?: "left" | "center" | "right";
  readonly uppercase?: boolean;
  /** D129: lower and title case (upper is `uppercase`); wins over uppercase when set. */
  readonly case?: "lower" | "title";
  /** D129: slanted (the font's italic, else a synthesized oblique). */
  readonly italic?: boolean;
  /** D80: false = none (even when the preset's look has one); absent = the look's. */
  readonly stroke?: TextStroke | false;
  readonly shadow?: TextShadow | false;
  readonly background?: TextBackground | false;
}

/** A text's outline (D80): width in canvas px, colour a theme token or CSS colour. */
export interface TextStroke {
  readonly width: number;
  readonly color?: string;
}
/** A text's drop shadow (D80): offsets and blur in canvas px, opacity 0–1. */
export interface TextShadow {
  readonly x?: number;
  readonly y?: number;
  readonly blur?: number;
  readonly color?: string;
  readonly opacity?: number;
}
/** A box behind a text (D80): one box around its text box, or one behind each line; padding (the sides; top and bottom get half) and radius in canvas px. */
export interface TextBackground {
  readonly color?: string;
  readonly opacity?: number;
  readonly padding?: number;
  readonly radius?: number;
  readonly wrap?: "box" | "lines";
}

/**
 * An edit of one element of a graphic (D316), by the element's id in the file. `from`, `in`, `out`:
 * the graphic's own frames, where the file has it and where it plays now (all three or none).
 * `x`, `y`: canvas pixels added to its place. `sourceLength`: its text's length in the file, whitespace aside, so a
 * new text still types on as the old one did.
 */
export interface GraphicElementEdit {
  readonly from?: ReadonlyArray<Frame>;
  readonly in?: Frame;
  readonly out?: Frame;
  readonly hidden?: boolean;
  readonly text?: string;
  readonly sourceLength?: number;
  readonly color?: string;
  readonly x?: number;
  readonly y?: number;
  readonly scale?: number;
  readonly opacity?: number;
}

export type ItemType = "clip" | "component" | "graphic" | "text" | "captions" | "audio" | "sequence";

export interface Item {
  readonly id: Id;
  readonly type: ItemType;
  readonly name?: string;
  /** Free tracks only; main-track items are placed by their order and `gap`. */
  readonly start?: Frame;
  /**
   * Main track only (D224): empty frames before the item, after the one before it (or frame 0).
   * Absent = 0, back to back. A gap shows black and is silent; a transition can't cross one.
   */
  readonly gap?: Frame;
  readonly duration: Frame;
  readonly locked?: boolean;
  /** D157: items with the same group move, trim and delete together on the timeline (a kicker and its title). */
  readonly group?: string;
  readonly transform?: Transform;
  /** Clips: keyframes of x, y, scale and opacity (D75, box.ts); ease may name a spring (D192, spring.ts). */
  readonly keys?: ReadonlyArray<{
    readonly frame: Frame;
    readonly ease?: "linear" | "in" | "out" | "inOut" | "spring" | "spring.snap" | "spring.settle" | "spring.land" | "spring.bounce";
    readonly x?: number;
    readonly y?: number;
    readonly scale?: number;
    readonly opacity?: number;
    readonly [key: string]: unknown;
  }>;
  readonly transitionIn?: TimedModule;
  readonly animation?: { readonly in?: TimedModule; readonly out?: TimedModule; readonly loop?: TimedModule };
  readonly effects?: ReadonlyArray<ModuleUse>;
  /** Sequence items: the sequence it plays, from its frame `in`. Main track only. */
  readonly sequence?: Id;
  // clip, component, audio
  readonly media?: Id;
  readonly in?: Frame;
  // clip, audio: playback rate (D125); keepPitch false lets the pitch follow it.
  readonly speed?: number;
  readonly keepPitch?: boolean;
  /** Clips (D327): a speed ramp, speed over the clip's local frames (speedRamp.ts); wins over `speed`. */
  readonly speedKeys?: ReadonlyArray<{ readonly frame: Frame; readonly speed: number; readonly ease?: "linear" | "in" | "out" | "inOut" }>;
  /** Clips (D327): plays its media backwards; `in` then counts from the media's end. */
  readonly reverse?: boolean;
  /** Clip, audio (D123): makes no sound. Detach audio sets it on the clip whose sound went to an audio item. */
  readonly mute?: boolean;
  /**
   * Clip, audio (D347): items with the same link are edited together by delta (arrange/links.ts
   * withLinks): the same move, the same trim of edges that lined up, a split at the same frame,
   * deleted together.
   */
  readonly link?: string;
  /** Legacy one-way link (D123, D215), read as a link with that clip and converted to `link` on open (D347). */
  readonly linkedTo?: Id;
  // clip, audio
  readonly gainDb?: number;
  // component
  readonly component?: ModuleId;
  // component, graphic
  readonly props?: { readonly [key: string]: unknown };
  // graphic
  readonly src?: string;
  /** Graphic (C6): at the item's frame `at` its own time jumps ahead `frames` (a ripple cut took that stretch out with the footage). In `at` order. */
  readonly skips?: ReadonlyArray<{ readonly at: Frame; readonly frames: Frame }>;
  /** Graphics (D316): edits of its elements, by element id. */
  readonly elements?: { readonly [key: string]: GraphicElementEdit };
  /** D291: false keeps this item sharp in an export with motion blur on (graphics, for now). */
  readonly motionBlur?: boolean;
  // text
  readonly text?: string;
  // text: TextStyle (the schema lists its fields); captions: a free-form object in the schema,
  // so other keys are allowed.
  readonly style?: TextStyle & { readonly [key: string]: unknown };
  // captions (D82): the source media, a snapshot of its transcript words (seconds of the media,
  // where each is heard), corrections by word index, forced card starts and how cards are grouped.
  readonly source?: Id;
  readonly mode?: "line" | "word" | "single";
  readonly words?: ReadonlyArray<{ readonly text: string; readonly start: number; readonly end: number; readonly filler?: boolean }>;
  readonly edits?: ReadonlyArray<{ readonly word: number; readonly text: string }>;
  readonly breaks?: ReadonlyArray<number>;
  readonly lines?: {
    readonly maxChars?: number;
    readonly maxLines?: number;
    readonly maxSeconds?: number;
    readonly maxWords?: number;
    readonly pause?: number;
  };
  readonly hideFillers?: boolean;
  /** Captions (D82): draw wherever the source plays on main, whatever start/duration say (set by Make captions). */
  readonly coversMain?: boolean;
  /** Captions (D215): follow every item that plays the source on any track (a take's microphone off Main), not only the main track's clips. */
  readonly anyTrack?: boolean;
  /** Drawn text only (captions' cards, never saved): transform.y is the box's bottom edge, so wrapping grows upward. */
  readonly anchor?: "bottom";
  // clip, audio
  readonly fadeIn?: Frame;
  readonly fadeOut?: Frame;
  /** The media starts over when the item is longer than it (clip: D75). */
  readonly loop?: boolean;
  /** Clips (D94): the media's last frame stays on screen when the clip is longer than it (a freeze); loop wins. */
  readonly hold?: boolean;
  readonly gainKeys?: ReadonlyArray<{ readonly frame: Frame; readonly db: number }>;
}

export interface Mixer {
  readonly gainDb?: number;
  readonly pan?: number;
  readonly mute?: boolean;
  /** Legacy (D123): the clip this sound was detached from; read as a link with it and converted to `link` on open (D347). */
  readonly linkedTo?: Id;
  readonly solo?: boolean;
  readonly effects?: ReadonlyArray<ModuleUse>;
}

export interface Track {
  readonly id: Id;
  readonly kind: "video" | "text" | "audio";
  readonly role?: "main";
  readonly name: string;
  readonly locked?: boolean;
  readonly hidden?: boolean;
  readonly mixer?: Mixer;
  readonly items: ReadonlyArray<Item>;
}

export interface Scene {
  readonly id: Id;
  readonly name: string;
  readonly start: Frame;
  readonly end: Frame;
}

/**
 * Issue #118: a stretch of the timeline the user marked, frames [start, end). "locked": nothing
 * playing there may move or change (applyEdit refuses an edit that would, whoever makes it);
 * "redo": not OK yet, for the agent to redo (`note` says what's wrong).
 */
export interface Section {
  readonly id: Id;
  readonly start: Frame;
  readonly end: Frame;
  readonly state: "locked" | "redo";
  readonly note?: string;
}

export interface Marker {
  readonly frame: Frame;
  readonly label?: string;
}

/** A part of the frame, as fractions of its width and height. */
export interface ReviewRegion {
  readonly x: number;
  readonly y: number;
  readonly w: number;
  readonly h: number;
}

/** A comment from a review page, imported from its file (core review.ts). The text is the reviewer's, never trusted. */
export interface ReviewNote {
  readonly id: Id;
  readonly frame: Frame;
  readonly text: string;
  readonly author?: string;
  readonly at?: string;
  readonly region?: ReviewRegion;
  readonly resolved?: boolean;
}

/** A timeline of its own (same canvas and media), played by sequence items on Main (nesting.ts). */
export interface Sequence {
  readonly id: Id;
  readonly name: string;
  readonly tracks: ReadonlyArray<Track>;
}

export interface Project {
  readonly format: string;
  readonly name: string;
  readonly canvas: Canvas;
  readonly theme?: { readonly colors?: Readonly<Record<string, string>>; readonly fonts?: Readonly<Record<string, string>>; readonly margin?: number };
  /** D80: 1 on projects created from D80 on (the older looks' soft shadow isn't drawn there); absent on older ones. */
  readonly textLooks?: number;
  readonly media: ReadonlyArray<Media>;
  readonly tracks: ReadonlyArray<Track>;
  readonly sequences?: ReadonlyArray<Sequence>;
  readonly scenes?: ReadonlyArray<Scene>;
  readonly markers?: ReadonlyArray<Marker>;
  readonly reviewNotes?: ReadonlyArray<ReviewNote>;
  /** Issue #118: locked stretches and ones flagged for the agent to redo. */
  readonly sections?: ReadonlyArray<Section>;
  /** D83: gainDb is the master volume (−60…+12 dB, after the tracks are summed). */
  readonly luts?: ReadonlyArray<ProjectLut>;
  readonly master?: { readonly gainDb?: number; readonly loudness?: { readonly targetLufs: number }; readonly effects?: ReadonlyArray<ModuleUse> };
  /**
   * D291: motion blur in the export (graphics): `on` its default (absent: on for Standard and High,
   * off for Draft; the Export dialog's switch decides in the end), `samples` sub-frames averaged per
   * frame (2–16, default 4) over `shutter` degrees of the frame interval (1–360, default 90).
   */
  readonly motionBlur?: { readonly on?: boolean; readonly samples?: number; readonly shutter?: number };
  /** D90: taste checks the project turned off (rule ids from core checks.ts). */
  readonly checks?: { readonly disabled?: ReadonlyArray<string>; readonly [key: string]: unknown };
}

/** Fields an op sets; a null value removes the field. */
export type FieldSet = { readonly [key: string]: unknown };

export type Op =
  | { readonly op: "insert_item"; readonly track: Id; readonly index?: number; readonly item: Item }
  | { readonly op: "update_item"; readonly item: Id; readonly set: FieldSet; readonly solo?: boolean }
  | { readonly op: "trim_item"; readonly item: Id; readonly edge: "start" | "end"; readonly frames: number; readonly solo?: boolean }
  // Slip: the same frames of the timeline show other frames of the media (frames > 0: later ones).
  | { readonly op: "slip_item"; readonly item: Id; readonly frames: number; readonly solo?: boolean }
  // Roll: the cut after `item` moves (frames > 0: later); the item after it gives up what `item` gains.
  | { readonly op: "roll_edit"; readonly item: Id; readonly frames: number }
  | { readonly op: "split_item"; readonly item: Id; readonly at: Frame; readonly newId: Id; readonly solo?: boolean }
  | { readonly op: "move_item"; readonly item: Id; readonly track?: Id; readonly index?: number; readonly start?: Frame; readonly solo?: boolean }
  | { readonly op: "delete_item"; readonly item: Id }
  | { readonly op: "set_transition"; readonly item: Id; readonly transition: TimedModule | null }
  // The schema only says "an object" for the new track (the project validator checks the result),
  // so every field is optional here. insert_item's item and add_media's media are also plain
  // objects in the schema but are typed as Item and Media: the engine reads their id and type.
  // Neighbouring Main items into a new sequence, played from one new item in their place.
  | { readonly op: "nest_items"; readonly items: ReadonlyArray<Id>; readonly sequence: Id; readonly item: Id; readonly name?: string }
  | { readonly op: "unnest_item"; readonly item: Id }
  // Item and track ops run on a sequence's own timeline.
  | { readonly op: "edit_sequence"; readonly sequence: Id; readonly ops: ReadonlyArray<Op> }
  | { readonly op: "delete_sequence"; readonly sequence: Id }
  | { readonly op: "add_track"; readonly track: Partial<Track> & { readonly [key: string]: unknown }; readonly index?: number }
  | { readonly op: "update_track"; readonly track: Id; readonly set: FieldSet }
  | { readonly op: "delete_track"; readonly track: Id }
  | { readonly op: "add_media"; readonly media: Media }
  // Another file (a re-shot recording, D98), name, probe or source of a media entry, in place.
  | { readonly op: "update_media"; readonly media: Id; readonly set: FieldSet }
  // F8 (D167): a media entry out of the project (no item may still use it; its file stays on disk).
  | { readonly op: "delete_media"; readonly media: Id }
  | { readonly op: "update_project"; readonly set: FieldSet }
  | { readonly op: "resolve_review_notes"; readonly notes: ReadonlyArray<Id>; readonly resolved?: boolean };

export type OpName = Op["op"];
export type Actor = "user" | "agent";

export interface LogEntry {
  readonly revision: number;
  /** ISO time. */
  readonly at: string;
  readonly actor: Actor;
  /** C12: which agent of the project made it (an agent entry); conflicts are checked by it. */
  readonly agentId?: string;
  readonly ops: ReadonlyArray<Op>;
  readonly turnId?: string;
  readonly summary?: string;
}

/** The open project, its revision and the edits that led there. */
export interface Session {
  readonly project: Project;
  readonly revision: number;
  readonly log: ReadonlyArray<LogEntry>;
}

/** One edit: a list of ops applied atomically by one actor. */
export interface Edit {
  readonly actor: Actor;
  readonly agentId?: string;
  readonly ops: ReadonlyArray<Op>;
  /** The revision the actor last saw; defaults to the session's. */
  readonly baseRevision?: number;
  readonly turnId?: string;
  readonly summary?: string;
  readonly at?: string;
}

/** A validation problem. */
export interface Problem {
  readonly code: string;
  readonly path: string;
  readonly message: string;
}

export type ModuleKind =
  | "transition"
  | "move"
  | "text-style"
  | "component"
  | "effect"
  | "audio-processor"
  | "analyzer"
  | "generator"
  | "capture-source"
  | "importer"
  | "pack";

/** A module manifest (*.json in a modules directory). Kind-specific blocks are left open. */
export interface ModuleManifest {
  readonly manifest: "uncut.module/0";
  readonly id: ModuleId;
  readonly kind: ModuleKind;
  readonly name: string;
  readonly version: string;
  readonly runtime: unknown;
  /** JSON Schema for the module's params or props. */
  readonly params?: object;
  readonly transition?: { readonly minFrames?: number; readonly maxFrames?: number; readonly [key: string]: unknown };
  readonly [key: string]: unknown;
}

export type Modules = ReadonlyMap<ModuleId, ModuleManifest>;
