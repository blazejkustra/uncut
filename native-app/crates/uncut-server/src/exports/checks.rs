//! What is asked of an export before it starts, and everything that may be wrong with it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustix::fs::{Access, access};
use uncut_compat::trouble;
use uncut_core::captions::{SPOKEN, shown_languages, with_languages};
use uncut_core::edit::{FrameRange, slice_project};
use uncut_core::ended::{ended_graphics, ended_sentence};
use uncut_core::few::first_few;
use uncut_core::review::manifest;
use uncut_core::source::media_of;
use uncut_core::subtitles::{SubtitleFormat, language_tag, without_overlaps, write_subtitles};
use uncut_core::{Timeline, flatten_sequences};
use uncut_engine::{encoder_for, why_not_writable, would_replace_footage};
use uncut_media::tools::Tools;
use uncut_media::{Codec, Encoder, Encoders};
use uncut_model::{Canvas, Item, ItemType, JsonField, Project};
use uncut_protocol::{
    Export, ExportCodec, ExportEncoder, ExportJob, ExportLoudness, ExportPhase, ExportQuality,
    ExportRange, ExportVideo, Refusal,
};
use uncut_store::check_chosen_place;
use uuid::Uuid;

use super::order::{WorkOrder, codec_of, encoder_of};
use super::review_page;
use crate::library::ProjectFiles;
use crate::paths::{name_of, real};
use crate::refusals::of_export as refusal;
use crate::service::ShownProject;
use crate::subtitles::{check_place, cues_to_save, format_of};

const MOST_NAMED: usize = 3;
const USUAL_LUFS: f64 = -14.0;
const BLUR_SAMPLES: f64 = 4.0;
/// In degrees.
const BLUR_SHUTTER: f64 = 90.0;
pub(super) const EMPTY: &str = "The timeline is empty: there's nothing to export yet.";
const BAD_SETTINGS: &str = "Those video settings can't be used: a bitrate of 0.1 to 500 Mb/s, a \
                            size of 16 to 8192 px and 1 to 120 fps.";
const NO_ALPHA: &str =
    "A transparent background needs ProRes 4444. Choose it, or turn transparency off.";
const REVIEW_CODEC: &str = "A review page needs H.264, which every browser plays.";
const NO_FFMPEG: &str = "ffmpeg isn't installed, and Uncut needs it to export.";

/// A checked export: the job as clients see it, and the order for the process that does it.
pub(super) struct Accepted {
    pub job: ExportJob,
    pub order: WorkOrder,
    pub project: Arc<Project>,
}

pub(super) struct Checks<'a> {
    pub encoders: &'a [Arc<dyn Encoders>],
    pub tools: &'a Tools,
    /// Where other exports that aren't done save to.
    pub in_use: Vec<PathBuf>,
}

