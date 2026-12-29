import type { SourceFault, TestName } from "../lib/broken-copy.ts";

const of =
  (file: string) =>
  (test: string): TestName => ["uncut-plugins", file, test];
const approvals = of("approvals");
const programs = of("programs");
const installs = of("installs");
const services = of("services");
const generators = of("plugin_generators");
const remote = (test: string): TestName => ["uncut-media", "all", `remote::${test}`];

const changed = approvals("a_changed_plugin_has_to_be_allowed_again");
const variables = programs("a_program_gets_the_variables_it_is_given_and_no_others");
const keyStays = services("the_key_stays_with_its_service_when_a_download_moves_on");
const asksOnly = generators("a_program_asks_its_service_and_nobody_else");
const addedKey = generators("the_key_is_added_by_uncut_and_taken_out_of_answers");
const oneFile = generators("one_file_a_call_and_nothing_after_it");
const wrongPart = remote("a_part_that_is_not_the_asked_one_is_refused");
const redirects = remote("redirects_are_checked_like_the_first_address");

export const PLUGIN_FAULTS: ReadonlyArray<SourceFault> = [
  {
    name: "a program that wasn't shown is allowed",
    file: "uncut-plugins/src/service.rs",
    find: "shown.fingerprint != Some(fingerprint(&plugin))",
    replace: "shown.fingerprint.is_none()",
    caughtBy: approvals("an_approval_is_for_the_program_that_was_shown"),
  },
  {
    name: "a fingerprint leaves out the arguments",
    file: "uncut-plugins/src/approval.rs",
    find: "        approval.args,\n",
    replace: "        approval.args.len(),\n",
    caughtBy: approvals("an_approval_is_for_the_program_that_was_shown"),
  },
  {
    name: "keys in memory are said to be in the Keychain",
    file: "uncut-store/src/secrets.rs",
    find: "        SecretPlace::Memory\n",
    replace: "        SecretPlace::Keychain\n",
    caughtBy: ["uncut-server", "--lib", "generate::keys::tests::keys_are_never_written_down_without_a_keychain"],
  },
  {
    name: "a drawing in the making outlives an Uncut that was killed",
    file: "uncut-server/src/generate/claude.rs",
    find: "    let _guard = Guard::over(group.id()).map_err(couldnt_start)?;\n",
    replace: "    let _ = Guard::over(group.id()).map_err(couldnt_start)?;\n",
    caughtBy: ["uncut-server", "all", "agent_processes::a_drawing_in_the_making_ends_when_uncut_is_killed"],
  },
  {
    name: "an approval survives another command",
    file: "uncut-plugins/src/approval.rs",
    find: "        && approval.command == command\n",
    replace: "        && (approval.command == command || !command.is_empty())\n",
    caughtBy: changed,
  },
  {
    name: "an approval survives other arguments",
    file: "uncut-plugins/src/approval.rs",
    find: "        && approval.args == arguments\n",
    replace: "        && approval.args.len() == arguments.len()\n",
    caughtBy: changed,
  },
  {
    name: "an approval survives other skills",
    file: "uncut-plugins/src/approval.rs",
    find: "(skills.is_none() || approval.skills == skills)",
    replace: "(skills.is_none() || approval.skills.is_some())",
    caughtBy: approvals("other_words_in_an_allowed_skill_have_to_be_allowed_again"),
  },
  {
    name: "an approval survives a new capability",
    file: "uncut-plugins/src/approval.rs",
    find: "capabilities.all(|one|",
    replace: "capabilities.any(|one|",
    caughtBy: changed,
  },
  {
    name: "an approval goes to another folder",
    file: "uncut-plugins/src/approval.rs",
    find: "    approval.dir == plugin.folder.shown()\n",
    replace: "    !approval.dir.is_empty()\n",
    caughtBy: approvals("an_approval_is_for_one_folder"),
  },
  {
    name: "a program is started with everything Uncut has in its environment",
    file: "uncut-plugins/src/host/process.rs",
    find: "            .env_clear()\n",
    replace: "",
    caughtBy: variables,
  },
  {
    name: "what a program started is left running",
    file: "uncut-plugins/src/group.rs",
    find: "        self.id.kill();\n",
    replace: "        self.id.ask_to_end();\n",
    caughtBy: programs("a_child_that_does_not_want_to_end_ends_with_the_program"),
  },
  {
    name: "a program outlives an Uncut that is killed",
    file: "uncut-plugins/src/host/guard.rs",
    find: 'kill -KILL -- \\"-$1\\"',
    replace: 'kill -0 -- \\"-$1\\"',
    caughtBy: programs("nothing_outlives_an_uncut_that_is_killed"),
  },
  {
    name: "a tool that takes too long goes on",
    file: "uncut-plugins/src/host/mod.rs",
    find: "                process.kill();\n",
    replace: "",
    caughtBy: programs("a_tool_that_takes_too_long_is_stopped"),
  },
  {
    name: "a line without an end is read on",
    file: "uncut-plugins/src/host/process.rs",
    find: "        if line.len() > LONGEST_LINE {\n",
    replace: "        if line.len() > LONGEST_LINE * 100 {\n",
    caughtBy: programs("a_line_without_an_end_stops_the_program"),
  },
  {
    name: "a program that crashes is started again at once and for ever",
    file: "uncut-plugins/src/host/mod.rs",
    find: "crashes.len() >= MOST_CRASHES",
    replace: "crashes.len() >= MOST_CRASHES * 100",
    caughtBy: programs("one_that_keeps_crashing_is_left_alone_for_a_while"),
  },
  {
    name: "a cancelled call isn't told to the program",
    file: "uncut-plugins/src/host/process.rs",
    find: '"method": "notifications/cancelled",',
    replace: '"method": "notifications/canceled",',
    caughtBy: programs("a_cancelled_call_is_told_to_the_program"),
  },
  {
    name: "a new copy runs under the old approval",
    file: "uncut-plugins/src/service.rs",
    find: "        let forgotten = self.settings.set_plugin_approval(&id, None);\n        forgotten.map_err(|error| {\n            PluginError::new(\n                PluginReason::Io,\n                format!(\"{name} wasn't installed",
    replace:
      "        let forgotten = Ok::<_, std::io::Error>(());\n        forgotten.map_err(|error| {\n            PluginError::new(\n                PluginReason::Io,\n                format!(\"{name} wasn't installed",
    caughtBy: installs("the_old_approval_is_gone_before_the_new_copy_is_there"),
  },
  {
    name: "a link out of a plugin's folder is copied",
    file: "uncut-plugins/src/install/files.rs",
    find: "target.is_ok_and(|target| target.starts_with(&self.root))",
    replace: "target.is_ok()",
    caughtBy: installs("what_is_no_plugin_is_refused_and_leaves_nothing"),
  },
  {
    name: "git gets everything Uncut has in its environment",
    file: "uncut-plugins/src/install/git.rs",
    find: "            .env_clear()\n            .envs(self.environment())\n",
    replace: "            .envs(self.environment())\n",
    caughtBy: installs("git_gets_the_variables_it_needs_and_no_others"),
  },
  {
    name: "the key goes along to a second host",
    file: "uncut-plugins/src/generators/services/web.rs",
    find: "            if service.is_at(url) {\n",
    replace: '            if service.is_at(url) || url.scheme() == "http" {\n',
    caughtBy: keyStays,
  },
  {
    name: "another port of the same computer is the same service",
    file: "uncut-plugins/src/generators/services/web.rs",
    find: "url.origin() == self.base.origin()",
    replace: "url.host_str() == self.base.host_str()",
    caughtBy: keyStays,
  },
  {
    name: "a request with a key follows redirects",
    file: "uncut-media/src/remote/reach.rs",
    find: "    reqwest::Client::builder()\n        .redirect(reqwest::redirect::Policy::none())\n",
    replace: "    reqwest::Client::builder()\n",
    caughtBy: services("a_request_with_the_key_follows_no_redirect"),
  },
  {
    name: "a key goes over plain http",
    file: "uncut-plugins/src/generators/services/web.rs",
    find: "        if let Some(problem) = self.reach.problem(request.url()) {\n            let name = service.name;\n",
    replace: "        if let Some(problem) = self.reach.problem(request.url()).filter(|_| false) {\n            let name = service.name;\n",
    caughtBy: services("an_address_without_https_gets_no_key"),
  },
  {
    name: "a refusal repeats the key",
    file: "uncut-plugins/src/generators/services/web.rs",
    find: "first_units(&redact(&detail, key), ERROR_SHOWN)",
    replace: "first_units(&detail, ERROR_SHOWN)",
    caughtBy: services("a_refusal_is_a_sentence_without_the_key"),
  },
  {
    name: "a plugin's program reads the key in an answer",
    file: "uncut-plugins/src/generators/grants.rs",
    find: '"text": redact(&text, &grant.key)',
    replace: '"text": text',
    caughtBy: addedKey,
  },
  {
    name: "a plugin's own credentials pass",
    file: "uncut-plugins/src/generators/grants.rs",
    find: "        && !REFUSED_IN_HEADERS.iter().any(|part| name.contains(part))\n",
    replace: "",
    caughtBy: addedKey,
  },
  {
    name: "a grant works for another plugin",
    file: "uncut-plugins/src/generators/grants.rs",
    find: "given.filter(|given| given.grant.plugin == plugin)",
    replace: "given.filter(|given| !given.grant.plugin.is_empty() || plugin.is_empty())",
    caughtBy: asksOnly,
  },
  {
    name: "a grant that only reads can make something",
    file: "uncut-plugins/src/generators/grants.rs",
    find: "if may_cost && grant.out.is_none() {",
    replace: "if may_cost && grant.out.is_none() && url.host().is_none() {",
    caughtBy: oneFile,
  },
  {
    name: "a grant outlives its call",
    file: "uncut-plugins/src/generators/grants.rs",
    find: "    fn drop(&mut self) {\n        lock(&self.all).remove(&self.token);\n    }\n",
    replace: "    fn drop(&mut self) {\n        lock(&self.all).insert(self.token.clone(), Arc::clone(&self.given));\n    }\n",
    caughtBy: oneFile,
  },
  {
    name: "a job that failed leaves its file",
    file: "uncut-plugins/src/generators/services/mod.rs",
    find: "            let _ = std::fs::remove_file(path);\n",
    replace: "            let _ = path;\n",
    caughtBy: services("a_broken_or_empty_download_leaves_no_file"),
  },
  {
    name: "two jobs at once may spend past the limit",
    file: "uncut-plugins/src/generators/spend.rs",
    find: "        self.now = rounded(self.now + estimate);\n",
    replace: "",
    caughtBy: ["uncut-plugins", "--lib", "generators::spend::tests::an_estimate_counts_while_the_request_runs"],
  },
  {
    name: "a redirect leads into the user's network",
    file: "uncut-media/src/remote/reach.rs",
    find: "        (!self.reaches(address)).then(||",
    replace: "        (!self.reaches(address) && self == Self::OwnServer).then(||",
    caughtBy: redirects,
  },
  {
    name: "a name that points into the user's network is asked",
    file: "uncut-media/src/remote/reach.rs",
    find: "if found.is_empty() || !found.iter().all(|address| reach.reaches(address.ip())) {",
    replace: "if found.is_empty() || !found.iter().all(|address| reach.reaches(address.ip()) || address.port() == 0) {",
    caughtBy: remote("addresses_that_lead_into_this_computer_are_refused"),
  },
  {
    name: "the token follows a redirect to another server",
    file: "uncut-media/src/remote/mod.rs",
    find: "if is_elsewhere && self.token.is_some() {",
    replace: "if is_elsewhere && self.token.is_none() && range.start > range.end {",
    caughtBy: remote("the_token_goes_to_its_own_server_alone"),
  },
  {
    name: "another part of a file than the asked one is believed",
    file: "uncut-media/src/remote/mod.rs",
    find: "if sent.start != range.start || sent.end != range.end.min(total) {",
    replace: "if sent.end > total {",
    caughtBy: wrongPart,
  },
  {
    name: "a file that changed on the server is read on",
    file: "uncut-media/src/remote/mod.rs",
    find: "known.is_some_and(|(len, known)| len != total || *known != version)",
    replace: "known.is_some_and(|(len, _)| len != total)",
    caughtBy: remote("a_file_that_changes_is_noticed"),
  },
];
