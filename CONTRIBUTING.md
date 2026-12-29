# Contributing to Uncut

Thanks for helping. Bug reports, fixes and plugins are all welcome. For anything bigger than a fix, open an issue first so we can agree on the shape.

## Setup

The app is in `native-app/`, a Rust workspace. You need an Apple silicon Mac with Xcode, Rust (through rustup, which takes the version from `native-app/rust-toolchain.toml`) and ffmpeg. For the agent, have Claude Code or Codex signed in; for transcription, `brew install whisper-cpp`.

```sh
cd native-app
cargo run --release -p uncut        # builds and opens the app
```

The website (`site/`, Next.js), the plugin SDK (`packages/plugin-sdk`) and the repo checks are TypeScript. They need Node 24 and pnpm:

```sh
corepack enable
pnpm install
pnpm site:dev                       # the website at localhost:3000
```

## Tests

Tests don't run on GitHub for the app, so run them on your Mac, in `native-app/`:

- `cargo test -p uncut-core`: the tests of one crate, while you work on it.
- `cargo xtask test`: the tests of all crates, side by side. Some start the programs in `judge/fakes`, so they need Node 24.
- `cargo xtask gate`: everything a change has to pass: formatting, clippy, all tests, and the judges, which compare the app's answers, pictures and sounds with recorded ones (`judge/FORMAT.txt`).

For TypeScript, at the root: `pnpm typecheck`, `pnpm lint`, `pnpm format:check` and `pnpm test:repo`, which GitHub runs on every pull request, and `pnpm test`, which also opens the website in Chrome.

New behaviour comes with a test. A visible change comes with a look at it in the app.

## Plugins

This is the full plugin guide. Uncut has a shorter one in Settings › Plugins › Read the guide.

### What a plugin is

A plugin is one folder with an `uncut.module.json` manifest. It adds things to Uncut (text looks, components, checks, filters, shader effects, skills) and can give the agent tools of its own.

- A data plugin (`"runtime": {"type": "data"}`) starts no program: Uncut reads its manifest, and draws its components with their scripts, which can do nothing but draw.
- A process plugin (`"runtime": {"type": "process"}`) is a program Uncut starts on the first call to one of its tools: a small MCP server over stdio, written in TypeScript with `@uncut/plugin-sdk`. It runs on the user's Node or Bun, and Uncut brings the SDK, so there's no package.json, node_modules or build step.
- Nothing a plugin adds shows, and none of its tools run, until the user allows it. The approval dialog says where it came from, what it adds and what it asks for.

Community plugins live in this repo, in `plugins/catalog/<id with dots as dashes>/`. Uncut's Settings › Plugins lists them as a marketplace. `plugins/bundled.json` names the few that ship installed and allowed; every other plugin is install-only.

### Start from one that works

In Uncut, open Settings › Plugins › Read the guide › Make one. Type who you are and a name, and pick one of two:

- a data plugin with a text look, a component, a filter, a shader effect, a check and a skill
- a process plugin with one tool for the agent

Uncut writes its files into a new folder, for you to change. The folder is the plugin's id with dots as dashes (`acme.promo-kit` in `acme-promo-kit`). Every contribution id starts with the id (`acme.promo-kit.headline`), and so do tool names (`acme_promo_kit_word_count`).

For more to read, `plugins/catalog/` has the Example kit (`uncut-example-kit`), a pack with checks (`taste-extra`), shader effects (`typegpu-effects`) and a process plugin (`uncut-link-import`).

### The manifest

`uncut.module.json` follows `spec/schema/module.schema.json`. The fields a plugin uses:

| | |
| --- | --- |
| manifest, apiVersion | Always `"uncut.module/0"` and `"uncut.module/1"`, the frozen plugin API. |
| id | `<you>.<what>`, unique in the repo. The folder is named after it. |
| kind | `pack` for a plugin that adds data; a process plugin uses what it is: `capture-source`, `analyzer`, `generator`, `effect`... |
| name, version, description | What the marketplace card shows. version is semver (`1.0.0`). |
| author, license | Who made it, and its licence (MIT, like Uncut, unless you have a reason). |
| runtime | `{"type": "data"}`, or `{"type": "process", "command": "node", "args": ["server.ts"], "timeoutSeconds": 120}`. One tool call may take timeoutSeconds (at most 1800). |
| capabilities | What it may touch, shown before the user allows it: `project:read`, `project:write`, `media:read`, `media:write`, `network`, `process:spawn`, `gpu`, `microphone`, `screen`, `api-key`. Ask only for what you use; a data plugin asks for none. |
| requires | A program it needs on PATH, with the command that installs it (`{"binary": "whisper-cli", "install": "brew install whisper-cpp"}`). |
| agentTools | A process plugin's tools for the agent: name, description (what the agent reads to decide) and inputSchema (a JSON Schema object). |
| contributes | What it adds: looks, components, rules, filters, shaders, skills (next section). At most 50 of each. |

