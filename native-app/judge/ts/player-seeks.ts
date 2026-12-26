import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { REPOSITORY, type Item, loadCore, type Project } from "./lib/core.ts";
import { Random } from "./lib/random.ts";

/**
 * node player-seeks.ts: writes crates/uncut-mac/tests/seeks.json, 500 seeks in films of the media
 * set with the moment of the file that the TypeScript core shows at each.
 */
const OUT = join(REPOSITORY, "native-app/crates/uncut-mac/tests/seeks.json");
const SEEKS = 500;
const RATES = [30, 24000 / 1001, 30000 / 1001, 25];
const VIDEOS = ["h264-23.976.mp4", "h264-29.97.mp4", "h264-59.94.mp4", "vfr.mp4", "h264-bframes.mp4", "h264-open-gop.mp4", "hevc-10bit.mov"];

const RAMP = [
  { frame: 0, speed: 0.4 },
  { frame: 30, speed: 2.5, ease: "inOut" },
  { frame: 70, speed: 0.7, ease: "out" },
];
const PACES = [{}, { speed: 1.5 }, { speed: 0.37 }, { speedKeys: RAMP }];

function filmOf(fps: number): Project {
  const media = VIDEOS.map((id) => ({ id, kind: "video", name: id, path: id, probe: { frames: Math.floor(8 * fps), width: 640, height: 360 } }));
  const items = VIDEOS.flatMap((id, k) =>
    PACES.map((pace, j) => ({ id: `clip-${k}-${j}`, type: "clip", media: id, in: 7 * j + k, duration: 90, ...pace }) as Item),
  );
  const tracks = [{ id: "main", kind: "video", role: "main", name: "Main", items }];
  return { format: "uncut/0", name: `Seeks at ${fps.toFixed(3)}`, canvas: { width: 640, height: 360, fps }, media, tracks } as unknown as Project;
}

const { timeline } = await loadCore();
const rng = new Random(20);
const films = RATES.map(filmOf);
const seeks = Array.from({ length: SEEKS }, (_, index) => {
  const film = Math.floor((index * films.length) / SEEKS);
  const project = films[film]!;
  const { starts, duration } = timeline.layout(project);
  const frame = rng.int(0, duration - 1);
  const [visual] = timeline.visualsAt(project, starts, frame);
  return { film, frame, media: visual!.item.media, seconds: visual!.source };
});
writeFileSync(OUT, `${JSON.stringify({ films, seeks })}\n`);
console.log(`${seeks.length} seeks in ${films.length} films`);
