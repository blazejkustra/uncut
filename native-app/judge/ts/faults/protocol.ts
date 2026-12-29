export interface ProtocolFault {
  readonly name: string;
  /** Under native-app/crates. */
  readonly file: string;
  readonly find: string;
  readonly replace: string;
}

type Change = readonly [name: string, find: string, replace: string];

const faults = (file: string, changes: ReadonlyArray<Change>): Array<ProtocolFault> => changes.map(([name, find, replace]) => ({ name, file, find, replace }));

export const PROTOCOL_FAULTS: ReadonlyArray<ProtocolFault> = [
  ...faults("uncut-server/src/service/desk.rs", [
    [
      "undo and redo aren't told to those who follow the project",
      "Ok(publish(&self.shown, open))\n    }\n\n    /// Loads",
      "Ok(open.snapshot())\n    }\n\n    /// Loads",
    ],
    ["a redo with nothing to redo is told as a change", "if open.session.revision() == before {", "if false {"],
    ["closing the project isn't told", "self.shown.snapshots.set(None);", ""],
    [
      "undo and redo are swapped in the state",
      "can_undo: now.can_undo,\n            can_redo: now.can_redo,",
      "can_undo: now.can_redo,\n            can_redo: now.can_undo,",
    ],
  ]),
  ...faults("uncut-server/src/refusals.rs", [
    ["who holds the project isn't said", 'fields["holderPid"] = holder.into();', "let _ = holder;"],
    [
      "an import without a project names a folder",
      'json!({ "details": [] }))\n}\n\npub(crate) fn project_was_closed',
      'json!({ "dir": null, "details": [] }))\n}\n\npub(crate) fn project_was_closed',
    ],
    ["problems lose their place", '"path": problem.path,', '"path": "",'],
    ["a refused edit says ProjectError", '"_tag": "EditRefused", "details"', '"_tag": "ProjectError", "details"'],
  ]),
  ...faults("uncut-server/src/imports/job.rs", [
    ["files that aren't there don't count as looked at", "job.probed = already + done + 1", "job.probed = done + 1"],
    ["posters are counted for sounds too", ".filter(|it| it.media.kind != MediaKind::Audio)", ".filter(|_| true)"],
    ["an import skips its last phase", "job.phase = ImportPhase::Done;", "job.phase = ImportPhase::Posters;"],
  ]),
  ...faults("uncut-server/src/imports/names.rs", [
    ["ids keep the extension", "name[..dot.unwrap_or(name.len())]", "name[..dot.map_or(name.len(), |_| name.len())]"],
  ]),
  ...faults("uncut-server/src/methods.rs", [
    [
      "the canvas asked for is left out",
      "canvas: canvas.unwrap_or_else(|| made.canvas.clone()),",
      "canvas: canvas.map_or_else(|| made.canvas.clone(), |_| made.canvas.clone()),",
    ],
    [
      "the revision an edit was made on is dropped",
      "base_revision: edit.base_revision,\n        summary",
      "base_revision: edit.base_revision.map(|_| i64::MAX),\n        summary",
    ],
    ["new projects are suggested in the home folder", "if movies.exists() { movies } else { home }", "if movies.exists() { home } else { home }"],
  ]),
  ...faults("uncut-server/src/exports/loudness.rs", [
    [
      "a newer question doesn't end the one before it",
      "newest.cancel.cancel();\n        newest.cancel = Cancel::default();",
      "newest.cancel = Cancel::default();",
    ],
    ["an empty timeline has no loudness", 'return Err(refusal("empty", EMPTY));', "return Ok(MeasuredLoudness::default());"],
    ["the loudness is told with the gain", "gain.map(|gain| gain.mix_lufs)", "gain.map(|gain| gain.mix_lufs + gain.gain_db)"],
    ["every loudness is measured for the web", "asked.target_lufs, &cancel", "asked.target_lufs.max(-14.0), &cancel"],
  ]),
  ...faults("uncut-server/src/levels.rs", [
    ["measured levels aren't found", "None => cached_envelope(project_folder, file),", "None => cached_envelope(file, project_folder),"],
  ]),
];
