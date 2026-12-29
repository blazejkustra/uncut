//! The methods the editor's window needs first: projects, recent projects, imports and exports.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uncut_model::{Id, Op, Project};

use crate::agent::{
    AgentAt, AgentInfo, AgentPlan, AgentState, AgentStateChange, CardAccepted, CardReply, EditAt,
    MessageSent, NewAgent, PlanChange, Restored, ScreenTake, SendMessage, ThreadStarted, TurnAt,
    WhichAgent,
};
use crate::analysis::{
    AnalysisAt, AnalysisJob, AnalysisResult, AnalysisStarted, Analyze, AnyModel, CachedAnalysis,
    SaveSubtitles, SavedSubtitles, TranscriptionState, WhichModel,
};
use crate::brand::{
    AddBrandFile, BrandActive, BrandFileAdded, BrandImported, BrandState, ImportBrand, SaveKit,
    SaveSkill, TrustSkills, WhichBrand,
};
use crate::capture::{
    BootedDevice, CaptureStarted, CaptureState, RecordFlow, SaveMulti, SaveTake, SavedMulti,
    SavedTake, ShootAgain, ShotAgain, StartCapture, UnfinishedTake, WhichDevice, WhichTake,
};
use crate::checks::ProjectChecks;
use crate::client::{Feed, Method};
use crate::copies::ProxyState;
use crate::files::{FolderAsked, FolderListing};
use crate::footage::{FootageFound, FootageSearch, FootageStatus};
use crate::generate::{
    GenerateAt, GenerateJob, GenerateRequest, GenerateStarted, GeneratorChoice, GeneratorInfo,
    KeyInfo, SetKey, WhichChoices, WhichKey,
};
use crate::history::{HistoryState, PastProject, RevisionAt};
use crate::jobs::{
    Export, ExportAt, ExportJob, ExportStarted, Import, ImportJob, ImportStarted, MeasureLoudness,
    MeasuredExport, MeasuredLoudness, SaveTimeline, SavedTimeline,
};
use crate::library::{
    AddedSound, FolderAt, LibraryResult, LibrarySearch, LibraryState, SoundFolder,
    SoundFoldersAsked, WhichFolder, WhichSound,
};
use crate::link::{LinkAt, LinkJob, LinkRequest, LinkStarted, LinkTool};
use crate::missing::{MissingMedia, Relink, Relinked};
use crate::plugins::{
    AddedComponent, ApprovePlugin, Catalog, InstallPlugin, PluginChecks, PluginContributions,
    PluginInfo, PluginInstalled, WhichPlugin,
};
use crate::recent_media::{
    RecentMediaFound, RecentMediaImported, RecentMediaSearch, WhichRecentMedia,
};
use crate::setup::{SetupAsked, SetupCheck, SetupDone};
use crate::telemetry::{ClientCrash, SetTelemetry, TelemetryState};
use crate::templates::{
    SaveFilm, SaveTemplate, TemplateFilled, TemplateInfo, UseFilm, WhichTemplate,
};
use crate::vision::{
    LineUpBySound, PutBehind, Reframe, SplitAtShots, TrackObject, TrackedItem, VisionEdited,
};
use crate::voices::{CloneVoice, VoiceStarted, VoicesState, WhichVoice};

macro_rules! methods {
    ($($name:ident = $wire:literal, $input:ty => $output:ty;)*) => {
        $(
            pub struct $name;
            impl Method for $name {
                const NAME: &'static str = $wire;
                type Input = $input;
                type Output = $output;
            }
        )*
    };
}

