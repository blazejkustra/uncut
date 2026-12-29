import { spawn } from "node:child_process";
import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";

import type { Client } from "./export-job.ts";

export const TOKEN = "the-token-of-the-load-tests";
const TARGET = process.env.CARGO_TARGET_DIR ?? resolve(import.meta.dirname, "../../target");
const PROGRAM = process.env.UNCUT_NATIVE_SERVER ?? join(TARGET, "release/uncut-server");

interface Said {
  readonly id?: number;
  readonly ok?: unknown;
  readonly error?: { readonly message?: string };
  readonly event?: unknown;
}

interface Listener {
  readonly event: (value: any) => void;
  readonly reply: (value: any) => void;
  readonly refuse: (error: Error) => void;
}

const ignore = () => undefined;

function deferred<T>() {
  let settle: { resolve: (value: T) => void; reject: (error: Error) => void } | undefined;
  const promise = new Promise<T>((resolve, reject) => (settle = { resolve, reject }));
  return { promise, ...settle! };
}

/** Talks to a native server as test/helpers/server.ts does to the TypeScript one, as far as exports need it. */
export async function connectNative(port: number, token = TOKEN) {
  const socket = new WebSocket(`ws://127.0.0.1:${port}/ws?token=${token}`);
  const listeners = new Map<number, Listener>();
  const welcomed = deferred<void>();
  let lastId = 0;
  const say = (frame: unknown) => socket.send(JSON.stringify(frame));

  socket.onopen = () => say({ protocol: 1, app: "judge" });
  socket.onerror = () => welcomed.reject(new Error("no connection to the native server"));
  socket.onmessage = ({ data }) => {
    const frame = JSON.parse(String(data)) as Said;
    if (frame.id === undefined) return welcomed.resolve();
    const listener = listeners.get(frame.id);
    if ("event" in frame) {
      listener?.event(frame.event);
      say({ id: frame.id, credit: 1 });
    } else if (frame.error) listener?.refuse(Object.assign(new Error(frame.error.message), frame.error));
    else if ("ok" in frame) listener?.reply(frame.ok);
  };
  await welcomed.promise;

  const request = (method: string, payload: unknown, listener: Listener) => {
    lastId += 1;
    listeners.set(lastId, listener);
    say({ id: lastId, method, payload });
  };
  const ok = (method: string, payload: unknown = {}) => {
    const { promise, resolve: reply, reject: refuse } = deferred<any>();
    request(method, payload, { event: ignore, reply, refuse });
    return promise;
  };
  const subscribe = (method: string, payload: unknown = {}) => {
    const values: Array<any> = [];
    const waiting = new Set<() => void>();
    const event = (value: any) => {
      values.push(value);
      for (const look of waiting) look();
    };
    request(method, payload, { event, reply: ignore, refuse: ignore });
    const until = (isDone: (value: any) => boolean, timeoutMs: number) => {
      const { promise, resolve: found, reject: giveUp } = deferred<any>();
      const timer = setTimeout(() => giveUp(new Error(`${method}: nothing within ${timeoutMs} ms`)), timeoutMs);
      const look = () => {
        if (!values.some(isDone)) return;
        clearTimeout(timer);
        waiting.delete(look);
        found(values.find(isDone));
      };
      waiting.add(look);
      look();
      return promise;
    };
    return { values, until };
  };
  return { ok, subscribe, close: () => socket.close() } as unknown as Client;
}

/** `uncut-server` built with --release, or the one UNCUT_NATIVE_SERVER names. */
export async function startNativeServer(folder: string, name = "native-data") {
  const dataDir = join(folder, name);
  mkdirSync(dataDir, { recursive: true });
  const child = spawn(PROGRAM, ["--data-dir", dataDir], { env: { ...process.env, UNCUT_TOKEN: TOKEN }, stdio: ["ignore", "pipe", "inherit"] });
  const exited = new Promise((resolve) => child.once("exit", resolve));
  const { value: ready } = await createInterface({ input: child.stdout })[Symbol.asyncIterator]().next();
  if (!ready) throw new Error(`${PROGRAM} ended before it was ready`);
  const { port } = JSON.parse(ready) as { port: number };
  const stop = async () => {
    child.kill();
    await exited;
  };
  return { pid: child.pid!, port, client: await connectNative(port), stop };
}
