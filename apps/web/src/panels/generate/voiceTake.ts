import type { VoiceCloneRequest } from "@uncut/contracts";

export const SCRIPT =
  "The morning light crossed the quiet harbour as the first boats set out. I speak at an easy pace, the way I would talk to a friend over coffee.";
export const SCRIPT_LANGUAGE = "en";
export const DEFAULT_NAME = "My voice";
export const MIN_SECONDS = 3;
export const MAX_SECONDS = 15;

export interface Take {
  readonly blob: Blob;
  readonly seconds: number;
}

export type TakeState =
  | { readonly phase: "idle" }
  | { readonly phase: "opening" }
  | { readonly phase: "recording"; readonly startedAt: number }
  | { readonly phase: "done"; readonly take: Take }
  | { readonly phase: "failed"; readonly message: string };

export const cloneSeconds = (seconds: number) => Math.min(MAX_SECONDS, Math.max(MIN_SECONDS, Math.round(seconds * 10) / 10));

export const recordingRequest = (path: string, take: Take, name: string, consent: boolean): VoiceCloneRequest => ({
  path,
  start: 0,
  seconds: cloneSeconds(take.seconds),
  name: name.trim(),
  transcript: SCRIPT,
  language: SCRIPT_LANGUAGE,
  consent,
});

export type RecorderLike = Pick<MediaRecorder, "mimeType" | "ondataavailable" | "onstop" | "start" | "stop">;

export interface VoiceTakeDeps {
  readonly open: () => Promise<MediaStream>;
  readonly record: (stream: MediaStream) => RecorderLike;
  readonly describe: (error: unknown) => string;
  readonly now?: () => number;
}

const stopTracks = (stream: MediaStream) => stream.getTracks().forEach((t) => t.stop());

export class VoiceTakeRecorder {
  state: TakeState = { phase: "idle" };
  private readonly listeners = new Set<() => void>();
  private session: { stream: MediaStream; recorder: RecorderLike; timer: ReturnType<typeof setTimeout>; kept: boolean } | undefined;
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
    const session = { stream, recorder, timer: setTimeout(() => this.stop(), MAX_SECONDS * 1000), kept: true };
    this.session = session;
    recorder.ondataavailable = (e) => {
      if (e.data.size) chunks.push(e.data);
    };
    recorder.onstop = () => {
      clearTimeout(session.timer);
      stopTracks(stream);
      if (this.session === session) this.session = undefined;
      if (session.kept) this.finish(chunks, recorder.mimeType, (this.now() - startedAt) / 1000);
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

  private finish(chunks: Array<Blob>, mimeType: string, seconds: number) {
    if (seconds < MIN_SECONDS || !chunks.length)
      return this.set({ phase: "failed", message: `That take was under ${MIN_SECONDS} seconds. Record again and read the whole text.` });
    const blob = new Blob(chunks, { type: mimeType.split(";")[0] || "audio/webm" });
    this.set({ phase: "done", take: { blob, seconds: Math.min(seconds, MAX_SECONDS) } });
  }
}
