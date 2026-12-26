import type { Item, Project, Track } from "../lib/core.ts";
import { mediaOf, type MediaId } from "./media.ts";

export interface SoundCase {
  readonly name: string;
  readonly feature: string;
  readonly project: Project;
  /** Kept pitch takes its pieces from other places than atempo, so it is compared by what is heard. */
  readonly isStretched?: boolean | undefined;
  /** Undefined leaves the mix as it is. */
  readonly targetLufs?: number | undefined;
}

export const NORMAL_LUFS = -14;
export const FRAMES = 180;
export const CANVAS = { width: 1920, height: 1080, fps: 30 } as const;

export const sound = (media: MediaId, more: Partial<Item> = {}): Item => ({ id: `${media}-item`, type: "audio", media, in: 0, start: 0, duration: FRAMES, ...more });
export const clip = (id: string, media: MediaId, more: Partial<Item> = {}): Item => ({ id, type: "clip", media, in: 0, duration: FRAMES, ...more });
export const track = (name: string, items: ReadonlyArray<Item>, mixer?: Track["mixer"]): Track => ({
  id: `${name}-track`,
  kind: "audio",
  name,
  items,
  ...(mixer ? { mixer } : {}),
});
export const main = (items: ReadonlyArray<Item>): Track => ({ id: "main", kind: "video", role: "main", name: "Main", items });

export function mix(name: string, uses: ReadonlyArray<MediaId>, tracks: ReadonlyArray<Track>, more: Partial<Project> = {}, feature = "audio.preview-mix"): SoundCase {
  const project = { format: "uncut/0", name, canvas: CANVAS, tracks, ...more, media: uses.map(mediaOf) } as Project;
  return { name, feature, project };
}
