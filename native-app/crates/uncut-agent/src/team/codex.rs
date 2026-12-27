//! What Codex says, line by line.

use serde_json::{Value, json};
use uncut_protocol::agent::TurnStatus;

use super::Team;
use super::claude::message_tokens;
use super::end::{Ended, now_ms};
use super::permits::{Permit, Question};
use super::sessions::last_words;
use crate::js::{head, patterns, text_at};
use crate::limits::{codex_limit, why_codex_failed};
use crate::session::codex::{Asked, CONVERSATION, LoginShell, changed_files, folder, wants};
use crate::session::{Ending, Session, SessionId};
use crate::usage::{split, system_and_tools};

const NO_TOOLS: &str =
    "Uncut's tools didn't start for Codex, so it couldn't see or edit the project.";
const UNKNOWN_METHOD: i32 = -32601;

patterns! {
    COLOUR_CODES = r"\x1b\[[0-9;]*m";
}

impl Team {
    pub(super) fn on_codex(&mut self, id: SessionId, message: &Value) {
        let method = text_at(message, "method");
        match (message.get("id").is_some(), method.is_empty()) {
            (true, true) => self.on_codex_answer(id, message),
            (true, false) => self.on_codex_question(id, message),
            (false, _) => self.on_codex_news(id, method, &message["params"]),
        }
    }

    fn on_codex_answer(&mut self, id: SessionId, message: &Value) {
        let session = self.sessions.get_mut(&id);
        let Some(asked) = session.and_then(|session| session.codex.answered(message)) else {
            return;
        };
        let error = message.get("error").filter(|error| !error.is_null());
        let error = error.map(|error| text_at(error, "message").to_string());
        let result = &message["result"];
        match (asked, error) {
            (Asked::Initialize, Some(error)) => {
                let why = if error.is_empty() {
                    "initialize failed"
                } else {
                    &error
                };
                self.fail_codex(id, format!("Codex didn't start: {why}"));
            }
            (Asked::Initialize, None) => {
                self.say(id, &json!({ "method": "initialized" }));
                self.open_thread(id);
            }
            (Asked::Resume, _) if !result["thread"].is_object() => {
                if let Some((agent, _)) = self.worker(id) {
                    self.forget_conversation(&agent);
                    self.start_thread(id);
                }
            }
            (Asked::Start, error) if !result["thread"].is_object() => {
                let error = error.unwrap_or_default();
                let known = why_codex_failed(&json!({ "message": &error }), None, now_ms());
                let why = if error.is_empty() {
                    "no reason"
                } else {
                    &error
                };
                let why = known.unwrap_or(format!("Codex couldn't start a conversation: {why}"));
                self.fail_codex(id, why);
            }
            (Asked::Resume | Asked::Start, _) => self.thread_opened(id, &result["thread"]),
            (Asked::Turn(turn), Some(error)) => self.codex_refused(id, &turn, &error),
            (Asked::Turn(_), None) => {
                if let (Some(session), Some(turn)) =
                    (self.sessions.get_mut(&id), result["turn"]["id"].as_str())
                {
                    session.codex.turn = Some(turn.to_string());
                }
            }
            (Asked::Interrupt, _) => {}
        }
    }

    fn fail_codex(&mut self, id: SessionId, why: String) {
        let worker = self.worker(id);
        self.close(id, true);
        if let Some((agent, Some(_))) = worker {
            self.finish(&agent, Ended::failed(why));
        }
    }

    fn codex_refused(&mut self, id: SessionId, turn: &str, error: &str) {
        if self.worker(id).and_then(|(_, now)| now).as_deref() != Some(turn) {
            return;
        }
        let known = why_codex_failed(&json!({ "message": &error }), None, now_ms());
        let error = if error.is_empty() { "no reason" } else { error };
        self.fail_codex(
            id,
            known.unwrap_or(format!("Codex refused the message: {error}")),
        );
    }

