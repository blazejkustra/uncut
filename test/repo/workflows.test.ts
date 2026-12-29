import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";

const FOLDER = ".github/workflows";
const workflow = (name: string) => readFileSync(`${FOLDER}/${name}`, "utf8");

test("checks run on one Linux runner, and nothing runs on a schedule or when a tag is pushed", () => {
  const ci = workflow("ci.yml");
  assert.deepEqual(
    [...ci.matchAll(/runs-on: (.*)/g)].map((m) => m[1]),
    ["ubuntu-latest"],
  );
  for (const name of readdirSync(FOLDER)) {
    assert.doesNotMatch(workflow(name), /^\s*(schedule|tags):/m, name);
  }
});

test("a new push replaces a pull request's checks, and never those of a commit on main", () => {
  const ci = workflow("ci.yml");
  assert.ok(ci.includes("group: ci-${{ github.event_name == 'pull_request' && github.ref || github.sha }}"));
  assert.ok(ci.includes("cancel-in-progress: ${{ github.event_name == 'pull_request' }}"));
});

test("gh release names its repository, which a job without a checkout can't guess", () => {
  for (const name of ["release.yml", "native-release.yml"]) {
    const calls = workflow(name).match(/gh release .*/g) ?? [];
    assert.ok(calls.length > 0, name);
    for (const call of calls) assert.match(call, /--repo "\$GITHUB_REPOSITORY"/, `${name}: ${call}`);
  }
});

test("a published release puts its own cask into the Homebrew tap, if it is the latest one", () => {
  const release = workflow("release.yml");
  assert.match(release, /release:\s+types: \[published\]/);
  for (const part of [
    "releases/latest",
    "--pattern uncut.rb",
    "HOMEBREW_TAP_TOKEN",
    "repository: blazejkustra/homebrew-tap",
    "Casks/uncut.rb",
    "group: homebrew-tap",
    "::notice::No HOMEBREW_TAP_TOKEN",
  ]) {
    assert.ok(release.includes(part), part);
  }
});

test("the native app is built for a release only when asked by hand", () => {
  const release = workflow("release.yml");
  assert.ok(release.includes("if: github.event_name == 'workflow_dispatch' && inputs.native"));
  assert.ok(release.includes("uses: ./.github/workflows/native-release.yml"));
});
