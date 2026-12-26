use std::collections::VecDeque;
use std::sync::Arc;

use serde_json::Value;

const KEPT: usize = 8;

/// The last few states asked for, so that an edit and an undo don't rebuild them.
#[derive(Debug, Default)]
pub(super) struct RecentStates(VecDeque<(i64, Arc<Value>)>);

impl RecentStates {
    pub fn get(&self, revision: i64) -> Option<Arc<Value>> {
        self.0
            .iter()
            .find(|(known, _)| *known == revision)
            .map(|(_, state)| Arc::clone(state))
    }

    pub fn remember(&mut self, revision: i64, state: Arc<Value>) {
        self.keep(|known| known != revision);
        self.0.push_back((revision, state));
        if self.0.len() > KEPT {
            self.0.pop_front();
        }
    }

    pub fn keep(&mut self, is_kept: impl Fn(i64) -> bool) {
        self.0.retain(|(revision, _)| is_kept(*revision));
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}
