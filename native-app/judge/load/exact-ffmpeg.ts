import { spawn } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { constants } from "node:os";
import { pathToFileURL } from "node:url";

/**
 * An ffmpeg that draws the TypeScript app's exports as its own preview shows them. The export takes
 * short cuts that the preview doesn't: a reveal's shape is made at a quarter of the size, a blur is
 * three passes of gblur where the browser has a Gaussian, the light of a glow bounces off the
 * picture's edges, a key sees colours beyond the screen's, a blurred cut is cut off at the box it
 * softens, a shaken picture is scaled twice, and layers are put together in 8-bit steps. ProRes adds
 * noise of its own, so the movie is kept without loss.
 */

/** gblur falls off exponentially on each side of a point, and comes close to a wide Gaussian after many passes. It takes six at once. */
const PASSES = 6;
const IN_A_ROW = 4;
const NARROWER = Math.sqrt(IN_A_ROW);

const atFullSize = (graph: string) =>
  graph.replace(
    /color=c=black:s=\d+x\d+(:r=[^;]*?)geq=lum='([^']*)',scale=(?:in_chroma_loc=left:)?w=(\d+):h=(\d+):flags=bilinear/g,
    (_, between: string, shape: string, width: string, height: string) =>
      `color=c=black:s=${width}x${height}${between}geq=lum='${shape.replace(/\(([XY])\+0\.5\)\*4/g, "($1+0.5)").replace(/\/4\+0\.5,0,1\)$/, "+0.5,0,1)")}'`,
  );

const namesOf = (name: string) => Array.from({ length: IN_A_ROW }, (_, index) => (index === 0 ? name : `${name}x${index}`));

const inARow = (name: string, across: string, down: string) =>
  namesOf(name)
    .map((own) => `gblur${own.startsWith("@") ? own : ""}=sigma=${Number(across) / NARROWER}:sigmaV=${Number(down) / NARROWER}:steps=${PASSES}`)
    .join(",");

/** Up to this sigma gblur has a sharper peak than a Gaussian however many passes it takes, and all of a Gaussian fits in a row of `convolution`. */
const SMALL = 6;
const REACH = 24;
const WHOLE = 1_000_000;
const WAYS = ["row", "column"] as const;
const PLANES = [0, 1, 2, 3];

/** The weights of a Gaussian, whose sum is `WHOLE`. A sigma of 0 leaves a picture as it is. */
function weights(sigma: number) {
  const own = Array.from({ length: 2 * REACH + 1 }, (_, at) => (sigma === 0 ? Number(at === REACH) : Math.exp(-((at - REACH) ** 2) / (2 * sigma ** 2))));
  const sum = own.reduce((all, one) => all + one, 0);
  const whole = own.map((weight) => Math.round((weight / sum) * WHOLE));
  whole[REACH]! += WHOLE - whole.reduce((all, one) => all + one, 0);
  return whole.join("|");
}

const small = (sigma: string) => (Number(sigma) <= SMALL ? Number(sigma) : 0);
const large = (sigma: string) => (Number(sigma) > SMALL ? sigma : "0");

const rowsAndColumns = (name: string, sigma: string) =>
  WAYS.map((way) => {
    const planes = PLANES.map((plane) => `${plane}m=${weights(small(sigma))}:${plane}rdiv=${1 / WHOLE}:${plane}mode=${way}`);
    return `convolution${name}${way}=${planes.join(":")}`;
  }).join(",");

const smallCommands = (at: string, name: string, sigma: string) =>
  WAYS.flatMap((way) => PLANES.map((plane) => `${at} convolution${name}${way} ${plane}m ${weights(small(sigma))}`)).join(";");

const largeCommands = (at: string, name: string, side: string, sigma: string) =>
  namesOf(name)
    .map((own) => `${at} gblur${own} ${side} ${Number(large(sigma)) / NARROWER}`)
    .join(";");

const asGaussians = (graph: string) =>
  graph
    .replace(/([\d.]+) gblur(@g\d+) (sigmaV?) ([\d.]+)/g, (_, at: string, name: string, side: string, sigma: string) =>
      side === "sigma" ? `${smallCommands(at, name, sigma)};${largeCommands(at, name, side, sigma)}` : largeCommands(at, name, side, sigma),
    )
    .replace(/gblur(@g\d+)=sigma=([\d.]+):sigmaV=([\d.]+):steps=3/g, (_, name: string, across: string, down: string) =>
      [rowsAndColumns(name, across), inARow(name, large(across), large(down))].join(","),
    )
    .replace(/gblur=sigma=([\d.]+)(?::sigmaV=([\d.]+))?:steps=3/g, (_, across: string, down = across) => inARow("", across, down));

