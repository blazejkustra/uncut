import type { SourceFault, TestName } from "../lib/broken-copy.ts";

const rules = (test: string): TestName => ["uncut-agent", "all", `permissions::${test}`];
const talk = (test: string): TestName => ["uncut-server", "agents", test];
const programs = (test: string): TestName => ["uncut-server", "all", `agent_processes::${test}`];

const recorded = talk("conversations_agree_with_the_typescript_app");
const wayOut = rules("a_way_out_of_the_project_is_never_taken_and_never_remembered");
const cards = talk("cards_wait_behind_each_other_and_each_gets_its_own_answer");
const undo = talk("a_message_edits_the_project_and_its_undo_takes_everything_back");
const shells: TestName = ["uncut-agent", "all", "shell_reader::a_line_that_runs_without_a_question_only_reads_the_project"];
const variables: TestName = ["uncut-agent", "all", "environment::each_agent_gets_all_of_its_own_sign_ins_and_no_one_else_gets_any"];
const lostLink = rules("a_link_to_what_is_not_there_yet_leads_outside");
const dots = rules("a_file_that_starts_with_a_dot_is_asked_about");
const outOfProject: TestName = ["uncut-server", "all", "attacks::nothing_of_a_project_is_written_through_a_link_that_leads_out"];
const signIn = talk("an_agent_gets_its_own_sign_in_and_no_other_key");

