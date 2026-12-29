use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::Notify;
use uncut_protocol::Payload;

/// Changes that wait for one listener. Past this the oldest are dropped: every value is the whole
/// state, so a slow listener misses steps and never the newest state.
const MOST_WAITING: usize = 64;

/// Numbers the changes of every hub, so that a listener of several hubs sees them in order.
#[derive(Debug, Default)]
pub(crate) struct Order(AtomicU64);

/// A state, and those who follow it.
#[derive(Debug)]
pub(crate) struct Hub<T> {
    order: Arc<Order>,
    state: Mutex<State<T>>,
}

#[derive(Debug)]
struct State<T> {
    now: T,
    last_id: u64,
    listeners: Vec<Waiting<T>>,
}

#[derive(Debug)]
struct Waiting<T> {
    id: u64,
    changes: VecDeque<(u64, T)>,
    wake: Arc<Notify>,
}

/// The state when it was made, then every change. Ends when dropped.
#[derive(Debug)]
pub(crate) struct Listener<T: Clone> {
    hub: Arc<Hub<T>>,
    id: u64,
}

/// The events of a stream, whatever their type.
pub(crate) trait Events: Send {
    /// When the oldest waiting event happened, among all events.
    fn oldest(&self) -> Option<u64>;
    fn take(&self) -> Option<Payload>;
}

impl<T: Clone> Hub<T> {
    pub fn new(order: &Arc<Order>, now: T) -> Arc<Self> {
        Arc::new(Self {
            order: Arc::clone(order),
            state: Mutex::new(State {
                now,
                last_id: 0,
                listeners: Vec::new(),
            }),
        })
    }

    pub fn set(&self, value: T) {
        self.update(|now| *now = value);
    }

    pub fn update(&self, change: impl FnOnce(&mut T)) {
        let mut state = self.state();
        change(&mut state.now);
        let number = self.order.0.fetch_add(1, Ordering::Relaxed);
        let State { now, listeners, .. } = &mut *state;
        for listener in listeners {
            if listener.changes.len() == MOST_WAITING {
                listener.changes.pop_front();
            }
            listener.changes.push_back((number, now.clone()));
            listener.wake.notify_one();
        }
    }

    pub fn now(&self) -> T {
        self.state().now.clone()
    }

    /// `wake` is notified whenever an event waits.
    pub fn listen(self: &Arc<Self>, wake: Arc<Notify>) -> Listener<T> {
        let mut state = self.state();
        state.last_id += 1;
        let id = state.last_id;
        let number = self.order.0.fetch_add(1, Ordering::Relaxed);
        wake.notify_one();
        let changes = VecDeque::from([(number, state.now.clone())]);
        state.listeners.push(Waiting { id, changes, wake });
        Listener {
            hub: Arc::clone(self),
            id,
        }
    }

    fn state(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<T: Clone> Listener<T> {
    /// Takes everything that waits, and gives the last of it.
    pub fn newest(&self) -> Option<T> {
        let mut state = self.hub.state();
        let waiting = state.listeners.iter_mut().find(|it| it.id == self.id)?;
        let newest = waiting.changes.pop_back();
        waiting.changes.clear();
        newest.map(|(_, value)| value)
    }

    /// The oldest that waits.
    pub fn next(&self) -> Option<T> {
        let mut state = self.hub.state();
        let waiting = state.listeners.iter_mut().find(|it| it.id == self.id)?;
        waiting.changes.pop_front().map(|(_, value)| value)
    }
}

impl<T: Clone + Send + 'static> Events for Listener<T> {
    fn oldest(&self) -> Option<u64> {
        let state = self.hub.state();
        let waiting = state.listeners.iter().find(|it| it.id == self.id)?;
        waiting.changes.front().map(|(number, _)| *number)
    }

    fn take(&self) -> Option<Payload> {
        self.next().map(|value| Box::new(value) as Payload)
    }
}

impl<T: Clone> Drop for Listener<T> {
    fn drop(&mut self) {
        self.hub.state().listeners.retain(|it| it.id != self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taken(listener: &Listener<u32>) -> Vec<u32> {
        std::iter::from_fn(|| listener.take())
            .map(|value| *value.downcast().unwrap())
            .collect()
    }

    #[test]
    fn a_listener_gets_the_state_and_then_every_change() {
        let hub = Hub::new(&Arc::default(), 1);
        let listener = hub.listen(Arc::default());
        hub.set(2);
        hub.set(3);
        assert_eq!(taken(&listener), [1, 2, 3]);
        assert_eq!(taken(&hub.listen(Arc::default())), [3]);
    }

    #[test]
    fn a_slow_listener_keeps_the_newest() {
        let hub = Hub::new(&Arc::default(), 0);
        let listener = hub.listen(Arc::default());
        (1..=200).for_each(|value| hub.set(value));
        let seen = taken(&listener);
        assert_eq!(seen.len(), MOST_WAITING);
        assert_eq!(seen.last(), Some(&200));
        assert!(seen.is_sorted());
        hub.set(201);
        hub.set(202);
        assert_eq!((hub.now(), listener.newest()), (202, Some(202)));
        assert_eq!(listener.newest(), None);
    }

    #[test]
    fn a_dropped_listener_is_forgotten() {
        let hub = Hub::new(&Arc::default(), 0);
        drop(hub.listen(Arc::default()));
        assert!(hub.state().listeners.is_empty());
    }

    #[test]
    fn changes_of_two_hubs_have_one_order() {
        let order = Arc::default();
        let (first, second) = (Hub::new(&order, 0), Hub::new(&order, 0));
        let (one, two) = (first.listen(Arc::default()), second.listen(Arc::default()));
        taken(&one);
        taken(&two);
        second.set(1);
        first.set(1);
        assert!(two.oldest() < one.oldest());
    }
}
