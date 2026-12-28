//! What the graphics of a project show and whether they would stop its export, read from their
//! drawings without a GPU.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use uncut_components::ThemeStyle;
use uncut_core::Timeline;
use uncut_core::moves::Motion;
use uncut_core::transition::TransitionEffect;
use uncut_media::Cancel;
use uncut_model::{Item, Project};
use uncut_scene::kurbo::{Affine, Rect};
use uncut_scene::{
    Command, Fill, Fonts, Letters, NodeBox, PictureSource, Shutter, StandIn, scale_of,
};
use uncut_script::{FoundElements, Patience};

use crate::MediaLibrary;
use crate::graphics::{Blur, Cue, Performer, Study, Trouble, ended, is_graphic, sentence_of};

/// The most sub-frames of a fast frame that are tried.
const FINEST: u16 = 16;
/// A picture that takes less of the frame has no words to miss.
const SMALLEST_PICTURE: f64 = 0.01;

/// Reads the scripts of a project as its export does. One per thread.
pub struct Inspector {
    performer: Performer,
    fonts: Arc<Fonts>,
}

/// A line of a text in a graphic, as it stands on the frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Wording {
    pub text: String,
    /// In canvas pixels.
    pub font_size: f64,
    pub opacity: f64,
    /// The sigma of the blur over it, in canvas pixels.
    pub blur: f64,
}

/// What the graphics of a frame say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub lines: Vec<Wording>,
    /// Pictures, and graphics on their way in or out, whose words aren't known.
    pub unread: usize,
    /// Graphics that aren't drawn, and why.
    pub left_out: Vec<String>,
}

impl Inspector {
    pub fn new(library: Arc<dyn MediaLibrary>) -> Self {
        let fonts = Fonts::load(&library.brand_fonts());
        Self {
            performer: Performer::new(library, Arc::clone(&fonts), Patience::Export),
            fonts,
        }
    }

    /// Whether a font is there: a bundled one, one of the project or one of the system.
    pub fn has_font(&self, family: &str) -> bool {
        self.fonts.has(family)
    }

    /// Letters that the font of a text lacks. It is named as in a style, None for the usual one.
    pub fn stand_ins(&self, project: &Project, font: Option<&str>, text: &str) -> Vec<StandIn> {
        let fonts = ThemeStyle::of(project).fonts(font);
        self.fonts.stand_ins(&fonts, text)
    }

    pub fn has_emoji_font(&self) -> bool {
        self.fonts.has_emoji()
    }

    /// Draws a file of `graphics/` at several moments. An error says what to change.
    pub fn try_out(&mut self, project: &Arc<Project>, file: &str) -> Result<Study, String> {
        self.performer.try_out(project, file)
    }

    /// The same for a graphic on the timeline.
    pub fn study(&mut self, project: &Arc<Project>, item: &Item) -> Result<Study, String> {
        self.performer.study_item(project, item)
    }

    /// The parts of a graphic as its script has them, without what the item changes.
    pub fn elements(
        &mut self,
        project: &Arc<Project>,
        item: &Item,
    ) -> Result<FoundElements, String> {
        self.performer.elements(project, item)
    }

    /// Where the named nodes of a graphic are at a frame of its item, with what the item changes.
    pub fn boxes(
        &mut self,
        project: &Arc<Project>,
        item: &Arc<Item>,
        local: f64,
    ) -> Result<Vec<NodeBox>, String> {
        self.performer.boxes(project, item, local)
    }

    pub fn read(&mut self, timeline: &Timeline, frame: f64) -> Reading {
        let project = timeline.project();
        let mut reading = Reading::default();
        for visual in timeline.visuals_at(frame) {
            if !is_graphic(&visual.item) {
                continue;
            }
            let lists = match self.performer.draw(project, &Cue::of(&visual), None) {
                Ok(lists) => lists,
                Err(Trouble::Unreadable(why)) if ended(&visual.item).is_none() => {
                    let name = visual.item.name.as_ref().unwrap_or(&visual.item.id);
                    let source = visual.item.src.as_deref().unwrap_or_default();
                    let line = format!("the graphic \"{name}\" isn't drawn: {source}: {why}");
                    reading.left_out.push(line);
                    continue;
                }
                Err(_) => continue,
            };
            let is_at_rest = visual.opacity >= 1.0
                && visual.motion == Motion::default()
                && visual.cut == TransitionEffect::default();
            if !is_at_rest {
                reading.unread += 1;
                continue;
            }
            let canvas = &project.canvas;
            let mut reader = Reader::new(Rect::new(0.0, 0.0, canvas.width, canvas.height));
            for list in &lists {
                reader.read(&list.commands, Look::default());
            }
            reading.unread += reader.pictures;
            reading.lines.extend(reader.into_lines());
        }
        reading
    }

