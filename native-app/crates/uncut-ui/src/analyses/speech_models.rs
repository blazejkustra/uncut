//! The speech models: which one is used, which are here, and their downloads.

use gpui::Context;
use uncut_protocol::{
    AnyModel, DownloadPhase, ModelDownload, TranscriptionCancelDownload, TranscriptionDownload,
    TranscriptionSelectModel, TranscriptionState, WhichModel, WhisperModel,
};

use super::Analyses;

/// "574 MB", "1.6 GB".
pub fn amount(bytes: u64) -> String {
    let millions = bytes as f64 / 1e6;
    match millions >= 1000.0 {
        true => format!("{:.1} GB", millions / 1000.0),
        false => format!("{} MB", millions.round()),
    }
}

pub fn wanted_model(state: &TranscriptionState) -> Option<&WhisperModel> {
    state.models.iter().find(|it| it.id == state.selected)
}

pub fn is_ready(state: &TranscriptionState) -> bool {
    wanted_model(state).is_some_and(|model| model.installed)
}

/// The last download of a model, unless it's done.
pub fn download_of<'a>(state: &'a TranscriptionState, model: &str) -> Option<&'a ModelDownload> {
    let mut downloads = state.downloads.iter().rev();
    let last = downloads.find(|it| it.model == model)?;
    (last.phase != DownloadPhase::Done).then_some(last)
}

impl Analyses {
    pub fn speech_models(&self) -> Option<&TranscriptionState> {
        self.models.as_ref()
    }

    pub fn download(&mut self, model: &str, cx: &mut Context<Self>) {
        let model = Some(model.to_string());
        self.order::<TranscriptionDownload>(AnyModel { model }, cx);
    }

    pub fn stop_download(&mut self, model: &str, cx: &mut Context<Self>) {
        let model = Some(model.to_string());
        self.order::<TranscriptionCancelDownload>(AnyModel { model }, cx);
    }

    pub fn use_model(&mut self, model: &str, cx: &mut Context<Self>) {
        let model = model.to_string();
        self.order::<TranscriptionSelectModel>(WhichModel { model }, cx);
    }
}
