import type { SourceFault, TestName } from "../lib/broken-copy.ts";

const tools = (test: string): TestName => ["uncut-server", "all", `agent_tools::${test}`];
const graphics = (test: string): TestName => ["uncut-server", "all", `agent_graphics::${test}`];

const undo = tools("a_turns_undo_takes_back_what_every_tool_changed");
const unseen = tools("an_edit_on_a_revision_that_was_never_given_is_refused");

/** Breaks what the agents' tools show, overwrite and take back. */
export const AGENT_TOOL_FAULTS: ReadonlyArray<SourceFault> = [
  {
    name: "an import isn't on the turn, so its undo leaves it",
    file: "uncut-server/src/agents/media.rs",
    find: "        turn: asked.turn,\n",
    replace: '        turn: "another".to_owned(),\n',
    caughtBy: undo,
  },
  {
    name: "an edit on any revision is taken",
    file: "uncut-agent/src/tools/edit.rs",
    find: "if !by.given.contains(&self.base_revision) {",
    replace: "if by.given.is_empty() {",
    caughtBy: unseen,
  },
  {
    name: "an agent sees another frame than the export draws",
    file: "uncut-server/src/agents/studio/bench.rs",
    find: "grab(timeline, frame, size)",
    replace: "grab(timeline, frame + 200.0, size)",
    caughtBy: graphics("an_agent_sees_what_the_export_draws"),
  },
];
