import type { Family } from "../lib/cases.ts";

export interface RustFault {
  readonly name: string;
  readonly family: Family;
  /** Under native-app/crates. */
  readonly file: string;
  readonly find: string;
  readonly replace: string;
}

type Change = readonly [name: string, find: string, replace: string];

const faults = (family: Family, file: string, changes: ReadonlyArray<Change>): Array<RustFault> =>
  changes.map(([name, find, replace]) => ({ name, family, file, find, replace }));

export const RUST_FAULTS: ReadonlyArray<RustFault> = [
  ...faults("validate", "uncut-compat/src/number.rs", [
    ["large numbers are written in full", "ryu_js::Buffer::new().format(value).to_string()", 'format!("{value}")'],
  ]),
  ...faults("validate", "uncut-model/src/schema/evaluate.rs", [
    ["a text's length counts UTF-8 bytes", "let length = text.chars().count();", "let length = text.len();"],
    ["oneOf passes with any match", "matches_one = false;\n                break;", "break;"],
    ["a type checked before its keywords is never wrong", "if is_type_wrong && type_comes_first {", "if false {"],
    ["an exclusive minimum lets its limit pass", "|limit| value <= limit)", "|limit| value < limit)"],
    ["then isn't named", 'must match \\"{name}\\" schema', "must match {name} schema"],
    ["properties of a branch count as unevaluated", "Some(evaluated) => merge(track, evaluated),", "Some(_) => {}"],
    [
      "one message for all missing dependencies",
      "for _missing in needs.iter().filter(|need| !object.contains_key(*need)) {",
      "if needs.iter().any(|need| !object.contains_key(need)) {",
    ],
  ]),
  ...faults("validate", "uncut-model/src/validate/mod.rs", [
    ["allowed values aren't listed", 'IssueDetail::AllowedValues(values) => format!(" ({values})")', "IssueDetail::AllowedValues(_) => String::new()"],
  ]),
  ...faults("validate", "uncut-model/src/validate/ops.rs", [
    ["constructor is an allowed key", '["__proto__", "constructor", "prototype"]', '["__proto__", "__proto__", "prototype"]'],
  ]),
  ...faults("validate", "uncut-model/src/validate/project.rs", [
    ["a scene may be empty", "if scene.end <= scene.start {", "if scene.end < scene.start {"],
    ["the kinds of a module are listed with a comma", 'kinds.join(" or ")', 'kinds.join(", ")'],
    [
      "media in lists of props isn't checked",
      "for (index, item) in items.iter().enumerate() {\n                    self.check_media_references",
      "for (index, item) in items.iter().take(0).enumerate() {\n                    self.check_media_references",
    ],
    [
      "a transition's shortest length is allowed one less",
      "transition.duration < limits.min_frames.unwrap_or(1.0)",
      "transition.duration + 1.0 < limits.min_frames.unwrap_or(1.0)",
    ],
  ]),
  ...faults("validate", "uncut-model/src/timeline.rs", [
    ["clips may touch the last frame twice", "RAMP_SLACK } else { 0.0 }", "RAMP_SLACK } else { 1.0 }"],
    ["a transition needs handles on one side only", "previous.in_frame.unwrap_or(0.0) + previous.duration + needed > length", "false && length > 0.0"],
    ["a key may be one frame past the end", "|frame| *frame > item.duration)", "|frame| *frame > item.duration + 1.0)"],
  ]),
  ...faults("validate", "uncut-model/src/nesting.rs", [
    ["a loop of sequences isn't found", "if through.contains(&id) {\n        return true;", "if through.contains(&id) {\n        return false;"],
    ["a sequence item keeps its refused fields", "if !refused.is_empty() {", "if false {"],
  ]),
  ...faults("timeline", "uncut-core/src/layout.rs", [
    ["captions make the project longer", ".filter(|(item, _)| item.item_type != ItemType::Captions)", ".filter(|_| true)"],
  ]),
  ...faults("timeline", "uncut-core/src/span.rs", [
    ["a clip shows one frame too long", "(self.from..self.to).contains(&frame)", "(self.from..=self.to).contains(&frame)"],
    ["a transition ends too early", "frame - (self.to - 2.0 * overlap.half)", "frame - (self.to - 2.0 * overlap.half) + 1.0"],
    ["a clip's own move plays through its transition", "blends_in: into.is_some(),", "blends_in: false,"],
  ]),
  ...faults("timeline", "uncut-core/src/transition.rs", [
    ["a push moves the outgoing clip the wrong way", "exit: (-x, -y),", "exit: (x, y),"],
    ["a zoom out starts too large", "const ZOOM_OUT: f64 = 1.25;", "const ZOOM_OUT: f64 = 1.26;"],
  ]),
  ...faults("timeline", "uncut-core/src/clip_box.rs", [
    ["cover fits like contain", "Fit::Cover => across.max(down),", "Fit::Cover => across.min(down),"],
    ["a corner is rounder than its box", "radius.min(area.w / 2.0).min(area.h / 2.0)", "radius"],
    ["a transition's shift leaves the picture behind", "content: zoomed.content.moved(x, y),", "content: zoomed.content,"],
  ]),
  ...faults("timeline", "uncut-core/src/component.rs", [
    ["components keep their size on a small canvas", "f64::min(canvas.width, canvas.height) / DESIGN_SIDE", "canvas.width / DESIGN_SIDE"],
  ]),
  ...faults("timeline", "uncut-core/src/source.rs", [
    ["a loop starts over a frame late", "frames >= length && item.loops", "frames > length && item.loops"],
    ["a held clip shows a frame past its media", "=> length - 1.0,", "=> length,"],
    ["a reversed copy ignores the transition before it", "item.source_frames(-half(into))", "item.source_frames(0.0)"],
  ]),
  ...faults("timeline", "uncut-core/src/moves.rs", [
    ["a move out ends a frame late", "last_frame - at) / out.duration", "item.duration - at) / out.duration"],
    ["words leave from the last to the first", "Way::Out => count - 1 - word,", "Way::Out => word,"],
    ["a typewriter is a character ahead", "+ DUE) as usize", "+ 1.0) as usize"],
    ["a pop doesn't overshoot", "const PAST: f64 = 1.70158;", "const PAST: f64 = 0.0;"],
  ]),
  ...faults("timeline", "uncut-core/src/effects/motion.rs", [
    ["a pulse runs backwards", "0.5 - 0.5 * libm::cos", "0.5 + 0.5 * libm::cos"],
  ]),
  ...faults("timeline", "uncut-core/src/transcript.rs", [
    ["a word belongs to the clip that plays its start", "(word.start + word.end) / 2.0", "word.start"],
    ["words are heard in a reversed clip", "filter(|_| item.reverse != Some(true))", "filter(|_| true)"],
  ]),
  ...faults("timeline", "uncut-core/src/captions/cards.rs", [
    ["a card isn't closed up to the next", "const BRIDGE_SECONDS: f64 = 0.5;", "const BRIDGE_SECONDS: f64 = 0.0;"],
    ["a card holds into other footage", "to = to.min(*limit).max(from + 1.0);", "to = to.max(*limit).min(to);"],
    ["an abbreviation ends a sentence", "closed.ends_with(SENTENCE_ENDS) && !ABBREVIATIONS", "closed.ends_with(SENTENCE_ENDS) || ABBREVIATIONS"],
    ["a hidden word makes a pause", "heard_until = heard_until.max(heard.to);\n", ""],
  ]),
  ...faults("timeline", "uncut-core/src/links.rs", [
    ["old links aren't followed", "followed.contains(id).then_some(Link::To(id))", "None"],
  ]),
  ...faults("timeline", "uncut-maths/src/keys.rs", [
    [
      "a spring stops at the next key",
      "Pace::Spring(spring) => spring.value_at(",
      "Pace::Spring(_) if frame >= next.frame => 1.0,\n            Pace::Spring(spring) => spring.value_at(",
    ],
  ]),
  ...faults("timeline", "uncut-maths/src/ease.rs", [["easing in is quadratic", "Self::In => pow(share, 3.0),", "Self::In => pow(share, 2.0),"]]),
  ...faults("timeline", "uncut-model/src/speed.rs", [
    ["a ramp's ease doesn't count", "from.ease.area(share)", "Ease::Linear.area(share)"],
    ["a word in a ramp lands on the wrong frame", "source_frames + self.played_to(0.0);", "source_frames;"],
  ]),
];
