import { type ChildProcess, spawn } from "node:child_process";
import { join } from "node:path";
import { createInterface } from "node:readline";

const PATIENCE = 20_000;

export type Reply = { ok: any } | { error: any };

/** A server with one client on it. Both servers look the same from here. */
export interface Server {
  readonly pid: number;
  call(method: string, payload?: unknown): Promise<Reply>;
  /** Tells every value of a feed. */
  follow(method: string, tell: (value: any) => void): void;
  stop(signal?: NodeJS.Signals): Promise<void>;
}

export interface Start {
  readonly variables: Record<string, string>;
  readonly dataFolder: string;
}

export interface StartServer {
  (start: Start): Promise<Server>;
  /** What the graphics of this app are written in. */
  readonly language: "html" | "js";
}

interface Program {
  readonly child: ChildProcess;
  readonly ready: any;
  readonly ended: Promise<unknown>;
}

async function startProgram(command: string, args: Array<string>, variables: Record<string, string>): Promise<Program> {
  const child = spawn(command, args, { env: variables, stdio: ["pipe", "pipe", process.env.JUDGE_LOUD ? "inherit" : "ignore"] });
  const ended = new Promise((resolve) => child.once("exit", resolve));
  const line = await new Promise<string>((resolve, reject) => {
    createInterface({ input: child.stdout! }).once("line", resolve);
    child.once("error", reject);
    void ended.then(() => reject(new Error(`${command} ended before it was ready`)));
  });
  return { child, ready: JSON.parse(line), ended };
}

async function openSocket(address: string): Promise<WebSocket> {
  const socket = new WebSocket(address);
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = () => reject(new Error("the server took no connection"));
  });
  return socket;
}

/** Answers and feeds by the id they were asked with. */
class Waiting {
  private lastId = 0;
  private readonly answers = new Map<number, (reply: Reply) => void>();
  private readonly feeds = new Map<number, (value: any) => void>();

  ask(what: string, send: (id: number) => void): Promise<Reply> {
    const id = ++this.lastId;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(`${what} got no answer`)), PATIENCE);
      this.answers.set(id, (reply) => {
        clearTimeout(timer);
        this.answers.delete(id);
        resolve(reply);
      });
      send(id);
    });
  }

  follow(tell: (value: any) => void, send: (id: number) => void) {
    const id = ++this.lastId;
    this.feeds.set(id, tell);
    send(id);
  }

  answer(id: number, reply: Reply) {
    this.answers.get(id)?.(reply);
  }

  tell(id: number, value: unknown) {
    this.feeds.get(id)?.(value);
  }
}

async function stopProgram({ child, ended }: Program, socket: WebSocket, signal: NodeJS.Signals) {
  socket.close();
  child.kill(signal);
  await ended;
}

/** The built server of the TypeScript app, in a checkout with every package installed. */
export function referenceServer(root: string): StartServer {
  const start = async ({ variables, dataFolder }: Start) => {
    const settings = {
      UNCUT_TOKEN: "",
      UNCUT_PORT: "",
      UNCUT_DATA_DIR: dataFolder,
      UNCUT_MEDIA_BIN: join(root, "native/media/target/release/uncut-media"),
      UNCUT_MODULES_DIR: join(root, "spec/modules/builtin"),
      UNCUT_PROXIES: "off",
      UNCUT_TELEMETRY: "off",
    };
    const program = await startProgram(process.execPath, [join(root, "apps/server/dist/server.mjs")], { ...variables, ...settings });
    const { port, token } = program.ready;
    const socket = await openSocket(`ws://127.0.0.1:${port}/ws?token=${encodeURIComponent(token)}`);
    const waiting = new Waiting();
    const send = (frame: unknown) => socket.send(JSON.stringify(frame));
    socket.onmessage = ({ data }) => {
      const frame = JSON.parse(String(data));
      const id = Number(frame.requestId);
      if (frame._tag === "Exit") waiting.answer(id, replyOf(frame.exit));
      if (frame._tag !== "Chunk") return;
      for (const value of frame.values) waiting.tell(id, value);
      send({ _tag: "Ack", requestId: frame.requestId });
    };
    const ask = (method: string, payload: unknown) => (id: number) => send({ _tag: "Request", id: String(id), tag: method, payload, headers: [] });
    return {
      pid: program.child.pid!,
      call: (method: string, payload: unknown = {}) => waiting.ask(method, ask(method, payload)),
      follow: (method: string, tell: (value: any) => void) => waiting.follow(tell, ask(method, {})),
      stop: (signal: NodeJS.Signals = "SIGTERM") => stopProgram(program, socket, signal),
    };
  };
  return Object.assign(start, { language: "html" as const });
}

const replyOf = (exit: any): Reply => (exit._tag === "Success" ? { ok: exit.value ?? null } : { error: exit.cause[0]?.error ?? exit.cause });

const TOKEN = "a-token-for-the-judge-0123456789";

export function nativeServer(program: string): StartServer {
  const start = async ({ variables, dataFolder }: Start) => {
    const started = await startProgram(program, ["--data-dir", dataFolder], { ...variables, UNCUT_TOKEN: TOKEN });
    const socket = await openSocket(`ws://127.0.0.1:${started.ready.port}/ws?token=${TOKEN}`);
    const waiting = new Waiting();
    const send = (frame: unknown) => socket.send(JSON.stringify(frame));
    send({ protocol: 1, app: "judge" });
    socket.onmessage = ({ data }) => {
      const frame = JSON.parse(String(data));
      if ("event" in frame) {
        send({ id: frame.id, credit: 1 });
        return waiting.tell(frame.id, frame.event);
      }
      if ("ok" in frame) return waiting.answer(frame.id, { ok: frame.ok });
      if ("error" in frame) waiting.answer(frame.id, { error: { ...frame.error.details, ...frame.error } });
    };
    const ask = (method: string, payload: unknown) => (id: number) => send({ id, method, payload });
    return {
      pid: started.child.pid!,
      call: (method: string, payload: unknown = {}) => waiting.ask(method, ask(method, payload)),
      follow: (method: string, tell: (value: any) => void) => waiting.follow(tell, ask(method, {})),
      stop: (signal: NodeJS.Signals = "SIGTERM") => stopProgram(started, socket, signal),
    };
  };
  return Object.assign(start, { language: "js" as const });
}
