import type { Scenario } from "../play.ts";
import { BRINGING } from "./bringing.ts";
import { FILM } from "./film.ts";
import { LOOKING } from "./looking.ts";
import { WORDS } from "./words.ts";

/** Every tool of the agents with real and wrong arguments, and a whole film made with them. */
export const TOOLS: ReadonlyArray<Scenario> = [...BRINGING, ...LOOKING, ...WORDS, ...FILM];
