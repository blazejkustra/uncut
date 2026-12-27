use std::ffi::OsString;

use tokio::sync::OnceCell;
use uncut_agent::environment::{Environment, Variables};

/// The variables that plugins and drawings run with. The login shell is asked when the first of
/// them starts, once.
pub(crate) struct Programs {
    environment: Environment,
    asked: OnceCell<()>,
}

impl Programs {
    pub fn new(variables: Variables, version: &str) -> Self {
        Self {
            environment: Environment::new(variables, version),
            asked: OnceCell::new(),
        }
    }

    pub async fn environment(&self) -> &Environment {
        let ask = || self.environment.ask_shell();
        self.asked.get_or_init(ask).await;
        &self.environment
    }

    /// Without what the login shell says when it wasn't asked yet.
    pub fn known_environment(&self) -> &Environment {
        &self.environment
    }

    /// Without any key.
    pub async fn variables_of_plugins(&self) -> Vec<(String, OsString)> {
        let variables = self.environment().await.of_plugins();
        let variables = variables.iter();
        variables
            .map(|(name, value)| (name.to_string(), value.to_os_string()))
            .collect()
    }
}
