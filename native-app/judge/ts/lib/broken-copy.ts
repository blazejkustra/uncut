import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { REPOSITORY } from "./repository.ts";

const APP = join(REPOSITORY, "native-app");
const COPIED = ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo", "c", "crates", "assets"];
/** What the code takes from the repository around it. */
const SHARED = ["spec", "assets", "plugins", "packages/plugin-sdk/src"];

/** One test: its crate, its file under tests/ (or "lib" for one beside the code) and its name. */
export type TestName = readonly [crate: string, file: string, test: string];

export interface SourceFault {
  readonly name: string;
  /** In native-app/crates. */
  readonly file: string;
  readonly find: string;
  readonly replace: string;
  readonly caughtBy: TestName;
}

/** The Rust code in a folder of its own, where a fault can be put in and the tests be asked. */
export class BrokenCopy {
  readonly #scratch = mkdtempSync(join(tmpdir(), "judge-faults-"));
  readonly #app = join(this.#scratch, "native-app");

  constructor() {
    mkdirSync(this.#app);
    for (const name of COPIED.filter((name) => existsSync(join(APP, name)))) cpSync(join(APP, name), join(this.#app, name), { recursive: true });
    for (const name of SHARED) cpSync(join(REPOSITORY, name), join(this.#scratch, name), { recursive: true });
  }

  /** Adds a folder of native-app that only some tests use. */
  add(name: string) {
    cpSync(join(APP, name), join(this.#app, name), { recursive: true });
  }

  #cargo([crate, file]: TestName, ...more: ReadonlyArray<string>) {
    return spawnSync("cargo", ["test", "--quiet", "--package", crate, ...(file === "lib" ? ["--lib"] : ["--test", file]), ...more], {
      cwd: this.#app,
      env: { ...process.env, CARGO_TARGET_DIR: join(this.#scratch, "target") },
      encoding: "utf8",
    });
  }

  /** What failed, or undefined when nothing did. */
  failureOf(test: TestName): string | undefined {
    const built = this.#cargo(test, "--no-run");
    if (built.status !== 0) throw new Error(`The copy doesn't build: ${built.stderr.slice(-2000)}`);
    const run = this.#cargo(test, "--", test[2]);
    if (!/running [1-9]/.test(run.stdout)) throw new Error(`There is no test ${test[2]}`);
    if (run.status === 0) return undefined;
    const reason = /panicked at [^\n]*\n[^\n]*/.exec(run.stdout + run.stderr)?.[0];
    return reason?.replace(/\s+/g, " ").slice(0, 200) ?? "it failed";
  }

  /** The same with a fault in the source, which is taken out again. */
  failureWith(fault: SourceFault): string | undefined {
    const path = join(this.#app, "crates", fault.file);
    const source = readFileSync(path, "utf8");
    if (source.split(fault.find).length !== 2) throw new Error(`"${fault.name}": its text must be in ${fault.file} exactly once`);
    writeFileSync(
      path,
      source.replace(fault.find, () => fault.replace),
    );
    try {
      return this.failureOf(fault.caughtBy);
    } finally {
      writeFileSync(path, source);
    }
  }

  remove() {
    rmSync(this.#scratch, { recursive: true });
  }
}
