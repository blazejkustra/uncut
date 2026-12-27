//! Lines of letters, placed as Chromium places them: from the metrics of the first font in the list,
//! rounded to whole pixels, whatever font a letter then falls back to.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use kurbo::Rect;
use parley::layout::{
    BreakReason, Cluster, GlyphRun, Line as ParleyLine, PositionedLayoutItem, Run as ParleyRun,
    SpanMetrics,
};
use parley::{FontContext, Layout, LayoutContext};
use peniko::FontData;
use unicode_segmentation::UnicodeSegmentation as _;

use super::advances::Fractions;
use super::shape::{SpanBrush, shape};
use super::{
    Fonts, LetterHeights, Panel, TextAlign, TextNode, TextSpan, TextWidth, emoji, ink, stem_lift,
    stem_room,
};
use crate::digest::Digest;

const MOST_KEPT: usize = 4096;
/// Chromium keeps lengths in 64ths of a pixel, so a line that fits by less than that still fits.
const LEEWAY: f64 = 1.0 / 64.0;

#[derive(Clone, Copy, Debug)]
pub struct PlacedGlyph {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub advance: f32,
    /// The byte of the text its cluster starts at.
    pub byte: u32,
}

/// Letters of one font, size and span on one line.
#[derive(Debug)]
pub struct Run {
    pub font: FontData,
    pub size: f32,
    pub coords: Vec<i16>,
    /// How far a point leans to the right per pixel above the baseline, for a font without italics.
    pub skew: f64,
    /// How much of what its letters grow by, to look as heavy as in a browser, goes up.
    pub lift: f64,
    /// The font has no such weight and asks for wider strokes.
    pub is_emboldened: bool,
    /// The font holds pictures instead of outlines.
    pub has_pictures: bool,
    pub span: Option<usize>,
    pub line: usize,
    pub glyphs: Vec<PlacedGlyph>,
    /// The box around its outlines.
    pub ink: Option<Rect>,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub text: Range<usize>,
    pub x: f64,
    pub top: f64,
    pub baseline: f64,
    /// Before it was rounded.
    pub exact_baseline: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelRect {
    pub rect: Rect,
    pub radius: f64,
}

/// A text in lines. Everything counts from the top left corner of its box.
#[derive(Debug)]
pub struct Laid {
    /// With the ellipsis of one that was cut.
    pub text: Arc<str>,
    pub size: [f64; 2],
    /// A word is wider than its box and goes on in the next line.
    pub is_torn: bool,
    pub lines: Vec<Line>,
    pub runs: Vec<Run>,
    pub panels: Vec<PanelRect>,
    /// The markers behind spans, with the index of their span.
    pub markers: Vec<(usize, PanelRect)>,
    /// The lines through spans, with the index of their span.
    pub strikes: Vec<(usize, Rect)>,
}

pub(crate) struct TextEngine {
    fonts: FontContext,
    layouts: LayoutContext<SpanBrush>,
    kept: HashMap<u64, Arc<Laid>>,
}

impl TextEngine {
    pub(crate) fn new(fonts: &Fonts) -> Self {
        Self {
            fonts: fonts.context(),
            layouts: LayoutContext::new(),
            kept: HashMap::new(),
        }
    }

    pub(crate) fn lay_out(&mut self, node: &TextNode) -> Arc<Laid> {
        let key = layout_key(node);
        if let Some(laid) = self.kept.get(&key) {
            return Arc::clone(laid);
        }
        let laid = Arc::new(self.set(node));
        if self.kept.len() >= MOST_KEPT {
            self.kept.clear();
        }
        self.kept.insert(key, Arc::clone(&laid));
        laid
    }
}

impl TextEngine {
    fn set(&mut self, node: &TextNode) -> Laid {
        let whole = self.set_all(node);
        let most = node.style.max_lines.unwrap_or(usize::MAX).max(1);
        if whole.lines.len() <= most {
            return whole;
        }
        let kept = whole.lines[most - 1].text.end;
        let ends = node.text[..kept].grapheme_indices(true).rev();
        for (end, _) in ends {
            let laid = self.set_all(&shortened(node, end));
            if laid.lines.len() <= most {
                return laid;
            }
        }
        whole
    }

    fn set_all(&mut self, node: &TextNode) -> Laid {
        let layout = shape(&mut self.fonts, &mut self.layouts, node);
        Setter::new(node).set(layout)
    }

