use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded, select};
use uncut_audio::DeviceEvent;

use super::Follow;
use super::hardware::{Delays, Device, Property};
use super::listeners::Listeners;

/// Changes come in bursts: a new default device, its rate, its buffer.
const BURST: Duration = Duration::from_millis(20);

/// Follows the output device on a thread of its own until it is dropped.
pub struct Watch {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    /// The delays are set when it returns.
    pub fn start(
        device: Device,
        follow: Follow,
        events: Arc<dyn Fn(DeviceEvent) + Send + Sync>,
    ) -> Self {
        let mut watching = Watching::new(device, follow, events);
        watching.move_to(device);
        let (stop, stopped) = bounded(0);
        let thread = thread::Builder::new()
            .name("uncut-sound-device".into())
            .spawn(move || watching.run(&stopped));
        Self {
            stop: Some(stop),
            thread: thread.ok(),
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Watching {
    device: Device,
    delays: Option<Delays>,
    follow: Follow,
    events: Arc<dyn Fn(DeviceEvent) + Send + Sync>,
    send: Sender<()>,
    notes: Receiver<()>,
    listeners: Option<Listeners>,
}

impl Watching {
    fn new(device: Device, follow: Follow, events: Arc<dyn Fn(DeviceEvent) + Send + Sync>) -> Self {
        let (send, notes) = bounded(1);
        Self {
            device,
            delays: None,
            follow,
            events,
            send,
            notes,
            listeners: None,
        }
    }

    fn run(mut self, stopped: &Receiver<()>) {
        loop {
            select! {
                recv(stopped) -> _ => return,
                recv(self.notes) -> _ => {
                    thread::sleep(BURST);
                    self.look_again();
                }
            }
        }
    }

    fn move_to(&mut self, device: Device) {
        self.device = device;
        device.use_short_buffer();
        let mut properties = device.properties();
        properties.push(Property::DEFAULT_OUTPUT);
        self.listeners = Some(Listeners::new(properties, self.send.clone()));
        self.read_delays();
    }

    fn read_delays(&mut self) {
        if let Some(delays) = self.device.delays() {
            self.follow.set(delays);
            self.delays = Some(delays);
        }
    }

    fn look_again(&mut self) {
        let _ = self.notes.try_recv();
        let Some(device) = Device::default_output() else {
            (self.events)(DeviceEvent::Lost);
            return;
        };
        let before = (self.device, self.delays);
        if device == self.device {
            self.read_delays();
        } else {
            self.move_to(device);
        }
        if (self.device, self.delays) != before {
            (self.events)(DeviceEvent::Changed);
        }
    }
}
