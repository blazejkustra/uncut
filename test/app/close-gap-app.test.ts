// D350 on the packaged app: a click in the gap between two V1 clips selects it (highlighted), ⌫
// closes it (the clip after it and its linked sound on A1 move left), ⌘Z brings it back, and the
// lane's right-click menu closes it too.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { Page } from "puppeteer-core";
import { launchApp, lockApps, unlockApps, type LaunchedApp, waitForWelcome } from "../helpers/app.ts";

const APP = resolve("dist/mac-arm64/Uncut.app/Contents/MacOS/Uncut");
const FAKE = resolve("test/helpers/fake-claude.ts");
const hasFfmpeg = !spawnSync("ffmpeg", ["-version"], { stdio: "ignore" }).error;
const skip = existsSync(APP) ? (hasFfmpeg ? false : "needs ffmpeg to make the talk") : `packaged app not built: run pnpm dist to create ${APP}`;

let root = "";
const apps = new Set<LaunchedApp>();
const out = (name: string) => resolve("test-output", name);
const revision = (page: Page) => page.$eval("[data-testid=saved]", (el) => Number(/revision (\d+)/.exec((el as HTMLElement).title)?.[1] ?? -1));

async function savedAfter(page: Page, after: number) {
  await page.waitForFunction(
    (r) => Number(/revision (\d+)/.exec(document.querySelector<HTMLElement>("[data-testid=saved]")!.title)?.[1] ?? -1) > r,
    { timeout: 10000 },
    after,
  );
  return revision(page);
}

const box = async (page: Page, selector: string) => (await (await page.$(selector))!.boundingBox())!;

/** The middle of the 45-frame gap after clip `a` on V1. */
async function gapPoint(page: Page) {
  const a = await box(page, '[data-testid=timeline-item][data-item="a"]');
  const ppf = a.width / 60;
  return { x: a.x + a.width + 22 * ppf, y: a.y + a.height / 2 };
}

before(async () => {
  if (skip) return;
  await lockApps();
  mkdirSync("test-output", { recursive: true });
  root = realpathSync(mkdtempSync(join(tmpdir(), "uncut-close-gap-")));
  execFileSync("ffmpeg", [
    ...["-v", "error", "-y", "-threads", "2"],
    ...["-f", "lavfi", "-i", "testsrc=size=320x240:rate=30:d=6", "-f", "lavfi", "-i", "sine=frequency=220:sample_rate=48000:d=6"],
    ...["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest", join(root, "Talk.mp4")],
  ]);
  const dir = join(root, "Gap.uncut");
  mkdirSync(dir);
  const probe = { frames: 180, fps: 30, width: 320, height: 240, hasAudio: true };
  writeFileSync(
    join(dir, "project.json"),
    JSON.stringify({
      format: "uncut/0",
      name: "Gap",
      canvas: { width: 1920, height: 1080, fps: 30 },
      media: [{ id: "m-talk", kind: "video", name: "Talk.mp4", path: join(root, "Talk.mp4"), probe }],
      tracks: [
        {
          id: "main",
          kind: "video",
          role: "main",
          name: "Main",
          items: [
            { id: "a", type: "clip", media: "m-talk", in: 0, duration: 60, mute: true, link: "link-a" },
            { id: "b", type: "clip", media: "m-talk", in: 90, duration: 60, gap: 45, mute: true, link: "link-b" },
          ],
        },
        {
          id: "audio",
          kind: "audio",
          name: "Audio",
          items: [
            { id: "as", type: "audio", media: "m-talk", in: 0, start: 0, duration: 60, link: "link-a" },
            { id: "bs", type: "audio", media: "m-talk", in: 90, start: 105, duration: 60, link: "link-b" },
          ],
        },
      ],
    }),
  );
  writeFileSync(join(root, "prompts.jsonl"), "");
  writeFileSync(join(root, "plan.json"), JSON.stringify([[{ text: "Noted." }]]));
});
after(async () => {
  for (const app of apps) await app.close();
  unlockApps();
  if (root) rmSync(root, { recursive: true, force: true });
});

test("close gap: click the gap and ⌫, the clip after it and its sound move left, ⌘Z, and the lane menu's Close gap", { skip, timeout: 180000 }, async () => {
  const dir = join(root, "Gap.uncut");
  const app = await launchApp({
    command: APP,
    env: {
      UNCUT_DATA_DIR: join(root, "data"),
      UNCUT_TEST_DIALOG: JSON.stringify([dir]),
      UNCUT_CLAUDE: FAKE,
      FAKE_PLAN: join(root, "plan.json"),
      FAKE_PROMPT_LOG: join(root, "prompts.jsonl"),
    },
  });
  apps.add(app);
  const { page } = app;
  type Saved = { tracks: Array<{ items: Array<{ id: string; start?: number; gap?: number }> }> };
  const item = (id: string) => (JSON.parse(readFileSync(join(dir, "project.json"), "utf8")) as Saved).tracks.flatMap((t) => t.items).find((i) => i.id === id)!;

  await waitForWelcome(page);
  await page.click("[data-testid=open-project]");
  await page.waitForSelector('[data-testid=timeline-item][data-item="b"]', { timeout: 15000 });

  // A click in the gap selects it: the highlight covers the 45 frames before b.
  const at = await gapPoint(page);
  await page.mouse.click(at.x, at.y);
  const gap = await page.waitForSelector("[data-testid=timeline-gap]", { timeout: 5000 });
  assert.deepEqual(await gap!.evaluate((el) => [(el as HTMLElement).dataset.from, (el as HTMLElement).dataset.to, (el as HTMLElement).dataset.next]), [
    "60",
    "105",
    "b",
  ]);
  await page.screenshot({ path: out("close-gap-selected.png") });

  // A click past the last clip (no gap there) clears it; a click in the gap selects it again.
  const b = await box(page, '[data-testid=timeline-item][data-item="b"]');
  await page.mouse.click(b.x + b.width + 40, at.y);
  await page.waitForFunction(() => !document.querySelector("[data-testid=timeline-gap]"), { timeout: 5000 });
  await page.mouse.click(at.x, at.y);
  await page.waitForSelector("[data-testid=timeline-gap]", { timeout: 5000 });

  let rev = await revision(page);
  await page.keyboard.press("Backspace");
  rev = await savedAfter(page, rev);
  assert.equal(item("b").gap, undefined, "b follows a straight on");
  assert.equal(item("bs").start, 60, "b's sound moved left with it");
  assert.equal(await page.$("[data-testid=timeline-gap]"), null, "the highlight is gone");
  await page.screenshot({ path: out("close-gap-closed.png") });

  await page.keyboard.down("Meta");
  await page.keyboard.press("KeyZ");
  await page.keyboard.up("Meta");
  rev = await savedAfter(page, rev);
  assert.deepEqual([item("b").gap, item("bs").start], [45, 105], "one ⌘Z brings the gap back");

  // Right-click in the gap: it's selected and the menu closes it.
  const again = await gapPoint(page);
  await page.mouse.click(again.x, again.y, { button: "right" });
  await page.waitForSelector("[data-testid=menu-close-gap]", { timeout: 5000 });
  assert.ok(await page.$("[data-testid=timeline-gap]"), "the right-clicked gap is highlighted");
  await page.click("[data-testid=menu-close-gap]");
  await savedAfter(page, rev);
  assert.deepEqual([item("b").gap, item("bs").start], [undefined, 60]);
});
