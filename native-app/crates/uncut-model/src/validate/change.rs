use std::collections::HashSet;
use std::sync::{Arc, LazyLock};

use super::{PROJECT_SCHEMA, parse_embedded, validate_project, validate_rules};
use crate::fields::JsonField;
use crate::module::Modules;
use crate::problem::Problem;
use crate::project::{Item, Media, Project, Sequence, Track, TrackKind};
use crate::schema::Schema;

static ITEM_SCHEMA: LazyLock<Schema> = LazyLock::new(|| part_schema("/$defs/item"));
static TRACK_SCHEMA: LazyLock<Schema> = LazyLock::new(|| part_schema("/$defs/track"));
static MEDIA_SCHEMA: LazyLock<Schema> = LazyLock::new(|| part_schema("/$defs/media"));
static SEQUENCE_SCHEMA: LazyLock<Schema> =
    LazyLock::new(|| part_schema("/properties/sequences/items"));

fn part_schema(pointer: &str) -> Schema {
    let document = parse_embedded(include_str!(
        "../../../../../spec/schema/project.schema.json"
    ));
    Schema::compile_part(&document, pointer)
        .expect("project.schema.json has the parts of a project")
}

/// `validate_project` for a project made from one that fits the schema. The parts both share are
/// not checked against the schema again, which is most of the work in a long project.
pub fn validate_change(before: &Project, after: &Project, modules: &Modules) -> Vec<Problem> {
    let problems = if Known::parts_of(before).fit(after) {
        validate_rules(after, modules)
    } else {
        validate_project(&after.to_value(), modules)
    };
    debug_assert_eq!(problems, validate_project(&after.to_value(), modules));
    problems
}

/// The parts of a project that fits the schema.
struct Known<'a> {
    project: &'a Project,
    media: HashSet<*const Media>,
    sequences: HashSet<*const Sequence>,
    tracks: HashSet<*const Track>,
    items: HashSet<*const Item>,
}

impl<'a> Known<'a> {
    fn parts_of(project: &'a Project) -> Self {
        let sequences = project.sequences.iter().flatten();
        let nested = sequences.clone().flat_map(|sequence| &sequence.tracks);
        let tracks: Vec<_> = project.tracks.iter().chain(nested).collect();
        let items = tracks.iter().flat_map(|track| &track.items);
        Self {
            project,
            media: project.media.iter().map(Arc::as_ptr).collect(),
            sequences: sequences.map(Arc::as_ptr).collect(),
            items: items.map(Arc::as_ptr).collect(),
            tracks: tracks.into_iter().map(Arc::as_ptr).collect(),
        }
    }

    /// Whether another project fits the schema too.
    fn fit(&self, project: &Project) -> bool {
        let is_known = |media: &Arc<Media>| self.media.contains(&Arc::as_ptr(media));
        let mut media = project.media.iter().filter(|media| !is_known(media));
        self.fields_fit(project)
            && media.all(|media| MEDIA_SCHEMA.is_valid(&media.to_value()))
            && project.tracks.iter().all(|track| self.track_fits(track))
            && (project.sequences.iter().flatten()).all(|sequence| self.sequence_fits(sequence))
    }

    fn fields_fit(&self, project: &Project) -> bool {
        let fields = without_parts(project);
        fields == without_parts(self.project) || PROJECT_SCHEMA.is_valid(&fields.to_value())
    }

    fn sequence_fits(&self, sequence: &Arc<Sequence>) -> bool {
        if self.sequences.contains(&Arc::as_ptr(sequence)) {
            return true;
        }
        let fields = Sequence {
            tracks: stand_in(&sequence.tracks),
            ..Sequence::clone(sequence)
        };
        SEQUENCE_SCHEMA.is_valid(&fields.to_value())
            && sequence.tracks.iter().all(|track| self.track_fits(track))
    }

    fn track_fits(&self, track: &Arc<Track>) -> bool {
        if self.tracks.contains(&Arc::as_ptr(track)) {
            return true;
        }
        let fields = Track {
            items: Vec::new(),
            ..Track::clone(track)
        };
        let is_known = |item: &Arc<Item>| self.items.contains(&Arc::as_ptr(item));
        let mut items = track.items.iter().filter(|item| !is_known(item));
        TRACK_SCHEMA.is_valid(&fields.to_value())
            && items.all(|item| ITEM_SCHEMA.is_valid(&item.to_value()))
    }
}

fn without_parts(project: &Project) -> Project {
    Project {
        media: Vec::new(),
        tracks: stand_in(&project.tracks),
        sequences: None,
        ..project.clone()
    }
}

/// The schema only asks a list of tracks to have one: a small one in place of them all.
fn stand_in(tracks: &[Arc<Track>]) -> Vec<Arc<Track>> {
    if tracks.is_empty() {
        return Vec::new();
    }
    let track = Track::new("main".into(), TrackKind::Video, "Main".into(), Vec::new());
    vec![Arc::new(track)]
}
