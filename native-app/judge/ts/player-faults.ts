import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { PLAYER_FAULTS, type PlayerFault } from "./faults/player.ts";
import { REPOSITORY } from "./lib/repository.ts";

/** Breaks the player in a scratch copy, one fault at a time; its tests must notice. Holds nothing: take the machine's lock. */
const APP = join(REPOSITORY, "native-app");
const SOUND_LIST = "assets/sfx/library.json";
const scratch = mkdtempSync(join(tmpdir(), "judge-player-faults-"));
const copy = join(scratch, "native-app");
const only = process.argv[2] ?? "";

function copyCrates() {
  mkdirSync(copy, { recursive: true });
  for (const name of ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo", "c", "crates", "assets", "judge/media", "target/media-set"])
    if (existsSync(join(APP, name))) cpSync(join(APP, name), join(copy, name), { recursive: true });
  cpSync(join(REPOSITORY, "spec"), join(scratch, "spec"), { recursive: true });
  cpSync(join(REPOSITORY, SOUND_LIST), join(scratch, SOUND_LIST));
}

/** What failed, or that nothing did. */
function test([crate, name]: PlayerFault["caughtBy"]): string | undefined {
  const cargo = (...more: ReadonlyArray<string>) =>
    spawnSync("cargo", ["test", "--quiet", "--package", crate, "--test", "player", ...more], {
      cwd: copy,
      env: { ...process.env, CARGO_TARGET_DIR: join(copy, "target") },
      encoding: "utf8",
    });
  const built = cargo("--no-run");
  if (built.status !== 0) throw new Error(`The copy doesn't build: ${built.stderr.slice(0, 2000)}`);
  const run = cargo("--", name);
  if (!/running [1-9]/.test(run.stdout)) throw new Error(`There is no test ${name}`);
  if (run.status === 0) return undefined;
  return (
    /panicked at [^\n]*\n[^\n]*/
      .exec(run.stdout + run.stderr)?.[0]
      .replace(/\s+/g, " ")
      .slice(0, 200) ?? "it failed"
  );
}

function inject(fault: PlayerFault): string | undefined {
  const path = join(copy, "crates", fault.file);
  const source = readFileSync(path, "utf8");
  if (source.split(fault.find).length !== 2) throw new Error(`"${fault.name}": its text must be in ${fault.file} exactly once`);
  writeFileSync(
    path,
    source.replace(fault.find, () => fault.replace),
  );
  try {
    return test(fault.caughtBy);
  } finally {
    writeFileSync(path, source);
  }
}

function requireClean(when: string) {
  for (const crate of ["uncut-engine", "uncut-mac"] as const) {
    const failed = test([crate, ""]);
    if (failed) throw new Error(`A test of the player fails ${when}: ${failed}`);
  }
}

const faults = PLAYER_FAULTS.filter((fault) => fault.name.includes(only));
let missed = 0;
try {
  copyCrates();
  requireClean("before any fault");
  for (const fault of faults) {
    const failed = inject(fault);
    if (!failed) missed++;
    console.log([failed ? "caught" : "MISSED", fault.name, failed ?? ""].join("\t"));
  }
  requireClean("after the faults");
} finally {
  rmSync(scratch, { recursive: true });
}
console.log(`${faults.length - missed} caught, ${missed} missed; the clean copy passes before and after`);
process.exitCode = missed ? 1 : 0;
