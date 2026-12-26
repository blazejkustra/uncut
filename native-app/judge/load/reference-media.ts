import { mkdirSync } from "node:fs";
import { join } from "node:path";

import type { Media } from "../../../packages/core/src/timeline/types.ts";
import { ffmpeg, makeOnce } from "./media.ts";

const SECONDS = 10;
const TO_BT709 = "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p";
const BT709 = ["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"];
const HLG = ["-colorspace", "bt2020nc", "-color_primaries", "bt2020", "-color_trc", "arib-std-b67"];
const HUES =
  "color=c=black:s=1280x720:r=30,format=rgb24,geq=r='255*clip(abs(6*X/W-3)-1,0,1)*(0.2+0.8*Y/H)':g='255*clip(2-abs(6*X/W-2),0,1)*(0.2+0.8*Y/H)':b='255*clip(2-abs(6*X/W-4),0,1)*(0.2+0.8*Y/H)'";
const PATCHES =
  "drawbox=x=80:y=80:w=160:h=120:color=0xE0AC8A:t=fill,drawbox=x=280:y=80:w=160:h=120:color=white:t=fill,drawbox=x=480:y=80:w=160:h=120:color=0x111111:t=fill,drawbox=x=840:y=80:w=120:h=360:color=0x2a9d8f:t=fill";
const GREEN_SCREEN =
  "color=c=0x00ff00:s=1280x720:r=30,drawbox=x=440:y=160:w=400:h=480:color=0xc04040:t=fill,drawbox=x=540:y=220:w=200:h=120:color=white:t=fill";

const picture =
  (file: string, source: string, extra: ReadonlyArray<string> = []) =>
  (folder: string) =>
    makeOnce(join(folder, file), (out) =>
      ffmpeg([
        "-f",
        "lavfi",
        "-i",
        source,
        "-t",
        String(SECONDS),
        "-vf",
        TO_BT709,
        ...BT709,
        "-c:v",
        "libx264",
        "-crf",
        "10",
        "-g",
        "60",
        "-threads",
        "2",
        ...extra,
        out,
      ]),
    );
const sound = (file: string, expression: string) => (folder: string) =>
  makeOnce(join(folder, file), (out) => ffmpeg(["-f", "lavfi", "-i", `aevalsrc=exprs='${expression}':s=48000:d=${SECONDS}`, "-c:a", "pcm_s16le", out]));

const MAKERS = {
  pattern: picture("pattern.mp4", "testsrc2=size=1920x1080:rate=30"),
  colours: picture("colours.mp4", `${HUES},${PATCHES}`),
  square: picture("square.mp4", "testsrc=size=720x720:rate=30"),
  portrait: picture("portrait.mp4", "testsrc2=size=540x960:rate=30"),
  green: picture("green.mp4", GREEN_SCREEN),
  hlg: (folder: string) =>
    makeOnce(join(folder, "hlg.mp4"), (out) =>
      ffmpeg([
        ...["-f", "lavfi", "-i", "testsrc2=size=1920x1080:rate=30", "-t", "4", "-vf", "scale=out_color_matrix=bt2020:out_range=tv,format=yuv420p10le", ...HLG],
        ...["-c:v", "libx265", "-tag:v", "hvc1", "-crf", "12", "-x265-params", "pools=2:frame-threads=1:log-level=error", out],
      ]),
    ),
  still: (folder: string) => makeOnce(join(folder, "still.png"), (out) => ffmpeg(["-f", "lavfi", "-i", "testsrc=size=800x600", "-frames:v", "1", out])),
  music: sound("music.wav", "0.22*sin(2*PI*220*t)+0.12*sin(2*PI*330*t)|0.22*sin(2*PI*220*t)+0.12*sin(2*PI*440*t)"),
  speech: sound("speech.wav", "0.35*sin(2*PI*180*t)*between(mod(t\\,3)\\,0.5\\,1.9)*(0.7+0.3*sin(2*PI*4*t))"),
  sweep: sound("sweep.wav", "0.3*sin(2*PI*(60*t+440*t*t))"),
  loud: sound("loud.wav", "0.95*sin(2*PI*100*t)+0.3*sin(2*PI*1500*t)*between(mod(t\\,1)\\,0\\,0.1)"),
};
export type MediaId = keyof typeof MAKERS;

const probe = (width: number, height: number, frames = SECONDS * 30) => ({ width, height, frames, fps: 30, hasAudio: false });
const PROBES: Record<MediaId, { kind: Media["kind"]; probe: NonNullable<Media["probe"]> }> = {
  pattern: { kind: "video", probe: probe(1920, 1080) },
  colours: { kind: "video", probe: probe(1280, 720) },
  square: { kind: "video", probe: probe(720, 720) },
  portrait: { kind: "video", probe: probe(540, 960) },
  green: { kind: "video", probe: probe(1280, 720) },
  hlg: {
    kind: "video",
    probe: { ...probe(1920, 1080, 120), colour: { transfer: "arib-std-b67", primaries: "bt2020", matrix: "bt2020nc", bitDepth: 10 } },
  },
  still: { kind: "image", probe: { width: 800, height: 600 } },
  music: { kind: "audio", probe: { frames: SECONDS * 30, hasAudio: true } },
  speech: { kind: "audio", probe: { frames: SECONDS * 30, hasAudio: true } },
  sweep: { kind: "audio", probe: { frames: SECONDS * 30, hasAudio: true } },
  loud: { kind: "audio", probe: { frames: SECONDS * 30, hasAudio: true } },
};

export function makeReferenceMedia(folder: string): Record<MediaId, Media> {
  mkdirSync(folder, { recursive: true });
  const entries = (Object.keys(MAKERS) as Array<MediaId>).map((id) => {
    const path = MAKERS[id](folder);
    return [id, { id, name: path.slice(path.lastIndexOf("/") + 1), path, ...PROBES[id] }] as const;
  });
  return Object.fromEntries(entries) as unknown as Record<MediaId, Media>;
}
