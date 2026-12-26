import { EXPORT_FAULTS } from "./faults/export.ts";
import { BrokenCopy } from "./lib/broken-copy.ts";

/** Breaks the exporter in a scratch copy, one fault at a time; its tests must notice. Holds nothing: take the machine's lock. */
const only = process.argv[2] ?? "";
const faults = EXPORT_FAULTS.filter((fault) => fault.name.includes(only));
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
