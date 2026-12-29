//! The methods this version has, for clients in this process and over a wire alike.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Notify;
use uncut_model::{Canvas, JsonField};
use uncut_protocol::agent::{
    AgentAt, AgentInfo, AgentPlan, AgentState, AgentStateChange, CardAccepted, CardReply, EditAt,
    MessageSent, NewAgent, PlanChange, Restored, ScreenTake, SendMessage, ThreadStarted, TurnAt,
    WhichAgent,
};
use uncut_protocol::{
    AddBrandFile, BrandActive, BrandFileAdded, BrandImported, BrandState, ImportBrand, SaveKit,
    SaveSkill, TrustSkills, WhichBrand,
};
use uncut_protocol::{
    AddedComponent, ApprovePlugin, Catalog, GenerateAt, GenerateJob, GenerateRequest,
    GenerateStarted, GeneratorChoice, GeneratorInfo, InstallPlugin, KeyInfo, PluginChecks,
    PluginContributions, PluginInfo, PluginInstalled, ProjectChecks, SetKey, WhichChoices,
    WhichKey, WhichPlugin,
};
use uncut_protocol::{
    AddedSound, FolderAsked, FolderAt, FolderListing, FootageFound, FootageSearch, FootageStatus,
    LibraryResult, LibrarySearch, LibraryState, LinkAt, LinkJob, LinkRequest, LinkStarted,
    LinkTool, RecentMediaFound, RecentMediaImported, RecentMediaSearch, SoundFolder,
    SoundFoldersAsked, WhichFolder, WhichRecentMedia, WhichSound,
};
use uncut_protocol::{
    AnalysisAt, AnalysisJob, AnalysisResult, AnalysisStarted, Analyze, Answer, AnyModel,
    BrokenProject, CachedAnalysis, CopyFor, Export, ExportAt, ExportJob, ExportStarted,
    HistoryState, Import, ImportJob, ImportStarted, MeasureLoudness, MeasuredExport,
    MeasuredLoudness, NewProject, Nothing, PastProject, Payload, ProjectAt, ProjectSnapshot,
    ProxyState, RecentProject, Refusal, Rename, RevisionAt, SaveSubtitles, SaveTimeline,
    SavedSubtitles, SavedTimeline, ServerInfo, TranscriptionState, WhichModel,
};
use uncut_protocol::{
    BootedDevice, CaptureStarted, CaptureState, RecordFlow, SaveMulti, SaveTake, SavedMulti,
    SavedTake, ShootAgain, ShotAgain, StartCapture, UnfinishedTake, WhichDevice, WhichTake,
};
use uncut_protocol::{ClientCrash, SetTelemetry, TelemetryState};
use uncut_protocol::{CloneVoice, VoiceStarted, VoicesState, WhichVoice};
use uncut_protocol::{
    LineUpBySound, PutBehind, Reframe, SplitAtShots, TrackObject, TrackedItem, VisionEdited,
};
use uncut_protocol::{MissingMedia, Relink, Relinked};
use uncut_protocol::{
    SaveFilm, SaveTemplate, TemplateFilled, TemplateInfo, UseFilm, WhichTemplate,
};
use uncut_protocol::{SetupAsked, SetupCheck, SetupDone};
use uncut_store::CopyFormat;

use crate::capture;
use crate::refusals;
use crate::relink;
use crate::service::{Core, Desk, Events};
use crate::{
    agents, analyses, brand, exports, files, footage_search, generate, link_imports, people,
    plugins, recent_media, setup, sounds, subtitles, templates, timelines, vision, voices,
};

pub(crate) struct Method {
    pub name: &'static str,
    /// Reads what came over a wire.
    pub read: fn(&str, Value) -> Result<Payload, Refusal>,
    /// Writes an answer or an event for a wire.
    pub write: fn(Payload) -> Value,
    pub kind: Kind,
}

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    /// Takes its place among the calls before it returns.
    Call(fn(&Arc<Core>, Payload) -> Answer<Payload>),
    Feed(fn(&Arc<Core>, Arc<Notify>) -> Box<dyn Events>),
}

