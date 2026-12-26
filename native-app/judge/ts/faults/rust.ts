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
];
