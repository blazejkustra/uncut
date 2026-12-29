use std::sync::Arc;

use crossbeam_channel::Sender;

use super::MakeDevice;
use super::desk::Order;
use crate::{AudioClock, AudioDevice, DeviceEvent, Playout, SilentDevice};

/// Where the mix plays: a device while there is one and something to hear, else the host's clock.
pub struct Output {
    make: Option<MakeDevice>,
    device: Option<Box<dyn AudioDevice>>,
    silent: SilentDevice,
    playing_on: Option<Kind>,
    playout: Option<Playout>,
    clock: Arc<AudioClock>,
    orders: Sender<Order>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Device,
    Silent,
}

impl Output {
    pub fn new(
        make: Option<MakeDevice>,
        playout: Playout,
        clock: Arc<AudioClock>,
        orders: Sender<Order>,
    ) -> Self {
        Self {
            make,
            device: None,
            silent: SilentDevice::default(),
            playing_on: None,
            playout: Some(playout),
            clock,
            orders,
        }
    }

    pub fn clock(&self) -> &AudioClock {
        &self.clock
    }

    pub fn is_running(&self) -> bool {
        self.playing_on.is_some()
    }

    /// Runs on the right output. False when that should be a device and none starts.
    pub fn run(&mut self, is_audible: bool) -> bool {
        let wanted = match (is_audible, &self.make) {
            (true, Some(_)) => Kind::Device,
            _ => Kind::Silent,
        };
        if self.playing_on == Some(wanted) {
            return true;
        }
        self.stop();
        if wanted == Kind::Device && self.start(Kind::Device) {
            return true;
        }
        self.start(Kind::Silent);
        wanted == Kind::Silent
    }

    /// The device is gone: the host's clock goes on.
    pub fn go_silent(&mut self) {
        self.stop();
        self.device = None;
        self.start(Kind::Silent);
    }

    pub fn stop(&mut self) {
        let playout = match self.playing_on.take() {
            Some(Kind::Device) => self.device.as_mut().and_then(|device| device.stop()),
            Some(Kind::Silent) => self.silent.stop(),
            None => return,
        };
        self.playout = playout;
    }

    fn start(&mut self, kind: Kind) -> bool {
        if kind == Kind::Device && self.device.is_none() {
            self.device = self.make.as_ref().and_then(|make| make().ok());
        }
        let device: Option<&mut dyn AudioDevice> = match kind {
            Kind::Device => self.device.as_mut().map(|device| &mut **device as _),
            Kind::Silent => Some(&mut self.silent),
        };
        let (Some(device), Some(playout)) = (device, self.playout.take()) else {
            return false;
        };
        let orders = self.orders.clone();
        let events = Arc::new(move |event: DeviceEvent| {
            let _ = orders.send(Order::Device(event));
        });
        let started = device.start(playout, Arc::clone(&self.clock), events);
        if started.is_err() {
            self.playout = device.stop();
            return false;
        }
        self.playing_on = Some(kind);
        true
    }
}