pub(crate) fn find(name: &str) -> Option<&'static Method> {
    METHODS.iter().find(|method| method.name == name)
}

pub(crate) fn names() -> Vec<String> {
    let names = METHODS.iter().map(|method| method.name.to_string());
    names.collect()
}

macro_rules! call {
    ($name:literal, $input:ty => $output:ty, $run:expr) => {
        Method {
            name: $name,
            read: read::<$input>,
            write: write::<$output>,
            kind: Kind::Call(|core, input| {
                let run: fn(&Arc<Core>, $input) -> Answer<$output> = $run;
                match typed::<$input>($name, input) {
                    Ok(input) => boxed(run(core, input)),
                    Err(refusal) => refused(refusal),
                }
            }),
        }
    };
}

macro_rules! feed {
    ($name:literal, $event:ty, $hub:expr) => {
        Method {
            name: $name,
            read: read::<Nothing>,
            write: write::<$event>,
            kind: Kind::Feed(|core, wake| {
                let hub: fn(&Arc<Core>) -> &Arc<crate::service::Hub<$event>> = $hub;
                Box::new(hub(core).listen(wake))
            }),
        }
    };
}

static METHODS: [Method; 135] = [
    call!("media.missing", Nothing => Vec<MissingMedia>, |core, _| relink::missing(core)),
    call!("media.relink", Relink => Relinked, |core, asked| relink::relink(core, asked)),
    call!("server.hello", Nothing => ServerInfo, |core, _| ready(server_info(core))),
    call!("project.create", NewProject => ProjectSnapshot, |core, new| {
        core.project.ask(move |desk| desk.create(&new_project(new)))
    }),
    call!("project.open", ProjectAt => ProjectSnapshot, |core, at| {
        core.project.ask(move |desk| desk.open(Path::new(&at.dir)))
    }),
    call!("project.get", Nothing => ProjectSnapshot, |core, _| core.project.ask(Desk::snapshot)),
    call!("project.close", Nothing => (), |core, _| {
        core.project.ask(|desk| {
            desk.close();
            Ok(())
        })
    }),
    Method {
        name: "project.edit",
        read: read::<WireEdit>,
        write: write::<ProjectSnapshot>,
        kind: Kind::Call(|core, input| match store_edit(input) {
            Ok((edit, true)) => boxed(people::edit(core, edit)),
            Ok((edit, false)) => boxed(core.project.ask(move |desk| desk.edit(&edit))),
            Err(refusal) => refused(refusal),
        }),
    },
    call!("project.undo", Nothing => ProjectSnapshot, |core, _| core.project.ask(Desk::undo)),
    call!("project.redo", Nothing => ProjectSnapshot, |core, _| core.project.ask(Desk::redo)),
    call!("project.broken", ProjectAt => Option<BrokenProject>, |core, at| {
        core.project.ask(move |desk| desk.broken(Path::new(&at.dir)))
    }),
    call!("project.openLastGood", ProjectAt => ProjectSnapshot, |core, at| {
        core.project.ask(move |desk| desk.open_last_good(Path::new(&at.dir)))
    }),
    call!("project.reload", Nothing => ProjectSnapshot, |core, _| core.project.ask(Desk::reload)),
    call!("project.copy", CopyFor => ProjectSnapshot, |core, shape| {
        core.project.ask(move |desk| desk.copy(&copy_format(shape)))
    }),
    call!("project.duplicate", ProjectAt => ProjectAt, |core, at| {
        core.project.ask(move |desk| {
            let copy = desk.projects().duplicate(Path::new(&at.dir));
            let copy = copy.map_err(refusals::of_project)?;
            Ok(ProjectAt { dir: copy.display().to_string() })
        })
    }),
    call!("project.rename", Rename => (), |core, new| {
        core.project.ask(move |desk| desk.rename(Path::new(&new.dir), &new.name))
    }),
    feed!("project.subscribe", Option<ProjectSnapshot>, |core| &core
        .shown
        .snapshots),
    feed!("history.subscribe", Option<HistoryState>, |core| &core
        .shown
        .history),
    call!("history.preview", RevisionAt => PastProject, |core, at| {
        core.project.ask(move |desk| desk.project_at(at.revision))
    }),
    call!("history.jump", RevisionAt => ProjectSnapshot, |core, at| {
        core.project.ask(move |desk| desk.go_back_to(at.revision))
    }),
    call!("recents.forget", ProjectAt => (), |core, at| {
        core.project.ask(move |desk| {
            desk.projects().recents().forget(Path::new(&at.dir));
            Ok(())
        })
    }),
    call!("recents.list", Nothing => Vec<RecentProject>, |core, _| core.project.ask(recents)),
    call!("media.import", Import => ImportStarted, |core, import| core.imports.begin(import)),
    call!("media.thumbnails", Nothing => Vec<String>, |core, _| crate::posters::list(core)),
    feed!("media.jobs", Vec<ImportJob>, |core| core.imports.jobs()),
    feed!("media.proxies", Vec<ProxyState>, |core| &core.copies.states),
    call!("export.start", Export => ExportStarted, |core, asked| exports::start(core, asked)),
    call!("export.cancel", ExportAt => (), |core, at| {
        core.exports.cancel(&at.job_id);
        ready(())
    }),
    call!("export.measure", Export => MeasuredExport, |core, asked| {
        exports::measure_size(core, asked)
    }),
    call!("export.stopMeasuring", Nothing => (), |core, _| {
        exports::stop_measuring(core);
        ready(())
    }),
    feed!("export.jobs", Vec<ExportJob>, |core| core.exports.jobs()),
    call!("export.subtitles", SaveSubtitles => SavedSubtitles, |core, asked| {
        subtitles::save(core, asked)
    }),
    call!("export.timeline", SaveTimeline => SavedTimeline, |core, asked| {
        timelines::save(core, asked)
    }),
    call!("export.loudness", MeasureLoudness => MeasuredLoudness, |core, asked| {
        exports::measure_loudness(core, asked)
    }),
    call!("analysis.start", Analyze => Vec<AnalysisStarted>, |core, asked| {
        analyses::start(core, asked)
    }),
    feed!("analysis.jobs", Vec<AnalysisJob>, |core| &core
        .analyses
        .jobs),
    call!("analysis.cancel", AnalysisAt => (), |core, at| {
        core.analyses.queue.cancel(&at.job_id);
        ready(())
    }),
    call!("analysis.cached", CachedAnalysis => AnalysisResult, |core, asked| {
        analyses::cached(core, asked)
    }),
    feed!("transcription.state", TranscriptionState, |core| {
        core.analyses.models.refresh();
        &core.analyses.speech
    }),
    call!("transcription.download", AnyModel => (), |core, which| analyses::download(core, which)),
    call!("transcription.cancelDownload", AnyModel => (), |core, which| {
        core.analyses.models.cancel(which.model.as_deref());
        ready(())
    }),
    call!("vision.reframe", Reframe => VisionEdited, |core, asked| vision::reframe(core, asked)),
    call!("vision.behind", PutBehind => VisionEdited, |core, asked| vision::put_behind(core, asked)),
    call!("vision.splitAtShots", SplitAtShots => VisionEdited, |core, asked| {
        vision::split_at_shots(core, asked)
    }),
    call!("sound.lineUp", LineUpBySound => VisionEdited, |core, asked| vision::line_up(core, asked)),
    call!("vision.track", TrackObject => VisionEdited, |core, asked| vision::track(core, asked)),
    call!("vision.trackCancel", TrackedItem => (), |core, which| {
        core.copies.stop_seeing_for(&which.item_id);
        ready(())
    }),
    call!("vision.peopleCancel", Nothing => (), |core, _| {
        core.copies.stop_film();
        ready(())
    }),
    call!("transcription.selectModel", WhichModel => (), |core, which| {
        analyses::select_model(core, which)
    }),
    feed!("agent.subscribe", Option<AgentState>, |core| core
        .agents
        .states()),
    Method {
        name: "agent.watch",
        read: read::<Nothing>,
        write: write::<Option<AgentStateChange>>,
        kind: Kind::Feed(|core, wake| core.agents.watch(wake)),
    },
    call!("agent.send", SendMessage => MessageSent, |core, message| {
        core.agents.agents.send(message)
    }),
    call!("agent.cancel", WhichAgent => (), |core, which| core.agents.agents.cancel(which)),
    call!("project.check", Nothing => ProjectChecks, |core, _| agents::check_project(core)),
    call!("agent.undoTurn", TurnAt => ProjectSnapshot, |core, at| agents::undo_turn(core, at)),
    call!("agent.undoEdit", EditAt => ProjectSnapshot, |core, at| agents::undo_edit(core, at)),
    call!("agent.redoTurn", TurnAt => ProjectSnapshot, |core, at| agents::redo_turn(core, at)),
    call!("agent.approve", CardReply => CardAccepted, |core, reply| {
        core.agents.agents.approve(reply)
    }),
    call!("agent.screenTake", ScreenTake => (), |core, take| {
        core.agents.agents.screen_take(take)
    }),
    call!("agent.restoreCleanup", TurnAt => Restored, |core, at| {
        core.agents.agents.restore_cleanup(at.turn_id)
    }),
    call!("agent.newThread", WhichAgent => ThreadStarted, |core, which| {
        core.agents.agents.new_thread(which)
    }),
    call!("agent.create", NewAgent => AgentInfo, |core, new| core.agents.agents.create(new)),
    call!("agent.archive", AgentAt => (), |core, at| core.agents.agents.archive(at.agent_id)),
    call!("agent.planSave", PlanChange => AgentPlan, |core, change| {
        core.agents.agents.save_plan(change)
    }),
    call!("brand.get", Nothing => BrandState, |core, _| brand::get(core)),
    call!("brand.saveKit", SaveKit => BrandState, |core, asked| brand::save_kit(core, asked)),
    call!("brand.deleteKit", WhichBrand => BrandState, |core, which| {
        brand::delete_kit(core, which)
    }),
    call!("brand.saveSkill", SaveSkill => BrandState, |core, asked| {
        brand::save_skill(core, asked)
    }),
    call!("brand.deleteSkill", WhichBrand => BrandState, |core, which| {
        brand::delete_skill(core, which)
    }),
    call!("brand.setActive", BrandActive => BrandState, |core, active| {
        brand::set_active(core, active)
    }),
    call!("brand.trustProjectSkills", TrustSkills => BrandState, |core, asked| {
        brand::trust_project_skills(core, asked)
    }),
    call!("brand.addFile", AddBrandFile => BrandFileAdded, |core, asked| {
        brand::add_file(core, asked)
    }),
    call!("brand.import", ImportBrand => BrandImported, |core, asked| {
        brand::import(core, asked)
    }),
    call!("setup.check", SetupAsked => Vec<SetupCheck>, |core, asked| setup::check(core, asked)),
    call!("setup.state", Nothing => SetupDone, |core, _| setup::state(core)),
    call!("setup.complete", Nothing => SetupDone, |core, _| setup::complete(core)),
    call!("templates.list", Nothing => Vec<TemplateInfo>, |core, _| templates::list(core)),
    call!("templates.save", SaveTemplate => Vec<TemplateInfo>, |core, asked| {
        templates::save(core, asked)
    }),
    call!("templates.delete", WhichTemplate => Vec<TemplateInfo>, |core, which| {
        templates::delete(core, which)
    }),
    call!("templates.fill", WhichTemplate => TemplateFilled, |core, which| {
        templates::fill(core, which)
    }),
    call!("templates.saveFilm", SaveFilm => Vec<TemplateInfo>, |core, asked| {
        templates::save_film(core, asked)
    }),
    call!("templates.useFilm", UseFilm => ProjectSnapshot, |core, asked| {
        templates::use_film(core, asked)
    }),
    call!("plugins.list", Nothing => Vec<PluginInfo>, |core, _| {
        plugins::ask(core, async |plugins| Ok(plugins.list().await))
    }),
    call!("plugins.approve", ApprovePlugin => Vec<PluginInfo>, |core, shown| {
        plugins::ask(core, async move |plugins| plugins.approve(&shown).await)
    }),
    call!("plugins.revoke", WhichPlugin => Vec<PluginInfo>, |core, which| {
        plugins::ask(core, async move |plugins| plugins.revoke(&which.id).await)
    }),
    call!("plugins.install", InstallPlugin => PluginInstalled, |core, asked| {
        plugins::ask(core, async move |plugins| plugins.install(asked).await)
    }),
    call!("plugins.uninstall", WhichPlugin => Vec<PluginInfo>, |core, which| {
        plugins::ask(core, async move |plugins| plugins.uninstall(&which.id).await)
    }),
    call!("plugins.contributions", Nothing => PluginContributions, |core, _| {
        plugins::ask(core, plugins::contributions)
    }),
    call!("plugins.check", Nothing => PluginChecks, |core, _| plugins::check(core)),
    call!("plugins.addComponent", WhichPlugin => AddedComponent, |core, which| {
        plugins::add_component(core, which.id)
    }),
    call!("plugins.catalog", Nothing => Catalog, |core, _| {
        plugins::ask(core, async |plugins| Ok(plugins.catalog().await))
    }),
    call!("plugins.enable", WhichPlugin => PluginInstalled, |core, which| {
        plugins::ask(core, async move |plugins| plugins.enable(&which.id).await)
    }),
    call!("plugins.disable", WhichPlugin => Vec<PluginInfo>, |core, which| {
        plugins::ask(core, async move |plugins| plugins.disable(&which.id).await)
    }),
    call!("generate.list", Nothing => Vec<GeneratorInfo>, |core, _| {
        generate::ask(core, async |generators| Ok(generators.list().await))
    }),
    call!("generate.start", GenerateRequest => GenerateStarted, |core, request| {
        generate::start(core, request)
    }),
    feed!("generate.jobs", Vec<GenerateJob>, |core| core.making.jobs()),
    call!("generate.cancel", GenerateAt => (), |core, at| {
        core.making.cancel(&at.job_id);
        ready(())
    }),
    call!("generate.choices", WhichChoices => Vec<GeneratorChoice>, |core, which| {
        generate::ask(core, async move |generators| generators.choices(&which).await)
    }),
    feed!("voices.state", VoicesState, |core| core.voices.state()),
    call!("telemetry.state", Nothing => TelemetryState, |core, _| ready(core.telemetry.state())),
    call!("telemetry.set", SetTelemetry => TelemetryState, |core, asked| {
        let telemetry = core.telemetry.clone();
        core.off_the_loop(move || {
            let kept = telemetry.set(asked);
            kept.map_err(|error| Refusal::new("disk", error.sentence()))
        })
    }),
    call!("telemetry.crash", ClientCrash => (), |core, crash| {
        core.telemetry.client_crashed(&crash);
        ready(())
    }),
    call!("voices.clone", CloneVoice => VoiceStarted, |core, asked| voices::clone(core, asked)),
    call!("voices.cancel", Nothing => (), |core, _| {
        core.voices.cancel();
        ready(())
    }),
    call!("voices.remove", WhichVoice => (), |core, which| voices::remove(core, which.id)),
    call!("keys.list", Nothing => Vec<KeyInfo>, |core, _| {
        generate::ask(core, async |generators| Ok(generators.keys().list().await))
    }),
    call!("keys.set", SetKey => Vec<KeyInfo>, |core, new| {
        generate::ask(core, async move |generators| {
            generators.keys().set(new.provider, new.key).await
        })
    }),
    call!("keys.remove", WhichKey => Vec<KeyInfo>, |core, which| {
        generate::ask(core, async move |generators| generators.keys().remove(which.provider).await)
    }),
    call!("media.recent", RecentMediaSearch => RecentMediaFound, |core, asked| {
        recent_media::find(core, asked)
    }),
    call!("media.recentImport", WhichRecentMedia => RecentMediaImported, |core, which| {
        recent_media::import(core, which.id)
    }),
    call!("files.list", FolderAsked => FolderListing, |core, asked| {
        core.off_the_loop(move || files::list(asked.dir.as_deref()))
    }),
    call!("library.search", LibrarySearch => LibraryResult, |core, asked| {
        sounds::ask(core, async move |sounds| sounds.search(asked).await)
    }),
    call!("library.state", Nothing => LibraryState, |core, _| {
        sounds::ask(core, async |sounds| Ok(sounds.state().await))
    }),
    call!("library.add", WhichSound => AddedSound, |core, which| sounds::add(core, which.id)),
    call!("library.folders", SoundFoldersAsked => Vec<SoundFolder>, |core, asked| {
        let is_rescan = asked.rescan == Some(true);
        sounds::with_folders(core, move |sounds| Ok(sounds.list_folders(is_rescan)))
    }),
    call!("library.folderAdd", FolderAt => Vec<SoundFolder>, |core, at| {
        sounds::with_folders(core, move |sounds| sounds.add_folder(&at.path))
    }),
    call!("library.folderRemove", WhichFolder => Vec<SoundFolder>, |core, which| {
        sounds::with_folders(core, move |sounds| sounds.remove_folder(&which.id))
    }),
    call!("footage.search", FootageSearch => FootageFound, |core, asked| {
        footage_search::search(core, asked)
    }),
    feed!("footage.status", FootageStatus, |core| &core
        .footage
        .statuses),
    call!("footage.start", Nothing => (), |core, _| footage_search::start(core)),
    call!("footage.cancel", Nothing => (), |core, _| footage_search::cancel(core)),
    call!("link.check", Nothing => LinkTool, |core, _| link_imports::check(core)),
    call!("link.start", LinkRequest => LinkStarted, |core, request| {
        link_imports::start(core, request)
    }),
    feed!("link.jobs", Vec<LinkJob>, |core| core.links.jobs()),
    call!("link.cancel", LinkAt => (), |core, at| {
        core.links.cancel(&at.job_id);
        ready(())
    }),
    call!("capture.devices", Nothing => CaptureState, |core, _| capture::devices(core)),
    call!("capture.start", StartCapture => CaptureStarted, |core, asked| {
        capture::start(core, asked)
    }),
    call!("capture.stop", WhichDevice => SavedTake, |core, which| {
        capture::stop(core, which.device)
    }),
    call!("capture.record", RecordFlow => SavedTake, |core, asked| capture::record(core, asked)),
    call!("capture.boot", WhichDevice => BootedDevice, |core, which| {
        capture::boot(core, which.device)
    }),
    call!("capture.save", SaveTake => SavedTake, |core, asked| capture::save(core, asked)),
    call!("capture.saveMulti", SaveMulti => SavedMulti, |core, asked| {
        capture::save_multi(core, asked)
    }),
    call!("capture.unfinished", Nothing => Vec<UnfinishedTake>, |core, _| {
        capture::unfinished(core)
    }),
    call!("capture.recover", WhichTake => SavedMulti, |core, which| {
        capture::recover(core, which.id)
    }),
    call!("capture.again", ShootAgain => ShotAgain, |core, asked| {
        capture::shoot_again(core, asked.media_id)
    }),
];

