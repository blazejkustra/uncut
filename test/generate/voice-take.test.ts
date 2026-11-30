// Clone a voice's Record source without a microphone: a fake stream and MediaRecorder drive the
// take's states (Record, Stop, the 15 s auto-stop, a too short take, a refused microphone), the
// prefilled request for a recording, and the server's voice-take folder (the latest one only).
import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { Readable } from "node:stream";

import { receiveVoiceTake, voiceTakeFile } from "../../apps/server/src/speech/voiceTake.ts";
import {
  cloneSeconds,
  DEFAULT_NAME,
  MAX_SECONDS,
  recordingRequest,
  SCRIPT,
  SCRIPT_LANGUAGE,
  VoiceTakeRecorder,
  type RecorderLike,
  type TakeState,
} from "../../apps/web/src/panels/generate/voiceTake.ts";

class FakeRecorder {
  readonly mimeType = "audio/webm;codecs=opus";
  ondataavailable: RecorderLike["ondataavailable"] = null;
  onstop: RecorderLike["onstop"] = null;
  started = false;
  start() {
    this.started = true;
  }
  stop() {
    if (!this.started) return;
    this.started = false;
    this.ondataavailable?.call(this as never, { data: new Blob(["opus"]) } as BlobEvent);
    this.onstop?.call(this as never, new Event("stop"));
  }
}

const takeOf = (recorder: VoiceTakeRecorder) => {
  const state: TakeState = recorder.state;
  assert.equal(state.phase, "done");
  return (state as Extract<TakeState, { phase: "done" }>).take;
};

function harness(options: { refuse?: boolean } = {}) {
  let clock = 1000;
  const stopped: Array<string> = [];
  const recorders: Array<FakeRecorder> = [];
  const stream = { getTracks: () => [{ stop: () => stopped.push("track") }] } as unknown as MediaStream;
  const recorder = new VoiceTakeRecorder({
    open: async () => {
      if (options.refuse) throw Object.assign(new Error("denied"), { name: "NotAllowedError" });
      return stream;
    },
    record: () => {
      const r = new FakeRecorder();
      recorders.push(r);
      return r as unknown as RecorderLike;
    },
    describe: (e) => ((e as Error).name === "NotAllowedError" ? "macOS or Uncut didn't allow it." : String(e)),
    now: () => clock,
  });
  return { recorder, recorders, stopped, advance: (ms: number) => (clock += ms) };
}

test("Record then Stop gives a take of the recorded length; the microphone is released", async () => {
  const { recorder, stopped, advance } = harness();
  const phases: Array<string> = [];
  recorder.subscribe(() => phases.push(recorder.state.phase));
  await recorder.start();
  assert.equal(recorder.state.phase, "recording");
  advance(8400);
  recorder.stop();
  assert.deepEqual(phases, ["opening", "recording", "done"]);
  assert.equal(takeOf(recorder).seconds, 8.4);
  assert.equal(takeOf(recorder).blob.type, "audio/webm");
  assert.deepEqual(stopped, ["track"]);
});

test("a take stops by itself at 15 s", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { recorder, advance } = harness();
  await recorder.start();
  advance(MAX_SECONDS * 1000 + 40);
  t.mock.timers.tick(MAX_SECONDS * 1000);
  assert.equal(takeOf(recorder).seconds, MAX_SECONDS);
});

test("a take under 3 seconds asks to record again; a refused microphone says why", async () => {
  const short = harness();
  await short.recorder.start();
  short.advance(1500);
  short.recorder.stop();
  assert.match(JSON.stringify(short.recorder.state), /"phase":"failed","message":"That take was under 3 seconds/);

  const refused = harness({ refuse: true });
  await refused.recorder.start();
  assert.deepEqual(refused.recorder.state, { phase: "failed", message: "The microphone couldn't be opened: macOS or Uncut didn't allow it." });
});

test("Record again replaces the take; leaving the form drops a take in progress", async () => {
  const { recorder, recorders, advance } = harness();
  await recorder.start();
  advance(5000);
  recorder.stop();
  await recorder.start();
  assert.equal(recorder.state.phase, "recording");
  recorder.dispose();
  assert.equal(recorders[1]!.started, false);
  assert.equal(recorder.state.phase, "recording", "a dropped take never reports done");
});

test("a recording's clone request: its path, from 0, the take's length within 3 to 15 s, the script and its language", () => {
  const take = { blob: new Blob(["x"]), seconds: 9.24 };
  assert.deepEqual(recordingRequest("/data/voice-takes/Recording.webm", take, `  ${DEFAULT_NAME} `, true), {
    path: "/data/voice-takes/Recording.webm",
    start: 0,
    seconds: 9.2,
    name: "My voice",
    transcript: SCRIPT,
    language: SCRIPT_LANGUAGE,
    consent: true,
  });
  assert.deepEqual([cloneSeconds(2), cloneSeconds(15.3), cloneSeconds(10)], [3, 15, 10]);
});

test("the server keeps only the latest recording, in its data folder; one too large is refused", async () => {
  const dataDir = realpathSync(mkdtempSync(join(tmpdir(), "uncut-voice-take-")));
  try {
    const first = await receiveVoiceTake(Readable.from([Buffer.from("first")]), dataDir);
    const second = await receiveVoiceTake(Readable.from([Buffer.from("second")]), dataDir);
    assert.deepEqual(second, { path: voiceTakeFile(dataDir) });
    assert.deepEqual(first, second);
    assert.equal(readFileSync(voiceTakeFile(dataDir), "utf8"), "second");
    const big = await receiveVoiceTake(Readable.from([Buffer.alloc(64)]), dataDir, 32);
    assert.equal((big as { status: number }).status, 413);
    assert.deepEqual(readdirSync(dirname(voiceTakeFile(dataDir))), ["Recording.webm"]);
  } finally {
    rmSync(dataDir, { recursive: true, force: true });
  }
});
