// Writes what the agent of the native app takes over from the TypeScript app word for word:
//   node judge/ts/agent/assets.ts
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { CODEX_SYSTEM_PROMPT, mcpTools, SYSTEM_PROMPT } from "../../../../apps/server/src/agent/agentTools.ts";
import { componentInfo } from "../../../../packages/core/src/visual/components.ts";
import { effectInfo } from "../../../../packages/core/src/visual/fx/defs.ts";
import { transitionInfo } from "../../../../packages/core/src/visual/transitions.ts";

const root = join(import.meta.dirname, "../../..");
const assets = join(root, "crates/uncut-agent/assets");
const modules = join(root, "../spec/modules/builtin");

const ids = readdirSync(modules)
  .sort()
  .map((file) => JSON.parse(readFileSync(join(modules, file), "utf8")).id as string);

const namesBy = (nameOf: (id: string) => { readonly name: string } | undefined) =>
  Object.fromEntries(ids.flatMap((id) => (nameOf(id) ? [[id, nameOf(id)!.name]] : [])));

const writeJson = (name: string, value: unknown) => writeFileSync(join(assets, name), `${JSON.stringify(value, null, 1)}\n`);

writeJson("names.json", {
  components: namesBy(componentInfo),
  effects: namesBy(effectInfo),
  transitions: namesBy(transitionInfo),
});
writeJson("tools.json", mcpTools());
writeFileSync(join(assets, "system-prompt.txt"), SYSTEM_PROMPT);
writeFileSync(join(assets, "codex-system-prompt.txt"), CODEX_SYSTEM_PROMPT);
