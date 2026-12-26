import { registerHooks } from "node:module";
import { RECORDED } from "./recorder.ts";

const RECORDER = new URL("./recorder.ts", import.meta.url).href;
const MARK = "?recorded";

const isTest = (url: string | undefined) => !!url?.includes("/test/");
const isCore = (url: string) => /\/packages\/core\/src\/.*\.ts$/.test(url);

const recordedModule = (real: string) =>
  [
    `import * as real from ${JSON.stringify(real)};`,
    `import { recorded } from ${JSON.stringify(RECORDER)};`,
    `export * from ${JSON.stringify(real)};`,
    ...RECORDED.map((name) => `export const ${name} = recorded(${JSON.stringify(name)}, real[${JSON.stringify(name)}]);`),
  ].join("\n");

registerHooks({
  resolve(specifier, context, next) {
    const found = next(specifier, context);
    return isTest(context.parentURL) && isCore(found.url) ? { ...found, url: found.url + MARK } : found;
  },
  load(url, context, next) {
    if (!url.endsWith(MARK)) return next(url, context);
    return { format: "module", source: recordedModule(url.slice(0, -MARK.length)), shortCircuit: true };
  },
});
