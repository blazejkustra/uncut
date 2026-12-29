import { spawnSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { PICTURE_FAULTS, type PictureFault } from "./faults/pictures.ts";
import { REPOSITORY } from "./lib/repository.ts";

/** Breaks a scratch copy of the Rust crates, one fault at a time, and shows whether the picture judge catches it. With a pattern: only faults whose name or file it matches. */

const only = new RegExp(process.argv[2] ?? "");
const faults = PICTURE_FAULTS.filter((fault) => only.test(`${fault.name} ${fault.file}`));
const APP = join(REPOSITORY, "native-app");
const scratch = mkdtempSync(join(tmpdir(), "judge-picture-faults-"));
const copy = join(scratch, "native-app");
const target = join(scratch, "target");

function copyCrates() {
  mkdirSync(copy, { recursive: true });
  for (const name of [".cargo", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "assets", "c", "crates"])
    cpSync(join(APP, name), join(copy, name), { recursive: true });
  for (const name of ["spec", "assets"]) cpSync(join(REPOSITORY, name), join(scratch, name), { recursive: true });
}

function build() {
  const env = { ...process.env, CARGO_TARGET_DIR: target };
  const run = spawnSync("cargo", ["build", "--quiet", "--package", "judge-pictures"], { cwd: copy, env, encoding: "utf8" });
  if (run.status !== 0) throw new Error(`The copy doesn't build: ${run.stderr.slice(0, 2000)}`);
}

/** The first case that is off, or nothing when all of them pass. */
function judge(only: string): string | undefined {
  const run = spawnSync(join(target, "debug/judge-pictures"), ["--judge", join(APP, "judge"), "--only", only], { encoding: "utf8" });
  if (run.stdout.includes("SKIPPED")) throw new Error(run.stdout);
  const failed = /^FAIL.*$/m.exec(run.stdout)?.[0];
  if (!failed && run.status !== 0) throw new Error(run.stderr);
  return failed?.replace(/\s+/g, " ");
}

function inject(fault: PictureFault): string | undefined {
  const path = join(copy, "crates", fault.file);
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
  for (const cases of new Set(faults.map((fault) => fault.caughtBy))) {
    const failed = judge(cases);
    if (failed) throw new Error(`A picture is off ${when}: ${failed}`);
  }
}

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
