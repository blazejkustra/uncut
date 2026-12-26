import {
  type Access,
  decide,
  hideSecrets,
  namedFolders,
  type PermissionContext,
  sessionSettings,
} from "../../../../apps/server/src/agent/agentPermissions.ts";
import { type DiskMap, FakeDisk } from "./disk.ts";

export interface Scope {
  readonly access: Access;
  readonly project: string;
  readonly home: string;
  readonly roots: ReadonlyArray<string>;
  readonly sanctioned: ReadonlyArray<string>;
  readonly candidates: ReadonlyArray<string>;
  readonly grants: ReadonlyArray<string>;
  readonly webUsed: boolean;
  readonly tainted: ReadonlyArray<string>;
  readonly claudeFolders: ReadonlyArray<string>;
  readonly dataFolder?: string;
}

/** `Disk` is the name of one that a line before it defines, in a file of cases. */
export type Question<Disk = DiskMap> =
  | { readonly fn: "decide"; readonly tool: string; readonly input: unknown; readonly scope: Scope; readonly disk: Disk }
  | { readonly fn: "hideSecrets"; readonly text: string }
  | { readonly fn: "namedFolders"; readonly text: string; readonly project: string; readonly home: string; readonly disk: Disk }
  | {
      readonly fn: "settings";
      readonly access: Access;
      readonly projects: ReadonlyArray<string>;
      readonly claudeFolders: ReadonlyArray<string>;
      readonly dataFolder?: string;
    };

const contextOf = ({ grants, tainted, webUsed, claudeFolders, dataFolder, ...scope }: Scope, disk: FakeDisk): PermissionContext => ({
  ...scope,
  grants: new Set(grants),
  tainted: new Set(tainted),
  webUsed,
  claudeConfig: claudeFolders,
  ...(dataFolder ? { dataDir: dataFolder } : {}),
  realpath: disk.real,
  readdir: disk.names,
});

/** Half a surrogate pair at a cut can't be held by a Rust text. */
const wellFormed = (value: unknown) => JSON.parse(JSON.stringify(value), (_key, v) => (typeof v === "string" ? v.toWellFormed() : v));

export function answerPermission(question: Question): unknown {
  switch (question.fn) {
    case "decide":
      return wellFormed(decide(question.tool, question.input, contextOf(question.scope, new FakeDisk(question.disk))));
    case "hideSecrets":
      return hideSecrets(question.text);
    case "namedFolders": {
      const disk = new FakeDisk(question.disk);
      return namedFolders(question.text, question.project, disk.kind, question.home, disk.real);
    }
    case "settings":
      return JSON.parse(
        sessionSettings({ access: question.access, projects: question.projects, claudeConfig: question.claudeFolders, dataDir: question.dataFolder }),
      );
  }
}
