//! What a step of the agent's work is called for people.

use std::sync::Arc;

use serde_json::Value;
use uncut_model::Project;

use crate::labels::{self, Around};
use crate::message::names::{Names, friendly};

/// The project as it is at the moment, for names in the chat.
#[derive(Clone, Debug, Default)]
pub struct Words {
    pub names: Option<Arc<Names>>,
    pub project: Option<Arc<Project>>,
    pub folder: String,
    pub home: String,
}

impl Words {
    fn around(&self) -> Around<'_> {
        Around {
            plugin: None,
            project: &self.folder,
            home: &self.home,
        }
    }

    pub fn done(&self, tool: &str, input: &Value) -> String {
        self.friendly(&labels::done(tool, input, self.around()))
    }

    pub fn doing(&self, tool: &str, input: &Value) -> String {
        self.friendly(&labels::doing(tool, input, self.around()))
    }

    pub fn friendly(&self, text: &str) -> String {
        friendly(self.names.as_deref(), text)
    }
}
