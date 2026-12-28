//! What Claude Code says, line by line.

use serde_json::{Value, json};
use uncut_protocol::agent::{Compacted, ContextUse, TurnKind, TurnStatus};
use uncut_store::iso_now;

use super::Team;
use super::alarms::Alarm;
use super::end::{Ended, now_ms};
use super::permits::{Permit, Question};
use super::sessions::{control_request, last_words};
use crate::cursor::Call;
use crate::js::text_at;
use crate::limits::{LimitNews, SignIn, has_failed, why_claude_failed};
use crate::session::writing::{Called, result_text, secrets_in, short_name};
use crate::session::{Conversation, Ending, Session, SessionId};
use crate::usage::{
    ModelNames, added_to_message, answer_tokens, reported_usage, result_window, split,
    started_model, system_and_tools,
};

const NO_TOOLS: &str =
    "Uncut's tools didn't start for Claude Code, so it couldn't see or edit the project.";
const MOST_SECRETS: usize = 20_000;

impl Team {
    pub(super) fn on_claude(&mut self, id: SessionId, message: &Value) {
        match (text_at(message, "type"), text_at(message, "subtype")) {
            ("system", "init") => self.on_started(id, message),
            ("system", "compact_boundary") => self.on_compacted(id, message),
            ("control_response", _) => self.on_response(id, &message["response"]),
            ("control_request", _) => self.on_request(id, message),
            ("control_cancel_request", _) => {
                let request = as_id(&message["request_id"]);
                self.forget_permits(id, |key| key == request);
            }
            ("keep_alive" | "system", _) => {}
            _ => self.on_work(id, message),
        }
    }

    fn on_started(&mut self, id: SessionId, message: &Value) {
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        session.has_started = true;
        session.model = started_model(message).or(session.model.take());
        let sign_in = message["apiKeySource"].as_str().map(str::to_string);
        session.sign_in = sign_in.or(session.sign_in.take());
        let agent = session.agent.clone();
        if let Some(conversation) = message["session_id"].as_str() {
            self.remember_conversation(&agent, conversation);
        }
        let mut servers = message["mcp_servers"].as_array().into_iter().flatten();
        let has_failed = servers.any(|it| it["name"] == "uncut" && it["status"] == "failed");
        if has_failed {
            self.fail_and_close(id, NO_TOOLS);
        }
    }

    /// `conversation` as the project keeps it.
    pub(super) fn remember_conversation(&mut self, agent: &str, conversation: &str) {
        let Some(conversation) = Conversation::parse(conversation) else {
            return tracing::warn!("an agent's conversation has an id that isn't one");
        };
        let member = self.member_mut(agent);
        let is_new =
            |member: &&mut super::Member| member.conversation.as_ref() != Some(&conversation);
        if let Some(member) = member.filter(is_new) {
            member.conversation = Some(conversation);
            self.save(agent);
        }
    }

    /// Ends the program. Its turn ends with it, for this reason.
    pub(super) fn fail_and_close(&mut self, id: SessionId, why: &str) {
        if let Some((agent, Some(turn))) = self.worker(id) {
            let running = self
                .member_mut(&agent)
                .and_then(|member| member.running.as_mut());
            if let Some(running) = running.filter(|it| it.turn == turn && !it.is_stopped) {
                running.failure = Some(why.to_string());
            }
        }
        self.close(id, true);
    }

    /// The conversation is a summary now: the next message tells the brand kit and the plan again.
    fn on_compacted(&mut self, id: SessionId, message: &Value) {
        let Some((agent, _)) = self.worker(id) else {
            return;
        };
        let Some(member) = self.member_mut(&agent) else {
            return;
        };
        member.told = Default::default();
        let about = &message["compact_metadata"];
        let tokens = |key: &str| about[key].as_f64().filter(|tokens| *tokens >= 0.0);
        member.change_running(|running, turn| {
            running.is_usage_old = true;
            turn.compacted = Some(Compacted {
                trigger: about["trigger"].as_str().unwrap_or("auto").to_string(),
                before: tokens("pre_tokens"),
                after: tokens("post_tokens"),
            });
        });
        self.publish();
    }

