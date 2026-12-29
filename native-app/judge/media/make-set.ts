import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";

const { values } = parseArgs({ options: { out: { type: "string", default: resolve(import.meta.dirname, "../../target/media-set") } } });
const out = resolve(values.out);
const stamp = createHash("sha256")
  .update(readFileSync(import.meta.filename))
  .digest("hex");
const stampFile = join(out, "stamp");
if (existsSync(stampFile) && readFileSync(stampFile, "utf8") === stamp) {
  console.log(out);
  process.exit(0);
}

const folder = `${out}.part-${process.pid}`;
rmSync(folder, { recursive: true, force: true });
mkdirSync(folder, { recursive: true });
process.on("exit", () => rmSync(folder, { recursive: true, force: true }));
const at = (name: string) => join(folder, name);

function run(program: string, args: ReadonlyArray<string>) {
  const { status, stderr, error } = spawnSync(program, args, { cwd: folder, encoding: "utf8" });
  if (status !== 0) throw new Error(`${program} ${args.join(" ")}\n${error?.message ?? stderr}`);
}
const ffmpeg = (...args: ReadonlyArray<string>) => run("ffmpeg", ["-v", "error", "-nostdin", "-y", "-filter_threads", "2", "-threads", "2", ...args]);

const WIDTH = 640;
const HEIGHT = 360;
const FRAMES = 240;
const BITS = 16;
const CELL = WIDTH / BITS;

/** Every frame carries its number as 16 black or white cells along its top edge, lowest bit first. */
function makeMaster() {
  const bit = `mod(floor(N/pow(2,floor(X/${CELL}))),2)`;
  const luma = `if(lt(Y,${CELL}),16+219*${bit},lum(X,Y))`;
  const chroma = (plane: string) => `if(lt(Y,${CELL / 2}),128,${plane}(X,Y))`;
  const picture = `testsrc2=size=${WIDTH}x${HEIGHT}:rate=30,format=yuv420p,geq=lum='${luma}':cb='${chroma("cb")}':cr='${chroma("cr")}'`;
  ffmpeg("-f", "lavfi", "-i", picture, "-frames:v", String(FRAMES), "-c:v", "ffv1", at("master.mkv"));
}

const picture = (rate = "30") => ["-r", rate, "-i", at("master.mkv")];
const sound = (channels: string, seconds = 8) => {
  const tone = (hz: number) => `0.4*sin(2*PI*${hz}*t)*lt(mod(t,1),0.6)`;
  const tones = { mono: [440], stereo: [440, 660], "5.1": [440, 660, 330, 55, 880, 990] }[channels]!;
  return ["-f", "lavfi", "-i", `aevalsrc='${tones.map(tone).join("|")}':c=${channels}:s=48000:d=${seconds}`];
};

const AVC = ["-c:v", "libx264", "-preset", "veryfast", "-crf", "16", "-pix_fmt", "yuv420p"];
const HEVC = (x265 = "") => ["-c:v", "libx265", "-preset", "veryfast", "-crf", "16", "-x265-params", `log-level=error:pools=2${x265}`, "-tag:v", "hvc1"];
const AAC = ["-c:a", "aac", "-b:a", "128k", "-shortest"];
const BT709 = "setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv";
const bt2020 = (transfer: string) => `setparams=color_primaries=bt2020:color_trc=${transfer}:colorspace=bt2020nc:range=tv`;
const CREATED = ["-metadata", "creation_time=2026-10-10T11:22:28Z"];