fn server_info(core: &Core) -> ServerInfo {
    ServerInfo {
        home: std::env::home_dir().map(|home| home.display().to_string()),
        default_parent_dir: default_parent().map(|folder| folder.display().to_string()),
        hostname: Some(host_name()),
        ..ServerInfo::local(&core.version)
    }
}

pub(crate) fn host_name() -> String {
    let system = rustix::system::uname();
    system.nodename().to_string_lossy().into_owned()
}

/// Where New project suggests saving: ~/Movies where there is one, else home.
pub(crate) fn default_parent() -> Option<PathBuf> {
    let home = std::env::home_dir()?;
    let movies = home.join("Movies");
    Some(if movies.exists() { movies } else { home })
}

fn new_project(new: NewProject) -> uncut_store::NewProject {
    let made = uncut_store::NewProject::new(new.parent_dir, new.name);
    let canvas = new.canvas;
    let canvas = canvas.map(|canvas| Canvas {
        background: canvas.background,
        ..Canvas::new(canvas.width, canvas.height, canvas.fps)
    });
    uncut_store::NewProject {
        title: new.title,
        canvas: canvas.unwrap_or_else(|| made.canvas.clone()),
        matches_first_clip: new.match_first_clip.unwrap_or_default(),
        ..made
    }
}