    fn open_thread(&mut self, id: SessionId) {
        let Some(session) = self.sessions.get(&id) else {
            return;
        };
        let Some(conversation) = session.resumes.clone() else {
            return self.start_thread(id);
        };
        let mut params = self.codex_thread(session);
        params.shift_insert(0, "threadId".to_string(), conversation.into());
        self.ask_codex(id, Asked::Resume, "thread/resume", params.into());
    }

    fn start_thread(&mut self, id: SessionId) {
        if let Some(session) = self.sessions.get(&id) {
            let params = self.codex_thread(session);
            self.ask_codex(id, Asked::Start, "thread/start", params.into());
        }
    }

    fn ask_codex(&mut self, id: SessionId, what: Asked, method: &str, params: Value) {
        if let Some(session) = self.sessions.get_mut(&id) {
            let question = session.codex.ask(what, method, params);
            self.say(id, &question);
        }
    }

    fn thread_opened(&mut self, id: SessionId, thread: &Value) {
        let conversation = text_at(thread, "id").to_string();
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        session.codex.thread = Some(conversation.clone());
        session.model = thread["model"]
            .as_str()
            .map(str::to_string)
            .or(session.model.take());
        session.has_started = true;
        let agent = session.agent.clone();
        self.remember_conversation(&agent, &format!("{CONVERSATION}{conversation}"));
        session_ready(self, id);
    }

    /// Hands Codex a message, or a reminder, for the turn it works on.
    pub(super) fn start_codex_turn(&mut self, id: SessionId, input: Value) {
        let Some(session) = self.sessions.get(&id) else {
            return;
        };
        let Some(turn) = session.turn.clone() else {
            return;
        };
        let mut params = json!({ "threadId": session.codex.thread, "input": input });
        if let Some(model) = &session.setup.model {
            params["model"] = model.as_str().into();
        }
        if let Some(effort) = session.setup.effort {
            params["effort"] = effort.into();
        }
        params["summary"] = "auto".into();
        self.ask_codex(id, Asked::Turn(turn), "turn/start", params);
    }

    fn on_codex_question(&mut self, id: SessionId, message: &Value) {
        let question = message["id"].clone();
        let params = &message["params"];
        let key = format!("codex-{}", as_text(&question));
        let answer = |result: Value| json!({ "id": question, "result": result });
        let answer = match text_at(message, "method") {
            "item/commandExecution/requestApproval" => {
                let command = self.login_shell().command(&params["command"]);
                let mut input = json!({ "command": command });
                if let Some(reason) = params["reason"].as_str() {
                    input["description"] = reason.into();
                }
                return self.permit(Permit {
                    session: id,
                    key,
                    tool: "Bash".to_string(),
                    input,
                    question: Question::CodexCommand {
                        folder: folder(params, self.item_of(id, params)),
                        wants: wants(params),
                        id: question,
                    },
                });
            }
            "item/fileChange/requestApproval" => {
                let mut files = self.files_of(id, params);
                // The last one is asked first when they are taken from the end.
                files.reverse();
                let Some(first) = files.pop() else {
                    self.say(id, &answer(json!({ "decision": "decline" })));
                    return;
                };
                return self.permit(Permit {
                    session: id,
                    key,
                    tool: "Write".to_string(),
                    input: json!({ "file_path": first }),
                    question: Question::CodexFiles {
                        id: question,
                        others: files,
                    },
                });
            }
            "mcpServer/elicitation/request" => {
                let is_ours = params["serverName"] == "uncut";
                let is_call = params["_meta"]["codex_approval_kind"] == "mcp_tool_call";
                let action = if is_ours && is_call {
                    "accept"
                } else {
                    "decline"
                };
                let content = if is_ours { json!({}) } else { Value::Null };
                answer(json!({ "action": action, "content": content, "_meta": null }))
            }
            "item/tool/requestUserInput" => answer(json!({ "answers": {} })),
            method => {
                let message = format!("Uncut doesn't handle {method}");
                json!({ "id": question, "error": { "code": UNKNOWN_METHOD, "message": message } })
            }
        };
        self.say(id, &answer);
    }

    pub(super) fn login_shell(&self) -> LoginShell {
        LoginShell::of(self.shared.options.environment.own().text("SHELL"))
    }

