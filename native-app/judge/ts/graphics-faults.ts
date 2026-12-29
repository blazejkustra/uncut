import { GRAPHICS_FAULTS } from "./faults/graphics.ts";
import { injectAll } from "./lib/inject-all.ts";

/** Breaks what the engine does with graphics in a scratch copy, one fault at a time; its tests must notice. Holds nothing: take the machine's lock. */
injectAll(GRAPHICS_FAULTS);
