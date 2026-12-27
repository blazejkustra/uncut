import { mkdirSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { EFFECT_FILMS, OPEN, type EffectFilm } from "./effect-cases.ts";
import { startExactServer } from "./ffmpeg-shim.ts";
import { exportProject, writeCase } from "./frame-exports.ts";
import { ffmpeg } from "./media.ts";
import { OUTPUT } from "./paths.ts";
import { makeReferenceMedia } from "./reference-media.ts";
import { connect } from "./reference-server.ts";

/** Pictures of transitions, effects and moves by the TypeScript app without the short cuts of its export, and the lines of judge/effects.tsv for them. */

const TO = join(OUTPUT, "effects");
const TO_RGB = "scale=in_color_matrix=bt709:in_range=tv:out_range=pc:flags=accurate_rnd+full_chroma_int,format=rgb24";

/** All pictures of a movie in one go, since it is read from its start either way. */
function savePictures(movie: string, { shots }: EffectFilm, scratch: string) {
  const inOrder = [...shots].sort((one, other) => one.frame - other.frame);
  const wanted = inOrder.map((shot) => `eq(n\\,${shot.frame})`).join("+");
  ffmpeg(["-i", movie, "-vf", `select=${wanted},${TO_RGB}`, "-fps_mode", "passthrough", join(scratch, "%d.png")]);
  return inOrder.map((shot, index) => ({ shot, file: join(scratch, `${index + 1}.png`) }));
}

const [only = ""] = process.argv.slice(2);
const films = EFFECT_FILMS.filter((film) => film.name.includes(only));
const media = makeReferenceMedia(join(OUTPUT, "media"));
const folder = realpathSync(mkdtempSync(join(tmpdir(), "uncut-effects-")));
const server = await startExactServer(folder);
const client = await connect(server.ready.port, server.ready.token);
try {
  mkdirSync(TO, { recursive: true });
  for (const film of films) {
    const movie = join(folder, "film.mov");
    const started = performance.now();
    const warnings = await exportProject(client, writeCase(TO, { ...film, frame: 0 }, media), {
      output: movie,
      quality: "high",
      loudness: "off",
      overwrite: true,
      video: { codec: "prores4444", ...(film.shortSide ? { shortSide: film.shortSide } : {}) },
    });
    const seconds = ((performance.now() - started) / 1000).toFixed(0);
    console.error([`${film.name}: ${seconds} s`, ...warnings].join("\n  "));
    const scratch = mkdtempSync(join(folder, "pictures-"));
    for (const { shot, file } of savePictures(movie, film, scratch)) {
      ffmpeg(["-i", file, join(TO, `${shot.name}.png`)]);
      const why = OPEN[shot.name];
      console.log([shot.name, shot.frame, shot.rule, film.name, ...(why ? [why] : [])].join("\t"));
    }
    rmSync(movie);
  }
} finally {
  client.close();
  await server.stop();
  rmSync(folder, { recursive: true, force: true });
}
