//! Which media hold speech, as far as their transcripts tell.

use std::collections::HashSet;
use std::path::Path;

use uncut_model::{Id, Media, MediaKind, Project};

use crate::analyzer::Analyzer;
use crate::cache::cached_result;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Speaking {
    /// The media with a transcript that has words.
    pub speech: HashSet<Id>,
    /// Those with sound that nobody has transcribed.
    pub unheard: HashSet<Id>,
}

impl Speaking {
    /// Reads the transcripts in the cache of a project. Nothing is transcribed.
    pub fn of(project_folder: &Path, project: &Project) -> Self {
        let mut speaking = Self::default();
        for media in project.media.iter().filter(|media| has_sound(media)) {
            let file = project_folder.join(&media.path);
            match cached_result(project_folder, &file, Analyzer::Transcript) {
                None => speaking.unheard.insert(media.id.clone()),
                Some(transcript) => {
                    let words = transcript["words"].as_array();
                    let has_words = words.is_some_and(|words| !words.is_empty());
                    has_words && speaking.speech.insert(media.id.clone())
                }
            };
        }
        speaking
    }
}

/// Unless its probe says that it has none.
fn has_sound(media: &Media) -> bool {
    let has_audio = media.probe.as_ref().and_then(|probe| probe.has_audio);
    media.kind != MediaKind::Image && has_audio != Some(false)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;
    use uncut_model::JsonField;

    use super::*;
    use crate::cache::{Cache, Fingerprint};

    #[test]
    fn only_transcripts_with_words_tell_of_speech() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["talk.wav", "song.wav", "new.wav"] {
            fs::write(folder.path().join(name), name).unwrap();
        }
        let keep = |name: &str, transcript| {
            let fingerprint = Fingerprint::of(&folder.path().join(name)).unwrap();
            let cache = Cache::of(folder.path(), fingerprint);
            cache.write(Analyzer::Transcript, &transcript).unwrap();
        };
        let word = json!({ "text": "Hello", "start": 0, "end": 0.5, "p": 0.9 });
        let words = |words| {
            json!({
                "hasAudio": true, "durationSeconds": 1, "model": "tiny", "language": "en",
                "words": words, "segments": [],
            })
        };
        keep("talk.wav", words(json!([word])));
        keep("song.wav", words(json!([])));
        let media = |id: &str, kind: &str, path: &str| json!({ "id": id, "kind": kind, "name": id, "path": path });
        let mut silent = media("mute", "video", "mute.mp4");
        silent["probe"] = json!({ "hasAudio": false });
        let project = Project::from_value(json!({
            "format": "uncut/0", "name": "Film",
            "canvas": { "width": 1080, "height": 1080, "fps": 30 },
            "media": [
                media("talk", "audio", "talk.wav"), media("song", "audio", "song.wav"),
                media("new", "audio", "new.wav"), media("logo", "image", "logo.png"), silent,
            ],
            "tracks": [],
        }));
        let speaking = Speaking::of(folder.path(), &project.unwrap());
        assert_eq!(speaking.speech, HashSet::from(["talk".to_owned()]));
        assert_eq!(speaking.unheard, HashSet::from(["new".to_owned()]));
    }
}
