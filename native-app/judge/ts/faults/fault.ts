import type { Family } from "../lib/families.ts";

export interface RustFault {
  readonly name: string;
  readonly family: Family;
  /** Under native-app/crates. */
  readonly file: string;
  readonly find: string;
  readonly replace: string;
}

type Change = readonly [name: string, find: string, replace: string];

export const faults = (family: Family, file: string, changes: ReadonlyArray<Change>): Array<RustFault> =>
  changes.map(([name, find, replace]) => ({ name, family, file, find, replace }));