### What a plugin can add

Every entry of `contributes` has an id `<plugin id>.<name>` (skills have a name instead). A project never depends on a plugin: what a user adds is copied into the project, so it keeps drawing after the plugin is removed.

| | |
| --- | --- |
| looks | Text looks in the Text tab and for the agent's insert_text: the built-in look block (size, weight, font, colour, align, x, y, w as fractions of the frame, background, stroke, shadow, animation). Example: Lower third in the Example kit. |
| components | Elements tiles: a script named after the component's id (`acme.promo-kit.badge.js`) whose default export draws one frame from the time, the frame's size and the params, with the parts that `uncut` exports (`row`, `text`, `ellipse`...). The params are a JSON Schema with defaults. The same input has to draw the same picture, in the preview and the export. The manifest also needs a `template`, HTML that Uncut 0.0.x draws. Example: Callout badge in the Example kit. |
| rules | Checks in the Checks tab and the agent's project_check: `max-words`, `banned-phrases`, `min-text-size`, `end-card`, or `process` (Uncut calls the plugin's own `check` tool with the project). Each has a title, a severity (warn or info) and a hint. Example: plugins/catalog/taste-extra. |
| filters | Colour looks for the Effects tab: the numbers Uncut's colour maths draws (mixer, mono, adjust, curve, split toning, fade). |
| shaders | GPU effects for the Effects tab: a WGSL function `effect(uv, t, size, p)` that gives a pixel's colour, with `frame(uv)` to read the clip's picture, and its params (number, color, bool). `source` and `export` have to be there and may name the TypeGPU function you wrote it as; Uncut doesn't read that file. Example: Spotlight in the Example kit; more in plugins/catalog/typegpu-effects. |
| skills | Instructions the agent follows when they fit, in the shape of a SKILL.md: name (what the user types after /), title, description (what the agent reads to know when it fits) and instructions. Names are shared by every plugin, and Uncut's own can't be taken. Example: /example-kit-lower-thirds. |
| agent tools | A process plugin's agentTools: the agent sees them once the plugin is allowed and calls them like Uncut's own. Example: the process plugin that Uncut makes for you. |
| process plugins | Plugins that run a program for Uncut itself, by their kind: an importer for links (plugins/catalog/uncut-link-import), a generator, or an analyzer. |

### The SDK (process plugins)

`@uncut/plugin-sdk` (packages/plugin-sdk/src/index.ts) is the whole contract: its types are the documentation. A server is a manifest and one handler per tool:

```ts
import { serve, text, ToolError, type ToolContext } from "@uncut/plugin-sdk";

serve({
  manifest: new URL("./uncut.module.json", import.meta.url),
  tools: {
    acme_promo_kit_word_count: async (args, { projectDir, signal, progress }: ToolContext) => {
      if (!projectDir) throw new ToolError("No project is open.");
      // read projectDir/project.json, do the work, report progress(1, 3) on long jobs
      return text("12 words", { words: 12 });
    },
  },
});
```

- `serve` answers initialize, ping and tools/list, dispatches tools/call, passes progress on, cancels a call when Uncut asks (its `signal` aborts) and exits when Uncut closes stdin.
- `ToolContext` gives `projectDir`, `captureDir` and `flowsDir` (by capability), `signal`, `progress(done, total, message)` and the raw `meta`.
- `text(body, structured?)`, `failure(body)` and `image(data, mimeType)` build answers; throw a `ToolError` to answer with an error the agent reads as is.
- A plugin returns data and never edits project.json. One declared exception: with `media:write`, a file written into captureDir and named in `structuredContent.uncut` (an UncutDeclaration) is imported, or replaces a clip's media.
- stdout carries only protocol messages; log to stderr. Code imports only `node:` built-ins, `@uncut/plugin-sdk` and its own `./files.ts`: nothing is installed for it.

