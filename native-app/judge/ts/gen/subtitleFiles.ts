import type { Random } from "../lib/random.ts";

type Json = Record<string, any>;

const LINES = [
  "Hello there",
  "<i>Zażółć</i> gęślą",
  "{\\an8}Up here",
  "<v Ada>Say it</v> <00:01.000>now",
  "a &amp; b &lt;c&gt; &nbsp; &quot;d&quot; &#65; &#x1F680; &#12ab; &#0; &#x110000; &Unknown; &AMP;",
  "**bold** [[accent]] `mono`",
  "   ",
  "<b></b>",
  "{\\pos(3,4)}",
  "arrow -> and --",
  "12",
  "Zero\u200bwidth  and\ttabs",
] as const;
const WRONG_TIMES = ["00:61:00,000", "1:75", "00:00:60.5", "soon", "00:00:01;5", "-1:00", "99:59,9"] as const;
const OTHER_BLOCKS = ["NOTE a remark", "STYLE\n::cue { color: red }", "17", "just a text"] as const;
const HEADERS = ["WEBVTT", "WEBVTT - a title", "WEBVTT\nKind: captions\nLanguage: pl", "WEBVTT\n00:00.000 --> 00:01.000\nin the header"] as const;
const WINDOWS_1252 = Buffer.from([0x63, 0x61, 0x66, 0xe9, 0x20, 0x93, 0x6f, 0x6b, 0x94, 0x20, 0x80, 0x20, 0x81, 0x9f]);

const pad = (n: number, width = 2) => String(n).padStart(width, "0");

function clock(rng: Random, seconds: number, mark: string): string {
  if (rng.chance(0.01)) return rng.pick(WRONG_TIMES);
  const whole = Math.floor(seconds);
  const fraction = pad(Math.round((seconds % 1) * 1000) % 1000, 3);
  const [hours, minutes, rest] = [Math.floor(whole / 3600), Math.floor(whole / 60) % 60, whole % 60];
  const end = rng.chance(0.05) ? "" : mark + (rng.chance(0.1) ? fraction.slice(0, rng.int(1, 2)) : fraction);
  const short = `${pad(minutes)}:${pad(rest)}${end}`;
  return hours || rng.chance(0.85) ? `${pad(hours)}:${short}` : short;
}

function block(rng: Random, number: number, at: number, vtt: boolean): string {
  if (rng.chance(0.04)) return rng.pick(OTHER_BLOCKS);
  const mark = vtt === rng.chance(0.95) ? "." : ",";
  const length = rng.chance(0.05) ? rng.pick([0, -1]) : rng.decimal(0.2, 4, 3);
  const settings = vtt && rng.chance(0.2) ? " align:start line:0" : "";
  const arrow = rng.chance(0.95) ? " --> " : rng.pick(["-->", " -->  ", " --> 00:00:09,000 --> "]);
  const time = `${clock(rng, at, mark)}${arrow}${clock(rng, Math.max(0, at + length), mark)}${settings}`;
  const name = rng.chance(vtt ? 0.3 : 0.95) ? [String(number)] : [];
  const extra = rng.chance(0.01) ? ["one line too many"] : [];
  const text = Array.from({ length: rng.pick([1, 1, 2, 3, 0]) }, () => rng.pick(LINES));
  return [...name, ...extra, time, ...text].join("\n");
}

function encoded(rng: Random, text: string): Buffer {
  const utf16 = Buffer.from(text, "utf16le");
  const little = Buffer.from([0xff, 0xfe]);
  return rng.weighted<() => Buffer>([
    [8, () => Buffer.from(text)],
    [2, () => Buffer.from(`\ufeff${text}`)],
    [1, () => Buffer.concat([little, utf16])],
    [1, () => Buffer.concat([Buffer.from([0xfe, 0xff]), Buffer.from(utf16).swap16()])],
    [1, () => Buffer.concat([Buffer.from(text), WINDOWS_1252])],
    [0.3, () => Buffer.concat([little, utf16, Buffer.from([0x41])])],
  ])();
}

/** The bytes of a subtitle file, as programs and people write them. */
export function captionFile(rng: Random): Json {
  if (rng.chance(0.04)) {
    const text = rng.pick(["", " \n\n", "WEBVTT", "hello", "WEBVTTx\n\n1"]);
    return { bytes: Buffer.from(text).toString("base64"), name: rng.pick(["empty.srt", "empty.vtt"]) };
  }
  const vtt = rng.chance(0.45);
  let at = rng.decimal(0, 5, 3);
  const blocks = Array.from({ length: rng.int(1, 14) }, (_, index) => {
    const written = block(rng, index + 1, at, vtt);
    at = Math.max(0, at + rng.decimal(-0.5, 5, 3));
    return written;
  });
  const header = vtt ? [rng.pick(HEADERS)] : [];
  const text = [...header, ...blocks].join(rng.pick(["\n\n", "\n\n", "\n \n\n"])) + rng.pick(["\n", "", "\n\n"]);
  const lines = rng.chance(0.3) ? text.replaceAll("\n", rng.pick(["\r\n", "\r"])) : text;
  const ending = rng.chance(0.96) ? (vtt ? "vtt" : "srt") : rng.pick(["vtt", "srt", "txt"]);
  return { bytes: encoded(rng, lines).toString("base64"), name: `talk.${ending}` };
}

/** Cues that were read, to be put on the timeline. */
export function cuesToImport(rng: Random): Json {
  let at = rng.chance(0.08) ? 500 : rng.decimal(0, 3, 3);
  const cues = Array.from({ length: rng.int(1, 10) }, () => {
    const start = Number(at.toFixed(3));
    at = Math.max(0, at + rng.pick([0, 0.004, rng.decimal(-0.3, 3, 3)]));
    return { start, end: Number((start + rng.decimal(0.01, 4, 3)).toFixed(3)), text: rng.pick(["One", "Two\nlines", "**a** `b` [[[c]]]", "żółw", "x * y"]) };
  });
  return { cues, name: "talk.srt" };
}