    /// Of the first font that draws the text.
    pub(crate) fn heights(&mut self, node: &TextNode) -> LetterHeights {
        let laid = self.lay_out(node);
        let run = laid.runs.iter().find(|run| !run.has_pictures);
        run.and_then(ink::heights_of).unwrap_or_default()
    }
}

const ELLIPSIS: char = '\u{2026}';

/// The text up to a byte, with an ellipsis.
fn shortened(node: &TextNode, end: usize) -> TextNode {
    let mut text = node.text[..end].trim_end().to_owned();
    let end = text.len();
    text.push(ELLIPSIS);
    let whole = text.len();
    let spans = node.spans.iter().filter(|span| span.range.start < end);
    let spans = spans.map(|span| TextSpan {
        range: span.range.start..if span.range.end >= end {
            whole
        } else {
            span.range.end
        },
        ..span.clone()
    });
    TextNode {
        text: text.into(),
        spans: spans.collect(),
        ..node.clone()
    }
}

/// Only what moves letters counts. Colours and parts on their way don't.
fn layout_key(node: &TextNode) -> u64 {
    let mut hasher = DefaultHasher::new();
    node.text.hash(&mut hasher);
    node.style.digest(&mut hasher);
    node.spans.digest(&mut hasher);
    node.panel.digest(&mut hasher);
    hasher.finish()
}

/// How far a font reaches above and below the baseline, in whole pixels.
#[derive(Clone, Copy, Default)]
struct Reach {
    ascent: f64,
    descent: f64,
}

impl Reach {
    fn new(metrics: SpanMetrics) -> Self {
        Self {
            ascent: f64::from(metrics.ascent).round(),
            descent: f64::from(metrics.descent).round(),
        }
    }

    /// The same with the space of a line around it. As in Chromium, the half above is a whole number
    /// of pixels.
    fn leaded(self, line_height: f64) -> Self {
        let leading = line_height - self.ascent - self.descent;
        let above = (leading / 2.0).floor();
        Self {
            ascent: self.ascent + above,
            descent: self.descent + leading - above,
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            ascent: self.ascent.max(other.ascent),
            descent: self.descent.max(other.descent),
        }
    }
}

/// Browsers measure lines in 64ths of a pixel, rounded down.
fn in_steps(height: f64) -> f64 {
    (height * 64.0).floor() / 64.0
}

struct Setter<'a> {
    node: &'a TextNode,
    /// Around all lines, and around each of them.
    block: [f64; 2],
    inline: [f64; 2],
}

impl<'a> Setter<'a> {
    fn new(node: &'a TextNode) -> Self {
        let padding = |around_lines| {
            let panel = node.panel.as_ref();
            let panel = panel.filter(|panel| panel.around_lines == around_lines);
            panel.map_or([0.0; 2], |panel| panel.padding)
        };
        Self {
            node,
            block: padding(false),
            inline: padding(true),
        }
    }

    fn set(&self, mut layout: Layout<SpanBrush>) -> Laid {
        let around = 2.0 * (self.block[0] + self.inline[0]);
        let most = match self.node.style.width {
            TextWidth::Fixed(most) | TextWidth::UpTo(most) => Some(most),
            TextWidth::Unbroken => None,
        };
        let wider = shaped_wider(&mut layout);
        let room_of = |most: f64, taken: f64| {
            let room = (most - taken).max(0.0);
            (room * wider + LEEWAY) as f32
        };
        // The padding at the end of a line's own panel only counts on the last line.
        let before_end = around - self.inline[0];
        layout.break_all_lines(most.map(|most| room_of(most, before_end)));
        if let Some(most) = most.filter(|_| self.inline[0] > 0.0) {
            self.make_room_at_the_end(
                &mut layout,
                room_of(most, before_end),
                room_of(most, around),
            );
        }

        let widths: Vec<f64> = layout.lines().map(|line| inked_width(&line)).collect();
        let widest = widths.iter().copied().fold(0.0, f64::max) + around;
        let is_broken = layout.lines().any(|line| is_wrapped(&line));
        let width = match self.node.style.width {
            TextWidth::UpTo(most) if !is_broken => widest.min(most),
            TextWidth::Fixed(most) | TextWidth::UpTo(most) => most,
            TextWidth::Unbroken => widest,
        };

        let reach = layout
            .root_span_metrics()
            .map_or(Reach::default(), Reach::new);
        let mut laid = Laid {
            text: Arc::clone(&self.node.text),
            size: [width, 0.0],
            is_torn: layout
                .lines()
                .any(|line| line.break_reason() == BreakReason::Emergency),
            lines: Vec::with_capacity(widths.len()),
            runs: Vec::new(),
            panels: Vec::new(),
            markers: Vec::new(),
            strikes: Vec::new(),
        };
        let mut top = self.block[1];
        for (line, line_width) in layout.lines().zip(widths) {
            let extent = self.extent(&line, reach);
            let share = self.free_share();
            let free = (width - around - line_width).max(0.0);
            let placed = Line {
                text: line.text_range(),
                x: self.block[0] + self.inline[0] + free * share,
                top,
                baseline: (top + extent.ascent).round(),
                exact_baseline: top + extent.ascent,
                width: line_width,
                height: extent.ascent + extent.descent,
            };
            top += placed.height;
            self.add_line(&line, &placed, reach, &mut laid);
            laid.lines.push(placed);
        }
        laid.size[1] = top + self.block[1];
        self.add_block_panel(&mut laid);
        laid
    }

