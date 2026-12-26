import type { Random } from "../lib/random.ts";

type Mp4 = typeof import("../../../../packages/core/src/media/mp4index.ts");

const hex = (bytes: Uint8Array) => Buffer.from(bytes).toString("hex");

/** The sample table as the TypeScript app reads it, and the samples it shows at some times. */
export async function indexInTypeScript(mp4: Mp4, bytes: Buffer, at: ReadonlyArray<number>) {
  const read = async (offset: number, length: number) => new Uint8Array(bytes.subarray(offset, offset + length));
  const index = await mp4.readMp4Index(read, bytes.length).catch(() => undefined);
  if (!index) return null;
  const { colour } = index;
  return {
    codec: index.codec,
    description: hex(index.description),
    size: [index.codedWidth, index.codedHeight],
    rotation: index.rotation,
    colour: colour
      ? {
          primaries: colour.primaries ?? null,
          transfer: colour.transfer ?? null,
          matrix: colour.matrix ?? null,
          fullRange: colour.fullRange ?? null,
        }
      : null,
    offsets: [...index.offsets],
    sizes: [...index.sizes],
    keys: [...index.key],
    order: [...index.order],
    times: [...index.pts],
    durations: [...index.durations],
    shown: at.map((seconds) => mp4.sampleAt(index, seconds)),
  };
}

/** Where two values differ, or nothing. Numbers may differ by a rounding error. */
export function near(expected: unknown, actual: unknown, path = ""): string | undefined {
  if (typeof expected === "number" && typeof actual === "number") {
    const isNear = expected === actual || Math.abs(expected - actual) <= 1e-9 * Math.max(1, Math.abs(expected));
    return isNear ? undefined : `${path}: ${expected} became ${actual}`;
  }
  if (typeof expected === "object" && typeof actual === "object" && expected && actual) {
    if (Array.isArray(expected) && Array.isArray(actual) && expected.length !== actual.length)
      return `${path}: ${expected.length} entries became ${actual.length}`;
    for (const key of new Set([...Object.keys(expected), ...Object.keys(actual)])) {
      const found = near((expected as any)[key], (actual as any)[key], `${path}/${key}`);
      if (found) return found;
    }
    return undefined;
  }
  const show = (value: unknown) => JSON.stringify(value)?.slice(0, 200);
  return expected === actual ? undefined : `${path}: ${show(expected)} became ${show(actual)}`;
}

/** A copy with a few damaged bytes, most of them in the header, where they matter. */
export function mutated(bytes: Buffer, random: Random): Buffer {
  let copy = Buffer.from(bytes);
  const header = Math.max(0, copy.lastIndexOf("moov"));
  const place = () => (random.next() < 0.9 ? header + Math.floor(random.next() * Math.min(copy.length - header, 6000)) : Math.floor(random.next() * copy.length));
  const times = 1 + Math.floor(random.next() * 3);
  for (let time = 0; time < times; time++) {
    const at = Math.min(place(), copy.length - 1);
    const kind = Math.floor(random.next() * 4);
    if (kind === 0) copy[at] = Math.floor(random.next() * 256);
    else if (kind === 1 && at + 4 <= copy.length) copy.writeUInt32BE([0, 1, 2, 0x7fffffff, 0xffffffff, 0x80000000][Math.floor(random.next() * 6)]!, at);
    else if (kind === 2) copy.fill(0xff, at, Math.min(at + 8, copy.length));
    else if (random.next() < 0.2) copy = Buffer.from(copy.subarray(0, Math.max(1, at)));
  }
  return copy;
}
