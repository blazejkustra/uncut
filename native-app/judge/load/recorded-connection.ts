import { openSocket } from "./reference-server.ts";

const REPLY_TIMEOUT_MS = 60_000;
export type Json = Record<string, any>;
export type Entry = { connection: string; id: number; request?: { method: string; payload: unknown }; reply?: unknown; error?: unknown; event?: unknown };

/** One connection whose requests, answers and stream events are kept in the order they happened. */
export async function recordedConnection(connection: string, port: number, token: string, log: Array<Entry>) {
  const socket = await openSocket(`ws://127.0.0.1:${port}/ws?token=${encodeURIComponent(token)}`);
  const answers = new Map<number, (entry: Omit<Entry, "connection">) => void>();
  const watchers: Array<() => void> = [];
  let lastId = 0;

  const keep = (entry: Omit<Entry, "connection">) => {
    log.push({ connection, ...entry });
    for (const check of [...watchers]) check();
  };
  socket.onmessage = ({ data }) => {
    const frame = JSON.parse(String(data)) as Json;
    const id = Number(frame.requestId);
    if (frame._tag === "Chunk") {
      for (const event of frame.values) keep({ id, event });
      socket.send(JSON.stringify({ _tag: "Ack", requestId: frame.requestId }));
    }
    if (frame._tag !== "Exit") return;
    const entry = frame.exit._tag === "Success" ? { id, reply: frame.exit.value ?? null } : { id, error: frame.exit.cause[0]?.error ?? frame.exit.cause };
    keep(entry);
    answers.get(id)?.(entry);
  };
  const send = (method: string, payload: unknown) => {
    const id = ++lastId;
    keep({ id, request: { method, payload } });
    socket.send(JSON.stringify({ _tag: "Request", id: String(id), tag: method, payload, headers: [] }));
    return id;
  };
  const call = (method: string, payload: unknown = {}) =>
    new Promise<any>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(`${method}: no answer`)), REPLY_TIMEOUT_MS);
      answers.set(send(method, payload), (entry) => {
        clearTimeout(timer);
        resolve(entry.reply ?? entry.error);
      });
    });
  const eventOf = (id: number, wanted: (event: any) => boolean) =>
    new Promise<void>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(`no such event on stream ${id}`)), REPLY_TIMEOUT_MS);
      const check = () => {
        if (!log.some((entry) => entry.connection === connection && entry.id === id && "event" in entry && wanted(entry.event))) return;
        clearTimeout(timer);
        watchers.splice(watchers.indexOf(check), 1);
        resolve();
      };
      watchers.push(check);
      check();
    });
  return { call, stream: (method: string) => send(method, {}), eventOf, close: () => socket.close() };
}
