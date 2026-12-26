// Writes stickers.json and brands.json from the TypeScript app's sets. Run it with
// `node native-app/crates/uncut-components/assets/make.ts` when those change.
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { BRAND_ICONS } from "../../../../packages/core/src/visual/brandIcons.ts";

const HERE = import.meta.dirname;
const VISUAL = join(HERE, "../../../../packages/core/src/visual");

interface Art {
  readonly id: string;
  readonly name: string;
  readonly keywords: string;
  readonly group: string;
  readonly color?: string;
  readonly text?: { readonly value: string; readonly size: number; readonly max: number };
  readonly enter?: string;
  readonly body?: string;
  readonly size?: readonly [number, number];
}

type Emoji = readonly [string, string, string];

const folder = mkdtempSync(join(tmpdir(), "stickers-"));
const opened = join(folder, "stickers.ts");
const source = readFileSync(`${VISUAL}/stickers.ts`, "utf8").replace("./render.ts", `${VISUAL}/render.ts`);
writeFileSync(opened, `${source}\nexport { ART, EMOJI };`);
const { ART, EMOJI } = (await import(opened)) as { ART: ReadonlyArray<Art>; EMOJI: ReadonlyArray<Emoji> };
rmSync(folder, { recursive: true });

/** The words of a drawing apart from it, so that they are set like any other text. */
function withWordsApart(art: Art) {
  const tag = art.body?.match(/<text x="(\d+)" y="(\d+)" [^>]*fill="(#\w+)"[^>]*>{{t}}<\/text>/);
  if (!art.body || !art.text || !tag) return art;
  const [words, x, y, fill] = tag;
  const turn = Number(art.body.match(/<g transform="rotate\((-?\d+) 100 100\)"/)?.[1] ?? 0);
  return { ...art, text: { ...art.text, x: Number(x), y: Number(y), fill, turn }, body: art.body.replace(words, "") };
}

const save = (name: string, value: unknown) => writeFileSync(`${HERE}/${name}.json`, `${JSON.stringify(value, null, 1)}\n`);
save("stickers", { art: ART.map(withWordsApart), emoji: EMOJI });
save("brands", BRAND_ICONS);
