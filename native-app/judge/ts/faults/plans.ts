import { faults, type RustFault } from "./fault.ts";

const inPlan = (file: string, changes: Parameters<typeof faults>[2]) => faults("plan", `uncut-core/src/plan/${file}`, changes);
const inSpeed = (file: string, changes: Parameters<typeof faults>[2]) => faults("speed", `uncut-core/src/plan/${file}`, changes);

/** What a hand would notice at the timeline, each in the module that plans it. */
export const PLAN_FAULTS: ReadonlyArray<RustFault> = [
  ...inPlan("shift.rs", [
    ["a clip changes slot by its start instead of its middle", "let middle = start + moved.duration / 2.0;", "let middle = start;"],
    ["a clip that leaves Main keeps the transition after it", "ops.extend(cut_left_by(&spot));", ""],
    ["the snap line shows where the item doesn't land", "let snapped = snapped.filter(|_| landing == start);\n        Ok(Move {", "Ok(Move {"],
    ["a new track for a picture goes over the text track", "lane + 1\n        })\n    }", "lane\n        })\n    }"],
  ]),
  ...inPlan("snap.rs", [["review notes don't pull", "targets.extend(notes.map(|note| note.frame));", "let _ = notes;"]]),
  ...inPlan("beats.rs", [["beats show however close they are", "pub const LEAST_BEAT_PIXELS: f64 = ", "pub const LEAST_BEAT_PIXELS: f64 = 0.0 * "]]),
  ...inPlan("trim.rs", [
    ["a start trims past its media", "earliest = (-spare", "earliest = (-2.0 * spare"],
    ["an edge trims through a volume key", "keys.chain(gain_keys).fold(0.0, f64::max)", "keys.fold(0.0, f64::max)"],
  ]),
  ...inPlan("group.rs", [
    ["a group moves past the start", "let mut shift = f64::max(wanted, -earliest);", "let mut shift = wanted;"],
    ["the others of a group trim by their own frames", "desk.trim(other, edge, moved, None)", "desk.trim(other, edge, by, None)"],
  ]),
  ...inPlan("slip.rs", [
    ["a slip pushes the picture the other way", "self.slip(item, -round(by))", "self.slip(item, round(by))"],
    ["a roll eats the whole next clip", "f64::min(next.duration - 1.0,", "f64::min(next.duration,"],
  ]),
  ...inPlan("split.rs", [
    [
      "linked items are each split twice",
      "if mates.any(|mate| kept.contains(mate.item.id.as_str())) {",
      "if false && mates.any(|mate| kept.contains(mate.item.id.as_str())) {",
    ],
  ]),
  ...inPlan("delete.rs", [
    ["a delete closes the gap on Main", "ops.extend(keep_places(spot.track, &gone));", "let _ = spot;"],
    ["a locked item moves to close up", "if spot.is_locked() {", "if false && spot.is_locked() {"],
  ]),
  ...inPlan("clipboard.rs", [
    [
      "pasted items stay linked to the originals",
      'item.insert("link".to_owned(), link.as_str().into());',
      'let _ = link; item.insert("link".to_owned(), old.link.clone().into());',
    ],
    ["a paste ignores what it pushes on Main", "if pushed == 0.0 {", "if pushed >= 0.0 {"],
  ]),
  ...inPlan("close_gap.rs", [
    ["a gap is still there on the frame of the next item", "gap.from <= frame && frame < gap.to", "gap.from <= frame && frame <= gap.to"],
  ]),
  ...inPlan("overlays.rs", [
    ["an overlay follows the start of its clip", "now.start + round(local).max(0.0)", "now.start + (frame - old.start).min(round(local)).max(0.0)"],
  ]),
  ...inPlan("put_on_main.rs", [["a part of another length is linked", "&& part.item.duration == picture.item.duration", ""]]),
  ...inPlan("replace.rs", [
    ["the piece starts at the media's first frame", '|fields| fields.number("in", with.media_from)', '|fields| fields.number("in", 0.0)'],
  ]),
  ...inSpeed("speed.rs", [
    ["speed is kept to a hundredth", "round(speed * 1000.0) / 1000.0", "round(speed * 100.0) / 100.0"],
    ["a sound runs past its media", "stock.fit(from, new, round(wanted).max(1.0));", "(from, round(wanted).max(1.0));"],
    ["a ramp keeps the clip's length", "let duration = f64::max(1.0, round(local_frame(keys, span)));", "let duration = item.duration;"],
    ["a reversed clip starts where it did", "let from = f64::max(0.0, (from_end + ROUNDING).floor());", "let from = item.in_frame.unwrap_or(0.0);"],
    [
      "a transition that no longer fits stops a new speed",
      "if spot.is_main() {\n            let around",
      "if false && spot.is_main() {\n            let around",
    ],
  ]),
];
