import type { VoiceCloneRequest } from "@uncut/contracts";

export const SCRIPTS: ReadonlyArray<string> = [
  "The morning light crossed the quiet harbour as the first boats set out, and I spoke at an easy pace.",
  "Every good story starts with a small surprise. Let me show you something that changed how I work.",
  "When the rain stopped, the street smelled of wet stone and fresh bread, and we walked home slowly.",
  "A quick tip before we start: keep it short, keep it clear, and say it like you mean it.",
];
export const SCRIPT = SCRIPTS[0]!;
export const DEFAULT_LANGUAGE = "en";
export const DEFAULT_NAME = "My voice";
export const MIN_SECONDS = 3;
export const MAX_SECONDS = 15;
const WORDS_PER_SECOND = 2.5;

export const nextScript = (current: string) => {
  const at = SCRIPTS.indexOf(current.trim());
  return SCRIPTS[(at + 1) % SCRIPTS.length]!;
};

export const tidyScript = (text: string) => text.replace(/\s+/g, " ").trim();

export const readSeconds = (text: string) => {
  const words = tidyScript(text).split(" ").filter(Boolean).length;
  return Math.round((words / WORDS_PER_SECOND) * 10) / 10;
};

export type ScriptCheck = { readonly ok: true; readonly seconds: number } | { readonly ok: false; readonly seconds: number; readonly why: string };

export function checkScript(text: string): ScriptCheck {
  const seconds = readSeconds(text);
  if (!tidyScript(text)) return { ok: false, seconds, why: "Write something to read aloud first." };
  if (seconds > MAX_SECONDS - 1)
    return { ok: false, seconds, why: `This takes about ${Math.round(seconds)} s to read. Shorten it to fit in ${MAX_SECONDS} s.` };
  return { ok: true, seconds };
}

export interface Take {
  readonly blob: Blob;
  readonly seconds: number;
  readonly capped: boolean;
}

export type TakeState =
  | { readonly phase: "idle" }
  | { readonly phase: "opening" }
  | { readonly phase: "recording"; readonly startedAt: number }
  | { readonly phase: "done"; readonly take: Take }
  | { readonly phase: "failed"; readonly message: string };

export const cloneSeconds = (seconds: number) => Math.min(MAX_SECONDS, Math.max(MIN_SECONDS, Math.round(seconds * 10) / 10));

export const recordingRequest = (
  path: string,
  take: Take,
  meta: { readonly name: string; readonly consent: boolean; readonly script: string; readonly language: string },
): VoiceCloneRequest => ({
  path,
  start: 0,
  seconds: cloneSeconds(take.seconds),
  name: meta.name.trim(),
  transcript: tidyScript(meta.script),
  language: meta.language,
  consent: meta.consent,
});

export interface ClipFields {
  readonly start: string;
  readonly seconds: string;
  readonly name: string;
  readonly transcript: string;
  readonly language: string;
  readonly consent: boolean;
}

const numberOf = (text: string, min: number, max: number, fallback: number) => {
  const n = Number(text);
  return text.trim() && Number.isFinite(n) ? Math.min(max, Math.max(min, n)) : fallback;
};

export function clipRequest(from: { readonly media: string } | { readonly path: string }, fields: ClipFields): VoiceCloneRequest {
  const transcript = tidyScript(fields.transcript);
  const language = fields.language || (transcript ? DEFAULT_LANGUAGE : "");
  return {
    ...from,
    start: numberOf(fields.start, 0, 1e6, 0),
    seconds: numberOf(fields.seconds, MIN_SECONDS, MAX_SECONDS, 10),
    name: fields.name.trim(),
    ...(transcript ? { transcript } : {}),
    ...(language ? { language } : {}),
    consent: fields.consent,
  };
}

export interface MicInput {
  readonly id: string;
  readonly label: string;
  readonly group?: string | undefined;
}

export const DEFAULT_MIC = "default";

/** Real devices only: "default" follows whatever macOS switches to, so a pick on it would not stay put. */
export const concreteMics = <T extends MicInput>(mics: ReadonlyArray<T>) => mics.filter((m) => m.id !== DEFAULT_MIC);

