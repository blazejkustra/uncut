// No source file over MAX_LINES: a file that long wants splitting into modules. Vendored libraries
// aren't counted.
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";

const MAX_LINES = 1000;
const CODE = /\.(ts|tsx|js|mjs|cjs|css|rs|swift)$/;
const VENDORED = /^native-app\/crates\/uncut-voice\/assets\//;
const LONG = ["scripts/sfx-synth.ts"];

// Tracked files plus untracked, not ignored ones, so a new file is checked before it's committed.
const files = execFileSync("git", ["ls-files", "-z", "--cached", "--others", "--exclude-standard"], { encoding: "utf8" })
  .split("\0")
  .filter((f) => CODE.test(f) && !VENDORED.test(f) && !LONG.includes(f) && existsSync(f));
const lines = (f: string) => readFileSync(f, "utf8").split("\n").length - 1;

test(`no source file is over ${MAX_LINES} lines`, () => {
  const over = files.flatMap((f) => (lines(f) > MAX_LINES ? [`${f}: ${lines(f)} lines`] : []));
  assert.deepEqual(over, [], `split these into smaller modules (at most ${MAX_LINES} lines each)`);
});