    fn on_response(&mut self, id: SessionId, response: &Value) {
        let request = as_id(&response["request_id"]);
        let is_success = response["subtype"] == "success";
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        if session.handshake.as_ref() == Some(&request) {
            if !is_success {
                tracing::warn!(
                    "Claude Code refused the handshake: {}",
                    text_at(response, "error")
                );
            }
            session.handshake = None;
            return self.greeted(id);
        }
        let asked = session
            .context_question
            .take_if(|(asked, _)| *asked == request);
        if let Some((_, is_after_compaction)) = asked.filter(|_| is_success) {
            self.on_context(id, &response["response"], is_after_compaction);
        }
    }

    fn greeted(&mut self, id: SessionId) {
        self.alarms.cancel(&Alarm::Handshake(id));
        self.ask_context(id, false);
        self.now_ready(id);
    }

    /// The message that waited goes.
    pub(super) fn now_ready(&mut self, id: SessionId) {
        let session = self.sessions.get_mut(&id);
        let waiting = session.and_then(|session| {
            session.is_ready = true;
            session.waiting.take()
        });
        if let Some(message) = waiting {
            self.say(id, &message);
        }
    }

    /// How large the context may get, and after a compaction how large it is.
    fn ask_context(&mut self, id: SessionId, is_after_compaction: bool) {
        let request = json!({ "subtype": "get_context_usage", "detail": "summary" });
        let (question, message) = control_request("ctx", request);
        if let Some(session) = self
            .sessions
            .get_mut(&id)
            .filter(|session| !session.is_closed)
        {
            session.context_question = Some((question, is_after_compaction));
            self.say(id, &message);
        }
    }

    fn on_request(&mut self, id: SessionId, message: &Value) {
        let request = &message["request"];
        if request["subtype"] != "can_use_tool" {
            return;
        }
        self.permit(Permit {
            session: id,
            key: as_id(&message["request_id"]),
            tool: text_at(request, "tool_name").to_string(),
            input: match request["input"].is_object() {
                true => request["input"].clone(),
                false => json!({}),
            },
            question: Question::Claude {
                call: request["tool_use_id"].as_str().map(str::to_string),
            },
        });
    }

    /// What belongs to the turn.
    fn on_work(&mut self, id: SessionId, message: &Value) {
        let Some((agent, turn)) = self.worker(id) else {
            return;
        };
        let running = self
            .member_mut(&agent)
            .and_then(|member| member.running.as_mut());
        let running = running.filter(|it| Some(&it.turn) == turn.as_ref() && !it.is_ending);
        let Some(running) = running else {
            return;
        };
        let kind = text_at(message, "type");
        if kind == "rate_limit_event" {
            let news = running.limits.note(&message["rate_limit_info"], now_ms());
            return self.on_limit(&agent, news);
        }
        let is_helper = message["parent_tool_use_id"].is_string();
        if kind == "assistant" && !is_helper {
            running.limits.note_error(message);
        }
        self.watch_data(&agent, message);
        if is_helper {
            return self.on_helper(&agent, message);
        }
        match kind {
            "stream_event" => {
                self.delivered(&agent);
                self.on_event(&agent, &message["event"]);
            }
            "assistant" => {
                self.delivered(&agent);
                self.on_answer(id, &agent, message);
            }
            "user" => {
                self.delivered(&agent);
                self.on_results(&agent, message);
            }
            "result" => {
                self.delivered(&agent);
                self.on_result(id, &agent, message);
            }
            _ => {}
        }
    }

    fn on_limit(&mut self, agent: &str, news: Option<LimitNews>) {
        let Some(news) = news else {
            return;
        };
        if let Some(member) = self.member_mut(agent) {
            member.warning = match news {
                LimitNews::Paused(notice) => Some(notice),
                LimitNews::Cleared => None,
            };
        }
        self.publish();
    }

