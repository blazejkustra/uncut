import { EXPORT_FAULTS } from "./faults/export.ts";
import { injectAll } from "./lib/inject-all.ts";

/** Breaks the exporter in a scratch copy, one fault at a time; its tests must notice. Holds nothing: take the machine's lock. */
injectAll(EXPORT_FAULTS);
