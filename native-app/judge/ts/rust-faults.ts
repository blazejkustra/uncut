import { spawnSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
import type { RustFault } from "./faults/fault.ts";
import { RUST_FAULTS } from "./faults/rust.ts";
import { FAMILIES, type Family } from "./lib/cases.ts";
import { REPOSITORY } from "./lib/core.ts";

const USAGE = `node rust-faults.ts
Breaks a scratch copy of the Rust crates, one fault at a time, and shows whether the judge catches it:
first with the committed cases and the regressions, then with random ones, but for the families the
TypeScript app no longer measures (COMMITTED_ONLY). Every fault is a build.
  --seeds <n>   random seeds per family (default 1000)
  --family <f>  only the faults of one family
  --only <text> only the faults whose name contains the text`;

const { values } = parseArgs({
  options: {
    seeds: { type: "string", default: "1000" },
    family: { type: "string" },
    only: { type: "string" },
    help: { type: "boolean", default: false },
  },
});
if (values.help) {
  console.log(USAGE);
  process.exit(0);
}

/**
 * What these answer was changed in the native app on purpose: sound goes along with the time of its
 * picture, words and captions follow the sound, and timeline files carry more. Their committed cases
 * say what is meant; a random one would only ask the TypeScript app about its old ways.
 */
const COMMITTED_ONLY: ReadonlySet<Family> = new Set(["audio", "plan", "speed", "transcript", "captions", "interchange"]);

const APP = join(REPOSITORY, "native-app");
const JUDGE = join(APP, "judge");
const SOUND_LIST = "assets/sfx/library.json";
const MAX_OUTPUT = 1 << 28;
const scratch = mkdtempSync(join(tmpdir(), "judge-rust-faults-"));
const copy = join(scratch, "repository");
const target = join(scratch, "target");

function copyCrates() {
  mkdirSync(join(copy, "native-app"), { recursive: true });
  for (const name of ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo", "c", "crates", "assets"])
    cpSync(join(APP, name), join(copy, "native-app", name), { recursive: true });
  cpSync(join(REPOSITORY, "spec"), join(copy, "spec"), { recursive: true });
  cpSync(join(REPOSITORY, SOUND_LIST), join(copy, SOUND_LIST));
}

function build() {
  const run = spawnSync("cargo", ["build", "--quiet", "--package", "judge"], {
    cwd: join(copy, "native-app"),
    env: { ...process.env, CARGO_TARGET_DIR: target },
    encoding: "utf8",
    maxBuffer: MAX_OUTPUT,
  });
  if (run.status !== 0) throw new Error(`The copy doesn't build: ${run.stderr.slice(0, 2000)}`);
}

function judge(args: ReadonlyArray<string>) {
  const run = spawnSync(join(target, "debug/judge"), ["--judge", JUDGE, "--modules", join(copy, "spec/modules/builtin"), ...args], {
    encoding: "utf8",
    maxBuffer: MAX_OUTPUT,
  });
  return { ok: run.status === 0, output: `${run.stdout}${run.stderr}` };
}

const isChosen = (fault: RustFault) => (!values.family || fault.family === values.family) && (!values.only || fault.name.includes(values.only));
const chosen = RUST_FAULTS.filter(isChosen);
const families = FAMILIES.filter((family) => chosen.some((fault) => fault.family === family));
const casesOf = new Map<Family, ReadonlyArray<string>>();

function writeRandomCases(family: Family): string {
  const file = join(scratch, `${family}.jsonl`);
  const made = judge(["generate", "--family", family, "--seeds", values.seeds, "--seed", "100001", "--out", file]);
  if (!made.ok) throw new Error(made.output);
  return file;
}

function casesFor(family: Family): ReadonlyArray<string> {
  const committed = [join(JUDGE, "cases", family), join(JUDGE, "cases/regressions")];
  return COMMITTED_ONLY.has(family) ? committed : [...committed, writeRandomCases(family)];
}

function firstDifference(family: Family): string | undefined {
  for (const cases of casesOf.get(family)!) {
    const { ok, output } = judge(["check", "--stop-after", "1", cases]);
    const found = /^DIFFERS (.*)$/m.exec(output)?.[1];
    if (found) return found.slice(0, 170);
    if (!ok) throw new Error(output.slice(0, 500));
  }
  return undefined;
}

function inject(fault: RustFault): string | undefined {
  const path = join(copy, "native-app/crates", fault.file);
  const source = readFileSync(path, "utf8");
  if (source.split(fault.find).length !== 2) throw new Error(`"${fault.name}": its text must be in ${fault.file} exactly once`);
  writeFileSync(
    path,
    source.replace(fault.find, () => fault.replace),
  );
  try {
    build();
    return firstDifference(fault.family);
  } finally {
    writeFileSync(path, source);
  }
}

function requireClean(when: string) {
  build();
  for (const family of families) {
    const found = firstDifference(family);
    if (found) throw new Error(`The crates differ ${when}: ${found}`);
  }
}

let missed = 0;
try {
  copyCrates();
  build();
  for (const family of families) casesOf.set(family, casesFor(family));
  requireClean("before any fault");
  for (const fault of chosen) {
    const found = inject(fault);
    if (!found) missed++;
    console.log([found ? "caught" : "MISSED", fault.family, fault.name, found ?? ""].join("\t"));
  }
  requireClean("after the faults");
} finally {
  rmSync(scratch, { recursive: true });
}
console.log(`${chosen.length - missed} caught, ${missed} missed; the clean copy agrees before and after`);
process.exitCode = missed ? 1 : 0;
