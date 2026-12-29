import { faults, type RustFault } from "./fault.ts";

type Changes = Parameters<typeof faults>[2];
const inTranscript = (file: string, changes: Changes) => faults("transcript", `uncut-core/src/transcript/${file}`, changes);
const inCaptions = (file: string, changes: Changes) => faults("captions", `uncut-core/src/${file}`, changes);

/** What someone who cuts by words, or reads the captions, would notice. */
export const SPOKEN_FAULTS: ReadonlyArray<RustFault> = [
  ...inTranscript("edges.rs", [
    ["the sound isn't listened to where a word ends", "let cap = word_end + most_extension(is_moment);", "let cap = word_end;"],
    ["a word starts at any sound before it", "let cap = word_start - most_extension(is_moment);", "let cap = word_start - SHORT_WORD_MOST;"],
    ["the last word of a sentence is cut short", "&& next - end >= SEGMENT_EDGE_GAP", "&& next - end >= 3.0 * SEGMENT_EDGE_GAP"],
  ]),
  ...inTranscript("pauses.rs", [
    ["a pause exactly as long as asked isn't one", "pause.end - pause.start >= least - 1e-9", "pause.end - pause.start > least"],
    ["a word loses its first frame at a cut", "(HEAD_SECONDS * fps - 1e-6).ceil().max(2.0)", "(HEAD_SECONDS * fps - 1e-6).floor().max(2.0)"],
  ]),
  ...inTranscript("fillers.rs", [
    ["a word that means something is a filler", "count > 1 || ends_clause", "true || ends_clause"],
    ["two words of a phrase are counted again", "taken = count;", "taken = 1;"],
  ]),
  ...inTranscript("scope.rs", [["a recording on a track of its own is read as Main", "if asked.is_main() || is_on_main(item) {", "if asked.is_main() {"]]),
  ...inTranscript("heard.rs", [
    ["a word is highlighted a frame late", "let from = local(first).floor().max(0.0);", "let from = local(first).ceil().max(0.0);"],
  ]),
  ...inTranscript("spans.rs", [
    ["a cut leaves a sliver of a word", "while first > 0 && self.is_sliver(first - 1) {", "while false && first > 0 {"],
    [
      "a margin is kept where the sound has stopped",
      "let is_measured = self.heard.is_end_measured[kept];",
      "let is_measured = false && self.heard.is_end_measured[kept];",
    ],
    ["the volume jumps at the new end of a clip", "kept.push(GainKey::new(end, GainCurve::new(Some(keys)).at(end)));", "kept.push(GainKey::new(end, 0.0));"],
    ["fades are longer than what is left", "if fade_in + fade_out <= item.duration {", "if fade_in.max(fade_out) <= item.duration {"],
  ]),
  ...inTranscript("cut.rs", [
    ["a short pause asked for is taken literally", "least.max(0.05)", "least"],
    ["a locked clip is cut", "target.item.locked == Some(true) || target.track.locked == Some(true)", "target.track.locked == Some(true)"],
  ]),
  ...inTranscript("whole.rs", [
    [
      "the words of a selection are cut one short",
      "let last = words.iter().map(|word| word.index).max();",
      "let last = words.iter().map(|word| word.index).min();",
    ],
  ]),
  ...inCaptions("captions/make.rs", [
    ["captions of a locked track are made again", "own.find(|spot| spot.is_locked())", "own.find(|spot| spot.item.locked == Some(true))"],
  ]),
  ...inCaptions("captions/edit.rs", [["a word past the last can be fixed", "index < self.words().len() as f64", "index <= self.words().len() as f64"]]),
  ...inCaptions("captions/cards.rs", [
    [
      "a card goes on through a pause",
      "let is_paused = silence >= self.settings.pause - SECONDS_SLACK;",
      "let is_paused = silence > self.settings.pause + 0.2;",
    ],
    ["a card starts on the last frame of the one before", "to = next.max(from + 1.0);", "to = (next + 1.0).max(from + 1.0);"],
  ]),
  ...inCaptions("captions/agent.rs", [
    ["an agent may name half a word", "(number.fract() == 0.0 && number >= 0.0).then_some(number)", "(number >= 0.0).then_some(number.floor())"],
  ]),
  ...inCaptions("subtitles/read.rs", [
    ["a cue that ends when it starts is kept", "if lines.is_empty() || end <= start {", "if lines.is_empty() || end < start {"],
    ["tenths of a second are read as thousandths", "{digits:0<3}", "{digits:0>3}"],
  ]),
  ...inCaptions("subtitles/decode.rs", [
    [
      "an old file's curly quotes are control characters",
      "letter.copied().unwrap_or(char::from(byte))",
      "letter.map_or(char::from(byte), |_| char::from(byte))",
    ],
  ]),
  ...inCaptions("subtitles/write.rs", [
    [
      "times are cut to a thousandth",
      "let milliseconds = round(frame * 1000.0 / fps).max(0.0) as u64;",
      "let milliseconds = (frame * 1000.0 / fps).max(0.0) as u64;",
    ],
    ["a WebVTT file has raw angle brackets", ".replace('<', \"&lt;\")", ""],
    ["cues over each other are written twice", "if last.to == from && last.text == text", "if false && last.to == from && last.text == text"],
  ]),
  ...inCaptions("subtitles/import.rs", [
    ["cues on one frame lose a text", "last.to = last.to.max(to);", "last.to = to;"],
    ["cues past the end make the video longer", "if from >= end {", "if false && from >= end {"],
  ]),
];