### Installing and allowing

- Install copies the folder into Uncut's plugins folder; it runs nothing. The approval dialog follows: source, id, version, tools, what it adds and what it asks for.
- A data plugin says it runs no program. A process plugin says it runs with the user's rights. A plugin with skills says the agent follows them without asking.
- The approval is for that folder, command, capabilities and skills' text: a change to any of them asks again.
- Disable stops allowing it (nothing of it shows or runs); Remove deletes the copy. Plugins that ship with Uncut are always allowed.

### Testing it

```sh
/Applications/Uncut.app/Contents/MacOS/uncut check-plugin path/to/acme-promo-kit
# or, from a checkout, in native-app/:
cargo run -p uncut-server -- check-plugin ../plugins/catalog/acme-promo-kit
```

It loads the plugin as Uncut does when it is added, starts none of its programs, and says what is wrong: the manifest, ids and names that are taken, looks, components and checks that don't load, scripts that fail to draw, WGSL that doesn't compile, and missing files. `cargo test -p uncut-server --test all plugins` runs it on every plugin in the repo.

Then try it in Uncut: Settings › Plugins › Add, choose your folder, Allow, and use what it adds (the Text, Elements, Effects and Checks tabs, / in the composer for skills, or ask the agent to use a tool).

### Publishing to the catalog

- Open a pull request that adds only your folder under plugins/catalog/. A maintainer runs `check-plugin` and reads the code.
- Once merged, it's in the next Uncut's marketplace (Settings › Plugins), install-only.
- Whether a plugin ships installed is the maintainers' call: `plugins/bundled.json` lists those by id.
- To share a plugin outside the catalog, put the folder in a git repo: anyone can add it with Settings › Plugins › Add.

## Releases

1. Set the version in `native-app/Cargo.toml`, and write what's new in `native-app/packaging/notes/<version>.txt`.
2. `gh workflow run release.yml -f native=true` builds the app on GitHub, signs and notarizes it, and makes a draft release with its files. With `-f native_dry=true` it stops before the draft.
3. On the Mac with the update key, download the draft's files into a folder, then in `native-app/` run `cargo xtask release appcast <folder>`, which signs the update and writes `stable-appcast.xml`, and `cargo xtask release check <folder>`. Upload `stable-appcast.xml` to the draft.
4. Publish the draft. Installed apps find the update, and the Homebrew cask in the release goes to the [blazejkustra/homebrew-tap](https://github.com/blazejkustra/homebrew-tap) tap (with the `HOMEBREW_TAP_TOKEN` secret; without it the job only leaves a notice).

Each release also carries the last update files of Uncut 0.0.x, whose app looks for them in the newest release (`cargo xtask release carry` fetches them).

## Code style

- The app is Rust; the website, scripts and repo checks are TypeScript that Node runs as it is, so only erasable syntax (no enums, namespaces or parameter properties).
- Match the code around you: naming, comments, error messages.
- `cargo fmt` and `cargo clippy` for Rust, `pnpm format` (oxfmt) and `pnpm lint` (oxlint) for TypeScript. No source file goes over 1000 lines (`test/repo/file-size.test.ts`): split it into modules instead.
- Comments say why, not what. Messages users see are plain sentences that say what to do next.
- On-screen text never separates words with `·`, `•` or a lone `*`; use commas, line breaks or separate elements.
- Crates that the Linux server uses can't reach macOS ones (`cargo xtask check-deps`).
- Add dependencies only for a good reason. `cargo xtask licences` checks a crate's licence, and the app's notices list it by themselves. Anything else that ships goes into `THIRD_PARTY_NOTICES` by hand.
- Nothing personal in the repo: no home paths, emails, keys or footage (`test/repo/launch-hygiene.test.ts` checks it).

## Pull requests

- One change per PR, with tests, and `cargo xtask gate` passing (`pnpm test` for the website and TypeScript).
- Say what was broken, how you fixed it and what you checked, including what you didn't.
- Screenshots or a short recording for anything visible.

By contributing you agree that your work is released under the MIT licence (see LICENSE).