    /// Runs every graphic over all of its frames in the range in order, until the time is over. Gives
    /// the frame where the export would stop, and why.
    pub fn rehearse(
        &mut self,
        timeline: &Timeline,
        range: Range<f64>,
        limit: Duration,
        stop: &Cancel,
    ) -> Option<(f64, String)> {
        let begun = Instant::now();
        let project = timeline.project();
        let blur = blur_of(project);
        let playing = timeline.items_in(range.clone());
        for graphic in playing.iter().filter(|playing| is_graphic(&playing.item)) {
            let mut frame = graphic.frames.start.max(range.start).ceil();
            while frame < graphic.frames.end.min(range.end) {
                if begun.elapsed() >= limit || stop.is_cancelled() {
                    return None;
                }
                let visuals = timeline.visuals_at(frame);
                let own = visuals.iter().find(|own| own.item.id == graphic.item.id);
                if let Some(cue) = own.map(Cue::of) {
                    match self.performer.draw(project, &cue, blur) {
                        Ok(_) => {}
                        Err(Trouble::Unreadable(_)) => break,
                        Err(trouble) => return Some((frame, told(project, frame, &cue, &trouble))),
                    }
                }
                frame += 1.0;
            }
        }
        None
    }
}

/// As an export has it unless its quality is that of a draft.
pub(crate) fn blur_of(project: &Project) -> Option<Blur> {
    let blur = project.motion_blur.as_ref();
    let is_on = blur.and_then(|blur| blur.on) != Some(false);
    let samples = blur.and_then(|blur| blur.samples);
    let degrees = blur.and_then(|blur| blur.shutter);
    is_on.then(|| Blur {
        shutter: Shutter::of(samples, degrees),
        most: FINEST,
    })
}

fn told(project: &Project, frame: f64, cue: &Cue, trouble: &Trouble) -> String {
    let why = sentence_of(project, cue, trouble);
    let seconds = frame / project.canvas.fps;
    format!("The export would stop at {seconds:.2} s: {why}")
}

#[derive(Clone, Copy)]
struct Look {
    opacity: f64,
    blur: f64,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            blur: 0.0,
        }
    }
}

/// Puts the letters of drawings together to the lines they were.
struct Reader {
    canvas: Rect,
    /// By the text and the line in it.
    places: HashMap<(usize, usize), usize>,
    lines: Vec<(Wording, Option<Rect>)>,
    pictures: usize,
}

impl Reader {
    fn new(canvas: Rect) -> Self {
        Self {
            canvas,
            places: HashMap::new(),
            lines: Vec::new(),
            pictures: 0,
        }
    }

    fn read(&mut self, commands: &[Command], look: Look) {
        for command in commands {
            match command {
                Command::Letters {
                    letters,
                    place,
                    paint,
                    stroke: None,
                } => {
                    let opacity = look.opacity * opacity_of(&paint.fill);
                    self.add(letters, *place, command.bounds(), Look { opacity, ..look });
                }
                Command::Picture {
                    source: PictureSource::Decoded { .. },
                    ..
                }
                | Command::Drawing { .. } => {
                    let seen = command.bounds().map(|bounds| self.shown(bounds));
                    let whole = self.canvas.area();
                    let is_seen = seen.is_some_and(|area| area >= SMALLEST_PICTURE * whole);
                    self.pictures += usize::from(is_seen);
                }
                Command::Layer(layer) => {
                    let look = Look {
                        opacity: look.opacity * layer.opacity,
                        blur: look.blur.max(layer.blur),
                    };
                    self.read(&layer.commands, look);
                }
                _ => {}
            }
        }
    }

