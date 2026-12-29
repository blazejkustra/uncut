// On-screen text of the website has no ·, •, ∙, ⋅ or a lone * between words (commas, line breaks or
// separate elements instead), in its pages (site/src/**/*.tsx) and its blog posts (site/content/blog,
// and drafts when there are any). Comments are left out.
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

import { withoutComments } from "../helpers/withoutComments.ts";

/** Text in string literals and template literals (without their ${} parts). */
const literals = (code: string) =>
  [...code.matchAll(/"(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'|`(?:[^`\\]|\\.)*`/g)].map((m) => m[0].replace(/\$\{[^}]*\}/g, " "));

/** The website's pages and components (its .ts files are browser logic and shaders, not copy). */
const files = (readdirSync("site/src", { recursive: true }) as Array<string>).filter((f) => f.endsWith(".tsx")).map((f) => join("site/src", f));

test("the guard itself: comments are left out, strings and JSX text are kept", () => {
  const code = withoutComments('// a · b\nconst x = "Swift · Kotlin"; /* • */ const y = `${a * b} ok`;\n<p>One · two</p>');
  assert.ok(!code.includes("a · b") && !code.includes("•"));
  assert.ok(code.includes("Swift · Kotlin") && code.includes("One · two"));
  assert.deepEqual(literals('x = "a * b" + `${c * d}`'), ['"a * b"', "` `"]);
});

test("no ·, •, ∙ or ⋅ in the website's on-screen text, and no lone * between words in its strings", () => {
  const found: Array<string> = [];
  for (const file of files) {
    const code = withoutComments(readFileSync(file, "utf8"));
    code.split("\n").forEach((line, n) => {
      if (/[·•∙⋅]/.test(line)) found.push(`${file}:${n + 1}: ${line.trim().slice(0, 140)}`);
    });
    for (const lit of literals(code)) {
      // "a * b" between words; not "**bold**", "* " list markers at a line start, or maths in ${}.
      if (/[A-Za-z0-9)] \* [A-Za-z(]/.test(lit)) found.push(`${file}: ${lit.slice(0, 140)}`);
    }
  }
  assert.deepEqual(found, []);
});

test("no ·, •, ∙ or ⋅ and no lone * between words in the blog's posts", () => {
  // Drafts (site/content/drafts, gitignored) are checked too when there are any on this machine.
  const md = (dir: string) => (existsSync(dir) ? (readdirSync(dir) as Array<string>).filter((f) => f.endsWith(".md")).map((f) => join(dir, f)) : []);
  const posts = md("site/content/blog");
  assert.ok(posts.length > 0);
  posts.push(...md("site/content/drafts"));
  const found: Array<string> = [];
  for (const file of posts) {
    // Prose only: fenced code blocks quote real code, where "a * b" is multiplication.
    let fenced = false;
    readFileSync(file, "utf8")
      .split("\n")
      .forEach((line, n) => {
        if (/^\s*```/.test(line)) fenced = !fenced;
        if (fenced) return;
        if (/[·•∙⋅]/.test(line) || /[A-Za-z0-9)] \* [A-Za-z(]/.test(line)) found.push(`${file}:${n + 1}: ${line.trim().slice(0, 140)}`);
      });
  }
  assert.deepEqual(found, []);
});
