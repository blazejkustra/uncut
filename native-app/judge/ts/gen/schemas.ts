import { readFileSync } from "node:fs";
import { join } from "node:path";
import { REPOSITORY } from "../lib/core.ts";
import type { Random } from "../lib/random.ts";

type Schema = Record<string, any>;
type Json = Record<string, unknown>;

const MISTAKE = 0.03;
const LONG_TEXT = 400;
const MOST_ITEMS = 6;
const MOST_DEPTH = 12;
const ODD_VALUES = [null, true, 0, -1, 2.5, 1e21, "", "é", [], ["a"], {}, { "a/b~c": 1 }];
const TEXTS = [
  "raw",
  "main",
  "clip-1",
  "cam",
  "music",
  "component.map-pin",
  "component.end-card",
  "move.zoom",
  "text.big-title",
  "effect.blur",
  "audio.duck",
  "#ff8800",
  "rgb(1, 2, 3)",
  "graphics/title.html",
  "graphics/é.html",
  "logo.svg",
  "AAAA",
  "uncut.module/1",
  "uncut.module/x",
  "1.2.3",
  "1.2.3-beta.1",
  "१.२.३",
  "a_1",
  "MyScene",
  "scene.ts",
  "my-plugin.scene.one",
  "Zażółć",
  "😀",
  "a b",
  "",
  "__proto__x",
  "x\n",
  "constructor",
];

const DOCUMENTS = Object.fromEntries(
  ["project", "module", "edit-ops"].map((name) => [name, JSON.parse(readFileSync(join(REPOSITORY, `spec/schema/${name}.schema.json`), "utf8")) as Schema]),
);

const isObject = (value: unknown): value is Json => typeof value === "object" && value !== null && !Array.isArray(value);

/** Makes values that a schema allows, with a mistake here and there, around every limit it sets. */
class Sampler {
  private readonly document: Schema;
  private readonly rng: Random;

  constructor(document: Schema, rng: Random) {
    this.document = document;
    this.rng = rng;
  }

  sample(schema: Schema, depth = 0): unknown {
    const { rng } = this;
    if (rng.chance(MISTAKE / (depth + 1))) return rng.pick(ODD_VALUES);
    if (schema.$ref) return this.sample(this.follow(schema.$ref), depth);
    if ("const" in schema) return schema.const;
    if (schema.enum) return rng.pick(schema.enum);
    const parts = [this.ofType(schema, depth), ...this.partsOf(schema).map((part) => this.sample(part, depth))];
    const objects = parts.filter(isObject);
    if (objects.length) return Object.assign({}, ...objects);
    return parts.find((part) => part !== undefined) ?? rng.pick<unknown>(TEXTS);
  }

  private follow(reference: string): Schema {
    return reference
      .slice(2)
      .split("/")
      .reduce((node, key) => node[key], this.document);
  }

  private partsOf(schema: Schema): Array<Schema> {
    const { rng } = this;
    const branches = schema.oneOf ?? schema.anyOf;
    return [...(schema.allOf ?? []), ...(branches ? [rng.pick(branches)] : []), ...(schema.then && rng.chance(0.4) ? [schema.if, schema.then] : [])];
  }

  private ofType(schema: Schema, depth: number): unknown {
    const type = Array.isArray(schema.type) ? this.rng.pick(schema.type) : (schema.type ?? (schema.properties ? "object" : undefined));
    if (type === "object") return this.object(schema, depth);
    if (type === "array") return this.list(schema, depth);
    if (type === "string") return this.text(schema);
    if (type === "number" || type === "integer") return this.number(schema, type === "integer");
    if (type === "boolean") return this.rng.chance(0.5);
    return type === "null" ? null : undefined;
  }

