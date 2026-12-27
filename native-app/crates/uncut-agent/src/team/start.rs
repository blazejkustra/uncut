//! Starts an agent's program.

use std::io;
use std::path::PathBuf;

use serde_json::json;
use tokio::process::Command;
use uncut_protocol::agent::AgentProvider;

use super::Team;
use super::alarms::Alarm;
use super::sessions::control_request;
use crate::claude_skills::write_plugins;
use crate::environment::give;
use crate::permissions::{Folders, RealDisk, claude_folders, session_settings};
use crate::session::codex::{self, Asked};
use crate::session::folder::{self, CODEX_FILE, TOOLS_FILE};
use crate::session::{
    Arguments, Conversation, Ending, Listener, Program, Rules, Session, SessionId, Setup, new_token,
};

impl Team {
    /// A session for the agent, which goes on with its conversation. The error is for the user.
    pub(super) fn start_session(&mut self, agent: &str, setup: Setup) -> Result<SessionId, String> {
        self.last_session += 1;
        let id = self.last_session;
        let member = self.member(agent).ok_or("The project was closed.")?;
        let conversation = member.conversation.clone();
        let session = match setup.provider {
            AgentProvider::Claude => {
                let ours = conversation.as_ref().and_then(Conversation::of_claude);
                self.start_claude(id, agent, setup, ours.map(str::to_string))
            }
            AgentProvider::Codex => {
                let ours = conversation.as_ref().and_then(Conversation::of_codex);
                self.start_codex(id, agent, setup, ours.map(str::to_string))
            }
        }?;
        self.sessions.insert(id, session);
        if let Some(member) = self.member_mut(agent) {
            member.session = Some(id);
        }
        self.greet(id);
        Ok(id)
    }

    fn start_claude(
        &self,
        id: SessionId,
        agent: &str,
        setup: Setup,
        resumes: Option<String>,
    ) -> Result<Session, String> {
        let environment = &self.shared.options.environment;
        let asked = environment.own().text("UNCUT_AGENT_THINKING_DISPLAY");
        let is_off = asked == Some("off") || self.refuses_thinking;
        let thinking = asked
            .filter(|asked| !asked.is_empty())
            .unwrap_or("summarized");
        let thinking = (!is_off).then(|| thinking.to_string());
        let has_fresh_prompt = !self.refuses_fresh_prompt;
        let project = self.folder().ok_or("The project was closed.")?;
        let failed = |error: io::Error| format!("Can't prepare the agent's tools: {error}");
        let folder = folder::make().map_err(failed)?;
        let token = new_token();
        let tools = self
            .shared
            .options
            .bridge
            .for_claude(self.shared.socket.path(), &token);
        let tools_file = folder.path().join(TOOLS_FILE);
        folder::write_private(&tools_file, &tools.to_string()).map_err(failed)?;
        let rules = self.rules(&project, &setup, folder.path().join("claude-settings.json"));
        let rules =
            rules.map_err(|error| format!("Can't prepare the agent's settings: {error}"))?;
        let plugins = write_plugins(&folder.path().join("claude-skills"), &setup.claude_skills);
        let plugins = plugins.unwrap_or_else(|error| {
            tracing::warn!("the user's Claude Code skills can't be loaded: {error}");
            Vec::new()
        });
        let arguments = Arguments {
            tools_file: &tools_file,
            rules,
            system_prompt: &setup.system_prompt,
            access: setup.access,
            folders: &setup.folders,
            plugins: &plugins,
            model: setup.model.as_deref(),
            effort: setup.effort,
            thinking: thinking.as_deref(),
            has_fresh_prompt,
            resumes: resumes.as_deref(),
        };
        let mut command = Command::new(&setup.program);
        command.args(arguments.list()).current_dir(&project);
        give(&mut command, &environment.of_claude_session());
        let program = self.run_program(id, &mut command);
        let program = program.map_err(|error| {
            format!(
                "Couldn't start Claude Code ({}): {error}",
                setup.program.display()
            )
        })?;
        Ok(Session {
            resumes,
            thinking,
            has_fresh_prompt,
            ..Session::new(agent.to_string(), setup, token, folder, program)
        })
    }