impl Checks<'_> {
    pub fn accept(&self, open: &ShownProject, asked: &Export) -> Result<Accepted, Refusal> {
        let whole = flatten_sequences(&open.project).unwrap_or_else(|_| Arc::clone(&open.project));
        let range = asked.range.as_ref().map(|range| FrameRange {
            from: range.from,
            to: range.to,
        });
        let project = match range {
            None => Arc::clone(&whole),
            Some(range) => {
                let part = slice_project(&whole, range).map_err(|why| refusal("empty", why))?;
                Arc::new(part)
            }
        };
        let video = asked.video.clone().unwrap_or_default();
        let codec = video.codec.unwrap_or(ExportCodec::H264);
        let output = PathBuf::from(asked.output.trim());
        let files = ProjectFiles::new(&open.folder, &project);
        let is_review = asked.review == Some(true);
        let ending = match is_review {
            true => review_page::ENDING,
            false => codec_of(codec).extension(),
        };
        self.check_place(&output, ending, &project, &files)?;
        let overwrite = asked.overwrite.unwrap_or(false);
        if !overwrite && output.symlink_metadata().is_ok() {
            let name = name_of(&output);
            return Err(refusal(
                "exists",
                format!("{name} already exists in that folder."),
            ));
        }
        let subtitles = Subtitles::asked(asked, &project, &files, &output)?;
        self.check_video(&video, asked.quality, codec)?;
        if is_review && codec != ExportCodec::H264 {
            return Err(refusal("invalid-settings", REVIEW_CODEC));
        }
        let timeline = Timeline::new(&project);
        check_contents(&timeline, &files)?;
        let left_out = ended_sentence(&ended_graphics(&whole, range), project.canvas.fps);
        let motion_blur = asked
            .motion_blur
            .unwrap_or_else(|| blurs_by_itself(&project, asked.quality));
        let target_lufs = target_of(asked);
        let size = output_size(&project.canvas, asked.quality, video.short_side);
        let fps = video.fps.unwrap_or(project.canvas.fps);
        let frames = timeline.layout().duration;
        let review = is_review.then(|| {
            let from = range.map_or(0.0, |range| range.from);
            manifest(&open.project, &review_id(), from, size)
        });
        let burn_captions = asked.burn_captions.unwrap_or(true);
        let project = in_languages(project, asked.caption_languages.as_deref());
        let paths = subtitles.files.iter();
        let mut paths = paths.map(|(path, _)| path.display().to_string());
        let job = ExportJob {
            id: Uuid::new_v4().to_string(),
            project_dir: open.folder.display().to_string(),
            name: project.name.clone(),
            output: output.display().to_string(),
            quality: asked.quality,
            codec: Some(codec),
            encoder: video.encoder,
            bitrate_mbps: video.bitrate_mbps,
            alpha: video.alpha.filter(|alpha| *alpha),
            loudness: asked.loudness,
            target_lufs,
            phase: ExportPhase::Queued,
            progress: 0.0,
            step: None,
            eta_seconds: None,
            width: size.0.into(),
            height: size.1.into(),
            fps,
            seconds: (frames / project.canvas.fps * 100.0).round() / 100.0,
            started_at: super::now(),
            finished_at: None,
            elapsed_seconds: None,
            error: None,
            warnings: left_out.map(|sentence| vec![sentence]),
            subtitles_file: paths.next(),
            more_subtitles_files: Some(paths.collect()).filter(|more: &Vec<_>| !more.is_empty()),
            subtitle_track: subtitles.languages(),
            burn_captions: (!burn_captions).then_some(false),
            range: range
                .and_then(|range| range.within(&whole))
                .map(|range| ExportRange {
                    from: range.from,
                    to: range.to,
                }),
            motion_blur: Some(motion_blur),
            review_folder: None,
            agent: None,
        };
        let order = WorkOrder {
            folder: open.folder.clone(),
            project: project.to_value(),
            output,
            overwrite,
            size,
            fps: video.fps,
            codec,
            encoder: encoder_wanted(asked.quality, &video),
            quality: asked.quality,
            bitrate: video.bitrate_mbps.map(bits_of),
            alpha: video.alpha.unwrap_or(false),
            sound: true,
            target_lufs,
            motion_blur: motion_blur.then(|| blur_of(&project)),
            burn_captions,
            subtitles_files: subtitles.files,
            subtitle_tracks: subtitles.tracks,
            review,
            is_measured: false,
        };
        Ok(Accepted {
            job,
            order,
            project,
        })
    }

    fn check_place(
        &self,
        output: &Path,
        extension: &str,
        project: &Project,
        files: &ProjectFiles,
    ) -> Result<(), Refusal> {
        let own = output.extension().map(|own| own.to_ascii_lowercase());
        if !output.is_absolute() || own.is_none_or(|own| own != extension) {
            let what = match extension {
                review_page::ENDING => "page",
                _ => "video",
            };
            let message = format!("Choose where to save the {what}: a .{extension} file.");
            return Err(refusal("invalid-path", message));
        }
        let parent = output.parent().unwrap_or(output);
        if !parent.is_dir() {
            let message = format!("The folder {} doesn't exist.", parent.display());
            return Err(refusal("invalid-path", message));
        }
        if let Err(error) = access(parent, Access::WRITE_OK) {
            return Err(refusal(
                "invalid-path",
                why_not_writable(&error.into(), parent),
            ));
        }
        check_chosen_place(files.folder(), output)
            .map_err(|error| refusal("invalid-path", trouble::sentence(&error)))?;
        let target = real(output);
        let mut media = project.media.iter();
        if media.any(|media| {
            files
                .path(&media.id)
                .is_some_and(|path| real(path) == target)
        }) {
            return Err(refusal("source-media", would_replace_footage(output)));
        }
        if self.in_use.iter().any(|other| real(other) == target) {
            let message = format!(
                "Another export is already saving to {}. Wait for it, or choose another name.",
                name_of(output)
            );
            return Err(refusal("busy", message));
        }
        Ok(())
    }

    fn check_video(
        &self,
        video: &ExportVideo,
        quality: ExportQuality,
        codec: ExportCodec,
    ) -> Result<(), Refusal> {
        let is_within = |value: Option<f64>, least, most| {
            value.is_none_or(|value| (least..=most).contains(&value))
        };
        let is_usable = is_within(video.bitrate_mbps, 0.1, 500.0)
            && is_within(video.short_side, 16.0, 8192.0)
            && is_within(video.fps, 1.0, 120.0);
        if !is_usable {
            return Err(refusal("invalid-settings", BAD_SETTINGS));
        }
        if video.alpha == Some(true) && codec != ExportCodec::Prores4444 {
            return Err(refusal("invalid-settings", NO_ALPHA));
        }
        let encoder = encoder_of(encoder_wanted(quality, video));
        if self.encoder_for(codec_of(codec), encoder).is_some() {
            return Ok(());
        }
        if self.tools.ffmpeg().is_err() {
            return Err(refusal("no-ffmpeg", NO_FFMPEG));
        }
        let message = match codec {
            ExportCodec::H264 => "This ffmpeg can't make H.264 videos.",
            ExportCodec::Hevc => "This ffmpeg can't make HEVC videos. Choose H.264.",
            _ => "This ffmpeg can't make ProRes videos. Choose H.264.",
        };
        Err(refusal("no-codec", message))
    }

    pub fn encoder_for(&self, codec: Codec, wanted: Encoder) -> Option<Encoder> {
        encoder_for(self.encoders, codec, wanted)
    }
}

