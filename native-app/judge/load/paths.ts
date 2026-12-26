import { join, resolve } from "node:path";

export const REFERENCE = process.env.UNCUT_REFERENCE ?? resolve(import.meta.dirname, "../../../../uncut-reference");
export const OUTPUT = join(REFERENCE, "native-reference");
export const PROJECTS = join(OUTPUT, "load");
export const RESULTS = join(OUTPUT, "results");
export const TOOLS = join(OUTPUT, "tools");
export const TYPESCRIPT_APP = join(REFERENCE, "dist/mac-arm64/Uncut.app/Contents/MacOS/Uncut");
