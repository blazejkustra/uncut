//! The jobs and models as clients see them.

use std::path::Path;

use uncut_analysis::models::{ModelDownload, ModelState, ModelsState, Phase, usual_model};
use uncut_analysis::{Analyzer, JobPhase, Stage};
use uncut_protocol::{
    AnalysisJob, AnalysisPhase, AnalysisStage, AnalyzerName, DownloadPhase, TranscriptionState,
    WaitsFor, WhisperModel,
};

pub(super) fn job(job: &uncut_analysis::AnalysisJob) -> AnalysisJob {
    AnalysisJob {
        id: job.id.clone(),
        project_dir: job.project.display().to_string(),
        media_id: job.media.clone(),
        media_ids: job.media_ids.clone(),
        analyzer: name_of(job.analyzer),
        phase: match job.phase {
            JobPhase::Queued => AnalysisPhase::Queued,
            JobPhase::Running => AnalysisPhase::Running,
            JobPhase::Done => AnalysisPhase::Done,
            JobPhase::Failed => AnalysisPhase::Failed,
            JobPhase::Cancelled => AnalysisPhase::Cancelled,
        },
        progress: job.progress,
        waiting: job.waits_for_export.then_some(WaitsFor::Export),
        stage: job.stage.map(|Stage::Model| AnalysisStage::Model),
        error: job.error.clone(),
        started_at: job.started_at.clone(),
        finished_at: job.finished_at.clone(),
    }
}

pub(super) fn name_of(analyzer: Analyzer) -> AnalyzerName {
    match analyzer {
        Analyzer::Loudness => AnalyzerName::Loudness,
        Analyzer::Video => AnalyzerName::Video,
        Analyzer::Transcript => AnalyzerName::Transcript,
        Analyzer::Beats => AnalyzerName::Beats,
    }
}

pub(super) fn analyzer_of(name: AnalyzerName) -> Analyzer {
    match name {
        AnalyzerName::Loudness => Analyzer::Loudness,
        AnalyzerName::Video => Analyzer::Video,
        AnalyzerName::Transcript => Analyzer::Transcript,
        AnalyzerName::Beats => Analyzer::Beats,
    }
}

/// Before anyone has looked which models are there.
pub(super) fn no_models(folder: &Path) -> TranscriptionState {
    TranscriptionState {
        selected: usual_model().id.to_owned(),
        dir: folder.display().to_string(),
        models: Vec::new(),
        downloads: Vec::new(),
    }
}

pub(super) fn speech_state(state: &ModelsState) -> TranscriptionState {
    TranscriptionState {
        selected: state.selected.to_owned(),
        dir: state.folder.display().to_string(),
        models: state.models.iter().map(model).collect(),
        downloads: state.downloads.iter().map(download).collect(),
    }
}

fn model(model: &ModelState) -> WhisperModel {
    WhisperModel {
        id: model.info.id.to_owned(),
        name: model.info.name.to_owned(),
        bytes: model.info.bytes,
        multilingual: model.info.is_multilingual,
        offered: model.info.is_offered,
        installed: model.is_installed,
    }
}

fn download(download: &ModelDownload) -> uncut_protocol::ModelDownload {
    uncut_protocol::ModelDownload {
        model: download.model.to_owned(),
        phase: match download.phase {
            Phase::Downloading => DownloadPhase::Downloading,
            Phase::Done => DownloadPhase::Done,
            Phase::Failed => DownloadPhase::Failed,
            Phase::Cancelled => DownloadPhase::Cancelled,
        },
        received: download.received,
        total: download.total,
        error: download.error.clone(),
    }
}
