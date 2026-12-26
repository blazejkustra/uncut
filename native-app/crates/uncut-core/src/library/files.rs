//! Search among the files of the user's own sound folders.

use super::search::{Candidate, Query, SoundKind, best_first};

/// What a sound file's words are.
#[derive(Clone, Copy, Debug)]
pub struct SoundFile<'a> {
    pub name: &'a str,
    /// Its path in the folder.
    pub path: &'a str,
    pub extension: &'a str,
}

/// The places in the list of the files that answer a search, best first. All of them without words.
pub fn find_files<'a>(query: &str, files: impl IntoIterator<Item = SoundFile<'a>>) -> Vec<usize> {
    let query = Query::new(query);
    let files = files.into_iter().enumerate();
    if query.is_empty() {
        return files.map(|(at, _)| at).collect();
    }
    let scored = files.filter_map(|(at, file)| {
        let words = [folders_and_type(&file)];
        let by_words = Candidate {
            title: file.name,
            extra: &words[0],
            ..Candidate::default()
        };
        let is_found = query.matches(&by_words) || query.is_named_in(file.name);
        let tagged = Candidate {
            title: file.name,
            tags: &words,
            ..Candidate::default()
        };
        is_found.then(|| (at, query.score(&tagged, SoundKind::Effect)))
    });
    best_first(scored)
}

fn folders_and_type(file: &SoundFile) -> String {
    let folders = file
        .path
        .rsplit_once('/')
        .map_or("", |(folders, _)| folders);
    format!("{folders} {}", file.extension)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_found_by_name_folder_and_spelling() {
        let file = |name, path, extension| SoundFile {
            name,
            path,
            extension,
        };
        let files = [
            file("FAHHH meme", "memes/FAHHH meme.mp3", "mp3"),
            file("big whoosh 02", "transitions/big_whoosh_02.wav", "wav"),
            file("click", "ui/click.wav", "wav"),
        ];
        for (query, found) in [
            ("fahh", vec![0]),
            ("swoosh", vec![1]),
            ("transitions", vec![1]),
            ("memes", vec![0]),
            ("", vec![0, 1, 2]),
            ("zzqx", vec![]),
        ] {
            assert_eq!(find_files(query, files), found, "{query}");
        }
    }
}