    /// Remembers what the turn does with the web and which secrets it reads, its helpers' work
    /// included.
    fn watch_data(&mut self, agent: &str, message: &Value) {
        let Some(member) = self.member_mut(agent) else {
            return;
        };
        let (Some(running), rights) = (&mut member.running, &mut member.rights) else {
            return;
        };
        for block in message["message"]["content"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let ("tool_use", Some(tool)) = (text_at(block, "type"), block["name"].as_str()) {
                running.tools.insert(as_id(&block["id"]), tool.to_string());
                if crate::tools::is_known(tool) && !running.bare_calls.iter().any(|it| it == tool) {
                    running.bare_calls.push(tool.to_string());
                }
                rights.is_web_used |= is_web(tool);
            } else if message["type"] == "user" && block["type"] == "tool_result" {
                let tool = running.tools.get(&as_id(&block["tool_use_id"]));
                if tool.is_some_and(|tool| is_web(tool)) || rights.secrets.len() > MOST_SECRETS {
                    continue;
                }
                let said = result_text(&block["content"]);
                rights.secrets.extend(secrets_in(&said).map(str::to_string));
            }
        }
    }

    fn on_helper(&mut self, agent: &str, message: &Value) {
        let project = self
            .loaded
            .as_ref()
            .map(|loaded| loaded.view.project.clone());
        let running = self
            .member_mut(agent)
            .and_then(|member| member.running.as_mut());
        let (Some(running), "assistant") = (running, text_at(message, "type")) else {
            return;
        };
        let parent = text_at(message, "parent_tool_use_id");
        let blocks = message["message"]["content"]
            .as_array()
            .into_iter()
            .flatten();
        let mut has_moved = false;
        for block in blocks.filter(|block| block["type"] == "tool_use") {
            let tool = short_name(text_at(block, "name"));
            running
                .trail
                .follow_child(parent, tool, &block["input"], project.as_ref());
            has_moved = true;
        }
        if has_moved {
            self.publish_soon();
        }
    }

    fn on_event(&mut self, agent: &str, event: &Value) {
        let words = self.words();
        let member = self.member_mut(agent);
        let is_news = member.and_then(|member| {
            member.change_running(|running, turn| running.writing.on_event(event, turn, &words))
        });
        if is_news == Some(true) {
            self.publish_soon();
        }
    }

    fn on_answer(&mut self, id: SessionId, agent: &str, message: &Value) {
        self.note_usage(id, agent, message);
        let words = self.words();
        let member = self.member_mut(agent);
        let calls = member.and_then(|member| {
            member.change_running(|running, turn| {
                running
                    .writing
                    .on_message(&message["message"], turn, &words)
            })
        });
        for call in calls.into_iter().flatten() {
            self.point_at(agent, &call);
        }
        self.publish();
    }

    /// The agent's cursor goes to what the call touches.
    pub(super) fn point_at(&mut self, agent: &str, call: &Called) {
        let words = self.words();
        let is_logged = self.shared.options.environment.logs_calls();
        let running = self
            .member_mut(agent)
            .and_then(|member| member.running.as_mut());
        if let Some(running) = running {
            if is_logged {
                let announced = (call.tool.clone(), call.input.clone());
                running.announced.push(announced);
            }
            let call = Call {
                id: &call.id,
                step: call.place,
                tool: &call.tool,
                input: &call.input,
                label: words.doing(&call.tool, &call.input),
            };
            running.trail.follow(call, words.project.as_ref());
        }
    }

    fn on_results(&mut self, agent: &str, message: &Value) {
        let blocks = message["message"]["content"]
            .as_array()
            .into_iter()
            .flatten();
        let results: Vec<_> = blocks
            .filter(|block| block["type"] == "tool_result")
            .collect();
        if let Some(member) = self.member_mut(agent) {
            member.change_running(|running, turn| {
                for result in results {
                    running.trail.end_call(&as_id(&result["tool_use_id"]));
                    running.writing.on_result(result, turn);
                }
            });
        }
        self.publish();
    }

