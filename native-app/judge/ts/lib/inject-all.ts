import { existsSync } from "node:fs";
import { join } from "node:path";

import { BrokenCopy, type SourceFault } from "./broken-copy.ts";
import { REPOSITORY } from "./repository.ts";

/** What makes the media the tests play, and the media when they are made already. */
const MEDIA_SET = ["judge/media", "target/media-set"];

/** Breaks a scratch copy of the Rust code, one fault at a time; the tests must notice. Takes the part of a name from the command line. */
export function injectAll(all: ReadonlyArray<SourceFault>) {
  const only = process.argv[2] ?? "";
  const faults = all.filter((fault) => fault.name.includes(only));
  const tests = [...new Map(faults.map(({ caughtBy }) => [caughtBy.join(" "), caughtBy])).values()];
  const copy = new BrokenCopy();
  const isThere = (folder: string) => existsSync(join(REPOSITORY, "native-app", folder));

  function requireClean(when: string) {
    for (const test of tests) {
      const failed = copy.failureOf(test);
      if (failed) throw new Error(`${test.join(" ")} fails ${when}: ${failed}`);
    }
  }

  let missed = 0;
  try {
    for (const folder of MEDIA_SET.filter(isThere)) copy.add(folder);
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
}
