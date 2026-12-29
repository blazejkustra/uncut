//! How large the files become that the sheet offers. The server makes short pieces of each, one after
//! another, and none while an export runs.

use std::time::Duration;

use gpui::{Context, Entity, Task};
use uncut_protocol::{Export, MeasuredExport, Refusal};

use crate::exports::{Exports, is_active};

/// A handle that is dragged changes the export with every frame.
const SETTLES: Duration = Duration::from_millis(300);
const MEGABYTE: f64 = 1e6;

#[derive(Clone, Copy, PartialEq)]
pub enum Size {
    Megabytes(f64),
    /// It couldn't be measured.
    Untold,
    /// Nobody has measured it yet.
    Unknown,
}

pub struct Sizes {
    exports: Entity<Exports>,
    wanted: Vec<Export>,
    known: Vec<(Export, Size)>,
    measuring: Option<(Export, Task<()>)>,
}

impl Sizes {
    pub fn new(exports: Entity<Exports>, cx: &mut Context<Self>) -> Self {
        cx.observe(&exports, |this, _, cx| this.measure(cx))
            .detach();
        cx.on_release(|this, cx| {
            if this.measuring.is_some() {
                this.exports.read(cx).stop_measuring(cx);
            }
        })
        .detach();
        Self {
            exports,
            wanted: Vec::new(),
            known: Vec::new(),
            measuring: None,
        }
    }

    pub fn of(&self, export: &Export) -> Size {
        let known = self.known.iter().find(|(known, _)| known == export);
        known.map_or(Size::Unknown, |(_, size)| *size)
    }

    /// The first one is measured first.
    pub fn want(&mut self, wanted: Vec<Export>, cx: &mut Context<Self>) {
        self.wanted = wanted;
        self.measure(cx);
    }

    /// The project has changed.
    pub fn forget(&mut self) {
        self.known.clear();
        self.measuring = None;
    }

    fn next(&self, cx: &Context<Self>) -> Option<&Export> {
        if self.exports.read(cx).all().iter().any(is_active) {
            return None;
        }
        let is_known = |export: &Export| self.known.iter().any(|(known, _)| known == export);
        self.wanted.iter().find(|export| !is_known(export))
    }

    fn measure(&mut self, cx: &mut Context<Self>) {
        let next = self.next(cx).cloned();
        let now = self.measuring.as_ref().map(|(export, _)| export);
        if now == next.as_ref() {
            return;
        }
        self.measuring = next.map(|export| {
            let asked = export.clone();
            let measuring = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SETTLES).await;
                let ask =
                    |this: &mut Self, cx: &mut Context<Self>| this.exports.read(cx).measure(asked);
                let Ok(answer) = this.update(cx, ask) else {
                    return;
                };
                let answer = answer.await;
                this.update(cx, |this, cx| this.take(answer, cx)).ok();
            });
            (export, measuring)
        });
    }

    fn take(&mut self, answer: Result<MeasuredExport, Refusal>, cx: &mut Context<Self>) {
        let Some((export, _)) = self.measuring.take() else {
            return;
        };
        let answer = answer.unwrap_or_default();
        if answer.cancelled == Some(true) {
            return;
        }
        let measured = answer.bytes.map(|bytes| Size::Megabytes(bytes / MEGABYTE));
        self.known.push((export, measured.unwrap_or(Size::Untold)));
        self.measure(cx);
        cx.notify();
    }
}
