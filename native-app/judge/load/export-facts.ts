import { execFileSync } from "node:child_process";
import { closeSync, openSync, readSync } from "node:fs";

const SHOWN_VIDEO = [
  ...["codec_name", "codec_tag_string", "width", "height", "pix_fmt", "sample_aspect_ratio", "field_order", "r_frame_rate"],
  ...["avg_frame_rate", "start_time", "duration", "nb_read_packets", "color_range", "color_space", "color_transfer", "color_primaries", "chroma_location"],
];
const SHOWN_AUDIO = ["codec_name", "codec_tag_string", "sample_rate", "channels", "channel_layout", "start_time"];

/** What a player learns of a file before it decodes a picture. */
export interface Facts {
  readonly [fact: string]: string;
}

interface Stream {
  readonly [field: string]: unknown;
}

const picked = (kind: string, stream: Stream | undefined, fields: ReadonlyArray<string>) =>
  fields.map((field): [string, string] => [`${kind} ${field}`, String(stream?.[field] ?? "none")]);

export function factsOf(file: string): Facts {
  const said = execFileSync("ffprobe", ["-v", "error", "-count_packets", "-show_streams", "-show_format", "-of", "json", file], { encoding: "utf8" });
  const { streams, format } = JSON.parse(said) as { streams: ReadonlyArray<Stream>; format: Stream };
  const video = streams.find((stream) => stream.codec_type === "video");
  const audio = streams.find((stream) => stream.codec_type === "audio");
  return Object.fromEntries([
    ["streams", streams.map((stream) => stream.codec_type).join(" ")],
    ["container", String(format.format_name)],
    ["index", boxes(file).indexOf("moov") < boxes(file).indexOf("mdat") ? "first" : "last"],
    ...picked("video", video, SHOWN_VIDEO),
    ...picked("audio", audio, SHOWN_AUDIO),
  ]);
}

/** The names of the boxes a QuickTime file consists of, in their order. */
function boxes(file: string) {
  const open = openSync(file, "r");
  const header = Buffer.alloc(16);
  const names: Array<string> = [];
  let at = 0;
  while (readSync(open, header, 0, 16, at) >= 8) {
    const short = header.readUInt32BE(0);
    names.push(header.toString("latin1", 4, 8));
    if (short === 0) break;
    at += short === 1 ? Number(header.readBigUInt64BE(8)) : short;
  }
  closeSync(open);
  return names;
}

export const differingFacts = (expected: Facts, own: Facts) =>
  Object.keys(expected)
    .filter((fact) => expected[fact] !== own[fact])
    .map((fact) => `${fact}: ${expected[fact]} there, ${own[fact]} here`);