export const AGENT_FAULTS: ReadonlyArray<SourceFault> = [
  {
    name: "a card that comes while another waits is dropped",
    file: "uncut-agent/src/team/cards.rs",
    find: "            member.cards.push_back(card);\n",
    replace: "            if member.cards.is_empty() {\n                member.cards.push_back(card);\n            }\n",
    caughtBy: cards,
  },
  {
    name: "an answer goes to the first card",
    file: "uncut-agent/src/team/cards.rs",
    find: "member.cards.iter().position(|card| card.shown.id == id)?",
    replace: "member.cards.iter().position(|card| !card.shown.id.is_empty())?",
    caughtBy: cards,
  },
  {
    name: "a command built out of quoted pieces is one simple word",
    file: "uncut-agent/src/permissions/shell/words.rs",
    find: "if whole.start() > 0 && !is_apart {",
    replace: "if whole.start() > line.len() && !is_apart {",
    caughtBy: wayOut,
  },
  {
    name: "double quotes hide what the shell runs in them",
    file: "uncut-agent/src/permissions/shell/words.rs",
    find: "Some('\"') if matches!(sign, '$' | '`' | '\\\\') => sign,",
    replace: "Some('\"') if sign == '\\\\' => sign,",
    caughtBy: wayOut,
  },
  {
    name: "links aren't followed",
    file: "uncut-agent/src/permissions/paths.rs",
    find: "            return Some((found, posix::below(path, existing).unwrap_or_default()));\n",
    replace: "            return Some((found, \"\")).map(|(_, rest)| (path.to_string(), rest));\n",
    caughtBy: rules("a_link_out_is_outside_for_files_too"),
  },
  {
    name: "a cd that fails lets the line go on",
    file: "uncut-agent/src/permissions/shell/reads.rs",
    find: "|| exit 1; }}",
    replace: "|| true; }}",
    caughtBy: rules("a_cd_that_fails_ends_the_line"),
  },
  {
    name: "ffmpeg gets the names of keys",
    file: "uncut-media/src/tools/environment.rs",
    find: 'const SECRET_ENDINGS: [&str; 4] = ["_KEY", ',
    replace: "const SECRET_ENDINGS: [&str; 3] = [",
    caughtBy: programs("programs_that_arent_agents_get_no_key"),
  },
  {
    name: "the login shell gets the names of keys",
    file: "uncut-agent/src/environment/shell.rs",
    find: "!super::may_sign_in(name) && !super::is_a_key(name)",
    replace: "!super::may_sign_in(name)",
    caughtBy: programs("programs_that_arent_agents_get_no_key"),
  },
  {
    name: "Claude Code gets the keys of other services",
    file: "uncut-agent/src/environment/names.rs",
    find: "SERVICE_KEYS.contains(&name) || looks_secret(name)",
    replace: "SERVICE_KEYS.contains(&name) || (looks_secret(name) && name.is_empty())",
    caughtBy: signIn,
  },
  {
    name: "a way to sign in is taken from Claude Code",
    file: "uncut-agent/src/environment/names.rs",
    find: 'const SIGN_IN: [&str; 18] = [\n    "CLAUDE_CODE_OAUTH_TOKEN",\n',
    replace: "const SIGN_IN: [&str; 17] = [\n",
    caughtBy: signIn,
  },
  {
    name: "a client certificate is taken from Claude Code",
    file: "uncut-agent/src/environment/names.rs",
    find: '    "CLAUDE_CODE_CERT_STORE",\n',
    replace: '    "CLAUDE_CODE_OAUTH_TOKEN",\n',
    caughtBy: variables,
  },
  {
    name: "Codex doesn't hear of the login shell's sign-ins",
    file: "uncut-agent/src/environment/mod.rs",
    find: "        all.add(self.shell.borrow().codex.clone());\n",
    replace: "",
    caughtBy: variables,
  },
  {
    name: "a saved conversation is taken as it is",
    file: "uncut-agent/src/session/conversation.rs",
    find: "is_id.then(|| Self(saved.to_string()))",
    replace: "(is_id || !saved.is_empty()).then(|| Self(saved.to_string()))",
    caughtBy: talk("a_saved_conversation_that_is_no_id_starts_a_new_one"),
  },
  {
    name: "a queue that came with the project goes out by itself",
    file: "uncut-agent/src/team/load.rs",
    find: "    member.waits_for_user = chat.queued.is_some();\n",
    replace: "",
    caughtBy: talk("a_waiting_message_that_came_with_the_project_waits_for_the_user"),
  },
  {
    name: "a comment sign is a letter",
    file: "uncut-agent/src/permissions/shell/plain.rs",
    find: "'#' | '^' => false,",
    replace: "'^' => false,",
    caughtBy: rules("a_line_that_shells_may_read_in_another_way_is_asked_about"),
  },
  {
    name: "a comment sign is a letter, against real shells",
    file: "uncut-agent/src/permissions/shell/plain.rs",
    find: "'#' | '^' => false,",
    replace: "'^' => false,",
    caughtBy: shells,
  },
  {
    name: "a backslash means nothing, against real shells",
    file: "uncut-agent/src/permissions/shell/reads.rs",
    find: "                if signs.next() != Some(' ') {\n                    return None;\n                }\n",
    replace: "                signs.next();\n",
    caughtBy: shells,
  },
  {
    name: "a command of Codex is judged in the project",
    file: "uncut-agent/src/team/permits.rs",
    find: "folder: folder.as_deref(),",
    replace: "folder: folder.as_ref().and(Some(scope.project)),",
    caughtBy: talk("a_command_of_codex_is_judged_in_the_folder_it_runs_in"),
  },
  {
    name: "a yes for one folder counts for another",
    file: "uncut-agent/src/permissions/commands.rs",
    find: "match place.folder == self.scope.project {",
    replace: "match place.folder.starts_with('/') {",
    caughtBy: rules("a_command_in_a_folder_of_the_project_reads_from_there"),
  },
  {
    name: "a link to nothing stays where it is",
    file: "uncut-agent/src/permissions/paths.rs",
    find: "disk.link(&at).filter(|_| !first.is_empty())",
    replace: "disk.link(&at).filter(|_| first.is_empty())",
    caughtBy: lostLink,
  },
  {
    name: "the undo of a turn leaves its first edit",
    file: "uncut-core/src/edit/turns.rs",
    find: "    let kept = log.iter().filter(|edit| !edit.is_of(turn_id));\n",
    replace:
      "    let first = log.iter().position(|edit| edit.is_of(turn_id));\n" +
      "    let kept = log.iter().enumerate();\n" +
      "    let kept = kept.filter(move |(at, edit)| !edit.is_of(turn_id) || Some(*at) == first);\n" +
      "    let kept = kept.map(|(_, edit)| edit);\n",
    caughtBy: undo,
  },
  {
    name: "a turn is undone though a later edit needs it",
    file: "uncut-core/src/edit/turns.rs",
    find: "        project = applied.map_err(|error| TurnError::Depends(dependency(edit, &error)))?;\n",
    replace:
      "        let applied = applied.map_err(|error| TurnError::Depends(dependency(edit, &error)));\n" + "        project = applied.unwrap_or(project);\n",
    caughtBy: talk("a_turn_that_a_later_edit_builds_on_is_undone_as_a_whole_or_not_at_all"),
  },
  {
    name: "an undone turn doesn't say so",
    file: "uncut-agent/src/team/undo.rs",
    find: "turn.undone_at = Some(iso_now());",
    replace: "turn.redone_at = Some(iso_now());",
    caughtBy: undo,
  },
  {
    name: "a message that waits isn't saved",
    file: "uncut-agent/src/team/save.rs",
    find: "        fields.push((AgentField::Queued, queued));\n",
    replace: "        fields.extend(queued.filter(String::is_empty).map(|it| (AgentField::Queued, Some(it))));\n",
    caughtBy: talk("a_waiting_message_is_kept_with_the_project_and_sent_when_the_turn_ends"),
  },
  {
    name: "a message that waits is never sent",
    file: "uncut-agent/src/team/end.rs",
    find: "        self.publish();\n        self.send_queued(agent);\n",
    replace: "        self.publish();\n",
    caughtBy: talk("a_waiting_message_goes_out_after_the_turn"),
  },
  {
    name: "any token opens the tools",
    file: "uncut-agent/src/team/tools.rs",
    find: ".filter(|(_, session)| is_same(&session.token))",
    replace: ".filter(|(_, session)| is_same(&session.token) || !token.is_empty())",
    caughtBy: talk("an_edit_from_a_turn_that_was_stopped_changes_nothing"),
  },
  {
    name: "a quiet session stays open",
    file: "uncut-agent/src/team/end.rs",
    find: "            self.set_alarm(self.shared.times.idle, Alarm::Idle(id));\n",
    replace: "            self.alarms.cancel(&Alarm::Idle(id));\n",
    caughtBy: talk("a_quiet_session_closes_and_its_conversation_goes_on"),
  },
  {
    name: "a new program forgets the conversation",
    file: "uncut-agent/src/team/start.rs",
    find: "let conversation = member.conversation.clone();",
    replace: "let conversation = member.conversation.clone().filter(String::is_empty);",
    caughtBy: talk("a_quiet_session_closes_and_its_conversation_goes_on"),
  },
  {
    name: "nobody waits for Claude Code's first answer",
    file: "uncut-agent/src/team/start.rs",
    find: "        self.set_alarm(self.shared.times.handshake, Alarm::Handshake(id));\n",
    replace: "",
    caughtBy: talk("a_claude_code_that_never_answers_ends_the_turn"),
  },
  {
    name: "a deaf program is asked to stop and no more",
    file: "uncut-agent/src/team/stop.rs",
    find: "            self.set_alarm(self.shared.times.interrupt, Alarm::Interrupt(id));\n",
    replace: "            self.alarms.cancel(&Alarm::Interrupt(id));\n",
    caughtBy: talk("stop_ends_a_program_that_doesnt_listen"),
  },
  {
    name: "programs outlive an Uncut that was killed",
    file: "uncut-agent/src/bridge/pipe.rs",
    find: "    group.kill();\n",
    replace: "    let _ = group;\n",
    caughtBy: programs("an_agents_programs_end_when_uncut_is_killed"),
  },
  {
    name: "a chat that only looks may edit",
    file: "uncut-agent/src/tools/gate.rs",
    find: "const LOOKING: [&str; 24] = [\n",
    replace: 'const LOOKING: [&str; 25] = [\n    "timeline_edit",\n',
    caughtBy: recorded,
  },
  {
    name: "a big change isn't asked for",
    file: "uncut-agent/src/tools/gate.rs",
    find: 'name.starts_with("delete_") || name == "update_project"',
    replace: 'name == "update_project"',
    caughtBy: recorded,
  },
  {
    name: "a limit pauses the turn without a word",
    file: "uncut-agent/src/limits.rs",
    find: "if !self.announced.insert(",
    replace: "if self.announced.insert(",
    caughtBy: recorded,
  },
  {
    name: "an agent isn't told what the user did",
    file: "uncut-agent/src/notes/mod.rs",
    find: "edits_by_hand(&changes(&|edit| !reader.is_own(edit)), revision)",
    replace: "edits_by_hand(&changes(&|edit| reader.is_own(edit)), revision)",
    caughtBy: recorded,
  },
  {
    name: "a beat is told without where its clip starts",
    file: "uncut-analysis/src/agent_tools/beats.rs",
    find: "round(self.start + (seconds * fps - self.first) / speed)",
    replace: "round((seconds * fps - self.first) / speed)",
    caughtBy: recorded,
  },
  {
    name: "an agent can't start an analysis",
    file: "uncut-server/src/agents/mod.rs",
    find: "            analyzer: Some(Arc::new(analyzer)),\n",
    replace: "",
    caughtBy: recorded,
  },
  {
    name: "Codex is told to trust the project",
    file: "uncut-agent/src/session/codex.rs",
    find: "\"{}={{trust_level=\\\"untrusted\\\"}}\"",
    replace: "\"{}={{trust_level=\\\"trusted\\\"}}\"",
    caughtBy: talk("codex_is_told_never_to_trust_a_project"),
  },
  {
    name: "a program of the project counts as the user's shell",
    file: "uncut-agent/src/session/codex.rs",
    find: "SHELLS.contains(&program) || ",
    replace: "program.ends_with(\"sh\") || ",
    caughtBy: ["uncut-agent", "lib", "session::codex::tests::only_a_shell_of_the_system_or_of_the_user_is_one"],
  },
  {
    name: "a write follows a link out of the project",
    file: "uncut-store/src/in_project.rs",
    find: "if place != real_project && place.starts_with(&real_project) =>",
    replace: "if place != real_project =>",
    caughtBy: outOfProject,
  },
  {
    name: "Auto writes a file that starts with a dot",
    file: "uncut-agent/src/permissions/mod.rs",
    find: "is_auto && !is_hidden(path, self.scope.project)",
    replace: "is_auto",
    caughtBy: dots,
  },
  {
    name: "a read runs with the user's aliases",
    file: "uncut-agent/src/permissions/shell/reads.rs",
    find: "format!(\"/bin/sh -c {}\", quoted(&script))",
    replace: "format!(\"eval {}\", quoted(&script))",
    caughtBy: rules("a_read_runs_without_the_users_aliases_and_functions"),
  },
  {
    name: "a letter that the disk takes for another isn't folded",
    file: "uncut-agent/src/permissions/paths.rs",
    find: "('ﬆ', \"st\")",
    replace: "('ﬆ', \"ﬆ\")",
    caughtBy: rules("uncuts_own_files_are_never_written_by_hand"),
  },
  {
    name: "plugins get every variable that doesn't look like a key",
    file: "uncut-agent/src/environment/mod.rs",
    find: "self.of_agent().only(is_for_plugins)",
    replace: "self.of_agent()",
    caughtBy: ["uncut-agent", "all", "environment::a_plugin_gets_what_a_program_needs_and_nothing_else"],
  },
  {
    name: "a sign-in through a gateway is lost",
    file: "uncut-agent/src/environment/names.rs",
    find: "\"CLAUDE_CODE_USE_GATEWAY\",",
    replace: "\"CLAUDE_CODE_USE_GATEWAYS\",",
    caughtBy: variables,
  },
  {
    name: "a skill's scripts change unseen",
    file: "uncut-agent/src/claude_skills/trust.rs",
    find: "{}:{}:{files}",
    replace: "{}:{}:{files:.0}",
    caughtBy: ["uncut-agent", "lib", "claude_skills::trust::tests::a_changed_file_beside_a_skill_asks_again"],
  },
  {
    name: "files behind a link are swept as old copies",
    file: "uncut-media/src/copies/leftovers.rs",
    find: "place_in_project(project, folder)",
    replace: "place_in_project(Path::new(\"/\"), folder)",
    caughtBy: ["uncut-media", "lib", "copies::leftovers::tests::files_behind_a_link_out_of_the_project_are_no_copies"],
  },
];