    /// Every file a change touches, and the folder it asks for.
    fn files_of(&self, id: SessionId, params: &Value) -> Vec<String> {
        let item = self.item_of(id, params);
        let mut files = item.map(changed_files).unwrap_or_default();
        files.extend(params["grantRoot"].as_str().map(str::to_string));
        files
    }

    fn item_of(&self, id: SessionId, params: &Value) -> Option<&Value> {
        let items = &self.sessions.get(&id)?.codex.items;
        items.get(text_at(params, "itemId"))
    }

    fn on_codex_news(&mut self, id: SessionId, method: &str, params: &Value) {
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        let agent = session.agent.clone();
        let thread = params["threadId"].as_str();
        if thread.is_some()
            && session.codex.thread.is_some()
            && thread != session.codex.thread.as_deref()
        {
            return;
        }
        match method {
            "mcpServer/startupStatus/updated"
                if params["name"] == "uncut" && params["status"] == "failed" =>
            {
                return self.fail_and_close(id, NO_TOOLS);
            }
            "thread/compacted" => {
                if let Some(member) = self.member_mut(&agent) {
                    member.told = Default::default();
                }
                return;
            }
            "serverRequest/resolved" => {
                let key = format!("codex-{}", as_text(&params["requestId"]));
                return self.forget_permits(id, |known| known == key);
            }
            _ => {}
        }
        let turn = session.turn.clone();
        let running = self
            .member(&agent)
            .and_then(|member| member.running.as_ref());
        if running.is_some_and(|it| Some(&it.turn) == turn.as_ref() && !it.is_ending) {
            self.on_codex_work(id, &agent, method, params);
        }
    }

    fn on_codex_work(&mut self, id: SessionId, agent: &str, method: &str, params: &Value) {
        match method {
            "turn/started" => {
                if let (Some(session), Some(turn)) =
                    (self.sessions.get_mut(&id), params["turn"]["id"].as_str())
                {
                    session.codex.turn = Some(turn.to_string());
                }
                self.delivered(agent);
            }
            "item/started" => self.on_codex_item(id, agent, &params["item"], false),
            "item/completed" => self.on_codex_item(id, agent, &params["item"], true),
            "item/agentMessage/delta"
            | "item/reasoning/summaryTextDelta"
            | "item/reasoning/textDelta" => {
                let member = self.member_mut(agent);
                let is_news = member.and_then(|member| {
                    member.change_running(|running, turn| running.codex_items.on_text(params, turn))
                });
                if is_news == Some(true) {
                    self.publish_soon();
                }
            }
            "thread/tokenUsage/updated" => self.note_codex_usage(id, agent, &params["tokenUsage"]),
            "account/rateLimits/updated" => self.on_codex_limit(id, agent, &params["rateLimits"]),
            "error" if uncut_compat::json::is_truthy(&params["willRetry"]) => {
                let said = params["error"]["message"]
                    .as_str()
                    .unwrap_or("the request failed");
                self.warn(
                    agent,
                    Some(format!("Codex is retrying: {}", head(said, 200))),
                );
            }
            "turn/completed" => self.on_codex_result(id, agent, &params["turn"]),
            _ => {}
        }
    }

    fn on_codex_item(&mut self, id: SessionId, agent: &str, item: &Value, is_over: bool) {
        let key = text_at(item, "id").to_string();
        if key.is_empty() {
            return;
        }
        if let Some(session) = self.sessions.get_mut(&id) {
            if is_over {
                session.codex.items.remove(&key);
            } else {
                session.codex.items.insert(key.clone(), item.clone());
            }
        }
        let words = self.words();
        let Some(member) = self.member_mut(agent) else {
            return;
        };
        let call = member.change_running(|running, turn| match is_over {
            true => {
                running.trail.end_call(&key);
                running.codex_items.on_completed(item, turn, &words)
            }
            false => running.codex_items.on_started(item, turn, &words),
        });
        if let Some(call) = call.flatten() {
            member.rights.is_web_used |= call.tool == "WebSearch";
            if let Some(running) = &mut member.running {
                running.tools.insert(call.id.clone(), call.tool.clone());
            }
            self.point_at(agent, &call);
        }
        self.publish();
    }

