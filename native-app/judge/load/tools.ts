import { execFile, execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { promisify } from "node:util";

import { PROJECTS, TOOLS } from "./paths.ts";

export interface Usage {
  readonly cpuPercent: number;
  readonly gpuPercent: number;
  readonly idleWakeupsPerSecond: number;
  readonly interruptWakeupsPerSecond: number;
  readonly watts: number;
  readonly peakRssMb: number;
  readonly peakFootprintMb: number;
  readonly cpuSeconds: number;
  readonly [key: string]: unknown;
}

const USAGE = join(import.meta.dirname, "usage.py");

function startUsage(args: ReadonlyArray<string>) {
  const child = spawn("python3", [USAGE, ...args], { stdio: ["pipe", "pipe", "pipe"] });
  let printed = "";
  child.stdout.on("data", (chunk) => (printed += chunk));
  const ready = new Promise<void>((resolve) => child.stderr.once("data", () => resolve()));
  const report = new Promise<Usage>((resolve, reject) =>
    child.once("close", (code) => (code === 0 ? resolve(JSON.parse(printed) as Usage) : reject(new Error(`usage.py ended with ${code}`)))),
  );
  return { ready, report, stop: () => child.stdin.end() };
}

export const usageFor = (pid: number, seconds: number) => startUsage(["--pid", String(pid), "--seconds", String(seconds), "--every", "5"]).report;

export async function usageDuring<T>(pid: number, work: () => Promise<T>): Promise<{ value: T; usage: Usage }> {
  const usage = startUsage(["--pid", String(pid)]);
  await usage.ready;
  try {
    const value = await work();
    usage.stop();
    return { value, usage: await usage.report };
  } catch (error) {
    usage.stop();
    throw error;
  }
}

function windowSeenBinary() {
  const binary = join(TOOLS, "window-seen");
  if (existsSync(binary)) return binary;
  mkdirSync(TOOLS, { recursive: true });
  execFileSync("swiftc", ["-O", join(import.meta.dirname, "window-seen.swift"), "-o", binary]);
  return binary;
}

/** When (epoch ms) a process first has a window on screen. */
export async function windowSeen(pid: number) {
  const { stdout } = await promisify(execFile)(windowSeenBinary(), [String(pid)]);
  const at = Number(stdout);
  if (at < 0) throw new Error(`process ${pid} showed no window`);
  return at;
}

/** Stops ffmpeg runs over our media that outlived the app that started them; how many there were. */
export function stopOrphans() {
  const rows = execFileSync("ps", ["-A", "-ww", "-o", "pid=,ppid=,command="], { encoding: "utf8", maxBuffer: 64 * 2 ** 20 }).split("\n");
  const orphans = rows
    .map((row) => /^\s*(\d+)\s+1\s+(\S*ffmpeg)\s(.*)$/.exec(row))
    .filter((match) => match?.[3]!.includes(`${PROJECTS}/`))
    .map((match) => Number(match![1]));
  for (const pid of orphans) process.kill(pid, "SIGKILL");
  return orphans.length;
}

export const powerSource = () => /'(.+?)'/.exec(execFileSync("pmset", ["-g", "batt"], { encoding: "utf8" }))?.[1] ?? "unknown";