    /// The message was read: what it told needn't be told again.
    pub(super) fn delivered(&mut self, agent: &str) {
        let Some(member) = self.member_mut(agent) else {
            return;
        };
        let is_compaction = member
            .running_turn()
            .is_some_and(|turn| turn.kind == Some(TurnKind::Compact));
        let running = member
            .running
            .as_mut()
            .filter(|running| !running.is_delivered);
        let Some(running) = running else {
            return;
        };
        running.is_delivered = true;
        if is_compaction {
            return;
        }
        member.seen_to = member.seen_to.max(running.note_revision);
        member.carried.clear();
        member.pending.clear();
        let pending = member
            .told
            .pending
            .take_if(|pending| pending.turn == running.turn);
        if let Some(pending) = pending {
            member.told.known = Some(pending.known);
            member.told.conversation = member.conversation.clone();
        }
        self.renew_notes();
        self.save(agent);
    }

    /// How full the conversation is, from an answer or from a result.
    fn note_usage(&mut self, id: SessionId, agent: &str, message: &Value) {
        let Self {
            sessions,
            loaded,
            windows,
            ..
        } = self;
        let members = loaded.iter_mut().flat_map(|loaded| &mut loaded.members);
        let member = members.into_iter().find(|member| member.info.id == agent);
        let (Some(session), Some(member)) = (sessions.get(&id), member) else {
            return;
        };
        let last = member.context.as_ref();
        let last_model = last.and_then(|last| last.model.as_deref());
        let names = |answered| ModelNames {
            answered,
            started: session.model.as_deref(),
            chosen: session.setup.model.as_deref(),
        };
        let Some((tokens, model)) = answer_tokens(message) else {
            let model = last_model
                .or(session.model.as_deref())
                .or(session.setup.model.as_deref());
            let window = session.window.or_else(|| result_window(message, model));
            if let (Some(window), Some(key)) = (window, names(last_model).key())
                && last.is_some()
            {
                windows.insert(key, window);
            }
            if let (Some(window), Some(context)) = (window, &mut member.context) {
                context.window = Some(window);
            }
            return;
        };
        let known = names(model).window(windows);
        let model = model
            .or(session.model.as_deref())
            .or(session.setup.model.as_deref());
        let same = last.filter(|last| last.model.as_deref() == model);
        let system = system_and_tools(
            uncut_compat::text::utf16_len(&session.setup.system_prompt),
            session.tools_length,
        );
        let context = ContextUse {
            window: session
                .window
                .or(known)
                .or(same.and_then(|last| last.window)),
            compact_at: session.compact_at.or(same.and_then(|last| last.compact_at)),
            model: model.map(str::to_string),
            fresh: Some(tokens.fresh),
            cache_read: Some(tokens.cache_read),
            cache_write: Some(tokens.cache_write),
            output: Some(tokens.output),
            answered_at: Some(iso_now()),
            billed_to_key: Some(sign_in(session).is_key()).filter(|is_key| *is_key),
            ..split(tokens.read(), system, message_tokens(member))
        };
        member.context = Some(context);
        if let Some(running) = &mut member.running {
            running.is_usage_old = false;
        }
    }

    fn on_context(&mut self, id: SessionId, reply: &Value, is_after_compaction: bool) {
        let Some(usage) = reported_usage(reply) else {
            return;
        };
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        session.window = usage.window.or(session.window);
        session.compact_at = usage.compact_at.or(session.compact_at);
        let (window, compact_at) = (session.window, session.compact_at);
        let names = ModelNames {
            answered: None,
            started: session.model.as_deref(),
            chosen: session.setup.model.as_deref(),
        };
        let key = names.key();
        let system = system_and_tools(
            uncut_compat::text::utf16_len(&session.setup.system_prompt),
            session.tools_length,
        );
        let agent = session.agent.clone();
        if let (Some(key), Some(window)) = (key, usage.window) {
            self.windows.insert(key, window);
        }
        let Some(member) = self.member_mut(&agent) else {
            return;
        };
        let last = member.context.take();
        member.context = match (usage.total.filter(|_| is_after_compaction), last) {
            (Some(total), last) => Some(ContextUse {
                window,
                compact_at,
                model: last.as_ref().and_then(|last| last.model.clone()),
                answered_at: Some(iso_now()),
                billed_to_key: last.and_then(|last| last.billed_to_key),
                ..split(total, system, 0.0)
            }),
            (None, Some(last)) => Some(ContextUse {
                window: window.or(last.window),
                compact_at: compact_at.or(last.compact_at),
                ..last
            }),
            (None, None) => return,
        };
        self.save(&agent);
        self.publish();
    }

