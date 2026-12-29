import { readFileSync } from "node:fs";
import type { Note } from "./play.ts";

/** A difference that is meant. `*` stands for one part of a path or a name. */
export interface Accepted {
  readonly scenario: string;
  readonly path: string;
  isUsed: boolean;
}

export const readAccepted = (file: string): Array<Accepted> =>
  readFileSync(file, "utf8")
    .split("\n")
    .filter((line) => line && !line.startsWith("#"))
    .map((line) => {
      const [scenario, path] = line.split("\t") as [string, string];
      return { scenario, path, isUsed: false };
    });

const MOST_SHOWN = Number(process.env.JUDGE_SHOWN ?? 12);

export function differenceOf(scenario: string, expected: ReadonlyArray<Note>, actual: ReadonlyArray<Note>, accepted: Array<Accepted>): Array<string> {
  const found: Array<string> = [];
  const at = (path: string, is: unknown, was: unknown) => {
    const line = accepted.find((one) => isLike(one.scenario, scenario) && isLike(one.path, path));
    if (line) line.isUsed = true;
    else found.push(`${path} was ${short(was)}, is ${short(is)}`);
  };
  for (let index = 0; index < Math.max(expected.length, actual.length); index++) {
    const [was, is] = [expected[index], actual[index]];
    if (was?.what === is?.what) compare(was!.what, is!.value, was!.value, at);
    else {
      found.push(`note ${index} was ${was?.what}, is ${is?.what} ${short(is?.value)}`);
      break;
    }
  }
  return found.slice(0, MOST_SHOWN);
}

function isLike(pattern: string, text: string) {
  const parts = pattern.split("*").map((part) => part.replace(/[.\\+?^${}()|[\]]/g, "\\$&"));
  return new RegExp(`^${parts.join(".*")}$`, "s").test(text);
}

function compare(path: string, is: any, was: any, tell: (path: string, is: unknown, was: unknown) => void) {
  if (typeof is === "string" && typeof was === "string" && is !== was) return tell(path, from(is, was), from(was, is));
  if (!is || !was || typeof is !== "object" || typeof was !== "object" || Array.isArray(is) !== Array.isArray(was)) {
    if (is !== was) tell(path, is, was);
    return;
  }
  const keys = new Set([...Object.keys(was), ...Object.keys(is)]);
  for (const key of keys) compare(`${path}.${key}`, is[key], was[key], tell);
}

/** From a little before the first letter that differs. */
function from(text: string, other: string) {
  let same = 0;
  while (same < text.length && text[same] === other[same]) same++;
  return same < 40 ? text : `...${text.slice(same - 30)}`;
}

const short = (value: unknown) => {
  const text = value === undefined ? "absent" : JSON.stringify(value);
  return text.length > 400 ? `${text.slice(0, 400)}...` : text;
};
