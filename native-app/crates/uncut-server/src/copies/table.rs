//! Which copies the open project needs, and how far each of them is.

use std::sync::Arc;

use uncut_media::Cancel;
use uncut_protocol::{ProxyPhase, ProxyState, ProxyWait};

use super::runs::NoCopy;

/// Which kind waits until all of another are made: the first goes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Turn {
    Backwards,
    Vision,
    Small,
    Film,
}

/// One of the kinds of copies.
pub(super) trait Copy: Send + Sync + 'static {
    const TURN: Turn;

    /// Whether both are the same file.
    fn is(&self, other: &Self) -> bool;
    /// Its state without how far it is.
    fn describe(&self) -> ProxyState;
}

/// A copy the project needs, and whether it is there.
pub(super) struct Needed<C> {
    pub copy: C,
    pub is_there: bool,
}

pub(super) struct Line<C>(Vec<Entry<C>>);

struct Entry<C> {
    copy: Arc<C>,
    phase: Phase,
}

enum Phase {
    Queued,
    Running {
        share: f64,
        cancel: Cancel,
    },
    /// `is_news` for one that was made since the project was last looked at.
    Done {
        is_news: bool,
    },
    Failed {
        share: f64,
        why: String,
    },
}

impl<C> Default for Line<C> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<C: Copy> Line<C> {
    /// Takes over what is known of the copies that are still needed, and stops the others.
    pub fn replace(&mut self, needed: Vec<Needed<C>>) {
        let mut before = std::mem::take(&mut self.0);
        for Needed { copy, is_there } in needed {
            let known = before.iter().position(|entry| entry.copy.is(&copy));
            let known = known.map(|index| before.swap_remove(index));
            let known = known.filter(|entry| !matches!(entry.phase, Phase::Done { .. }));
            self.0.push(match known {
                Some(entry) if !is_there || entry.is_running() => entry,
                _ => Entry {
                    copy: Arc::new(copy),
                    phase: if is_there {
                        Phase::Done { is_news: false }
                    } else {
                        Phase::Queued
                    },
                },
            });
        }
        before.iter().for_each(Entry::stop);
    }

    pub fn stop(&self) {
        self.0.iter().for_each(Entry::stop);
    }

    pub fn is_busy(&self) -> bool {
        let mut entries = self.0.iter();
        entries.any(|entry| entry.is_running() || matches!(entry.phase, Phase::Queued))
    }

    /// The first that waits, which runs from now on.
    pub fn begin(&mut self) -> Option<(Arc<C>, Cancel)> {
        let mut entries = self.0.iter_mut();
        let entry = entries.find(|entry| matches!(entry.phase, Phase::Queued))?;
        let cancel = Cancel::default();
        entry.phase = Phase::Running {
            share: 0.0,
            cancel: cancel.clone(),
        };
        Some((Arc::clone(&entry.copy), cancel))
    }

    pub fn tell(&mut self, copy: &Arc<C>, now: f64) {
        if let Some(Phase::Running { share, .. }) = self.phase_of(copy) {
            *share = now;
        }
    }

    pub fn finish(&mut self, copy: &Arc<C>, made: Result<(), NoCopy>) {
        let Some(phase) = self.phase_of(copy) else {
            return;
        };
        let reached = match phase {
            Phase::Running { share, .. } => *share,
            _ => 0.0,
        };
        *phase = match made {
            Ok(()) => Phase::Done { is_news: true },
            Err(NoCopy::Cancelled) => Phase::Queued,
            Err(NoCopy::Failed(why)) => Phase::Failed {
                share: reached,
                why,
            },
        };
    }

    fn phase_of(&mut self, copy: &Arc<C>) -> Option<&mut Phase> {
        let mut entries = self.0.iter_mut();
        let entry = entries.find(|entry| Arc::ptr_eq(&entry.copy, copy))?;
        Some(&mut entry.phase)
    }

    pub fn finished(&self) -> impl Iterator<Item = &Arc<C>> {
        let done = |entry: &&Entry<C>| matches!(entry.phase, Phase::Done { .. });
        self.0.iter().filter(done).map(|entry| &entry.copy)
    }

    pub fn copies(&self) -> impl Iterator<Item = &Arc<C>> {
        self.0.iter().map(|entry| &entry.copy)
    }

    /// Each with its state.
    pub fn told(&self, waits_for_export: bool) -> impl Iterator<Item = (&C, ProxyState)> {
        let entries = self.0.iter();
        entries.map(move |entry| (&*entry.copy, entry.state(waits_for_export)))
    }

    pub fn states(&self, waits_for_export: bool) -> impl Iterator<Item = ProxyState> {
        self.0
            .iter()
            .map(move |entry| entry.state(waits_for_export))
    }
}

impl<C: Copy> Entry<C> {
    fn is_running(&self) -> bool {
        matches!(self.phase, Phase::Running { .. })
    }

    fn stop(&self) {
        if let Phase::Running { cancel, .. } = &self.phase {
            cancel.cancel();
        }
    }

    fn state(&self, waits_for_export: bool) -> ProxyState {
        let mut state = self.copy.describe();
        match &self.phase {
            Phase::Queued => {
                state.phase = ProxyPhase::Queued;
                state.progress = Some(0.0);
                state.waiting = waits_for_export.then_some(ProxyWait::Export);
            }
            Phase::Running { share, .. } => {
                state.phase = ProxyPhase::Running;
                state.progress = Some(*share);
            }
            Phase::Done { is_news } => {
                state.phase = ProxyPhase::Done;
                let is_told = *is_news || state.reverse.is_some();
                state.progress = is_told.then_some(1.0);
            }
            Phase::Failed { share, why } => {
                state.phase = ProxyPhase::Failed;
                state.progress = Some(*share);
                state.error = Some(why.clone());
            }
        }
        state
    }
}