methods! {
    ServerHello = "server.hello", Nothing => ServerInfo;
    BrandGet = "brand.get", Nothing => BrandState;
    BrandSaveKit = "brand.saveKit", SaveKit => BrandState;
    BrandDeleteKit = "brand.deleteKit", WhichBrand => BrandState;
    BrandSaveSkill = "brand.saveSkill", SaveSkill => BrandState;
    BrandDeleteSkill = "brand.deleteSkill", WhichBrand => BrandState;
    BrandSetActive = "brand.setActive", BrandActive => BrandState;
    BrandTrustProjectSkills = "brand.trustProjectSkills", TrustSkills => BrandState;
    BrandAddFile = "brand.addFile", AddBrandFile => BrandFileAdded;
    BrandImport = "brand.import", ImportBrand => BrandImported;
    TemplatesList = "templates.list", Nothing => Vec<TemplateInfo>;
    TemplatesSave = "templates.save", SaveTemplate => Vec<TemplateInfo>;
    TemplatesDelete = "templates.delete", WhichTemplate => Vec<TemplateInfo>;
    TemplatesFill = "templates.fill", WhichTemplate => TemplateFilled;
    TemplatesSaveFilm = "templates.saveFilm", SaveFilm => Vec<TemplateInfo>;
    TemplatesUseFilm = "templates.useFilm", UseFilm => ProjectSnapshot;
    ProjectCreate = "project.create", NewProject => ProjectSnapshot;
    ProjectOpen = "project.open", ProjectAt => ProjectSnapshot;
    ProjectGet = "project.get", Nothing => ProjectSnapshot;
    ProjectClose = "project.close", Nothing => ();
    ProjectEdit = "project.edit", Edit => ProjectSnapshot;
    ProjectUndo = "project.undo", Nothing => ProjectSnapshot;
    ProjectRedo = "project.redo", Nothing => ProjectSnapshot;
    ProjectReload = "project.reload", Nothing => ProjectSnapshot;
    ProjectBroken = "project.broken", ProjectAt => Option<BrokenProject>;
    ProjectOpenLastGood = "project.openLastGood", ProjectAt => ProjectSnapshot;
    ProjectCopy = "project.copy", CopyFor => ProjectSnapshot;
    ProjectDuplicate = "project.duplicate", ProjectAt => ProjectAt;
    ProjectRename = "project.rename", Rename => ();
    ProjectCheck = "project.check", Nothing => ProjectChecks;
    HistoryPreview = "history.preview", RevisionAt => PastProject;
    HistoryJump = "history.jump", RevisionAt => ProjectSnapshot;
    RecentsForget = "recents.forget", ProjectAt => ();
    RecentsList = "recents.list", Nothing => Vec<RecentProject>;
    MediaImport = "media.import", Import => ImportStarted;
    MediaMissing = "media.missing", Nothing => Vec<MissingMedia>;
    MediaRelink = "media.relink", Relink => Relinked;
    MediaThumbnails = "media.thumbnails", Nothing => Vec<Id>;
    ExportStart = "export.start", Export => ExportStarted;
    ExportCancel = "export.cancel", ExportAt => ();
    ExportMeasure = "export.measure", Export => MeasuredExport;
    ExportStopMeasuring = "export.stopMeasuring", Nothing => ();
    AgentSend = "agent.send", SendMessage => MessageSent;
    AgentCancel = "agent.cancel", WhichAgent => ();
    AgentUndoTurn = "agent.undoTurn", TurnAt => ProjectSnapshot;
    AgentUndoEdit = "agent.undoEdit", EditAt => ProjectSnapshot;
    AgentRedoTurn = "agent.redoTurn", TurnAt => ProjectSnapshot;
    AgentApprove = "agent.approve", CardReply => CardAccepted;
    AgentScreenTake = "agent.screenTake", ScreenTake => ();
    AgentRestoreCleanup = "agent.restoreCleanup", TurnAt => Restored;
    AgentNewThread = "agent.newThread", WhichAgent => ThreadStarted;
    AgentCreate = "agent.create", NewAgent => AgentInfo;
    AgentArchive = "agent.archive", AgentAt => ();
    AgentPlanSave = "agent.planSave", PlanChange => AgentPlan;
    ExportSubtitlesFile = "export.subtitles", SaveSubtitles => SavedSubtitles;
    ExportTimelineFile = "export.timeline", SaveTimeline => SavedTimeline;
    ExportLoudnessGain = "export.loudness", MeasureLoudness => MeasuredLoudness;
    AnalysisStart = "analysis.start", Analyze => Vec<AnalysisStarted>;
    AnalysisCancel = "analysis.cancel", AnalysisAt => ();
    AnalysisCached = "analysis.cached", CachedAnalysis => AnalysisResult;
    TranscriptionDownload = "transcription.download", AnyModel => ();
    TranscriptionCancelDownload = "transcription.cancelDownload", AnyModel => ();
    TranscriptionSelectModel = "transcription.selectModel", WhichModel => ();
    PluginsList = "plugins.list", Nothing => Vec<PluginInfo>;
    PluginsApprove = "plugins.approve", ApprovePlugin => Vec<PluginInfo>;
    PluginsRevoke = "plugins.revoke", WhichPlugin => Vec<PluginInfo>;
    PluginsInstall = "plugins.install", InstallPlugin => PluginInstalled;
    PluginsUninstall = "plugins.uninstall", WhichPlugin => Vec<PluginInfo>;
    PluginsContributions = "plugins.contributions", Nothing => PluginContributions;
    PluginsCheck = "plugins.check", Nothing => PluginChecks;
    PluginsAddComponent = "plugins.addComponent", WhichPlugin => AddedComponent;
    PluginsCatalog = "plugins.catalog", Nothing => Catalog;
    PluginsEnable = "plugins.enable", WhichPlugin => PluginInstalled;
    PluginsDisable = "plugins.disable", WhichPlugin => Vec<PluginInfo>;
    GenerateList = "generate.list", Nothing => Vec<GeneratorInfo>;
    GenerateStart = "generate.start", GenerateRequest => GenerateStarted;
    GenerateCancel = "generate.cancel", GenerateAt => ();
    GenerateChoices = "generate.choices", WhichChoices => Vec<GeneratorChoice>;
    KeysList = "keys.list", Nothing => Vec<KeyInfo>;
    KeysSet = "keys.set", SetKey => Vec<KeyInfo>;
    KeysRemove = "keys.remove", WhichKey => Vec<KeyInfo>;
    MediaRecent = "media.recent", RecentMediaSearch => RecentMediaFound;
    MediaRecentImport = "media.recentImport", WhichRecentMedia => RecentMediaImported;
    FilesList = "files.list", FolderAsked => FolderListing;
    LibraryFind = "library.search", LibrarySearch => LibraryResult;
    LibraryAdd = "library.add", WhichSound => AddedSound;
    LibraryStateNow = "library.state", Nothing => LibraryState;
    LibraryFolders = "library.folders", SoundFoldersAsked => Vec<SoundFolder>;
    LibraryFolderAdd = "library.folderAdd", FolderAt => Vec<SoundFolder>;
    LibraryFolderRemove = "library.folderRemove", WhichFolder => Vec<SoundFolder>;
    FootageFind = "footage.search", FootageSearch => FootageFound;
    FootageStart = "footage.start", Nothing => ();
    FootageCancel = "footage.cancel", Nothing => ();
    LinkCheck = "link.check", Nothing => LinkTool;
    LinkStart = "link.start", LinkRequest => LinkStarted;
    LinkCancel = "link.cancel", LinkAt => ();
    VisionReframe = "vision.reframe", Reframe => VisionEdited;
    VisionBehind = "vision.behind", PutBehind => VisionEdited;
    VisionSplitAtShots = "vision.splitAtShots", SplitAtShots => VisionEdited;
    SoundLineUp = "sound.lineUp", LineUpBySound => VisionEdited;
    VisionTrack = "vision.track", TrackObject => VisionEdited;
    VisionTrackCancel = "vision.trackCancel", TrackedItem => ();
    VisionPeopleCancel = "vision.peopleCancel", Nothing => ();
    SetupCheckNow = "setup.check", SetupAsked => Vec<SetupCheck>;
    SetupState = "setup.state", Nothing => SetupDone;
    SetupComplete = "setup.complete", Nothing => SetupDone;
    CaptureDevices = "capture.devices", Nothing => CaptureState;
    CaptureStart = "capture.start", StartCapture => CaptureStarted;
    CaptureStop = "capture.stop", WhichDevice => SavedTake;
    CaptureRecord = "capture.record", RecordFlow => SavedTake;
    CaptureBoot = "capture.boot", WhichDevice => BootedDevice;
    CaptureSave = "capture.save", SaveTake => SavedTake;
    CaptureSaveMulti = "capture.saveMulti", SaveMulti => SavedMulti;
    TelemetryNow = "telemetry.state", Nothing => TelemetryState;
    TelemetrySet = "telemetry.set", SetTelemetry => TelemetryState;
    TelemetryCrash = "telemetry.crash", ClientCrash => ();
    VoicesClone = "voices.clone", CloneVoice => VoiceStarted;
    VoicesCancel = "voices.cancel", Nothing => ();
    VoicesRemove = "voices.remove", WhichVoice => ();
    CaptureUnfinished = "capture.unfinished", Nothing => Vec<UnfinishedTake>;
    CaptureRecover = "capture.recover", WhichTake => SavedMulti;
    CaptureAgain = "capture.again", ShootAgain => ShotAgain;
}

