import { cpSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

/** Argent as somebody has it who installed and allowed it: it ships in the catalog, off. */
export function addArgent(dataDir: string, settings: Record<string, unknown> = {}) {
  const added = join(dataDir, "plugins", "argent-capture");
  cpSync(resolve("plugins/argent-capture"), added, { recursive: true });
  const dir = realpathSync(added);
  const { version, runtime, capabilities } = JSON.parse(readFileSync(join(dir, "uncut.module.json"), "utf8"));
  const at = new Date().toISOString();
  const install = { dir, source: dir, kind: "catalog", installedAt: at };
  const approval = { dir, version, command: runtime.command, args: runtime.args, capabilities, approvedAt: at };
  const plugins = { pluginInstalls: { "argent.capture": install }, pluginApprovals: { "argent.capture": approval } };
  writeFileSync(join(dataDir, "settings.json"), JSON.stringify({ ...settings, ...plugins }));
}
