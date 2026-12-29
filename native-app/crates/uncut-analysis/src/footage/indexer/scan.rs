use std::fs::{self, Metadata};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::UNIX_EPOCH;

use uncut_compat::number::to_text;

use super::run::Run;
use super::{Shared, warned};
use crate::analyzer::Analyzer;
use crate::cache::{Cache, Fingerprint};
use crate::footage::passages::{speech_passages, words_of};
use crate::footage::project::{ProjectClip, ProjectFootage};
use crate::footage::store::Place;
use crate::queue::{Target, TargetKind};

const READERS: usize = 4;

/// A clip whose file is there, and what is in it.
#[derive(Clone, Debug)]
pub(super) struct SeenClip {
    pub fingerprint: String,
    pub name: String,
    pub target: Target,
    stamp: String,
}

/// A file that may have to be read.
struct Look<'a> {
    clip: &'a ProjectClip,
    stamp: String,
    fingerprint: OnceLock<String>,
}

impl Shared {
    pub(super) fn scan(&self) {
        let open = self.state().open.clone();
        for (folder, name) in (self.surroundings.recent_projects)() {
            if open.as_ref().is_some_and(|open| open.folder == folder) {
                continue;
            }
            if let Some(project) = ProjectFootage::read(&folder, &name) {
                self.take_in(&project);
            }
        }
        let clips = open.as_ref().map(|open| self.take_in(open));
        self.forget_deleted();
        self.sweep_pictures();
        self.state().clips = clips.unwrap_or_default();
        self.publish_change();
        if let Some(open) = &open {
            self.run_if_wanted(&open.folder);
        }
    }

    fn run_if_wanted(&self, folder: &Path) {
        let is_auto = warned(self.store().is_auto(folder));
        if !is_auto || self.next_clip().is_none() {
            return;
        }
        let mut state = self.state();
        if state.run.is_none() && !state.is_closed {
            state.run = Some(Run::of(folder.to_path_buf()));
        }
        drop(state);
        self.advance();
    }

    /// Writes down what a project holds and takes in the transcripts it has. Gives the clips that
    /// can have one.
    fn take_in(&self, project: &ProjectFootage) -> Vec<SeenClip> {
        let looks: Vec<_> = project
            .clips
            .iter()
            .map(|clip| self.look_at(clip))
            .collect();
        self.read_unknown(looks.iter().flatten());
        if self.state().is_closed {
            return Vec::new();
        }
        let clips: Vec<_> = looks.into_iter().map(|look| look.and_then(seen)).collect();
        let is_absent = clips.iter().map(Option::is_none);
        let absent = project.clips.iter().zip(is_absent);
        let absent = absent.filter(|(_, is_absent)| *is_absent);
        let absent: Vec<_> = absent.map(|(clip, _)| clip.target.media.as_str()).collect();
        let mut clips: Vec<_> = clips.into_iter().flatten().collect();
        let places: Vec<_> = clips.iter().map(|clip| place_of(clip, project)).collect();
        warned(self.store().set_places(&project.folder, &places, &absent));

        clips.retain(|clip| clip.target.kind != TargetKind::Image);
        for clip in &clips {
            self.take_in_transcript(clip);
        }
        clips
    }

    /// None when the file isn't there.
    fn look_at<'a>(&self, clip: &'a ProjectClip) -> Option<Look<'a>> {
        let target = &clip.target;
        let file = fs::metadata(&target.path).ok()?;
        let stamp = stamp_of(&file).filter(|_| file.is_file())?;
        let known =
            self.store()
                .known_fingerprint(&target.project, &target.media, &target.path, &stamp);
        Some(Look {
            clip,
            stamp,
            fingerprint: warned(known).map_or_else(OnceLock::new, OnceLock::from),
        })
    }

    fn read_unknown<'a>(&self, looks: impl Iterator<Item = &'a Look<'a>>) {
        let unknown: Vec<_> = looks
            .filter(|look| look.fingerprint.get().is_none())
            .collect();
        let next = AtomicUsize::new(0);
        let read = || {
            while let Some(look) = unknown.get(next.fetch_add(1, Ordering::Relaxed)) {
                if self.state().is_closed {
                    return;
                }
                if let Ok(fingerprint) = Fingerprint::of(&look.clip.target.path) {
                    let _ = look.fingerprint.set(fingerprint.as_str().to_owned());
                }
            }
        };
        thread::scope(|scope| {
            for _ in 0..READERS.min(unknown.len()) {
                scope.spawn(read);
            }
        });
    }

    fn take_in_transcript(&self, clip: &SeenClip) {
        let target = &clip.target;
        let media = (target.project.clone(), target.media.clone());
        let is_changed = self.state().changed.remove(&media);
        if !is_changed && warned(self.store().is_indexed(&clip.fingerprint)) {
            return;
        }
        let cache = Cache::of(&target.project, clip.fingerprint.as_str().into());
        if let Some(transcript) = cache.read(Analyzer::Transcript) {
            let passages = speech_passages(&words_of(&transcript));
            warned(self.store().put_speech(&clip.fingerprint, &passages));
        }
    }

    fn forget_deleted(&self) {
        let mut folders = warned(self.store().project_folders());
        folders.retain(|folder| is_deleted(folder));
        warned(self.store().prune(&folders));
    }

    fn sweep_pictures(&self) {
        let Ok(files) = fs::read_dir(&self.surroundings.pictures) else {
            return;
        };
        for file in files.flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let fingerprint = name.split('-').next().unwrap_or_default();
            let places = self.store().places(fingerprint);
            if places.is_ok_and(|places| places.is_empty()) {
                let _ = fs::remove_file(file.path());
            }
        }
    }
}

fn seen(look: Look) -> Option<SeenClip> {
    Some(SeenClip {
        fingerprint: look.fingerprint.into_inner()?,
        name: look.clip.name.clone(),
        target: look.clip.target.clone(),
        stamp: look.stamp,
    })
}

fn place_of(clip: &SeenClip, project: &ProjectFootage) -> Place {
    Place {
        project_folder: project.folder.clone(),
        project_name: project.name.clone(),
        media: clip.target.media.clone(),
        fingerprint: clip.fingerprint.clone(),
        path: clip.target.path.clone(),
        stamp: clip.stamp.clone(),
        name: clip.name.clone(),
        kind: clip.target.kind,
    }
}

/// As the TypeScript app writes it, so that neither reads the files again after the other.
fn stamp_of(file: &Metadata) -> Option<String> {
    let changed = file.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    let milliseconds =
        changed.as_secs() as f64 * 1000.0 + f64::from(changed.subsec_nanos()) / 1_000_000.0;
    Some(format!("{}:{}", file.len(), to_text(milliseconds)))
}

/// A folder whose parent is missing too may be on a disk that comes back.
fn is_deleted(folder: &Path) -> bool {
    !folder.exists() && folder.parent().is_some_and(Path::exists)
}