fn copy_format(shape: CopyFor) -> CopyFormat {
    CopyFormat {
        label: shape.format,
        width: shape.width,
        height: shape.height,
    }
}

fn recents(desk: &mut Desk) -> Result<Vec<RecentProject>, Refusal> {
    let recents = desk.projects().recents().all().into_iter();
    let recents = recents.map(|recent| RecentProject {
        dir: recent.folder.display().to_string(),
        name: recent.name,
        opened_at: recent.opened_at,
        missing: recent.is_missing,
    });
    Ok(recents.collect())
}

/// An edit with its ops as they were sent, so that the project's own checks say what is wrong.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireEdit {
    ops: Vec<Value>,
    base_revision: Option<i64>,
    summary: Option<String>,
    keeps_people: Option<bool>,
}

/// The edit, and whether whoever is in the shots is to stay in the picture.
fn store_edit(input: Payload) -> Result<(uncut_store::session::Edit, bool), Refusal> {
    let edit = match input.downcast::<WireEdit>() {
        Ok(edit) => *edit,
        Err(input) => {
            let edit = typed::<uncut_protocol::Edit>("project.edit", input)?;
            WireEdit {
                ops: edit.ops.iter().map(JsonField::to_value).collect(),
                base_revision: edit.base_revision.and_then(|base| base.try_into().ok()),
                summary: edit.summary,
                keeps_people: edit.keeps_people,
            }
        }
    };
    let stored = uncut_store::session::Edit {
        base_revision: edit.base_revision,
        summary: edit.summary,
        ..uncut_store::session::Edit::new(Value::Array(edit.ops))
    };
    Ok((stored, edit.keeps_people == Some(true)))
}

fn read<T: DeserializeOwned + Send + 'static>(
    method: &str,
    wire: Value,
) -> Result<Payload, Refusal> {
    let read = serde_json::from_value::<T>(wire);
    read.map(|input| Box::new(input) as Payload)
        .map_err(|error| refusals::invalid_request(method, error))
}

fn write<T: Serialize + 'static>(value: Payload) -> Value {
    let value = value.downcast::<T>().ok();
    let written = value.and_then(|value| serde_json::to_value(*value).ok());
    written.unwrap_or_default()
}

fn typed<T: 'static>(method: &str, input: Payload) -> Result<T, Refusal> {
    let input = input.downcast::<T>();
    input
        .map(|input| *input)
        .map_err(|_| refusals::invalid_request(method, "a value of another type"))
}

fn ready<T: Send + 'static>(value: T) -> Answer<T> {
    Box::pin(async move { Ok(value) })
}

fn refused(refusal: Refusal) -> Answer<Payload> {
    Box::pin(async move { Err(refusal) })
}

fn boxed<T: Send + 'static>(answer: Answer<T>) -> Answer<Payload> {
    Box::pin(async move { answer.await.map(|value| Box::new(value) as Payload) })
}
