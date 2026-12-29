//! What the agents' tools bring into the project and take out of it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Map, Value};
use tokio_util::sync::CancellationToken;
use uncut_agent::hosts::{
    Arrived, DownloadAsked, Downloaded, ExportDesk, Generated, Generators, ImportAsked, Indexed,
    MakeAsked, MediaDesk, Moment, NotGenerated, Priced, Reused,
};
use uncut_analysis::footage::Note;
use uncut_media::probe::is_really_media;
use uncut_protocol::{AddedSound, Answer, CloneVoice, Export, ExportJob, Refusal, VoiceInfo};

use super::client::LateClient;
use super::download::download;
use crate::imports::{Brought, Came, TurnImport};
use crate::methods::default_parent;
use crate::recent_media::reuse;
use crate::service::Core;
use crate::{exports, refusals};

impl MediaDesk for LateClient {
    fn import(&self, asked: ImportAsked) -> Answer<Arrived> {
        self.with_core(async move |core| import(&core, asked).await)
    }

    fn reuse(&self, project: PathBuf, file: PathBuf) -> Answer<Reused> {
        self.with_core(async move |core| {
            let reusing = core.off_the_loop(move || {
                let reused = reuse(&file, &project).map_err(|error| told(&error))?;
                Ok(Reused {
                    path: reused.path,
                    is_copy: reused.is_copy,
                })
            });
            reusing.await
        })
    }

    fn download(&self, asked: DownloadAsked) -> Answer<Downloaded> {
        self.with_core(async move |core| {
            let got = download(core.sounds.web(), asked).await;
            got.map_err(|problem| told(&problem))
        })
    }

    fn add_sound(&self, project: PathBuf, id: String) -> Answer<AddedSound> {
        self.with_core(async move |core| core.sounds.add(id, project).await)
    }

    fn describe(&self, file: PathBuf, moments: Vec<Moment>) -> Answer<()> {
        self.with_core(async move |core| {
            let index = Arc::clone(&core.footage);
            let describing = core.off_the_loop(move || {
                let notes = moments.into_iter().map(|moment| Note {
                    start: moment.start,
                    end: moment.end,
                    text: moment.text,
                });
                let kept = index.indexer.describe(&file, &notes.collect::<Vec<_>>());
                kept.map_err(|error| told(&error))
            });
            describing.await
        })
    }

    fn indexed(&self) -> Indexed {
        let Ok(core) = self.core() else {
            return Indexed::default();
        };
        let status = core.footage.statuses.now();
        Indexed {
            clips: status.clips as usize,
            indexed: status.indexed as usize,
        }
    }

    fn is_media(&self, file: &Path) -> bool {
        self.core()
            .is_ok_and(|core| is_really_media(&core.tools, file))
    }
}

/// A problem in words, for the agent.
fn told(problem: &impl ToString) -> Refusal {
    Refusal::new("io", problem.to_string())
}

async fn import(core: &Arc<Core>, asked: ImportAsked) -> Result<Arrived, Refusal> {
    let opening = asked.opening;
    let opening = core.project.ask(move |desk| Ok(desk.opening_of(opening)));
    let opening = opening.await?.ok_or_else(refusals::project_was_closed)?;
    let brought = asked.source.map(|source| Brought {
        name: asked.name.clone().unwrap_or_default(),
        source,
    });
    let turn = TurnImport {
        turn: asked.turn,
        name: asked.name,
        is_relative: asked.is_relative,
        work: asked.work,
    };
    let came = core.imports.import_for(opening, asked.paths, turn, brought);
    let Came {
        edit,
        media,
        subtitles,
        luts,
        timeline,
        skipped,
        failed,
    } = came.await.map_err(|problem| told(&problem))?;
    Ok(Arrived {
        edit,
        media,
        subtitles,
        luts,
        timeline,
        skipped,
        failed,
    })
}

impl ExportDesk for LateClient {
    fn jobs(&self) -> Vec<ExportJob> {
        let core = self.core();
        core.map(|core| core.exports.jobs().now())
            .unwrap_or_default()
    }

    fn start(&self, opening: u64, asked: Export) -> Answer<String> {
        self.with_core(async move |core| {
            let started = exports::start_for_agent(&core, opening, asked).await?;
            Ok(started.job_id)
        })
    }

    fn cancel(&self, job: &str) {
        if let Ok(core) = self.core() {
            core.exports.cancel(job);
        }
    }

    fn usual_folder(&self) -> PathBuf {
        default_parent().unwrap_or_default()
    }
}

impl Generators for LateClient {
    fn price(&self, arguments: Map<String, Value>) -> Answer<Priced> {
        self.with_core(async move |core| core.making.price(arguments).await)
    }

    fn keys(&self) -> Answer<Vec<(String, bool)>> {
        self.with_core(async |core| Ok(core.making.keys().await))
    }

    fn make(&self, asked: MakeAsked) -> Answer<Result<Generated, NotGenerated>> {
        self.with_core(async move |core| Arc::clone(&core.making).make_in_turn(asked).await)
    }

    fn voices(&self) -> Answer<Vec<VoiceInfo>> {
        self.with_core(async |core| Ok(core.voices.list()))
    }

    fn clone_voice(&self, asked: CloneVoice, work: CancellationToken) -> Answer<VoiceInfo> {
        self.with_core(async move |core| {
            let open = core.shown.project();
            let voices = Arc::clone(&core.voices);
            voices.clone_in_turn(asked, open.as_ref(), work).await
        })
    }
}
