import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AGENT_TOOL_FAULTS } from "./faults/agent-tools.ts";
import { AGENT_FAULTS } from "./faults/agents.ts";
import type { SourceFault, TestName } from "./lib/broken-copy.ts";
import { REPOSITORY } from "./lib/repository.ts";

/**
 * Breaks the agents in a scratch copy, one fault at a time; their tests must notice. The tests read
 * the plugins and the spec of the repository, so the copy stands beside links to them. Holds nothing: take one of
 * the machine's locks. Arguments choose faults by a part of their name or by their place in the list.
 */
const COPIED = ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo", "c", "crates", "assets", "judge"];
const LINKED = ["assets", "packages", "plugins", "spec", "node_modules", "package.json"];
const LONGEST_TEST_MS = 240_000;
const FAULTS: ReadonlyArray<SourceFault> = [...AGENT_FAULTS, ...AGENT_TOOL_FAULTS];

const scratch = mkdtempSync(join(tmpdir(), "agent-faults-"));
const app = join(scratch, "native-app");

function makeCopy() {
  mkdirSync(app);
  const own = join(REPOSITORY, "native-app");
  for (const name of COPIED.filter((name) => existsSync(join(own, name)))) cpSync(join(own, name), join(app, name), { recursive: true });
  for (const name of LINKED) symlinkSync(join(REPOSITORY, name), join(scratch, name));
}

function cargo([crate, file]: TestName, ...more: ReadonlyArray<string>) {
  const tests = file === "lib" ? ["--lib"] : ["--test", file];
  return spawnSync("cargo", ["test", "--quiet", "--package", crate, ...tests, ...more], {
    cwd: app,
    env: { ...process.env, CARGO_TARGET_DIR: join(scratch, "target"), CARGO_PROFILE_DEV_DEBUG: "0" },
    encoding: "utf8",
    timeout: more.includes("--no-run") ? undefined : LONGEST_TEST_MS,
  });
}

/** What failed, or undefined when nothing did. */
function failureOf(test: TestName): string | undefined {
  const built = cargo(test, "--no-run");
  if (built.status !== 0) throw new Error(`The copy doesn't build: ${built.stderr.slice(-2500)}`);
  const run = cargo(test, "--", "--exact", test[2]);
  if (run.status === 0 && !/1 passed/.test(run.stdout)) throw new Error(`There is no test ${test[2]}`);
  if (run.status === 0) return undefined;
  const reason = /panicked at [^\n]*\n[^\n]*/.exec(run.stdout + run.stderr)?.[0];
  return reason?.replace(/\s+/g, " ").slice(0, 220) ?? (run.error ? "it never ended" : "it failed");
}

function failureWith(fault: SourceFault): string | undefined {
  const path = join(app, "crates", fault.file);
  const source = readFileSync(path, "utf8");
  if (source.split(fault.find).length !== 2) throw new Error(`"${fault.name}": its text must be in ${fault.file} exactly once`);
  writeFileSync(
    path,
    source.replace(fault.find, () => fault.replace),
  );
  try {
    return failureOf(fault.caughtBy);
  } finally {
    writeFileSync(path, source);
  }
}

function chosen(): ReadonlyArray<SourceFault> {
  const wanted = process.argv.slice(2);
  if (!wanted.length) return FAULTS;
  return FAULTS.filter((fault, place) => wanted.some((one) => one === String(place) || (!/^\d+$/.test(one) && fault.name.includes(one))));
}

function requireClean(faults: ReadonlyArray<SourceFault>, when: string) {
  const tests = new Map(faults.map(({ caughtBy }) => [caughtBy.join(" "), caughtBy]));
  for (const [name, test] of tests) {
    const failed = failureOf(test);
    if (failed) throw new Error(`${name} fails ${when}: ${failed}`);
  }
}

const faults = chosen();
let missed = 0;
try {
  makeCopy();
  requireClean(faults, "before any fault");
  for (const fault of faults) {
    const failed = failureWith(fault);
    if (!failed) missed++;
    console.log([failed ? "caught" : "MISSED", fault.name, failed ?? ""].join("\t"));
  }
  requireClean(faults, "after the faults");
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
console.log(`${faults.length - missed} caught, ${missed} missed; the clean copy passes before and after`);
process.exitCode = missed ? 1 : 0;
