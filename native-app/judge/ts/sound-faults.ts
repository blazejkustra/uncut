import { spawnSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { SOUND_FAULTS, type SoundFault } from "./faults/sound.ts";
import { REPOSITORY } from "./lib/repository.ts";

const APP = join(REPOSITORY, "native-app");
const SOUND_LIST = "assets/sfx/library.json";
const scratch = mkdtempSync(join(tmpdir(), "judge-sound-faults-"));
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
  const env = { ...process.env, CARGO_TARGET_DIR: target };
  const run = spawnSync("cargo", ["build", "--quiet", "--package", "judge-sounds"], { cwd: join(copy, "native-app"), env, encoding: "utf8" });
  if (run.status !== 0) throw new Error(`The copy doesn't build: ${run.stderr.slice(0, 2000)}`);
}

/** The first case that is off, or that all of them pass. */
function judge(only: string): string | undefined {
  const run = spawnSync(join(target, "debug/judge-sounds"), ["--judge", join(APP, "judge"), "--only", only], { encoding: "utf8" });
  const failed = /^.*FAIL.*$/m.exec(run.stdout)?.[0];
  if (!failed && run.status !== 0) throw new Error(run.stderr);
  return failed?.replace(/\s+/g, " ");
}

function inject(fault: SoundFault): string | undefined {
  const path = join(copy, "native-app/crates/uncut-audio/src", fault.file);
  const source = readFileSync(path, "utf8");
  if (source.split(fault.find).length !== 2) throw new Error(`"${fault.name}": its text must be in ${fault.file} exactly once`);
  writeFileSync(
    path,
    source.replace(fault.find, () => fault.replace),
  );
  try {
    build();
    return judge(fault.caughtBy);
  } finally {
    writeFileSync(path, source);
  }
}

function requireClean(when: string) {
  build();
  const failed = judge("");
  if (failed) throw new Error(`A mix is off ${when}: ${failed}`);
}

let missed = 0;
try {
  copyCrates();
  requireClean("before any fault");
  for (const fault of SOUND_FAULTS) {
    const failed = inject(fault);
    if (!failed) missed++;
    console.log([failed ? "caught" : "MISSED", fault.name, failed ?? ""].join("\t"));
  }
  requireClean("after the faults");
} finally {
  rmSync(scratch, { recursive: true });
}
console.log(`${SOUND_FAULTS.length - missed} caught, ${missed} missed; the clean copy passes before and after`);
process.exitCode = missed ? 1 : 0;