    fn on_result(&mut self, id: SessionId, agent: &str, result: &Value) {
        self.note_usage(id, agent, result);
        let Some(member) = self.member(agent) else {
            return;
        };
        let (Some(running), Some(turn)) = (&member.running, member.running_turn()) else {
            return;
        };
        if turn.compacted.is_some() {
            let is_old = turn.kind == Some(TurnKind::Compact) || running.is_usage_old;
            self.ask_context(id, is_old);
        }
        let Some(running) = self
            .member(agent)
            .and_then(|member| member.running.as_ref())
        else {
            return;
        };
        let is_error = uncut_compat::json::is_truthy(&result["is_error"]);
        if running.is_stopped && is_error {
            let error = running.stop_reason.clone();
            let ended = Ended::with(TurnStatus::Cancelled);
            return self.finish(agent, Ended { error, ..ended });
        }
        if let Some(failure) = running.failure.clone() {
            return self.finish(agent, Ended::failed(failure));
        }
        let has_gone_on = running.has_gone_on;
        if !is_error && !has_failed(result) {
            if let Some(reminder) = self.reminder(agent) {
                self.say(
                    id,
                    &user_message(vec![json!({ "type": "text", "text": reminder })]),
                );
                return;
            }
            let seconds = result["duration_ms"].as_f64().filter(|_| !has_gone_on);
            return self.tidy_up(agent, seconds);
        }
        let why = self
            .sessions
            .get(&id)
            .and_then(|session| self.why_failed(session, agent, result));
        let why = why.unwrap_or_else(|| format!("Claude Code stopped: {}", own_words(result)));
        self.finish(agent, Ended::failed(why));
    }

    fn why_failed(&self, session: &Session, agent: &str, result: &Value) -> Option<String> {
        let environment = &self.shared.options.environment;
        let folder = environment
            .own()
            .get("CLAUDE_CONFIG_DIR")
            .map(std::path::Path::new);
        let sign_in = SignIn {
            key_place: environment.key_place(),
            ..sign_in(session)
        };
        let running = self.member(agent)?.running.as_ref()?;
        why_claude_failed(result, &running.limits, now_ms(), folder, sign_in)
    }

    pub(super) fn why_claude_ended(
        &self,
        session: &Session,
        agent: &str,
        ending: &Ending,
    ) -> String {
        let why = last_words(ending);
        let known = self.why_failed(session, agent, &json!({ "result": why }));
        known.unwrap_or_else(|| format!("Claude Code stopped: {why}"))
    }
}

fn sign_in(session: &Session) -> SignIn<'_> {
    SignIn {
        source: session.sign_in.as_deref(),
        key_place: None,
    }
}

/// Roughly what the message of the running turn takes, without the user's words.
pub(super) fn message_tokens(member: &super::Member) -> f64 {
    let words = member.running.as_ref().zip(member.running_turn());
    words.map_or(0.0, |(running, turn)| {
        added_to_message(&running.message, &turn.prompt)
    })
}

fn own_words(result: &Value) -> String {
    let said = uncut_compat::text::trim(text_at(result, "result"));
    if !said.is_empty() {
        return said.to_string();
    }
    let errors = result["errors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str);
    let errors = errors.collect::<Vec<_>>().join(" ");
    let subtype = text_at(result, "subtype");
    let known = [errors.as_str(), subtype]
        .into_iter()
        .find(|words| !words.is_empty());
    known.unwrap_or("it reported an error").to_string()
}

pub(super) fn user_message(content: Vec<Value>) -> Value {
    let message = json!({ "role": "user", "content": content });
    json!({ "type": "user", "message": message, "parent_tool_use_id": null })
}

fn is_web(tool: &str) -> bool {
    matches!(tool, "WebSearch" | "WebFetch")
}

/// An id, which some versions write as a number.
fn as_id(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_string)
}