macro_rules! feeds {
    ($($(#[$doc:meta])* $name:ident = $wire:literal, $input:ty => $event:ty;)*) => {
        $(
            $(#[$doc])*
            pub struct $name;
            impl Feed for $name {
                const NAME: &'static str = $wire;
                type Input = $input;
                type Event = $event;
            }
        )*
    };
}

feeds! {
    /// `None` while no project is open.
    ProjectSubscribe = "project.subscribe", Nothing => Option<ProjectSnapshot>;
    /// `None` while no project is open.
    HistorySubscribe = "history.subscribe", Nothing => Option<HistoryState>;
    /// The queued, the running and the last finished imports.
    MediaJobs = "media.jobs", Nothing => Vec<ImportJob>;
    ExportJobs = "export.jobs", Nothing => Vec<ExportJob>;
    /// `None` while no project is open.
    AgentSubscribe = "agent.subscribe", Nothing => Option<AgentState>;
    /// `None` while no project is open. Each value has only the turns that changed.
    AgentWatch = "agent.watch", Nothing => Option<AgentStateChange>;
    /// The queued, the running and the last finished analyses.
    AnalysisJobs = "analysis.jobs", Nothing => Vec<AnalysisJob>;
    /// The copies of the footage of the open project, small ones and backwards ones.
    ProxyStates = "media.proxies", Nothing => Vec<ProxyState>;
    TranscriptionStates = "transcription.state", Nothing => TranscriptionState;
    /// The running and the last finished generations.
    GenerateJobs = "generate.jobs", Nothing => Vec<GenerateJob>;
    /// The index of what is said in the media, for the open project.
    FootageStatusNow = "footage.status", Nothing => FootageStatus;
    /// The running and the last finished imports from links.
    LinkJobs = "link.jobs", Nothing => Vec<LinkJob>;
    VoicesStateNow = "voices.state", Nothing => VoicesState;
}

/// An empty JSON object.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Nothing {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    pub version: String,
    pub pid: u32,
    pub media_core: MediaCore,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
    /// Where New project suggests saving.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_parent_dir: Option<String>,
    /// The name of the server's machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaCore {
    pub version: String,
}

impl ServerInfo {
    /// This process, without its folders and the name of its machine.
    pub fn local(version: &str) -> Self {
        Self {
            version: version.to_string(),
            pid: std::process::id(),
            media_core: MediaCore {
                version: version.to_string(),
            },
            home: None,
            default_parent_dir: None,
            hostname: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CanvasSize {
    pub width: f64,
    pub height: f64,
    pub fps: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProject {
    pub parent_dir: String,
    /// Of its folder, and of the project when it has no title.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<CanvasSize>,
    /// The first clip placed sets the canvas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_first_clip: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectAt {
    pub dir: String,
}

/// Why the file of a project can't be used, and what there is to go back to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrokenProject {
    /// Sentences for the user.
    pub why: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_good: Option<GoodVersion>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoodVersion {
    pub at: String,
    /// The change that led to it.
    pub label: String,
}

/// The shape a copy of the open project is made for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CopyFor {
    /// "9:16" for example.
    pub format: String,
    pub width: f64,
    pub height: f64,
}

/// A new name for a project that isn't open. Its folder keeps its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rename {
    pub dir: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Edit {
    #[serde(with = "model_list")]
    pub ops: Vec<Op>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// For a new shape of the canvas: whoever is in the shots is looked for after it, and stays in
    /// the picture. Both are one step of undo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeps_people: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSnapshot {
    pub dir: String,
    #[serde(with = "model_value")]
    pub project: Arc<Project>,
    /// Goes up with every change, undo and redo included.
    pub revision: u64,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Why undo can't go further back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_stop: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_problem: Option<String>,
    /// Why `project.json`, as something outside Uncut left it, can't be loaded. The project here is
    /// the last good one, and saving is refused until the file is a project again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentProject {
    pub dir: String,
    pub name: String,
    pub opened_at: String,
    /// Its folder has no project any more: moved, deleted or on a disk that isn't there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
}

pub(crate) mod model_value {
    use super::*;
    use serde::{Deserializer, Serializer, de::Error};
    use uncut_model::JsonField;

    pub fn serialize<S: Serializer>(value: &Arc<Project>, to: S) -> Result<S::Ok, S::Error> {
        value.to_value().serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Arc<Project>, D::Error> {
        let value = Value::deserialize(from)?;
        Project::from_value(value)
            .map(Arc::new)
            .map_err(D::Error::custom)
    }
}

pub(crate) mod model_list {
    use super::*;
    use serde::{Deserializer, Serializer, de::Error};
    use uncut_model::JsonField;

    pub fn serialize<S: Serializer>(ops: &[Op], to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(ops.iter().map(JsonField::to_value))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Op>, D::Error> {
        Vec::<Value>::deserialize(from)?
            .into_iter()
            .map(|op| Op::from_value(op).map_err(D::Error::custom))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_edit_has_the_wire_shape_of_today() {
        let wire = json!({
            "ops": [{ "op": "trim_item", "item": "a", "edge": "end", "frames": 12 }],
            "baseRevision": 4,
            "summary": "Trim",
        });
        let edit: Edit = serde_json::from_value(wire.clone()).unwrap();
        assert!(matches!(&edit.ops[0], Op::TrimItem(op) if op.item == "a"));
        assert_eq!(serde_json::to_value(&edit).unwrap(), wire);
    }

    #[test]
    fn a_snapshot_carries_the_project_as_its_file_has_it() {
        let wire = json!({
            "dir": "/Movies/A.uncut",
            "project": {
                "format": "uncut@1", "name": "A",
                "canvas": { "width": 1920, "height": 1080, "fps": 30 },
                "media": [], "tracks": [],
            },
            "revision": 1, "canUndo": false, "canRedo": false,
        });
        let snapshot: ProjectSnapshot = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(snapshot.project.name, "A");
        assert_eq!(serde_json::to_value(&snapshot).unwrap(), wire);
    }

    #[test]
    fn an_edit_with_an_unknown_op_is_refused() {
        let wire = json!({ "ops": [{ "op": "paint_item" }] });
        assert!(serde_json::from_value::<Edit>(wire).is_err());
    }
}