export function resolveMic(mics: ReadonlyArray<MicInput>, wanted: string | undefined): string {
  const real = concreteMics(mics);
  if (wanted && real.some((m) => m.id === wanted)) return wanted;
  const alias = mics.find((m) => m.id === DEFAULT_MIC);
  const followed = alias?.group ? real.find((m) => m.group === alias.group) : undefined;
  return (followed ?? real[0])?.id ?? "";
}

export type RecorderLike = Pick<MediaRecorder, "mimeType" | "ondataavailable" | "onstop" | "start" | "stop">;

export interface VoiceTakeDeps {
  readonly open: () => Promise<MediaStream>;
  readonly record: (stream: MediaStream) => RecorderLike;
  readonly describe: (error: unknown) => string;
  readonly now?: () => number;
}

const stopTracks = (stream: MediaStream) => stream.getTracks().forEach((t) => t.stop());

interface Session {
  readonly stream: MediaStream;
  readonly recorder: RecorderLike;
  readonly timer: ReturnType<typeof setTimeout>;
  kept: boolean;
  capped: boolean;
}

export class VoiceTakeRecorder {
  state: TakeState = { phase: "idle" };
  private readonly listeners = new Set<() => void>();
  private session: Session | undefined;
  private seq = 0;
  private readonly deps: VoiceTakeDeps;

  constructor(deps: VoiceTakeDeps) {
    this.deps = deps;
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => void this.listeners.delete(listener);
  };

  private set(state: TakeState) {
    this.state = state;
    for (const l of this.listeners) l();
  }

  private now() {
    return (this.deps.now ?? Date.now)();
  }

  async start() {
    if (this.state.phase === "opening" || this.state.phase === "recording") return;
    const seq = ++this.seq;
    this.set({ phase: "opening" });
    let stream: MediaStream;
    let recorder: RecorderLike;
    try {
      stream = await this.deps.open();
    } catch (error) {
      if (seq === this.seq) this.set({ phase: "failed", message: `The microphone couldn't be opened: ${this.deps.describe(error)}` });
      return;
    }
    if (seq !== this.seq) return stopTracks(stream);
    try {
      recorder = this.deps.record(stream);
    } catch (error) {
      stopTracks(stream);
      return this.set({ phase: "failed", message: `Recording couldn't start: ${this.deps.describe(error)}` });
    }
    const chunks: Array<Blob> = [];
    const startedAt = this.now();
    const session: Session = { stream, recorder, timer: setTimeout(() => this.cap(session), MAX_SECONDS * 1000), kept: true, capped: false };
    this.session = session;
    recorder.ondataavailable = (e) => {
      if (e.data.size) chunks.push(e.data);
    };
    recorder.onstop = () => {
      clearTimeout(session.timer);
      stopTracks(stream);
      if (this.session === session) this.session = undefined;
      if (session.kept) this.finish(chunks, recorder.mimeType, (this.now() - startedAt) / 1000, session.capped);
    };
    recorder.start(250);
    this.set({ phase: "recording", startedAt });
  }

  stop() {
    this.session?.recorder.stop();
  }

  reset() {
    this.dispose();
    this.set({ phase: "idle" });
  }

  dispose() {
    ++this.seq;
    if (!this.session) return;
    this.session.kept = false;
    this.session.recorder.stop();
  }

  private cap(session: Session) {
    session.capped = true;
    session.recorder.stop();
  }

  private finish(chunks: Array<Blob>, mimeType: string, seconds: number, capped: boolean) {
    if (seconds < MIN_SECONDS || !chunks.length)
      return this.set({ phase: "failed", message: `That take was under ${MIN_SECONDS} seconds. Record again and read the whole text.` });
    const blob = new Blob(chunks, { type: mimeType.split(";")[0] || "audio/webm" });
    this.set({ phase: "done", take: { blob, seconds: Math.min(seconds, MAX_SECONDS), capped } });
  }
}