    fn shown(&self, bounds: Rect) -> f64 {
        let seen = bounds.intersect(self.canvas);
        seen.width().max(0.0) * seen.height().max(0.0)
    }

    fn add(&mut self, letters: &Letters, place: Affine, bounds: Option<Rect>, look: Look) {
        let laid = &letters.laid;
        let run = &laid.runs[letters.run];
        let font_size = f64::from(run.size) * scale_of(place);
        let key = (Arc::as_ptr(laid).addr(), run.line);
        let index = *self.places.entry(key).or_insert_with(|| {
            let line = laid.lines.get(run.line).map(|line| line.text.clone());
            let text = line
                .and_then(|line| laid.text.get(line))
                .unwrap_or_default();
            let wording = Wording {
                text: text.split_whitespace().collect::<Vec<_>>().join(" "),
                font_size,
                opacity: look.opacity,
                blur: look.blur,
            };
            self.lines.push((wording, None));
            self.lines.len() - 1
        });
        let (line, around) = &mut self.lines[index];
        line.font_size = line.font_size.max(font_size);
        line.opacity = line.opacity.max(look.opacity);
        line.blur = line.blur.min(look.blur);
        *around = match (*around, bounds) {
            (Some(all), Some(own)) => Some(all.union(own)),
            (all, own) => all.or(own),
        };
    }

    /// Those with at least half of them on the frame.
    fn into_lines(self) -> Vec<Wording> {
        let is_shown = |bounds: &Option<Rect>| {
            bounds.is_some_and(|bounds| self.shown(bounds) >= bounds.area() / 2.0)
        };
        let shown: Vec<_> = self
            .lines
            .iter()
            .map(|(_, bounds)| is_shown(bounds))
            .collect();
        let lines = self.lines.into_iter().zip(shown);
        lines
            .filter_map(|((line, _), is_shown)| is_shown.then_some(line))
            .collect()
    }
}

fn opacity_of(fill: &Fill) -> f64 {
    let most = match fill {
        Fill::Solid(color) => color.0[3],
        Fill::Linear { stops, .. } | Fill::Radial { stops, .. } | Fill::Conic { stops, .. } => {
            let alphas = stops.iter().map(|(_, color)| color.0[3]);
            alphas.fold(0.0, f32::max)
        }
    };
    most.into()
}

#[cfg(test)]
mod tests {
    use uncut_scene::{Color, FontName, Node, NodeContent, Resolver, TextNode, TextStyle};
    use uncut_scene::{TextAlign, TextWidth};

    use super::*;

    fn text(words: &str, size: f64, opacity: f64) -> Node {
        let style = TextStyle {
            fonts: [FontName::named("Inter")].into(),
            size,
            weight: 400.0,
            italic: false,
            line_height: 1.2,
            letter_spacing: 0.0,
            tabular: false,
            align: TextAlign::Left,
            width: TextWidth::Unbroken,
            max_lines: None,
        };
        let content = TextNode {
            text: words.into(),
            style,
            spans: [].into(),
            fill: Fill::Solid(Color([1.0; 4])),
            stroke: None,
            shadow: None,
            panel: None,
            parts: Vec::new(),
        };
        Node {
            opacity,
            ..Node::new(NodeContent::Text(Box::new(content)))
        }
    }

    #[test]
    fn lines_are_read_as_they_stand_on_the_frame() {
        let mut faded = text("Faded line", 40.0, 0.25);
        faded.y = 100.0;
        faded.scale = [2.0, 2.0];
        let mut away = text("Out of sight", 40.0, 1.0);
        away.x = 5_000.0;
        let nodes = [text("Two words", 20.0, 1.0), faded, away];
        let mut resolver = Resolver::new(Fonts::load(&[]));
        let list = resolver.resolve(&nodes, (640, 360)).unwrap();
        let mut reader = Reader::new(Rect::new(0.0, 0.0, 640.0, 360.0));
        reader.read(&list.commands, Look::default());
        let lines = reader.into_lines();
        let read: Vec<_> = lines
            .iter()
            .map(|line| (line.text.as_str(), line.font_size, line.opacity))
            .collect();
        assert_eq!(read, [("Two words", 20.0, 1.0), ("Faded line", 80.0, 0.25)]);
    }
}
