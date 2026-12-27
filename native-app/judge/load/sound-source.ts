import { readFileSync } from "node:fs";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { join, resolve } from "node:path";

interface Answer {
  readonly path: string;
  readonly with?: string;
  readonly status?: number;
  readonly headers?: Record<string, string>;
  readonly json?: unknown;
  readonly tone?: boolean;
}

const LIST = join(resolve(import.meta.dirname, "../protocol"), "sounds.json");
const SAMPLES = 4000;
const SAMPLES_A_SECOND = 8000;

/** The sound that protocol/sounds.json describes. */
export function tone(): Buffer {
  const header = Buffer.alloc(44);
  header.write("RIFF", 0);
  header.writeUInt32LE(36 + SAMPLES, 4);
  header.write("WAVEfmt ", 8);
  header.writeUInt32LE(16, 16);
  header.writeUInt16LE(1, 20);
  header.writeUInt16LE(1, 22);
  header.writeUInt32LE(SAMPLES_A_SECOND, 24);
  header.writeUInt32LE(SAMPLES_A_SECOND, 28);
  header.writeUInt16LE(1, 32);
  header.writeUInt16LE(8, 34);
  header.write("data", 36);
  header.writeUInt32LE(SAMPLES, 40);
  const samples = Array.from({ length: SAMPLES }, (_, at) => (Math.floor((at * 880) / SAMPLES_A_SECOND) % 2 ? 56 : 200));
  return Buffer.concat([header, Buffer.from(samples)]);
}

/** Plays Openverse and Freesound with the answers of protocol/sounds.json. */
export async function startSoundSource(): Promise<{ address: string; stop: () => void }> {
  const { answers } = JSON.parse(readFileSync(LIST, "utf8")) as { answers: ReadonlyArray<Answer> };
  let address = "";
  const filled = (value: unknown) => JSON.parse(JSON.stringify(value).replaceAll("{base}", address));
  const server: Server = createServer((request, response) => {
    const [path, query = ""] = request.url!.split("?");
    const answer = answers.find((one) => one.path === path && query.includes(one.with ?? ""));
    if (!answer) return response.writeHead(404).end();
    const body = answer.tone ? tone() : answer.json === undefined ? "" : JSON.stringify(filled(answer.json));
    const type = answer.tone ? "audio/wav" : "application/json";
    response.writeHead(answer.status ?? 200, { "content-type": type, "content-length": String(Buffer.byteLength(body)), ...filled(answer.headers ?? {}) });
    response.end(body);
  });
  await new Promise<void>((ready) => server.listen(0, "127.0.0.1", ready));
  address = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  return { address, stop: () => (server.closeAllConnections(), server.close()) };
}