/// The subtitles that go along with a video.
#[derive(Default)]
struct Subtitles {
    /// Files beside it, and what is in them.
    files: Vec<(PathBuf, String)>,
    /// Tracks in it, and their languages.
    tracks: Vec<(String, String)>,
}

impl Subtitles {
    fn asked(
        asked: &Export,
        project: &Arc<Project>,
        files: &ProjectFiles,
        output: &Path,
    ) -> Result<Self, Refusal> {
        let wanted = asked.subtitles.clone().unwrap_or_default();
        let wants_track = wanted.track.unwrap_or(false);
        if wanted.file.is_none() && !wants_track {
            return Ok(Self::default());
        }
        let spoken = spoken_language(project).or(wanted.language);
        let mut subtitles = Self::default();
        let languages = wanted.languages.filter(|languages| !languages.is_empty());
        let languages = languages.map_or(vec![None], |all| all.into_iter().map(Some).collect());
        for language in languages {
            let cues = cues_to_save(project, language.as_deref())?;
            let shown = || shown_language(project).unwrap_or_else(|| SPOKEN.to_owned());
            let code = match language.clone().unwrap_or_else(shown) {
                own if own == SPOKEN => spoken.clone(),
                own => Some(own),
            };
            let fps = project.canvas.fps;
            if let Some(format) = wanted.file.map(format_of) {
                let code = code.as_ref().filter(|_| language.is_some());
                let ending = code.map_or_else(
                    || format.ending().to_owned(),
                    |code| format!("{code}.{}", format.ending()),
                );
                let path = output.with_extension(ending);
                check_place(&path, project, files, asked.overwrite.unwrap_or(false))?;
                let text = write_subtitles(&cues, fps, format);
                subtitles.files.push((path, text));
            }
            if wants_track {
                let text = write_subtitles(&without_overlaps(&cues), fps, SubtitleFormat::Srt);
                let tag = language_tag(code.as_deref());
                subtitles.tracks.push((text, tag));
            }
        }
        Ok(subtitles)
    }

    fn languages(&self) -> Option<String> {
        let tags: Vec<_> = self.tracks.iter().map(|(_, tag)| tag.as_str()).collect();
        (!tags.is_empty()).then(|| tags.join(", "))
    }
}

fn captions_in(project: &Project) -> impl Iterator<Item = &Arc<Item>> {
    let items = project.tracks.iter().flat_map(|track| &track.items);
    items.filter(|item| item.item_type == ItemType::Captions)
}

fn spoken_language(project: &Project) -> Option<String> {
    captions_in(project).find_map(|item| item.language.clone())
}

/// The main language in the picture, None for the spoken one.
fn shown_language(project: &Project) -> Option<String> {
    let captions = captions_in(project).next()?;
    shown_languages(captions)[0].map(str::to_owned)
}

/// The project with the captions in the languages an export asks for.
fn in_languages(project: Arc<Project>, languages: Option<&[String]>) -> Arc<Project> {
    let Some(languages) = languages else {
        return project;
    };
    let mut project = Arc::unwrap_or_clone(project);
    with_languages(&mut project, languages);
    Arc::new(project)
}

fn review_id() -> String {
    let id = Uuid::new_v4().simple().to_string();
    id[..12].to_owned()
}

fn check_contents(timeline: &Timeline, files: &ProjectFiles) -> Result<(), Refusal> {
    let project = timeline.project();
    if project.tracks.iter().all(|track| track.items.is_empty()) {
        return Err(refusal("empty", EMPTY));
    }
    let playing = timeline.items_in(0.0..f64::INFINITY);
    let mut gone: Vec<(&str, &Path)> = Vec::new();
    for media in playing.iter().filter_map(|it| media_of(project, &it.item)) {
        let path = files.path(&media.id).unwrap_or(Path::new(&media.path));
        let file = (media.name.as_str(), path);
        if !path.exists() && !gone.contains(&file) {
            gone.push(file);
        }
    }
    if gone.is_empty() {
        return Ok(());
    }
    Err(refusal("missing-media", missing(&gone)))
}

