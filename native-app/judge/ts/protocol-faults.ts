import { spawnSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { PROTOCOL_FAULTS, type ProtocolFault } from "./faults/protocol.ts";
import { REPOSITORY } from "./lib/repository.ts";

const APP = join(REPOSITORY, "native-app");
const LINKED = ["assets", "packages", "plugins"];
const scratch = mkdtempSync(join(tmpdir(), "judge-protocol-faults-"));
const copy = join(scratch, "repository");
const target = join(scratch, "target");

function copyCrates() {
  mkdirSync(join(copy, "native-app"), { recursive: true });
  for (const name of ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo", "c", "crates", "assets"])
    cpSync(join(APP, name), join(copy, "native-app", name), { recursive: true });
  cpSync(join(REPOSITORY, "spec"), join(copy, "spec"), { recursive: true });
  for (const name of LINKED) symlinkSync(join(REPOSITORY, name), join(copy, name));
  symlinkSync(join(APP, "judge"), join(copy, "native-app/judge"));
}

function build() {
  const env = { ...process.env, CARGO_TARGET_DIR: target };
  const run = spawnSync("cargo", ["build", "--quiet", "--package", "judge-protocol"], { cwd: join(copy, "native-app"), env, encoding: "utf8" });
  if (run.status !== 0) throw new Error(`The copy doesn't build: ${run.stderr.slice(0, 2000)}`);
}

/** The first difference, or that everything agrees. */
function judge(): string | undefined {
  const run = spawnSync(join(target, "debug/judge-protocol"), ["--judge", join(APP, "judge")], { encoding: "utf8", maxBuffer: 1 << 28 });
  if (run.status === 0) return undefined;
  return (/^DIFFERS (.*)$/m.exec(run.stdout)?.[1] ?? run.stderr.trim()).slice(0, 200);
}

function inject(fault: ProtocolFault): string | undefined {
  const path = join(copy, "native-app/crates", fault.file);
  const source = readFileSync(path, "utf8");
  if (source.split(fault.find).length !== 2) throw new Error(`"${fault.name}": its text must be in ${fault.file} exactly once`);
  writeFileSync(
    path,
    source.replace(fault.find, () => fault.replace),
  );
  try {
    build();
    return judge();
  } finally {
    writeFileSync(path, source);
  }
}

function requireClean(when: string) {
  build();
  const found = judge();
  if (found) throw new Error(`The server differs ${when}: ${found}`);
}

let missed = 0;
try {
  copyCrates();
  requireClean("before any fault");
  for (const fault of PROTOCOL_FAULTS) {
    const found = inject(fault);
    if (!found) missed++;
    console.log([found ? "caught" : "MISSED", fault.name, found ?? ""].join("\t"));
  }
  requireClean("after the faults");
} finally {
  rmSync(scratch, { recursive: true });
}
console.log(`${PROTOCOL_FAULTS.length - missed} caught, ${missed} missed; the clean copy agrees before and after`);
process.exitCode = missed ? 1 : 0;
