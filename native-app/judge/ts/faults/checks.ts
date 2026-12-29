import { faults, type RustFault } from "./fault.ts";

const inChecks = (file: string, changes: Parameters<typeof faults>[2]) => faults("checks", `uncut-checks/src/${file}`, changes);

/** At least one for each check, named "<check>: what is wrong". */
export const CHECK_FAULTS: ReadonlyArray<RustFault> = [
  ...inChecks("context.rs", [
    ["text-read-time: a second and a half is enough", "f64::max(2.0, word_count", "f64::max(1.5, word_count"],
    ["text-read-time: a longer text may run into the next", "next - end < extra ||", "false && next < extra ||"],
    ["font of the theme isn't looked up", "themed.map_or(token, String::as_str)", "token"],
    [
      "music-ducking: captions say nothing about speech",
      "speech: speech.chain(captioned).collect(),",
      "speech: speech.chain(captioned.filter(|_| false)).collect(),",
    ],
  ]),
  ...inChecks("rules/text.rs", [
    ["last-text-hold: two seconds are enough", "let needed = 3.0 * context.fps;", "let needed = 2.0 * context.fps;"],
    ["late-text: a text may start in the last two seconds", "text.start > context.end - closing", "text.start > context.end - closing / 2.0"],
    [
      "trailing-period: a locked text is changed",
      "(!text.is_locked()).then(|| Fix::new(summary, ops))\n}\n\npub(crate) fn filler_phrases",
      "Some(Fix::new(summary, ops))\n}\n\npub(crate) fn filler_phrases",
    ],
    ["crowded-text: three texts are fine", "const TEXTS_AT_ONCE: usize = 2;", "const TEXTS_AT_ONCE: usize = 3;"],
    ["crowded-text: a footnote counts", "if !context.is_footnote(text) {", "if true || !context.is_footnote(text) {"],
    ["one-typeface: the first family wins", "Reverse(face.texts.len())", "Reverse(face.texts.len().min(1))"],
    ["small-text: 26 px are enough", "const SMALLEST_SIZE: f64 = 28.0;", "const SMALLEST_SIZE: f64 = 26.0;"],
    ["text-edge: a text may touch the whole margin", "sides_too_close(context, text, margin / 2.0)", "sides_too_close(context, text, margin / 4.0)"],
  ]),
  ...inChecks("text.rs", [
    [
      "trailing-period: an abbreviation loses its period",
      "if !ends_with_abbreviation(&text[..start + period]) =>",
      "if true || !ends_with_abbreviation(&text[..start + period]) =>",
    ],
    ["dot-separators: a bullet becomes a comma", "Some(point) if index > 0 || starts_line => {", "Some(point) if index > 0 && starts_line => {"],
    [
      "dot-separators: a star between numbers is one between words",
      "if before.ends_with(is_digit) && after.starts_with(is_digit) {",
      "if false && before.ends_with(is_digit) && after.starts_with(is_digit) {",
    ],
    ["filler-phrases: only the first is named", "if !found.contains(&phrase) {", "if found.is_empty() {"],
  ]),
  ...inChecks("rules/motion.rs", [
    ["frame-one: a faint picture counts as shown", "const SEEN_OPACITY: f64 = 0.5;", "const SEEN_OPACITY: f64 = 0.0;"],
    ["one-speed: the first speed is the usual one", "(Reverse(items.len()), *speed != 1.0)", "(Reverse(items.len().min(1)), *speed != 1.0)"],
    ["same-entrance: four texts may share a move", "const SAME_ENTRANCES: usize = 3;", "const SAME_ENTRANCES: usize = 4;"],
    ["long-transition: a dip counts too", "overlaps(&transition.module) && transition.duration", "transition.duration"],
    ["blank-gap: a single empty frame counts", "let shortest = round(context.fps / 5.0);", "let shortest = 1.0;"],
  ]),
  ...inChecks("rules/framing.rs", [
    ["camera-framing: three pixels are the same place", "const SAME_FRAMING: f64 = 2.0;", "const SAME_FRAMING: f64 = 3.0;"],
    ["camera-framing: a clip with keys is moved", ".filter(|item| !is_keyed(item) && !is_locked(track, item))", ".filter(|item| !is_locked(track, item))"],
  ]),
  ...inChecks("rules/sound.rs", [
    ["silent: a muted track counts as heard", "lanes.any(|lane| lane.is_on && context.sounds(lane.track))", "lanes.any(|lane| context.sounds(lane.track))"],
    ["music-fades: a fade of volume keys doesn't count", "const SILENT_DB: f64 = -40.0;", "const SILENT_DB: f64 = -90.0;"],
    ["music-ducking: a voice after the music counts", ".any(|(_, end)| *end > from)", ".any(|(_, end)| *end > from - 90.0)"],
    ["sound: two in the same frame count once", "if last + 1 - first > busiest.len() {", "if last + 1 - first > busiest.len() + 1 {"],
    ["sound: an effect goes to the music's own level", "const FIXED_UNDER_DB: f64 = 9.0;", "const FIXED_UNDER_DB: f64 = 6.0;"],
    ["sound: a click on a text is fine", "let is_on_text = hit.iter().all(|event| event.is_text);", "let is_on_text = false;"],
    ["sound: slow music may have more cuts", "if cuts < 4 || pace", "if cuts < 6 || pace"],
  ]),
  ...inChecks("sound/events.rs", [["sound: a riser hits with its start", "SfxKind::Riser => (end - round(RISER_LEAD_SECONDS * fps), end + after),", ""]]),
  ...inChecks("sound/names.rs", [["sound: the bundled boom is a meme", 'const DRAMATIC_BOOM: &str = "dramatic-boom";', 'const DRAMATIC_BOOM: &str = "boom";']]),
  ...inChecks("sound/parts.rs", [
    ["sound: a long file named like an effect is one", "const LONGEST_EFFECT_SECONDS: f64 = 15.0;", "const LONGEST_EFFECT_SECONDS: f64 = 150.0;"],
  ]),
  ...inChecks("rules/canvas.rs", [["canvas-format: nearly 4:5 isn't", ".abs() < 0.01 {", ".abs() < 0.001 {"]]),
  ...inChecks("rules/brand.rs", [
    ["brand-colours: the kit's first colour is always nearest", "min_by_key(|other| distance(other))", "min_by_key(|other| distance(other).min(0))"],
    ["brand-colours: outlines may have any colour", 'for part in ["stroke", "background"] {', 'for part in ["background"] {'],
  ]),
  ...inChecks("rules/fonts.rs", [
    [
      "font-missing: a font the graphic brings is missing",
      "let mut seen: HashSet<_> = fonts.own.iter()",
      "let mut seen: HashSet<_> = fonts.own.iter().take(0)",
    ],
    ["font-missing: a text repeats what the theme's finding says", "|| is_themed(context, family) {", "|| false && is_themed(context, family) {"],
  ]),
  ...inChecks("rules/layout.rs", [
    ["layout-off-canvas: a box that is wholly outside counts", "if is_outside {", "if false && is_outside {"],
    ["layout-off-centre: three hundredths are near enough", "0.015..=0.12;", "0.03..=0.12;"],
    ["layout-word-overflow: capitals are as narrow", "const UPPER_WIDTH: f64 = 0.68;", "const UPPER_WIDTH: f64 = 0.56;"],
    ["layout-round-text-box: a circle counts", "|| is_circle {", "|| false && is_circle {"],
  ]),
  ...inChecks("run.rs", [
    ["checks.run: a plugin's rule doesn't replace the app's", "!plugins.clone().any(|rule| rule.id == *id)", "true"],
    ["checks.run: by frame before severity", "by_severity.then(frame(a).total_cmp(&frame(b)))", "frame(a).total_cmp(&frame(b)).then(by_severity)"],
    ["checks.run: rules a project turned off run", "let off = [disabled_rules(project), request.without];", "let off = [&[], request.without];"],
  ]),
  ...inChecks("switch.rs", [["checks.run: the project's other settings of checks go", 'checks.shift_remove("disabled");', "checks.clear();"]]),
  ...inChecks("plugin_answer.rs", [
    ["checks.run: a plugin may add any number of findings", "const MOST_FINDINGS: usize = 100;", "const MOST_FINDINGS: usize = 1000;"],
  ]),
];