function makeVideos() {
  ffmpeg(...picture(), ...sound("stereo"), "-vf", BT709, ...AVC, "-bf", "3", "-g", "45", ...CREATED, ...AAC, at("h264-bframes.mp4"));
  ffmpeg(...picture(), ...AVC, "-bf", "3", "-g", "48", "-x264-params", "open-gop=1", at("h264-open-gop.mp4"));
  ffmpeg(...picture(), ...AVC, "-bf", "0", "-g", "240", "-sc_threshold", "0", at("h264-one-gop.mp4"));
  ffmpeg(...picture("25"), ...sound("mono"), ...AVC, "-g", "25", ...AAC, "-movflags", "+faststart", at("h264-mono.mov"));
  ffmpeg(...picture(), ...sound("5.1"), ...AVC, "-g", "30", ...AAC, "-b:a", "384k", at("h264-surround.mp4"));
  ffmpeg(...picture(), "-vf", "scale=out_range=pc,format=yuvj420p", "-c:v", "libx264", "-crf", "16", "-color_range", "pc", at("h264-full-range.mp4"));
  ffmpeg(...picture(), "-vf", BT709, ...HEVC(":keyint=60:open-gop=1"), "-pix_fmt", "yuv420p", at("hevc-8bit.mp4"));
  ffmpeg(...picture(), ...sound("stereo"), "-vf", BT709, ...HEVC(":keyint=60"), "-pix_fmt", "yuv420p10le", ...AAC, at("hevc-10bit.mov"));
  ffmpeg(...picture(), ...HEVC(":keyint=30"), "-pix_fmt", "yuv420p", "-tag:v", "hev1", at("hevc-hev1.mp4"));
  ffmpeg(...picture(), ...HEVC(":keyint=240:temporal-layers=4:b-adapt=0:bframes=7"), "-pix_fmt", "yuv420p", at("hevc-layers.mp4"));
  ffmpeg(...picture(), "-vf", bt2020("arib-std-b67"), ...HEVC(":keyint=60"), "-pix_fmt", "yuv420p10le", at("hlg.mp4"));
  ffmpeg(...picture(), "-vf", bt2020("smpte2084"), ...HEVC(":keyint=60"), "-pix_fmt", "yuv420p10le", at("pq.mp4"));
  for (const [name, rate] of [
    ["23.976", "24000/1001"],
    ["29.97", "30000/1001"],
    ["59.94", "60000/1001"],
  ])
    ffmpeg(...picture(rate), ...AVC, "-g", "48", at(`h264-${name}.mp4`));
  const uneven = "select='lt(n,60)+gte(n,60)*lt(n,150)*not(mod(n,3))+gte(n,150)*not(mod(n,7))'";
  ffmpeg(...picture("60"), "-vf", uneven, "-fps_mode", "vfr", ...AVC, "-g", "30", at("vfr.mp4"));
  ffmpeg(...picture(), "-vf", BT709, "-c:v", "prores_ks", "-profile:v", "hq", "-pix_fmt", "yuv422p10le", "-frames:v", "60", at("prores-hq.mov"));
  const faded = "format=yuva444p10le,geq=lum='lum(X,Y)':cb='cb(X,Y)':cr='cr(X,Y)':a='1023*X/W'";
  ffmpeg(...picture(), "-vf", `${faded},${BT709}`, "-c:v", "prores_ks", "-profile:v", "4444", "-frames:v", "30", at("prores-4444.mov"));
  ffmpeg(...picture(), "-c:v", "libsvtav1", "-preset", "10", "-crf", "20", "-g", "60", "-pix_fmt", "yuv420p", "-svtav1-params", "lp=2", at("av1.mp4"));
  ffmpeg(
    ...picture(),
    ...sound("stereo"),
    "-c:v",
    "libvpx-vp9",
    "-deadline",
    "realtime",
    "-cpu-used",
    "8",
    "-b:v",
    "3M",
    "-c:a",
    "libopus",
    "-shortest",
    at("vp9.webm"),
  );
}

function makeVariants() {
  const copy = (input: string, output: string, before: ReadonlyArray<string>, after: ReadonlyArray<string> = []) =>
    ffmpeg(...before, "-i", at(input), "-c", "copy", ...after, at(output));
  copy("h264-bframes.mp4", "rotated-90.mp4", ["-display_rotation", "-90"]);
  copy("h264-bframes.mp4", "rotated-180.mp4", ["-display_rotation", "180"]);
  copy("hevc-10bit.mov", "rotated-270.mov", ["-display_rotation", "90"]);
  copy("h264-bframes.mp4", "mirrored.mp4", ["-display_hflip"]);
  copy("h264-bframes.mp4", "trimmed.mp4", ["-ss", "2.4"]);
  copy("h264-bframes.mp4", "fragmented.mp4", [], ["-movflags", "frag_keyframe+empty_moov"]);
  copy("h264-bframes.mp4", "container.mkv", []);
  copy("h264-bframes.mp4", "transport.ts", []);
  ffmpeg("-i", at("h264-bframes.mp4"), "-itsoffset", "0.5", "-i", at("h264-bframes.mp4"), "-map", "1:v", "-map", "0:a", "-c", "copy", at("late-picture.mp4"));
  ffmpeg(
    "-i",
    at("h264-bframes.mp4"),
    "-itsoffset",
    "0.5",
    "-i",
    at("h264-bframes.mp4"),
    "-map",
    "0:v",
    "-map",
    "1:a",
    "-c",
    "copy",
    "-movie_timescale",
    "48000",
    at("late-sound.mp4"),
  );
}

