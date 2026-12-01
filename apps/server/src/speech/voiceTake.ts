// A voice recorded in the Generate tab's Clone a voice: the renderer posts it to VOICE_TAKE_PATH
// and clones from the path it gets back. Only the latest recording is kept, in the server's own
// data folder, so nothing lands in the user's project.
import { randomBytes } from "node:crypto";
import { createWriteStream } from "node:fs";
import { mkdir, rename, rm } from "node:fs/promises";
import { dirname, join } from "node:path";
import { Transform, type Readable } from "node:stream";
import { pipeline } from "node:stream/promises";

export const VOICE_TAKE_MAX_BYTES = 20 * 1024 ** 2;

export const voiceTakeFile = (dataDir: string) => join(dataDir, "voice-takes", "Recording.webm");

type VoiceTakeResult = { readonly path: string } | { readonly status: number; readonly message: string };

const sizeCap = (limit: number) => {
  let received = 0;
  return new Transform({
    transform(chunk: Buffer, _enc, done) {
      received += chunk.length;
      done(received > limit ? new Error("too big") : null, chunk);
    },
  });
};

export async function receiveVoiceTake(body: Readable, dataDir: string, limit = VOICE_TAKE_MAX_BYTES): Promise<VoiceTakeResult> {
  const file = voiceTakeFile(dataDir);
  await mkdir(dirname(file), { recursive: true });
  const part = `${file}.${randomBytes(6).toString("hex")}.part`;
  try {
    await pipeline(body, sizeCap(limit), createWriteStream(part, { flags: "wx" }));
  } catch (error) {
    await rm(part, { force: true });
    if ((error as Error).message === "too big") return { status: 413, message: "That recording is too large for a voice sample." };
    return { status: 400, message: `The recording didn't arrive: ${(error as Error).message}` };
  }
  await rename(part, file);
  return { path: file };
}
