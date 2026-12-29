import { COPY_FAULTS } from "./faults/copies.ts";
import { BrokenCopy } from "./lib/broken-copy.ts";

/** Breaks the copies of footage in a scratch copy, one fault at a time; the tests must notice. Holds nothing: take one of the machine's locks. */
const only = new RegExp(process.argv[2] ?? "");
const faults = COPY_FAULTS.filter(({ name }) => only.test(name));
const tests = [...new Map(faults.map(({ caughtBy }) => [caughtBy.join(" "), caughtBy])).values()];
const copy = new BrokenCopy();

function requireClean(when: string) {
  for (const test of tests) {
    const failed = copy.failureOf(test);
    if (failed) throw new Error(`${test.join(" ")} fails ${when}: ${failed}`);
  }
}

let missed = 0;
try {
  for (const folder of ["judge/media", "target/media-set"]) copy.add(folder);
  requireClean("before any fault");
  for (const fault of faults) {
    const failed = copy.failureWith(fault);
    if (!failed) missed++;
    console.log([failed ? "caught" : "MISSED", fault.name, failed ?? ""].join("\t"));
  }
  requireClean("after the faults");
} finally {
  copy.remove();
}
console.log(`${faults.length - missed} caught, ${missed} missed; the clean copy passes before and after`);
process.exitCode = missed ? 1 : 0;