    /// Breaks the last line again when it only fits without the padding at its end.
    fn make_room_at_the_end(&self, layout: &mut Layout<SpanBrush>, others: f32, last: f32) {
        let lines = layout.len();
        let Some(line) = layout.lines().last() else {
            return;
        };
        let metrics = line.metrics();
        if metrics.advance - metrics.hanging_advance <= last {
            return;
        }
        let mut breaker = layout.break_lines();
        breaker.state_mut().set_layout_max_advance(others);
        breaker.state_mut().set_line_max_advance(others);
        for _ in 1..lines {
            breaker.break_next();
        }
        breaker.break_remaining(last);
    }

    /// The share of the free space that lies to the left of a line.
    fn free_share(&self) -> f64 {
        match self.node.style.align {
            TextAlign::Left => 0.0,
            TextAlign::Center => 0.5,
            TextAlign::Right => 1.0,
        }
    }

    fn extent(&self, line: &ParleyLine<SpanBrush>, root: Reach) -> Reach {
        let style = &self.node.style;
        let root = root.leaded(in_steps(style.line_height * style.size));
        line.items().fold(root, |extent, item| {
            let PositionedLayoutItem::GlyphRun(run) = item else {
                return extent;
            };
            // Letters that another font stands in for don't make a line higher.
            if emoji::has_pictures(run.run().font()) {
                return extent;
            }
            let scale = self.span_of(&run).map_or(1.0, |(_, span)| span.scale);
            let reach = Reach::new(run.span_metrics());
            extent.union(reach.leaded(in_steps(style.line_height * style.size * scale)))
        })
    }

    fn span_of(&self, run: &GlyphRun<SpanBrush>) -> Option<(usize, &'a TextSpan)> {
        let index = usize::from(run.style().brush).checked_sub(1)?;
        Some((index, &self.node.spans[index]))
    }

    fn add_line(&self, line: &ParleyLine<SpanBrush>, placed: &Line, root: Reach, laid: &mut Laid) {
        if self.inline != [0.0; 2] && placed.width > 0.0 {
            laid.panels.push(self.line_panel(placed, root));
        }
        let mut x = placed.x;
        for run in line.runs() {
            let clusters: Vec<_> = run.visual_clusters().collect();
            for piece in clusters.chunk_by(|a, b| a.style_index() == b.style_index()) {
                let from = x;
                let index = laid.lines.len();
                let mut set = self.set_run(&run, piece, &mut x, placed.baseline);
                set.line = index;
                if let Some(marker) = self.marker_behind(&set, root, from, x, placed) {
                    laid.markers.push(marker);
                }
                laid.strikes
                    .extend(self.strike_through(&set, root, from, x, placed));
                laid.runs.push(set);
            }
        }
    }

    fn set_run(
        &self,
        run: &ParleyRun<SpanBrush>,
        clusters: &[Cluster<SpanBrush>],
        x: &mut f64,
        baseline: f64,
    ) -> Run {
        let mut glyphs = Vec::with_capacity(clusters.len());
        let fractions = Fractions::of(run);
        for cluster in clusters {
            let byte = cluster.text_range().start as u32;
            let mut pen = *x;
            let mut lost = 0.0;
            for glyph in cluster.glyphs() {
                glyphs.push(PlacedGlyph {
                    id: glyph.id,
                    x: (pen + f64::from(glyph.x)) as f32,
                    y: (baseline - f64::from(glyph.y)) as f32,
                    advance: glyph.advance,
                    byte,
                });
                let rest = fractions.lost(glyph.id);
                pen += f64::from(glyph.advance) + rest;
                lost += rest;
            }
            *x += f64::from(cluster.advance()) + lost;
        }
        let synthesis = run.synthesis();
        let coords: Vec<i16> = run
            .normalized_coords()
            .iter()
            .map(|coord| coord.to_bits())
            .collect();
        let skew = synthesis
            .skew()
            .map_or(0.0, |degrees| libm::tan(f64::from(degrees).to_radians()));
        let has_pictures = emoji::has_pictures(run.font());
        let ink = if has_pictures {
            None
        } else {
            ink::ink_of(run.font(), run.font_size(), &coords, skew, &glyphs)
        };
        let room = stem_room(f64::from(run.font_size()));
        let brush = clusters.first().map_or(0, |cluster| cluster.style().brush);
        let span = usize::from(brush).checked_sub(1);
        let own_weight = span.and_then(|span| self.node.spans[span].weight);
        Run {
            lift: stem_lift(own_weight.unwrap_or(self.node.style.weight)),
            font: run.font().clone(),
            size: run.font_size(),
            coords,
            skew,
            is_emboldened: synthesis.embolden(),
            has_pictures,
            span,
            line: 0,
            glyphs,
            ink: ink.map(|ink| ink.inflate(room, room)),
        }
    }

