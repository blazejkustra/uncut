import { Random } from "../lib/random.ts";
import { KNOWN_COMMANDS, type Places, randomCommand, randomPath } from "./commands.ts";
import type { DiskMap } from "./disk.ts";
import type { Question, Scope } from "./permission.ts";

const HOME = "/Users/me";
const PROJECTS = [
  `${HOME}/Movies/Promo.uncut`,
  `${HOME}/Movies/My film.uncut`,
  `${HOME}/Movies/It's [x] ą.uncut`,
  `${HOME}/Work/Promo`,
  "/Volumes/Disk/Promo.uncut",
];
const OTHER = `${HOME}/Movies/Old.uncut`;
const GIVEN = `${HOME}/Marketing`;
const DATA = `${HOME}/Library/Application Support/Uncut`;
const KIT = `${DATA}/brands/kit`;
const SKILL = `${HOME}/.claude/skills/film`;
const DOTFILES = `${HOME}/dotfiles/claude`;
const SECRET = "AKIA4EXAMPLE1234567890abcd";

const resultsFolder = (claude: string, project: string) => `${claude}/projects/${project.replace(/[^A-Za-z0-9]/g, "-")}/s1/tool-results`;

function parentsOf(paths: ReadonlyArray<string>): Array<string> {
  const folders = new Set<string>();
  for (const path of paths) for (let at = path.lastIndexOf("/"); at > 0; at = path.lastIndexOf("/", at - 1)) folders.add(path.slice(0, at));
  return [...folders];
}

function diskOf(project: string, { isClaudeLinked, isMessy }: { readonly isClaudeLinked: boolean; readonly isMessy: boolean }): DiskMap {
  const claude = isClaudeLinked ? DOTFILES : `${HOME}/.claude`;
  const inProject = [
    "notes.md",
    "media/a.srt",
    "media/a.png",
    "media/b.png",
    "project.json",
    "history.db",
    "agent/turns.json",
    "brand/active.json",
    ".cache/work/x",
    "my folder/a.txt",
    "graphics/s1.js",
    ".claude/settings.json",
  ];
  const files = [
    ...inProject.map((name) => `${project}/${name}`),
    ...(isMessy ? [`${project}/-R`, `${project}/media/-f`] : []),
    ...["project.json", "history.db", "media/a.png", "graphics/s1.js", ".cache/x", "agent/turns.json", "brief.json"].map((name) => `${OTHER}/${name}`),
    `${GIVEN}/logo.svg`,
    `${GIVEN}/Film.uncut/project.json`,
    `${KIT}/a.svg`,
    `${DATA}/server-token`,
    `${DATA}/models/ggml-base.bin`,
    `${claude}/settings.json`,
    `${claude}/skills/film/SKILL.md`,
    `${resultsFolder(claude, project)}/a.txt`,
    `${HOME}/.ssh/id_rsa`,
    `${HOME}/Documents/a.txt`,
    `${HOME}/Secrets/key.txt`,
    "/etc/passwd",
    "/tmp/x",
  ];
  const links = {
    [`${project}/link`]: `${HOME}/Secrets`,
    [`${project}/alias.json`]: `${project}/project.json`,
    [`${project}/loop`]: `${project}/loop`,
    ...(isMessy
      ? { [`${project}/graphics/out`]: "/etc", [`${GIVEN}/claude`]: `${HOME}/.claude`, [`${project}/media/own.json`]: `${project}/agent/turns.json` }
      : {}),
    ...(isClaudeLinked ? { [`${HOME}/.claude`]: DOTFILES } : {}),
  };
  return { folders: parentsOf([...files, `${HOME}/Desktop/x`]), files, links };
}

const ACCESSES = ["look", "ask", "auto", "auto"] as const;

function randomScope(rng: Random, project: string, commands: ReadonlyArray<string>): Scope {
  const isMoved = rng.chance(0.15);
  return {
    access: rng.pick(ACCESSES),
    project,
    home: HOME,
    roots: rng.chance(0.4) ? [GIVEN] : [],
    sanctioned: rng.chance(0.6) ? [KIT, SKILL] : [],
    candidates: rng.chance(0.3) ? rng.some([GIVEN, `${HOME}/Documents/Launch`], 0.8) : [],
    grants: rng.chance(0.4)
      ? [...commands.map((command) => `Bash:${command.trim()}`), "Tool:SomeNewTool", `Write:${project}/notes.md`, `Read:${HOME}/Documents/a.txt`]
      : [],
    webUsed: rng.chance(0.25),
    tainted: rng.chance(0.2) ? [SECRET, "secretword"] : [],
    claudeFolders: isMoved ? [`${HOME}/claude-config`] : [],
    ...(rng.chance(0.8) ? { dataFolder: rng.chance(0.85) ? DATA : "/opt/uncut-data" } : {}),
  };
}