/// That files are gone: one with its name and path, of several the first names.
pub(super) fn missing(files: &[(&str, &Path)]) -> String {
    if let [(name, path)] = files {
        return format!(
            "Can't export: {name} ({}) is missing. Put it back or remove its clips, then export \
             again.",
            path.display()
        );
    }
    let names: Vec<_> = files.iter().map(|(name, _)| name).collect();
    format!(
        "Can't export: {} files are missing: {}. Put them back or remove their clips, then \
         export again.",
        files.len(),
        first_few(&names, MOST_NAMED),
    )
}

fn encoder_wanted(quality: ExportQuality, video: &ExportVideo) -> ExportEncoder {
    video.encoder.unwrap_or(match quality {
        ExportQuality::High => ExportEncoder::Software,
        ExportQuality::Draft | ExportQuality::Standard => ExportEncoder::Hardware,
    })
}

/// By the shorter side, never larger than the canvas, and even.
fn output_size(canvas: &Canvas, quality: ExportQuality, short_side: Option<f64>) -> (u32, u32) {
    let short = canvas.width.min(canvas.height);
    let target = short_side.unwrap_or(match quality {
        ExportQuality::Draft => 720.0,
        ExportQuality::Standard => 1080.0,
        ExportQuality::High => short,
    });
    let scale = (target / short).min(1.0);
    let even = |side: f64| ((side * scale / 2.0).round() * 2.0).max(2.0) as u32;
    (even(canvas.width), even(canvas.height))
}

fn target_of(asked: &Export) -> Option<f64> {
    match asked.loudness {
        ExportLoudness::Off => None,
        ExportLoudness::Normal => Some(USUAL_LUFS),
        ExportLoudness::Quiet => Some(-16.0),
        ExportLoudness::Broadcast => Some(-23.0),
        ExportLoudness::Target => {
            let own = asked.target_lufs.filter(|lufs| lufs.is_finite());
            Some(own.unwrap_or(USUAL_LUFS).clamp(-30.0, -5.0))
        }
    }
}

/// Steps of 0.1 Mb/s.
fn bits_of(megabits: f64) -> u64 {
    (megabits * 10.0).round() as u64 * 100_000
}

fn blurs_by_itself(project: &Project, quality: ExportQuality) -> bool {
    let own = project.motion_blur.as_ref().and_then(|blur| blur.on);
    own.unwrap_or(quality != ExportQuality::Draft)
}

/// Pictures for one frame, and the shutter in degrees.
fn blur_of(project: &Project) -> (u16, f64) {
    let blur = project.motion_blur.as_ref();
    let samples = blur.and_then(|blur| blur.samples);
    let samples = samples.filter(|samples| samples.is_finite());
    let samples = samples.map_or(BLUR_SAMPLES, |samples| samples.round().clamp(2.0, 16.0));
    let shutter = blur.and_then(|blur| blur.shutter);
    let shutter = shutter.filter(|shutter| shutter.is_finite());
    let shutter = shutter.map_or(BLUR_SHUTTER, |shutter| shutter.clamp(1.0, 360.0));
    (samples as u16, shutter)
}

pub(super) fn no_project() -> Refusal {
    refusal("no-project", "Open a project first.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_keep_the_shape_and_are_never_larger() {
        let size = |w, h, quality, short| output_size(&Canvas::new(w, h, 30.0), quality, short);
        let (draft, standard, high) = (
            ExportQuality::Draft,
            ExportQuality::Standard,
            ExportQuality::High,
        );
        assert_eq!(size(3840.0, 2160.0, draft, None), (1280, 720));
        assert_eq!(size(3840.0, 2160.0, standard, None), (1920, 1080));
        assert_eq!(size(1080.0, 1920.0, draft, None), (720, 1280));
        assert_eq!(size(640.0, 360.0, high, None), (640, 360));
        assert_eq!(size(640.0, 360.0, draft, None), (640, 360));
        assert_eq!(size(1920.0, 1080.0, high, Some(480.0)), (854, 480));
        assert_eq!(size(1921.0, 1081.0, high, Some(4320.0)), (1922, 1082));
    }

    #[test]
    fn missing_files_are_named() {
        let one = [("A", Path::new("/a.mp4"))];
        assert_eq!(
            missing(&one),
            "Can't export: A (/a.mp4) is missing. Put it back or remove its clips, then export \
             again."
        );
        let two = [one[0], ("B", Path::new("/b.mp4"))];
        let sentence = missing(&two);
        assert!(sentence.starts_with("Can't export: 2 files are missing: A, B."));
    }
}
