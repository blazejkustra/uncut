import { faults, type RustFault } from "./fault.ts";

type Changes = Parameters<typeof faults>[2];
const inInterchange = (file: string, changes: Changes) => faults("interchange", `uncut-core/src/interchange/${file}`, changes);

/** What someone would notice who opens the file in another editor, or opens another editor's file here. */
export const INTERCHANGE_FAULTS: ReadonlyArray<RustFault> = [
  ...inInterchange("edl.rs", [
    ["a dissolve starts in another part of the clip before it", "source_end: source.to,", "source_end: source.from,"],
    ["29.97 counts 29 frames a second", "(round(frames) as i64, round(fps) as i64)", "(round(frames) as i64, fps as i64)"],
  ]),
  ...inInterchange("fcpxml.rs", [
    ["what lies over a trimmed clip moves", "self.frame.time(source + clip.start - stretch.offset)", "self.frame.time(clip.start - stretch.offset)"],
    ["a file with # in its name isn't found", 'b";,/:@&=+$-_.!~*\'()"', 'b";,/:@&=+$-_.!~*\'()#"'],
  ]),
  ...inInterchange("part.rs", [["a slowed clip plays past the end of its file", "end.floor()\n        }", "self.item.duration\n        }"]]),
  ...inInterchange("read.rs", [
    ["footage with a timecode of its own plays another part", "(from - seconds(asset_start)).max(0.0)", "(from - 0.0 * seconds(asset_start)).max(0.0)"],
    ["a sequence that starts at one hour begins with a gap of an hour", "(seconds(Some(offset)) - timecode_start).max(0.0)", "seconds(Some(offset)).max(0.0)"],
  ]),
  ...inInterchange("xml.rs", [["a name with & breaks the file", "'&' => written.push_str(\"&amp;\"),", "'&' => written.push('&'),"]]),
  ...inInterchange("import.rs", [["gaps close", "let gap = (clip.start - end).max(0.0);", "let gap = (clip.start - end).clamp(0.0, 0.0);"]]),
];
