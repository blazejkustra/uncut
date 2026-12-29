// What `git ls-files` would publish (tracked files plus untracked, not ignored ones, so a new file is
// checked before it's committed). No one's home folder or temp paths, no email addresses, no Software
// Mansion domain (the repo is the author's own), no big files, no footage, nothing that looks like a
// secret, no .md but README.md and CONTRIBUTING.md at the root, GitHub's pull request template and
// the website's blog posts, site/content/blog/*.md (other prose stays private), and an MIT LICENSE
// that every package names.
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, statSync } from "node:fs";

const files = execFileSync("git", ["ls-files", "-z", "--cached", "--others", "--exclude-standard"], { encoding: "utf8" })
  .split("\0")
  .filter((f) => f && existsSync(f) && statSync(f).isFile());
/** The only Markdown that's published; the scans below cover them like any other text file. */
const PUBLIC_MD = ["README.md", "CONTRIBUTING.md", ".github/PULL_REQUEST_TEMPLATE.md"];
/** The blog's posts are published too (the website's content), and only straight in that folder. */
const BLOG_POST = /^site\/content\/blog\/[a-z0-9-]+\.md$/;
/** The website's launch film, the one video the repo publishes. */
const SITE_FILM = "site/public/assets/video/launch.mp4";
/** Upstream licences word for word, with the addresses and links in them. */
const LICENCES = ["THIRD_PARTY_NOTICES", "native-app/packaging/sparkle.LICENSE.txt", "native-app/crates/uncut-voice/assets/verbalis/LICENSE.txt"];
/** Made-up home folders in the native app's tests of paths and permissions, by the file they are in. */
const MADE_UP_HOMES: Readonly<Record<string, ReadonlyArray<string>>> = {
  "native-app/crates/uncut-agent/src/claude_skills/find.rs": ["a"],
  "native-app/crates/uncut-server/src/telemetry/crashes.rs": ["ana"],
  "native-app/crates/uncut-server/src/telemetry/events.rs": ["ana"],
  "native-app/crates/uncut-ui/src/shell/naming.rs": ["a"],
  "native-app/crates/xtask/src/packing/paths.rs": ["somebody", "other\\0", "nobody"],
  "native-app/judge/agent/permission.jsonl": ["-R", ".CLAUDE", ".claude", "brand", "notes.md"],
};
const BINARY = /\.(mp4|m4a|mp3|wav|woff2?|ttf|otf|png|jpe?g|gif|icns|ico|webp)$/i;
const texts = files.filter((f) => !BINARY.test(f)).map((f) => ({ file: f, text: readFileSync(f, "utf8") }));

/** Every match of `re` in tracked text files, as "file:line: match", minus what `allowed` keeps. */
function scan(re: RegExp, allowed: (match: string, file: string) => boolean = () => false): Array<string> {
  const hits: Array<string> = [];
  for (const { file, text } of texts) {
    text.split("\n").forEach((line, i) => {
      for (const m of line.matchAll(new RegExp(re.source, re.flags.includes("g") ? re.flags : re.flags + "g"))) {
        if (!allowed(m[0], file)) hits.push(`${file}:${i + 1}: ${m[0]}`);
      }
    });
  }
  return hits;
}

test("git ls-files sees the repo", () => {
  assert.ok(files.includes("package.json") && files.length > 100, `${files.length} files`);
});

test("README.md, CONTRIBUTING.md and the PR template are published and go through every check below", () => {
  for (const f of PUBLIC_MD) {
    assert.ok(files.includes(f), `${f} is ignored or missing`);
    assert.ok(
      texts.some((t) => t.file === f),
      `${f} is not scanned`,
    );
  }
});