  private object(schema: Schema, depth: number): Json {
    const { rng } = this;
    const required = new Set<string>(schema.required);
    const made: Json = {};
    for (const [key, property] of Object.entries<Schema>(schema.properties ?? {})) {
      const share = required.has(key) ? 1 - MISTAKE / 3 : depth > MOST_DEPTH ? 0 : 0.25;
      if (rng.chance(share)) made[key] = this.sample(property, depth + 1);
    }
    if (isObject(schema.additionalProperties))
      for (let left = rng.int(0, 2); left > 0; left--) made[this.name(schema)] = this.sample(schema.additionalProperties, depth + 1);
    else if (!schema.properties && !schema.required) Object.assign(made, this.anything(2));
    if (rng.chance(MISTAKE)) made[rng.pick(["other", "", "a/b~c", "7"])] = rng.pick(ODD_VALUES);
    return made;
  }

  private name(schema: Schema): string {
    return schema.propertyNames && this.rng.chance(0.9) ? String(this.sample(schema.propertyNames)) : this.rng.pick(TEXTS);
  }

  anything(depth: number): Json {
    const { rng } = this;
    const value = (): unknown =>
      rng.weighted<() => unknown>([
        [3, () => rng.pick<unknown>(ODD_VALUES)],
        [3, () => ({ media: rng.pick(TEXTS) })],
        [depth, () => this.anything(depth - 1)],
        [depth, () => Array.from({ length: rng.int(0, 3) }, value)],
      ])();
    return Object.fromEntries(rng.some(["label", "logo", "items", "amount", "2"], 0.4).map((key) => [key, value()]));
  }

  private list(schema: Schema, depth: number): Array<unknown> {
    const { rng } = this;
    const least = schema.minItems ?? 0;
    const most = Math.min(schema.maxItems ?? MOST_ITEMS, Math.max(MOST_ITEMS, least));
    const length = rng.chance(MISTAKE) ? rng.pick([Math.max(0, least - 1), most + 1]) : rng.int(least, Math.min(most, least + 2));
    const items = Array.from({ length }, () => (schema.items ? this.sample(schema.items, depth + 1) : rng.pick(ODD_VALUES)));
    if (items.length > 1 && rng.chance(MISTAKE)) items[items.length - 1] = items[0];
    return items;
  }

  private text(schema: Schema): string {
    const { rng } = this;
    const { maxLength } = schema;
    if (maxLength <= LONG_TEXT && rng.chance(0.2)) return rng.pick(["a", "é", "😀"]).repeat(maxLength + rng.int(-1, 1));
    const fitting = TEXTS.filter((text) => !schema.pattern || new RegExp(schema.pattern, "u").test(text));
    return rng.pick(fitting.length && rng.chance(1 - MISTAKE) ? fitting : TEXTS);
  }

  private number(schema: Schema, isWhole: boolean): number {
    const { rng } = this;
    const low = schema.minimum ?? schema.exclusiveMinimum ?? -10;
    const high = schema.maximum ?? schema.exclusiveMaximum ?? low + 200;
    if (rng.chance(0.15)) return rng.pick([low, high]);
    if (rng.chance(MISTAKE)) return rng.pick([low - 1, high + 1, low + 0.5, 1e21]);
    return isWhole ? rng.int(Math.ceil(low), Math.floor(high)) : rng.decimal(low, high);
  }
}

/** An object: in a case a text would name a project. */
export function sampleProject(rng: Random): Json {
  const project = new Sampler(DOCUMENTS["project"]!, rng).sample(DOCUMENTS["project"]!);
  return isObject(project) ? project : {};
}

export function sampleManifest(rng: Random): unknown {
  return new Sampler(DOCUMENTS["module"]!, rng).sample(DOCUMENTS["module"]!);
}

export function sampleOp(rng: Random): unknown {
  const document = DOCUMENTS["edit-ops"]!;
  return new Sampler(document, rng).sample(document.$defs.op);
}

/** Props with media named at any depth, in objects and in lists. */
export function sampleProps(rng: Random): Json {
  return new Sampler({}, rng).anything(3);
}