function makeSounds() {
  ffmpeg(...sound("stereo", 3), "-c:a", "aac", at("stereo.m4a"));
  ffmpeg(...sound("mono", 3), "-c:a", "libmp3lame", at("mono.mp3"));
  ffmpeg(...sound("stereo", 3), "-c:a", "pcm_s16le", at("stereo.wav"));
  ffmpeg(...sound("5.1", 3), "-c:a", "flac", at("surround.flac"));
  ffmpeg(...sound("stereo", 3), "-c:a", "libopus", at("stereo.opus"));
  ffmpeg(...sound("stereo", 3), "-c:a", "aac", at("sound-only.mov"));
}

function makeImages() {
  const still = (size: string) => ["-f", "lavfi", "-i", `testsrc=size=${size}`, "-frames:v", "1"];
  ffmpeg(...still("640x360"), at("still.png"));
  ffmpeg("-f", "lavfi", "-i", "testsrc=size=200x100,format=rgba,colorchannelmixer=aa=0.5", "-frames:v", "1", at("clear.png"));
  ffmpeg(...still("800x600"), at("still.jpg"));
  ffmpeg(...still("320x240"), at("still.bmp"));
  ffmpeg(...still("320x240"), at("still.tiff"));
  ffmpeg("-f", "lavfi", "-i", "testsrc=size=160x120:rate=10", "-t", "1", at("moving.gif"));
  copyFileSync(at("still.png"), at("shot%d.png"));
  writeFileSync(at("turned.jpg"), withOrientation(readFileSync(at("still.jpg")), 6));
  writeFileSync(at("drawing.svg"), '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 40.6" width="60"><rect width="10" height="10"/></svg>');
  if (process.platform === "darwin") run("sips", ["-s", "format", "heic", at("still.jpg"), "--out", at("still.heic")]);
}

function withOrientation(jpeg: Buffer, orientation: number): Buffer {
  const exif = Buffer.from("457869660000" + "4d4d002a00000008" + "0001" + "0112000300000001" + "00000000" + "00000000", "hex");
  exif.writeUInt16BE(orientation, 24);
  const head = Buffer.from([0xff, 0xd8, 0xff, 0xe1, 0, 0]);
  head.writeUInt16BE(exif.length + 2, 4);
  return Buffer.concat([head, exif, jpeg.subarray(2)]);
}

function makeBroken() {
  const whole = readFileSync(at("h264-bframes.mp4"));
  ffmpeg("-i", at("h264-bframes.mp4"), "-c", "copy", "-movflags", "+faststart", at("whole.mp4"));
  const early = readFileSync(at("whole.mp4"));
  rmSync(at("whole.mp4"));
  writeFileSync(at("truncated.mp4"), early.subarray(0, Math.floor(early.length * 0.6)));
  writeFileSync(at("no-header.mp4"), whole.subarray(0, Math.floor(whole.length * 0.6)));
  writeFileSync(at("corrupted.mp4"), scrambled(whole, whole.indexOf("mdat") + 60_000, 90_000));
  writeFileSync(at("corrupted-header.mp4"), scrambled(whole, whole.lastIndexOf("stbl") + 40, 4_000));
  writeFileSync(at("empty.mp4"), "");
  writeFileSync(at("text.mp4"), "This is a letter and holds no picture.\n");
  writeFileSync(at("playlist.mp4"), "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nhttp://127.0.0.1:9/clip.ts\n#EXT-X-ENDLIST\n");
}

function scrambled(bytes: Buffer, from: number, length: number): Buffer {
  const copy = Buffer.from(bytes);
  let state = 0x9e3779b9;
  for (let index = from; index < Math.min(from + length, copy.length); index += 7) {
    state = Math.imul(state ^ (state >>> 15), 0x2c1b3c6d) >>> 0;
    copy[index] = state & 0xff;
  }
  return copy;
}

makeMaster();
makeVideos();
makeVariants();
makeSounds();
makeImages();
makeBroken();
writeFileSync(at("stamp"), stamp);
rmSync(out, { recursive: true, force: true });
renameSync(folder, out);
console.log(`${out} (${Math.round(statSync(join(out, "master.mkv")).size / 1e6)} MB master)`);