test("no real home folder or temp paths", () => {
  // Placeholders in examples and comments are fine: /Users/me, /Users/you, /Users/x, /Users/<name>.
  const PLACEHOLDER = /^\/Users\/((me|you|x|Shared)\b|<name>)/;
  assert.deepEqual(
    scan(/\/Users\/[^\s"'`/)]+/, (m, file) => PLACEHOLDER.test(m) || Boolean(MADE_UP_HOMES[file]?.includes(m.slice("/Users/".length)))),
    [],
  );
  assert.deepEqual(scan(/\/private\/var\/folders\/\S+|\/var\/folders\/[a-z0-9_]{2}\/\S+/), []);
});

test("no email addresses", () => {
  // Reserved example domains and .local hosts are placeholders; the lockfile carries upstream metadata.
  const placeholder = (m: string) => /@(example\.(com|org|net|invalid)|[\w.-]+\.(example|invalid|local|test))$/i.test(m) || m.startsWith("git@");
  // The README's Privacy section names the controller's contact, the one address the author publishes,
  // and the website's privacy and pricing pages repeat it.
  const contact = (m: string, file: string) =>
    (file === "README.md" || file === "site/src/app/privacy/page.tsx" || file === "site/src/app/pricing/page.tsx") &&
    m === ["kustrablazej", "gmail.com"].join("@");
  const hits = scan(
    /[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}/,
    (m, file) => file === "pnpm-lock.yaml" || LICENCES.includes(file) || contact(m, file) || placeholder(m),
  )
    // npm scopes (@uncut/core) and versions (react@19.2.6) aren't addresses.
    .filter((h) => !/: @?[\w.-]+@\d/.test(h));
  assert.deepEqual(hits, []);
});

test("no Software Mansion domain", () => {
  const domain = ["swmansion", "com"].join(".");
  assert.deepEqual(
    scan(new RegExp(domain.replace(".", "\\."), "i"), (_m, file) => LICENCES.includes(file)),
    [],
  );
});

test("no file over 5 MB", () => {
  const big = files.filter((f) => statSync(f).size > 5 * 1024 * 1024);
  assert.deepEqual(big, []);
});

test("no footage, no .md, no fixtures", () => {
  assert.deepEqual(
    files.filter((f) => f !== SITE_FILM && /\.(mp4|mov|m4v|mkv|avi|webm|mxf|braw|r3d|insv|lrf|dng)$/i.test(f)),
    [],
    "footage",
  );
  assert.deepEqual(
    files.filter((f) => /\.md$/i.test(f) && !PUBLIC_MD.includes(f) && !BLOG_POST.test(f)),
    [],
    ".md files stay private but README.md, CONTRIBUTING.md, the PR template and the blog's posts (the user's rule)",
  );
  assert.deepEqual(
    files.filter((f) => f.startsWith("fixtures/") || f.startsWith("planning/")),
    [],
    "fixtures and planning",
  );
});

test("nothing that looks like a secret", () => {
  // Real keys are long and have no order. The tests' stand-ins are short, say EXAMPLE or end with the alphabet and the digits.
  const isMadeUp = (key: string) => key.includes("EXAMPLE") || key.endsWith("abcdefghijklmnopqrstuvwxyz0123456789");
  const patterns = [
    /\bsk-(ant-|proj-)?[A-Za-z0-9_-]{40,}/,
    /\bgh[pousr]_[A-Za-z0-9]{30,}/,
    /\bgithub_pat_[A-Za-z0-9_]{30,}/,
    /\bAKIA[0-9A-Z]{16}\b/,
    /-----BEGIN [A-Z ]*PRIVATE KEY-----/,
    /\bxox[baprs]-[A-Za-z0-9-]{10,}/,
  ];
  assert.deepEqual(
    patterns.flatMap((re) => scan(re, isMadeUp)),
    [],
  );
});

test("LICENSE is MIT and every package says so", () => {
  const licence = readFileSync("LICENSE", "utf8");
  assert.match(licence, /^MIT License/);
  assert.match(licence, /Copyright \(c\) 2026 Błażej Kustra and Uncut contributors/);
  const manifests = files.filter((f) => /(^|\/)package\.json$/.test(f) && !f.startsWith("plugins/") && !f.startsWith("spec/"));
  assert.ok(manifests.length >= 4, manifests.join(", "));
  for (const m of manifests) {
    const pkg = JSON.parse(readFileSync(m, "utf8")) as { license?: string; repository?: { url?: string } | string };
    assert.equal(pkg.license, "MIT", m);
    const repo = typeof pkg.repository === "string" ? pkg.repository : pkg.repository?.url;
    assert.match(repo ?? "", /github\.com\/blazejkustra\/uncut/, m);
  }
  assert.match(readFileSync("native-app/Cargo.toml", "utf8"), /^license = "MIT"$/m);
});

test("THIRD_PARTY_NOTICES names what the app and the site ship, and the licence files it points to are there", () => {
  const notices = readFileSync("THIRD_PARTY_NOTICES", "utf8");
  assert.doesNotMatch(notices, /Music library|cozy-\d\.m4a/, "no bundled music");
  assert.match(notices, /Simple Icons \(CC0 1\.0\)[\s\S]*simple-icons@16\.33\.0/);
  for (const name of ["FFmpeg", "dav1d", "whisper.cpp", "Sparkle", "Verbalis", "Lucide", "TypeGPU", "Freesound", "t3code", "React", "Next.js"])
    assert.ok(notices.includes(name), name);
  for (const font of ["DM", "Inter", "JetBrainsMono", "LiberationSans"]) assert.ok(files.includes(`native-app/assets/fonts/${font}-OFL.txt`), font);
  for (const file of [
    "crates/uncut-ui/assets/icons/LICENSE-LUCIDE.txt",
    "crates/uncut-voice/assets/verbalis/LICENSE.txt",
    "crates/uncut-voice/assets/verbalis/LICENSE-UNICODE.txt",
    "packaging/sparkle.LICENSE.txt",
  ])
    assert.ok(files.includes(`native-app/${file}`), file);
});