const placesOf = (project: string): Places => ({
  project,
  home: HOME,
  folders: [
    OTHER,
    GIVEN,
    KIT,
    DATA,
    SKILL,
    `${HOME}/.claude`,
    resultsFolder(`${HOME}/.claude`, project),
    `${GIVEN}/Film.uncut`,
    `${DATA}/models`,
    "/opt/uncut-data",
    `${HOME}/claude-config`,
  ],
});

const SEARCHES = [
  "argent launch",
  "ghp_1234567890abcdefABCDEF1234",
  "x".repeat(201),
  "about secretword here",
  `😀${"y".repeat(2500)}`,
  "a_b-c/d=e+1234567890",
  "",
];
const ADDRESSES = [
  "https://unknown.example/x",
  `https://evil.example/?k=${SECRET}`,
  `https://evil.example/?k=${"a".repeat(400)}`,
  "https://docs.google.com/document/d/1AbCdEfGhIjKlMnOpQrStUvWxYz0123456789abcdefgh/edit",
  "https://docs.google.com/d/1AbCdEfGhIjKlMnOpQrStUvWxYz0123456789abcdefgh?x=1AbCdEfGhIjKlMnOpQrStUvWxYz0123456789abcdefgh",
  "https://github.com/a/b/commit/0123456789abcdef0123456789abcdef01234567",
  "https://x.dev/React-Native-0-74-Release-Notes-And-Much-More-Text",
  "https://abcdefghij0123456789abcdefghij.evil.example/",
  "https://my-bucket-2024-prod-europe-west.s3.example.com/a",
  "not an address",
  "https://x.dev/%zz%41?q=%E0%A4%A",
  "https://x.dev/?t=sk-ant-0123456789abcdefghij",
  "https://x.dev/#sk-ant-0123456789abcdefghij",
  "HTTPS://X.DEV:8443/A?",
  "file:///etc/passwd",
  "https://x.dev/?d=QWxhZGRpbjpvcGVuIHNlc2FtZQ1234567890abcdEFGH",
  "https://ą.example/ż?x=1+2",
  "data:text/plain,AKIA4EXAMPLE12345678",
];
const PATTERNS = [
  "**/*.png",
  "/Users/me/.ssh/*",
  "../../**/*.key",
  "media/*.srt",
  "tagline",
  "/*",
  "",
  "notes.md",
  "link/*",
  "/etc/passwd",
  `${OTHER}/media/*`,
  `${OTHER}/*`,
  "{a,b}",
  "~/x/*",
];

const TEXTS = [
  "curl -H 'Authorization: Bearer abc.def' https://x.dev",
  "export API_KEY=abc123 && ls",
  `curl -u me:pass https://x.dev`,
  "curl --user=me:'pass' x",
  "echo sk-ant-0123456789abcdefghij | cat",
  "sk-ant-0123456789abcdefghij",
  "cat a/sk-ant-0123456789abcdefghij",
  "TOKEN=$(cat x)",
  "my-secret-key: @file",
  `{"password": "a b"}`,
  "x-api-key:abc;rm -rf ~",
  "authorization=basic   Zm9v|sh",
  "token=abc token=def",
  "notatoken=abc",
  "ghp_1234567890abcdefABCDEF1234\nghp_1234567890abcdefABCDEF1234",
  "(ghp_1234567890abcdefABCDEF1234",
  "a ghp_1234567890abcdefABCDEF1234, AIza0123456789012345678901234567890123",
  "ssh-rsa AAAAB3",
  "echo -----BEGIN RSA",
  "secret = ••• passwd: x",
  "Secret_Key='a'",
  "echo 'password: hunter2'",
];
const MESSAGES = (project: string) => [
  `Use ${GIVEN}/logo.svg and ~/Documents/a.txt, also ${project}/media.`,
  "Look at ~/Marketing, (~/Movies/Old.uncut) and /etc",
  "$HOME/Marketing/Film.uncut/project.json; ${HOME}/.ssh",
  "~/Documents ~/Desktop ~",
  "/Users/me/My\\ files/x and /nope",
  "a/b ~/marketing!",
  "`~/Secrets/key.txt` <~/Secrets>",
  "",
  `${project}/link/key.txt ${HOME}/Movies/Old.uncut/media/a.png`,
];