    fn note_codex_usage(&mut self, id: SessionId, agent: &str, usage: &Value) {
        let last = &usage["last"];
        let count = |key: &str| last[key].as_f64();
        let used = count("totalTokens").unwrap_or_else(|| {
            count("inputTokens").unwrap_or_default() + count("outputTokens").unwrap_or_default()
        });
        let Some(session) = self.sessions.get(&id).filter(|_| used > 0.0) else {
            return;
        };
        let prompt = uncut_compat::text::utf16_len(&session.setup.system_prompt);
        let system = system_and_tools(prompt, session.tools_length);
        let model = session.model.clone().or(session.setup.model.clone());
        let window = usage["modelContextWindow"]
            .as_f64()
            .filter(|window| *window > 0.0);
        if let Some(member) = self.member_mut(agent) {
            member.context = Some(uncut_protocol::agent::ContextUse {
                window,
                model,
                ..split(used, system, message_tokens(member))
            });
        }
        self.publish_soon();
    }

    fn on_codex_limit(&mut self, id: SessionId, agent: &str, limits: &Value) {
        let limit = codex_limit(limits, now_ms());
        let resets_at = limit.as_ref().and_then(|(_, resets_at)| *resets_at);
        if let Some(session) = self.sessions.get_mut(&id) {
            session.codex.resets_at = resets_at.or(session.codex.resets_at);
        }
        self.warn(agent, limit.map(|(notice, _)| notice));
    }

    fn warn(&mut self, agent: &str, warning: Option<String>) {
        if let Some(member) = self.member_mut(agent)
            && member.warning != warning
        {
            member.warning = warning;
            self.publish();
        }
    }

    fn on_codex_result(&mut self, id: SessionId, agent: &str, result: &Value) {
        let resets_at = self.sessions.get_mut(&id).and_then(|session| {
            session.codex.turn = None;
            session.codex.resets_at
        });
        let Some(running) = self
            .member(agent)
            .and_then(|member| member.running.as_ref())
        else {
            return;
        };
        let status = text_at(result, "status");
        if running.is_stopped || status == "interrupted" {
            let error = running.stop_reason.clone();
            let ended = Ended::with(TurnStatus::Cancelled);
            return self.finish(agent, Ended { error, ..ended });
        }
        if let Some(failure) = running.failure.clone() {
            return self.finish(agent, Ended::failed(failure));
        }
        if status == "failed" {
            let error = &result["error"];
            let said = match text_at(error, "message").trim() {
                "" => "it reported an error",
                said => said,
            };
            let known = why_codex_failed(error, resets_at, now_ms());
            let why = known.unwrap_or_else(|| format!("Codex stopped: {said}"));
            return self.finish(agent, Ended::failed(why));
        }
        let was_reminded = running.is_reminded;
        if let Some(reminder) = self.reminder(agent) {
            let input = json!([{ "type": "text", "text": reminder, "text_elements": [] }]);
            return self.start_codex_turn(id, input);
        }
        let seconds = result["durationMs"].as_f64().filter(|_| !was_reminded);
        self.tidy_up(agent, seconds);
    }

    pub(super) fn why_codex_ended(&self, session: &Session, ending: &Ending) -> String {
        let ending = Ending {
            errors: COLOUR_CODES.replace_all(&ending.errors, "").into_owned(),
            ..*ending
        };
        let why = last_words(&ending);
        let error = json!({ "message": why });
        let known = why_codex_failed(&error, session.codex.resets_at, now_ms());
        known.unwrap_or_else(|| format!("Codex stopped: {why}"))
    }
}

/// The message that waited for the conversation goes into it.
fn session_ready(team: &mut Team, id: SessionId) {
    let waiting = team.sessions.get_mut(&id).and_then(|session| {
        session.is_ready = true;
        session.waiting.take()
    });
    if let Some(input) = waiting {
        team.start_codex_turn(id, input);
    }
}

fn as_text(id: &Value) -> String {
    id.as_str().map_or_else(|| id.to_string(), str::to_string)
}
