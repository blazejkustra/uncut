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
  ...faults("audio", "uncut-core/src/sound/level.rs", [
    ["silence starts below its level", "if db <= SILENCE_DB {", "if db < SILENCE_DB {"],
    ["a pan follows a straight line", "[1.0, (SQRT_2 * libm::sin(angle)).min(1.0)]", "[1.0, pan + 1.0]"],
    ["volume keys count from the next key", "partition_point(|(frame, _)| *frame < local)", "partition_point(|(frame, _)| *frame <= local)"],
  ]),
  ...faults("audio", "uncut-core/src/sound/mixer.rs", [
    ["a ramped clip keeps its sound", "&& item.speed_curve().is_none();", ";"],
    ["solo undoes a mute", "!is_muted(track) && (!is_solo || is_soloed(track))", "is_soloed(track) || (!is_muted(track) && !is_solo)"],
    ["a solo on a silent track counts", "*has_sound && is_soloed(track)", "is_soloed(track)"],
    ["the soloed tracks are named when all are muted", "let are = if names.len() == 1", "let are = if names.is_empty()"],
  ]),
  ...faults("audio", "uncut-core/src/sound/volume.rs", [
    ["a linked sound fades where its clip has a cut of its own", "start == mate.start && has_media_before", "has_media_before"],
    ["a linked sound plays past its media", "length.is_none_or(|length| end + needed <= length)", "length.is_none_or(|length| end <= length)"],
    ["a slipped sound plays from before its media", "item.in_frame.unwrap_or(0.0) >= needed", "needed >= 0.0"],
    ["clips fade apart at a crossfade", "before: half,\n                length: 2.0 * half,", "before: half,\n                length: half,"],
    ["the track's volume is ignored", "+ keys_db + self.track_db", "+ keys_db"],
    ["the last of two keys on the last frame counts past the end", "local.max(0.0).min(self.duration)", "local"],
    ["a fade out ends a frame early", "self.duration - local)", "self.duration - 1.0 - local)"],
  ]),
  ...faults("audio", "uncut-core/src/sound/timeline.rs", [
    ["a held clip keeps sounding", "if sound.is_held(item, local) {", "if false {"],
    ["the pan goes by without the master volume", "* master_gain(project);", ";"],
  ]),
  ...faults("audio", "uncut-core/src/sound/envelope.rs", [
    ["speech is measured from the loudest window", "level_above(0.9)", "level_above(0.999)"],
    ["quiet parts don't lift the threshold", "const ABOVE_FLOOR_DB: f64 = 10.0;", "const ABOVE_FLOOR_DB: f64 = 0.0;"],
  ]),
  ...faults("audio", "uncut-core/src/sound/ducking.rs", [
    ["muted speech ducks", "track != self.track && self.sounds.mixer.is_on(track)", "track != self.track"],
    ["the sound linked to a key clip doesn't duck", "sounds.extend(linked);", ""],
    ["a click ducks", "const SHORTEST: f64 = 0.05;", "const SHORTEST: f64 = 0.0;"],
    ["a pause between words lifts the duck", "const HOLD: f64 = 0.3;", "const HOLD: f64 = 0.1;"],
    ["ducks overlap", "HOLD.max(attack + release)", "HOLD"],
    ["a duck comes after the speech", "(from - attack, 0.0)", "(from, 0.0)"],
    ["a bypassed ducking works", "entry.module == DUCK && entry.bypass != Some(true)", "entry.module == DUCK"],
    ["silent speech ducks", "&& sound.volume.at(local, 0.0) > 0.0", ""],
    ["an unmeasured media isn't reported", "missing.insert(media.clone());", ""],
  ]),
  ...faults("apply", "uncut-core/src/edit/cut.rs", [
    ["a still image gets a moment of its media", "!media.is_some_and(Part::is_image)", "true || media.is_some_and(Part::is_image)"],
    ["an item can be trimmed to nothing", "if item.duration - frames < 1.0 {", "if item.duration - frames < 0.0 {"],
    ["a trimmed start keeps its place", "*start += frames;", "*start += 0.0;"],
    ["a ramp's in point is rounded to the nearest frame", "(played + RAMP_SLACK).floor()", "round(played)"],
    ["a graphic trimmed at its start keeps no skips", ".filter(|skip| skip.at <= local)", ".filter(|skip| skip.at < 0.0 * local)"],
    ["a trimmed start drops the volume there", "if !has_first && kept.len() < keys.len() {", "if false {"],
    ["a split puts no volume key on the cut", "keys.push(GainKey::new(at, level));", ""],
    ["the second half of a split keeps the transition", "second.transition_in = None;", ""],
    ["the second half of a split keeps the gap", "second.gap = None;", ""],
    ["the second half of a split fades in again", "second.fade_in = None;", ""],
    ["the second half of a split begins with the first", "item.start.map(|start| start + at)", "item.start"],
    ["a split loops by its first half", 'slot("loop", first.duration.min(second.duration))', 'slot("loop", first.duration)'],
    ["a cut ramp loses the key before the cut", "first.saturating_sub(1)", "first"],
    ["a skip on the cut goes to both halves", "skips.iter().filter(|skip| skip.at > from)", "skips.iter().filter(|skip| skip.at >= from)"],
    ["a slip has no limit before its media", "(-item.local_frame(-in_of(item))).floor()", "1e9"],
  ]),
  ...faults("apply", "uncut-core/src/moves.rs", [["what is at rest in a look sits a pixel low", "dy: 0.0,", "dy: 1.0,"]]),
  ...faults("apply", "uncut-core/src/edit/cut_keys.rs", [
    ["springs are cut as if every canvas had 30 fps", "rounded(curve.at(frame, fps))", "rounded(curve.at(frame, DEFAULT_FPS))"],
    ["an eased move is cut in one place only", "let mut frame = from.frame + 1.0;", "let mut frame = to.frame;"],
    ["springs are cut without keys", "if at <= first || at >= end {", "if true || at <= first || at >= end {"],
    ["keys on a spring keep their ease", "key.ease = Some(KeyEase::Linear);", ""],
  ]),
  ...faults("apply", "uncut-core/src/edit/loops.rs", [
    ["the pieces of one item loop at their own pace", "pieces.duration = pieces.duration.min(duration);", ""],
  ]),
  ...faults("apply", "uncut-core/src/edit/stage.rs", [
    ["an item moved to the main track goes to its end", "insert_at(&mut target.items, op.index, part);", "insert_at(&mut target.items, None, part);"],
    ["a locked item can't take a gap", 'key == "locked" || key == "gap"', 'key == "locked"'],
    ["a cut rolls over a gap", "next.filter(|next| gap_of(next) == 0.0)", "next.filter(|next| gap_of(next) >= 0.0)"],
    ["a moved item keeps its gap", "        item.gap = None;\n", ""],
    ["a moved item keeps its transition", "item.transition_in = None;", ""],
    ["an item moves to a locked track", "guard_track(&self.tracks[target])?;", ""],
    [
      "a locked item goes with its track",
      "            guard(track, item)?;\n        }\n        self.tracks.retain",
      "        }\n        self.tracks.retain",
    ],
  ]),
  ...faults("apply", "uncut-core/src/edit/ops.rs", [
    ["a media in the props of an element isn't used", "|| props.any(|props| refers_to(props, id))", ""],
    ["motion blur is replaced as a whole", "Some(Value::Object(blur)) => blur.clone(),", "Some(Value::Object(_)) => Object::new(),"],
    ["a reopened note stays resolved", 'note.shift_remove("resolved");', ""],
  ]),
  ...faults("apply", "uncut-core/src/edit/nest.rs", [
    ["a nested run keeps its first gap", "Arc::make_mut(&mut items[0]).gap = None;", ""],
    ["a sequence that plays twice is unnested", "&& uses.count() == 1", "&& uses.count() > 0"],
    [
      "the sequence of a locked item can be edited",
      "if item.sequence() == Some(&op.sequence) {",
      "if false && item.sequence() == Some(&op.sequence) {",
    ],
  ]),
  ...faults("apply", "uncut-core/src/edit/locks.rs", [
    ["a locked item can be linked anew", ".or_else(|| self.relinked(item))", ""],
  ]),
  ...faults("apply", "uncut-core/src/edit/sections.rs", [
    ["the agent can unlock a section", "if actor == Actor::Agent\n", "if false && actor == Actor::Agent\n"],
  ]),
  ...faults("apply", "uncut-core/src/edit/inert.rs", [
    ["keys an item had already are refused", "|| self.has(keys)", ""],
  ]),
  ...faults("edit", "uncut-core/src/arrange/follow.rs", [
    ["a linked sound stays when its clip goes", "ChangeKind::Deleted => self.delete(mate),", "ChangeKind::Deleted => Ok(Vec::new()),"],
    ["an item edited alone takes its mates along", "(solo == Some(true)).then_some", "(false && solo == Some(true)).then_some"],
    ["a locked mate goes along", "round.is_unchanged(placed) && !placed.is_locked()", "round.is_unchanged(placed)"],
    ["a mate grows past the end of its media", "f64::min(to, end + after)", "to"],
    ["the mates of what a moved main item moves stay", "const ROUNDS: usize = 4;", "const ROUNDS: usize = 1;"],
    ["a mate slips by the frames of the media", "by / speed_of(self.driver)", "by"],
    ["a mate keeps its distance when the speed changes", "number::round(offset * ratio)", "offset"],
    ["an edge that was trimmed alone jumps to the clip's", "if start == driver_start {", "if true {"],
  ]),
  ...faults("edit", "uncut-core/src/arrange/round.rs", [
    ["an item that lost its place starts at 0", "starts.insert(item.id.clone(), f64::NAN);", ""],
  ]),
  ...faults("edit", "uncut-core/src/arrange/spans.rs", [
    ["the parts of a cut clip keep one link", 'PieceLink::New(unique_id("link", &mut taken.links))', "PieceLink::Kept"],
    ["a part with another media keeps its link", "span.link = if span.is_foreign {\n            PieceLink::Cleared", "span.link = if span.is_foreign {\n            PieceLink::Kept"],
  ]),
  ...faults("edit", "uncut-core/src/arrange/gaps.rs", [["a transition stays over a changed cut", "|| follows_another", ""]]),
  ...faults("edit", "uncut-core/src/arrange/retime.rs", [
    ["volume keys stay when the speed changes", 'set.insert("gainKeys".to_owned(), keys.collect::<Vec<_>>().to_value());', "drop(keys);"],
  ]),
  ...faults("edit", "uncut-core/src/links.rs", [["an old link with something locked is converted", "|| members.iter().any(Placed::is_locked)", ""]]),
  ...faults("edit", "uncut-core/src/edit/turns.rs", [
    ["what an edit changes beside its item is no conflict", "mine.extend(ops.iter().flat_map(|op| touched_beside(project, op)));", ""],
    ["an author is in conflict with their own edits", "edit.revision > since && edit.author() != author", "edit.revision > since"],
    ["the edits made again after a turn share no loops", "apply_after(&mut loops, base", "apply_after(&mut SharedLoops::default(), base"],
    ["undoing a turn may change a locked section", "if changed.is_some() {", "if false && changed.is_some() {"],
    ["a turn is put back over later edits", "if !clash.is_empty() {", "if false && !clash.is_empty() {"],
  ]),
  ...faults("edit", "uncut-store/src/session/edit.rs", [
    ["each edit of a turn is a step of undo", "if turn_id.is_some() && turn_id ==", "if false && turn_id =="],
    ["an edit may build on a revision to come", "filter(|base| *base > self.revision)", "filter(|base| *base > self.revision + 1)"],
    ["a dry run changes the project", "is_some_and(|agent| agent.is_dry_run)", "is_some_and(|_| false)"],
    ["an agent isn't told of an undo", "|change| change.revision > base);", "|change| change.revision > base + 1);"],
    [
      "a key without effect is refused before a change it didn't see",
      "self.refuse_unseen_changes(edit.base_revision, agent_id)?;\n            self.refuse_inert_fields(&ops)?;",
      "self.refuse_inert_fields(&ops)?;\n            self.refuse_unseen_changes(edit.base_revision, agent_id)?;",
    ],
  ]),
  ...faults("edit", "uncut-store/src/session/mod.rs", [
    ["an edit after an undone turn joins its step", "fn finish_turn(&mut self, label: &str) {\n        self.joined_turn = None;", "fn finish_turn(&mut self, label: &str) {"],
    ["a new edit keeps what redo would do", "cursor.future.clear();", ""],
    ["undo leaves nothing to redo", "cursor.future.push(self.revision);", ""],
  ]),
  ...faults("timeline", "uncut-core/src/nesting.rs", [
    ["a sequence ends with its last item", "self.owed += item.duration - end;", ""],
    ["the gap of a sequence item is lost", "self.owed += gap_of(item);", ""],
    ["tracks above a sequence's main go below", "index < main)", "index > main)"],
    ["items beside a sequence's main begin with the project", "item.start.unwrap_or(0.0) + start", "item.start.unwrap_or(0.0)"],
    ["links inside a sequence point outside", "link: inner(&item.link),", ""],
  ]),
  ...faults("timeline", "uncut-core/src/edit/slice.rs", [
    ["every transition goes", "item.transition_in.is_some() && is_cut {", "item.transition_in.is_some() {"],
    ["a fade in starts over at the cut", "item.fade_in = shortened(item.fade_in, head);", ""],
    ["the end of an item plays past the range", "tail: f64::max(0.0, end - to),", "tail: 0.0,"],
  ]),
  ...faults("audio", "uncut-core/src/nesting.rs", [
    [
      "sounds beside a sequence's main begin with the project",
      "item.start.unwrap_or(0.0) + start",
      "item.start.unwrap_or(0.0)",
    ],
  ]),
];
