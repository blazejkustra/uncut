import type { Family } from "../lib/cases.ts";

export interface Fault {
  readonly name: string;
  readonly family: Family;
  /** Under packages/core/src. */
  readonly file: string;
  readonly find: string;
  readonly replace: string;
  /** Why no case can catch it. */
  readonly unreachable?: string;
}

type Change = readonly [name: string, find: string, replace: string];

const faults = (family: Family, file: string, changes: ReadonlyArray<Change>): Array<Fault> =>
  changes.map(([name, find, replace]) => ({ name, family, file, find, replace }));

export const FAULTS: ReadonlyArray<Fault> = [
  {
    name: "split accepts frame 0",
    family: "edit",
    file: "timeline/apply-ops.ts",
    find: "if (op.at < 1 ||",
    replace: "if (op.at < 0 ||",
    unreachable: "validateOps refuses it first: edit-ops.schema.json gives split_item.at a minimum of 1, inside edit_sequence too",
  },
  ...faults("edit", "timeline/apply-ops.ts", [
    ["trim may leave 0 frames", "if (item.duration - frames < 1)", "if (item.duration - frames < 0)"],
    ["split accepts the item's end", "op.at >= item.duration", "op.at > item.duration"],
    ["split loses the box key on the cut", "second.keys = keys.filter((k) => k.frame >= op.at)", "second.keys = keys.filter((k) => k.frame > op.at)"],
    [
      "split loses the volume key on the cut",
      "second.gainKeys = keys.filter((k) => k.frame >= op.at)",
      "second.gainKeys = keys.filter((k) => k.frame > op.at)",
    ],
    ["fade in stays longer than the first half", "item.fadeIn = Math.min(item.fadeIn, item.duration)", "item.fadeIn = item.fadeIn"],
    ["second half keeps the transition", "delete second.transitionIn;", ""],
    ["a graphic lengthened at its start ignores its speed", "Math.round(frames * (item.speed ?? 1))", "frames"],
    ["a trim may start before the media", "if (item.in !== undefined && item.in < 0) throw", "if (false) throw"],
    ["volume keys lose their value at a trimmed start", "kept.some((k) => k.frame === 0) || kept.length === item.gainKeys.length ? kept", "true ? kept"],
    ["refusal text changed", 'would leave "${item.id}" empty', 'would empty "${item.id}"'],
    ["a move keeps the gap", "      delete item.gap;\n      if (target.role", "      if (target.role"],
    ["a roll trims only the first clip", '  trimItem(project, next, "start", frames);', ""],
    ["nesting drops the gap", "    ...(gap ? { gap } : {}),\n    ...(op.name", "    ...(op.name"],
    ["a sequence in use may be deleted", "  if (user) throw new EditError(`Sequence", "  if (false) throw new EditError(`Sequence"],
    ["a deleted track ignores its locked items", "for (const item of track.items) guard(track, item);\n      project.tracks", "project.tracks"],
    ["revision goes up by 2", "const revision = session.revision + 1;", "const revision = session.revision + 2;"],
    ["a locked section may change", 'if (locked) throw new EditError("The edit would', 'if (false) throw new EditError("The edit would'],
    ["the agent may change a locked item next door", "if (lockProblem) throw", "if (false) throw"],
    ["a stale base revision is accepted", "if (by.size) throw new EditConflict", "if (false) throw new EditConflict"],
    ["your own edits conflict", "|| authorOf(e) === me) continue", ") continue"],
    [
      "undo turn drops later edits that need the turn",
      "if (error instanceof EditError) throw new TurnDependency(e, error);",
      "if (error instanceof EditError) continue;",
    ],
    ["redo turn ignores later changes", "if (clash.length) throw", "if (false) throw"],
    ["springs aren't baked at a cut", "if (!hasSpringKeys(keys)) return keys;", "return keys;"],
  ]),
  ...faults("edit", "timeline/arrange/linkFollow.ts", [
    ["deleting a clip leaves its linked sound", '  const ops: Array<Op> = [{ op: "delete_item", item: item.id }];', "  const ops: Array<Op> = [];"],
    ["a linked sound doesn't slip", 'return frames ? [{ op: "slip_item", item: y.id, frames }] : [];', "return [];"],
    ["a linked sound ignores a new speed", "return speedOps(round, driver, lone, mate);", "return [];"],
    ["a linked trim is one frame off at the end", 'edge: "end", frames: ye - y1 }', 'edge: "end", frames: ye - y1 + 1 }'],
  ]),
  ...faults("edit", "timeline/locks.ts", [["the agent may unlock an item", "if (item.locked && !now.item.locked) return", "if (false) return"]]),
  ...faults("validate", "timeline/rules.ts", [
    ["touching items count as an overlap", "if (startOf(b) < startOf(a) + a.duration)", "if (startOf(b) <= startOf(a) + a.duration)"],
    ["overlap names the items the other way round", '`"${b.id}" overlaps "${a.id}"', '`"${a.id}" overlaps "${b.id}"'],
    ["a transition may be as long as the shorter clip", "Math.min(prev.duration, item.duration) / 2", "Math.min(prev.duration, item.duration)"],
    ["a looped clip runs out of media", "            !item.loop &&\n", ""],
    [
      "a key on the last frame is refused",
      "for (const k of item.keys ?? []) {\n        if (k.frame > item.duration)",
      "for (const k of item.keys ?? []) {\n        if (k.frame >= item.duration)",
    ],
    ["a transition over a gap is allowed", "else if (gapOf(item) > 0) errors", "else if (false) errors"],
    ["a clip may run past its media", "used > m.probe.frames + (isRamped", "used > m.probe.frames + 1 + (isRamped"],
  ]),
  ...faults("validate", "timeline/validate.ts", [
    ["duplicate ids pass", "if (seen.has(id)) errors", "if (false) errors"],
    ["two main tracks pass", "if (mains.length !== 1)", "if (mains.length < 1)"],
    ["module settings aren't checked", "if (!check(value ?? {})) {", "if (false) {"],
    ["scenes may overlap", "if (i > 0 && s.start < scenes[i - 1]!.end)", "if (false)"],
    ["a marker on the last frame is refused", "if (mk.frame > duration)", "if (mk.frame >= duration)"],
    ["prototype keys pass", "if (UNSAFE_KEYS.has(key)) errors", "if (false) errors"],
    ["an item may be renamed", 'if (op!.op === "update_item" && op!.set', "if (false && op!.set"],
    ["ducking under a missing track passes", "if (!trackIds.has(under))", "if (false)"],
  ]),
  ...faults("validate", "timeline/nesting.ts", [
    ["a sequence may play itself", "if (reachesItself(project, sequence.id)) {", "if (false) {"],
    ["a sequence item may run past its sequence", "if (used > length)", "if (used > length + 1)"],
  ]),
  ...faults("timeline", "timeline/timeline.ts", [
    ["the last frame is drawn twice", "if (f < span.from || f >= span.to) return;", "if (f < span.from || f > span.to) return;"],
    ["layers are drawn upside down", "of [...project.tracks].reverse()) {\n    if (track.hidden", "of [...project.tracks]) {\n    if (track.hidden"],
    ["hidden tracks are drawn", 'if (track.hidden || track.kind === "audio")', 'if (track.kind === "audio")'],
    ["a transition runs one frame ahead", "clamp((f - span.from) / (2 * span.half))", "clamp((f - span.from + 1) / (2 * span.half))"],
    ["a dip stays black after the cut", "1 - (f - dip.cut) / dip.half", "1"],
    ["captions make the video longer", 'if (item.type !== "captions") duration', "if (true) duration"],
    ["a graphic ignores its opacity", 'if (item.type === "graphic" && typeof', 'if (item.type === "text" && typeof'],
  ]),
  ...faults("timeline", "timeline/rules.ts", [["main clips ignore their gap", 'typeof item.gap === "number" && item.gap > 0 ? item.gap : 0', "0"]]),
  ...faults("timeline", "timeline/nesting.ts", [["a sequence's end leaves no gap", "    owed += item.duration - end;", ""]]),
  ...faults("timeline", "visual/spring.ts", [["springs are half as fast", "const w0 = Math.sqrt(k / m);", "const w0 = Math.sqrt(k / m) / 2;"]]),
  ...faults("timeline", "timeline/speedRamp.ts", [["speed ramps ignore a key's ease", "? (e as RampEase)", '? "linear"']]),
  ...faults("audio", "audio/audio.ts", [
    ["volume is off by a factor of two in dB", "10 ** (db / 20)", "10 ** (db / 10)"],
    ["the fade out runs from the wrong end", "clamp01((item.duration - local) / item.fadeOut)", "clamp01(local / item.fadeOut)"],
    ["a crossfade starts at the cut", "gain *= clamp01((local + half) / (2 * half))", "gain *= clamp01(local / (2 * half))"],
    ["mute loses to solo", "if (track.mixer?.mute) return false;", "if (track.mixer?.mute && !track.mixer?.solo) return false;"],
    ["a solo on a silent track silences the rest", "t.mixer?.solo === true && trackHasSound(project, t)", "t.mixer?.solo === true"],
    ["pan loses level in the middle", "if (p === 0) return { left: 1, right: 1 };", "if (p === 0) return { left: Math.SQRT1_2, right: Math.SQRT1_2 };"],
    ["a held clip keeps sounding", "if (heldPast(project, item, local)) return;", ""],
    ["looped sound doesn't wrap", "item.loop ? frames % length : length - 1", "length - 1"],
    ["linked sound ignores its clip's transition", "return linkedEdges(project).get(item.id) ?? {};", "return {};"],
    ["the track's volume is ignored", " + (track.mixer?.gainDb ?? 0) + duckDb", " + duckDb"],
  ]),
  ...faults("audio", "audio/ducking.ts", [
    [
      "ducking by 10 dB when nothing is set",
      "amountDb: clamp(p.amountDb, DUCK_DEFAULTS.amountDb, -40, 0)",
      "amountDb: clamp(p.amountDb, DUCK_DEFAULTS.amountDb + 2, -40, 0)",
    ],
    ["ducking starts at the speech", "frame: round4((s - attack) * fps), db: 0", "frame: round4(s * fps), db: 0"],
    ["muted speech still ducks", "&& t.id !== track.id && trackAudible(project, t))", "&& t.id !== track.id)"],
    ["short noises duck", "e - s >= DUCK_MIN_S - 1e-9", "true"],
  ]),
];