    /// Rules with commands that sign in go into a file nobody else can read: arguments can be read
    /// by everyone on the computer.
    fn rules(&self, project: &std::path::Path, setup: &Setup, file: PathBuf) -> io::Result<Rules> {
        let environment = &self.shared.options.environment;
        let home = environment.home().display().to_string();
        let real = project
            .canonicalize()
            .unwrap_or_else(|_| project.to_path_buf());
        let projects = [project, &real].map(|folder| folder.display().to_string());
        let set = environment.own().text("CLAUDE_CONFIG_DIR");
        let folders = Folders {
            projects: &projects,
            data: self.shared.options.data_folder.to_str(),
            claude: &claude_folders(set, &home, &RealDisk),
        };
        let rules = session_settings(setup.access, folders);
        let sign_in = environment.sign_in_settings();
        if sign_in.is_empty() {
            return Ok(Rules::Inline(rules));
        }
        folder::write_private(&file, &sign_in.with(&rules).to_string())?;
        Ok(Rules::File(file))
    }

    fn start_codex(
        &self,
        id: SessionId,
        agent: &str,
        setup: Setup,
        resumes: Option<String>,
    ) -> Result<Session, String> {
        let project = self.folder().ok_or("The project was closed.")?;
        let failed = |error: io::Error| format!("Can't prepare the agent's tools: {error}");
        let folder = folder::make().map_err(failed)?;
        let mut command = Command::new(&setup.program);
        command
            .args(codex::arguments(&project))
            .current_dir(&project);
        give(&mut command, &self.shared.options.environment.of_codex());
        let program = self.run_program(id, &mut command);
        let program = program.map_err(|error| {
            format!(
                "Couldn't start Codex ({}): {error}",
                setup.program.display()
            )
        })?;
        let number = program.group().number().to_string();
        folder::write_private(&folder.path().join(CODEX_FILE), &number).map_err(failed)?;
        Ok(Session {
            resumes,
            ..Session::new(agent.to_string(), setup, new_token(), folder, program)
        })
    }

    fn run_program(&self, id: SessionId, command: &mut Command) -> io::Result<Program> {
        let agents = self.agents.clone();
        let listener: Listener = Box::new(move |heard| {
            let agents = agents.clone();
            Box::pin(async move { agents.tell(move |team| team.hear(id, heard)).await })
        });
        Program::start(&self.shared.runtime, command, listener)
    }

    /// The first words. The message waits for the answer.
    fn greet(&mut self, id: SessionId) {
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        if session.is_codex() {
            let version = self.shared.options.environment.version();
            let client = json!({ "name": "uncut", "title": "Uncut", "version": version });
            let params = json!({ "clientInfo": client });
            let hello = session.codex.ask(Asked::Initialize, "initialize", params);
            self.say(id, &hello);
            return;
        }
        let (request, hello) = control_request("init", json!({ "subtype": "initialize" }));
        session.handshake = Some(request);
        self.say(id, &hello);
        self.set_alarm(self.shared.times.handshake, Alarm::Handshake(id));
    }

    /// A program that ended before it began, for a reason that another start helps with.
    pub(super) fn start_again(&mut self, session: &Session, ending: &Ending) -> bool {
        let says = |words: &str| ending.errors.to_lowercase().contains(words);
        if session.is_codex() {
            return false;
        }
        if session.thinking.is_some() && says("--thinking") {
            self.refuses_thinking = true;
        } else if session.has_fresh_prompt && says("--system-prompt-snapshot") {
            self.refuses_fresh_prompt = true;
        } else if session.resumes.is_some() && says("no conversation found") {
            self.forget_conversation(&session.agent);
        } else {
            return false;
        }
        tracing::info!(
            "starting Claude Code again: {}",
            ending.errors.lines().next().unwrap_or_default()
        );
        self.work_in_new_session(&session.agent, session.setup.clone());
        true
    }

    /// What Codex is started or resumed with.
    pub(super) fn codex_thread(
        &self,
        session: &Session,
    ) -> serde_json::Map<String, serde_json::Value> {
        let project = self.folder().unwrap_or_default().display().to_string();
        let bridge = &self.shared.options.bridge;
        let tools = bridge.for_codex(self.shared.socket.path(), &session.token);
        let setup = &session.setup;
        codex::thread(
            &project,
            setup.access,
            setup.model.as_deref(),
            &setup.system_prompt,
            tools,
        )
    }
}