    fn line_panel(&self, line: &Line, reach: Reach) -> PanelRect {
        let [across, down] = self.inline;
        PanelRect {
            rect: Rect::new(
                line.x - across,
                line.baseline - reach.ascent - down,
                line.x + line.width + across,
                line.baseline + reach.descent + down,
            ),
            radius: self.node.panel.as_ref().map_or(0.0, |panel| panel.radius),
        }
    }

    fn marker_behind(
        &self,
        run: &Run,
        reach: Reach,
        from: f64,
        to: f64,
        line: &Line,
    ) -> Option<(usize, PanelRect)> {
        let index = run.span?;
        let marker = self.node.spans[index].marker?;
        let em = f64::from(run.size);
        let to = to.min(line.x + line.width);
        let [above, below] = marker.reach.map_or([reach.ascent, reach.descent], |reach| {
            reach.map(|share| share * em)
        });
        let rect = Rect::new(
            from - marker.overhang * em,
            line.baseline - above,
            to + marker.overhang * em,
            line.baseline + below,
        );
        let radius = marker.radius * em;
        (to > from).then_some((index, PanelRect { rect, radius }))
    }

    /// At a third of the ascent, as Chromium draws it.
    fn strike_through(
        &self,
        run: &Run,
        reach: Reach,
        from: f64,
        to: f64,
        line: &Line,
    ) -> Option<(usize, Rect)> {
        let index = run.span?;
        let thickness = self.node.spans[index].strike?;
        let to = to.min(line.x + line.width);
        let middle = line.baseline - reach.ascent / 3.0;
        let [top, bottom] = [middle - thickness / 2.0, middle + thickness / 2.0];
        (to > from).then(|| (index, Rect::new(from, top, to, bottom)))
    }

    fn add_block_panel(&self, laid: &mut Laid) {
        let around_all = |panel: &&Panel| !panel.around_lines;
        if let Some(panel) = self.node.panel.as_ref().filter(around_all) {
            let [width, height] = laid.size;
            laid.panels.push(PanelRect {
                rect: Rect::new(0.0, 0.0, width, height),
                radius: panel.radius,
            });
        }
    }
}

fn inked_width(line: &ParleyLine<SpanBrush>) -> f64 {
    let metrics = line.metrics();
    let lost: f64 = line.runs().map(|run| lost_in(&run)).sum();
    (f64::from(metrics.advance - metrics.hanging_advance) + lost).max(0.0)
}

/// How many times as wide the text was shaped as its letters are in the end: lines are broken by
/// the widths of shaping.
fn shaped_wider(layout: &mut Layout<SpanBrush>) -> f64 {
    layout.break_all_lines(None);
    let shaped: f64 = layout
        .lines()
        .map(|line| f64::from(line.metrics().advance))
        .sum();
    let lost: f64 = layout
        .lines()
        .flat_map(|line| line.runs().map(|run| lost_in(&run)).collect::<Vec<_>>())
        .sum();
    if shaped + lost > 0.0 {
        shaped / (shaped + lost)
    } else {
        1.0
    }
}

fn lost_in(run: &ParleyRun<SpanBrush>) -> f64 {
    let fractions = Fractions::of(run);
    let clusters = run.visual_clusters();
    clusters
        .flat_map(|cluster| cluster.glyphs())
        .map(|glyph| fractions.lost(glyph.id))
        .sum()
}

/// Whether the line ends where the text itself doesn't break.
fn is_wrapped(line: &ParleyLine<SpanBrush>) -> bool {
    matches!(
        line.break_reason(),
        BreakReason::Regular | BreakReason::Emergency
    )
}
