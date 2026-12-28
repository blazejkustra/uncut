//! How long the agents and the user may take.

use std::time::Duration;

use crate::environment::Variables;

const MINUTE: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug)]
pub(super) struct Times {
    /// A session without a turn. The next message goes on with its conversation in another one.
    pub idle: Duration,
    pub handshake: Duration,
    /// From Stop until the program is killed.
    pub interrupt: Duration,
    /// Between a program's end being asked and being forced.
    pub graceful: Duration,
    pub kill: Duration,
    /// A card about money or a big change.
    pub approval: Duration,
    pub question: Duration,
    /// A permission waits for as long as the user is away.
    pub permission: Option<Duration>,
    pub publish: Duration,
    /// A tool waits so long for its export, which goes on after that.
    pub export: Duration,
    /// The same for an agent outside Uncut. Codex gives up on a call after 60 seconds.
    pub export_outside: Duration,
    /// From an outside agent's last call until its turn ends.
    pub outside: Duration,
}

impl Times {
    pub fn of(variables: &Variables) -> Self {
        let set = |name: &str| {
            let milliseconds = variables.text(name)?.trim().parse::<u64>().ok()?;
            (milliseconds > 0).then(|| Duration::from_millis(milliseconds))
        };
        let answer = set("UNCUT_APPROVAL_MS");
        let export = set("UNCUT_EXPORT_WAIT_MS");
        Self {
            idle: set("UNCUT_AGENT_IDLE_MS").unwrap_or(15 * MINUTE),
            handshake: set("UNCUT_AGENT_INIT_MS").unwrap_or(Duration::from_secs(10)),
            interrupt: set("UNCUT_AGENT_INTERRUPT_MS").unwrap_or(Duration::from_secs(3)),
            graceful: Duration::from_secs(5),
            kill: Duration::from_millis(1500),
            approval: answer.unwrap_or(2 * MINUTE),
            question: answer.unwrap_or(15 * MINUTE),
            permission: answer,
            publish: Duration::from_millis(80),
            export: export.unwrap_or(25 * MINUTE),
            export_outside: export.unwrap_or(Duration::from_secs(45)),
            outside: set("UNCUT_EXTERNAL_IDLE_MS").unwrap_or(Duration::from_secs(30)),
        }
    }
}