/** The light of a glow, made in as small a picture as the preview makes it, whose edge goes on beyond it. */
const withLight = (graph: string) =>
  graph.replace(
    /(w=(\d+):h=(\d+):out_range=pc[^;]*?split=2\[(\w+)ga\]\[\4gb\];\s*\[\4gb\]lutrgb=[^[;]*?'),gblur=sigma=([\d.]+)[^[;]*/g,
    (_, light: string, width: string, height: string, _label: string, sigma: string) => {
      const smaller = Math.max(1, Math.floor(Number(sigma) / 4));
      const [w, h] = [Math.ceil(Number(width) / smaller), Math.ceil(Number(height) / smaller)];
      const own = Number(sigma) / smaller;
      const reach = Math.ceil(4 * own);
      return [
        `${light},scale=w=${w}:h=${h}:flags=area`,
        `pad=w=${w + 2 * reach}:h=${h + 2 * reach}:x=${reach}:y=${reach}`,
        `fillborders=left=${reach}:right=${reach}:top=${reach}:bottom=${reach}:mode=smear`,
        `gblur=sigma=${own}:sigmaV=${own}:steps=3`,
        `crop=w=${w}:h=${h}:x=${reach}:y=${reach}`,
        `scale=w=${width}:h=${height}:flags=bilinear`,
      ].join(",");
    },
  );

/** A picture that shakes is made larger straight from its file, and not from a copy in its own size. */
const scaledOnce = (graph: string) =>
  graph.replace(
    /w=\d+:h=\d+(:out_range=pc,format=gbrap16le(?:,hflip)?),scale=(?:in_chroma_loc=left:)?(w=\d+:h=\d+),crop=/g,
    (_, before: string, zoomed: string) => `${zoomed}${before},crop=`,
  );

/**
 * Layers are put together in 10 bits and mixed with what is below them in 12, as ffmpeg's blend
 * overflows in 16. Its overlay is wrong in 10 bits on a canvas that is see-through, so those stay as
 * they are, and `format` spoils a line of each slice when it drops the alpha of 12-bit planes.
 */
const inFineSteps = (graph: string) =>
  graph
    .replace(/(?<!\[(?:b\d+z|c\d+)\](?:\[\w+\])?)(overlay=[^;[]*?format=)yuv444(?=[:[,;])/g, "$1yuv444p10")
    .replace(/(?<!color=c=black@0[^;[]*?)format=(yuva?444p)(?=[,;[])(?!,split=3)/g, (_, eight: string) => `format=${eight}10le`)
    .replace(/format=gbrap,split=2\[(b\d+)c\]\[\1a\]/g, "format=gbrap12le,split=2[$1c][$1a]")
    .replace(/\[(b\d+)c\]format=gbrp\[\1s\]/g, "[$1c]mergeplanes=0x000102:gbrp12le[$1s]")
    .replace(/\[(b\d+)a\]alphaextract\[\1m\]/g, "[$1a]mergeplanes=0x030303:gbrp12le[$1m]")
    .replace(/format=gbrp,split=2\[(b\d+)b\]\[\1d\]/g, "format=gbrp12le,split=2[$1b][$1d]")
    .replace(/\[(b\d+)x\]\[\1m\]alphamerge\[\1y\];\s*\[\1d\]\[\1y\]overlay=eof_action=pass:format=gbrp:repeatlast=0/g, "[$1d][$1x][$1m]maskedmerge");

/** A key reads colours that exist, as in the preview: at an edge the scaler makes some that are greener than green. */
const withRealColours = (graph: string) =>
  graph.replace(/(scale=[^,;]*?):out_color_matrix=bt709:out_range=tv,format=yuva444p,split=3\[/g, (_, scaled: string) =>
    `${scaled}:out_range=pc,format=gbrap16le,scale=out_color_matrix=bt709:out_range=tv:sws_dither=none,format=yuva444p,split=3[`,
  );

/** The edits of `ffmpeg-shim.ts`, for a graph that comes as an argument. The quick way to 8-bit RGB is up to two steps off. */
const withPlaces = (graph: string) =>
  graph
    .replace(/scale=/g, "scale=in_chroma_loc=left:")
    .replace(/scale=[^,]*intent=perceptual/g, (toned) => `scale=in_chroma_loc=left,format=yuv444p10le,${toned}`)
    .replaceAll(":out_range=pc,format=rgba", ":out_range=pc:flags=bicubic+accurate_rnd+full_chroma_int,format=rgba");

/** A blurred box keeps its soft edges: it isn't cut back, and laid down that much further out. */
function withSoftEdges(graph: string) {
  let changed = graph;
  for (const [cut, margin, label] of graph.matchAll(/,crop=w=iw-\d+:h=ih-\d+:x=(\d+):y=\1(\[l\d+\])/g)) {
    const laid = new RegExp(`(\\${label!.slice(0, -1)}\\]overlay=[^;[]*?)x=('[^']*'|[^:;[]*):y=('[^']*'|[^:;[]*)`);
    if (!laid.test(changed)) continue;
    const further = (place: string) => `'(${place.replaceAll("'", "")})-${margin}'`;
    changed = changed.replace(cut!, label!).replace(laid, (_, start: string, x: string, y: string) => `${start}x=${further(x)}:y=${further(y)}`);
  }
  return changed;
}

export const exactGraph = (graph: string) => [atFullSize, withRealColours, withLight, scaledOnce, asGaussians, withSoftEdges, inFineSteps].reduce((edited, edit) => edit(edited), graph);

function withoutLoss(given: ReadonlyArray<string>) {
  const codec = given.indexOf("prores_ks");
  return codec < 0 ? given : [...given.slice(0, codec), "ffv1", ...given.slice(codec + 1).filter((argument, index, rest) => !isOfProRes(argument, rest[index - 1]))];
}
const PRORES_ONLY = ["-profile:v", "-vendor"];
const isOfProRes = (argument: string, before: string | undefined) => PRORES_ONLY.includes(argument) || PRORES_ONLY.includes(before ?? "");

function withExactGraph(given: ReadonlyArray<string>) {
  const file = given[given.indexOf("-/filter_complex") + 1]!;
  if (given.includes("-/filter_complex")) writeFileSync(file, exactGraph(readFileSync(file, "utf8")));
  return given.map((argument, index) => (given[index - 1] === "-filter_complex" ? exactGraph(withPlaces(argument)) : argument));
}

function run(ffmpeg: string, given: ReadonlyArray<string>) {
  const child = spawn(ffmpeg, withExactGraph(withoutLoss(given)), { stdio: "inherit" });
  for (const signal of ["SIGTERM", "SIGINT"] as const) process.on(signal, () => child.kill(signal));
  child.on("exit", (code, signal) => process.exit(code ?? 128 + (signal ? constants.signals[signal] : 0)));
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) run(process.argv[2]!, process.argv.slice(3));