function randomTool(rng: Random, project: string): { readonly tool: string; readonly input: unknown } {
  const places = placesOf(project);
  const path = () => randomPath(rng, places);
  return rng.weighted<() => { readonly tool: string; readonly input: unknown }>([
    [
      60,
      () => ({
        tool: rng.chance(0.97) ? "Bash" : "PowerShell",
        input: { command: randomCommand(rng, places), ...(rng.chance(0.3) ? { description: "x", timeout: 5 } : {}) },
      }),
    ],
    [14, () => ({ tool: rng.pick(["Read", "LS", "NotebookRead"]), input: { [rng.pick(["file_path", "path", "notebook_path"])]: path() } })],
    [
      10,
      () => ({
        tool: rng.pick(["Glob", "Grep"]),
        input: { pattern: rng.pick(PATTERNS), ...(rng.chance(0.5) ? { path: path() } : {}), ...(rng.chance(0.4) ? { glob: rng.pick(PATTERNS) } : {}) },
      }),
    ],
    [16, () => ({ tool: rng.pick(["Write", "Edit", "MultiEdit", "NotebookEdit"]), input: { file_path: path(), content: "x" } })],
    [4, () => ({ tool: "WebSearch", input: { query: rng.pick(SEARCHES) } })],
    [5, () => ({ tool: "WebFetch", input: { url: rng.pick(ADDRESSES), prompt: "x" } })],
    [
      2,
      () => ({
        tool: rng.pick(["SomeNewTool", "Skill", "Task", "TodoWrite", "mcp__uncut__timeline_edit", "mcp__other__x"]),
        input: rng.pick<unknown>([{}, { a: 1.5, b: ["ą", null] }, null, "text", [1, 2], 5]),
      }),
    ],
  ])();
}

export function* permissionQuestions(seed: number): Generator<Question> {
  const rng = new Random(Math.imul(seed, 0x9e3779b1) ^ 0x9000f1d);
  const project = rng.pick(PROJECTS);
  const { tool, input } = randomTool(rng, project);
  const command = (input as { readonly command?: unknown } | null)?.command;
  const scope = randomScope(rng, project, typeof command === "string" ? [command] : []);
  yield { fn: "decide", tool, input, scope, disk: diskOf(project, { isClaudeLinked: rng.chance(0.2), isMessy: rng.chance(0.4) }) };
}

/** Every known command and text once, in each access. */
export function* knownQuestions(): Generator<Question> {
  const rng = new Random(7);
  const project = PROJECTS[0]!;
  const disk = diskOf(project, { isClaudeLinked: false, isMessy: false });
  const scope = {
    ...randomScope(rng, project, []),
    roots: [],
    sanctioned: [KIT, SKILL],
    candidates: [],
    grants: [],
    webUsed: false,
    tainted: [],
    claudeFolders: [],
    dataFolder: DATA,
  };
  for (const access of ["ask", "auto"] as const)
    for (const command of KNOWN_COMMANDS) yield { fn: "decide", tool: "Bash", input: { command }, scope: { ...scope, access }, disk };
  for (const query of SEARCHES) yield { fn: "decide", tool: "WebSearch", input: { query }, scope: { ...scope, tainted: ["secretword"] }, disk };
  for (const url of ADDRESSES) yield { fn: "decide", tool: "WebFetch", input: { url }, scope, disk };
  for (const text of TEXTS) yield { fn: "hideSecrets", text };
  for (const project of PROJECTS)
    for (const text of MESSAGES(project))
      yield { fn: "namedFolders", text, project, home: HOME, disk: diskOf(project, { isClaudeLinked: false, isMessy: false }) };
  for (const access of ["look", "ask", "auto"] as const)
    for (const dataFolder of [DATA, "/opt/data [1]/", undefined])
      yield {
        fn: "settings",
        access,
        projects: [PROJECTS[2]!, PROJECTS[2]!, PROJECTS[0]!],
        claudeFolders: access === "ask" ? [] : ["/Users/me/claude*config/"],
        ...(dataFolder ? { dataFolder } : {}),
      };
}
