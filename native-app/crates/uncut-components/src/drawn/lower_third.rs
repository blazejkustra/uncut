use uncut_scene::{Color, Flex, Node, Place, Shadow};

use crate::parts::{
    Css, DARK, Draw, MIDDLE, Posed, WHITE, back_out, clipped, column, ease_out, ellipse, evenly,
    in_the_middle_of, ink_on, on_a_sheet, row, shadow, sheet,
};
use crate::words::{Words, fit_size};

const STYLES: [&str; 6] = ["bar", "pill", "underline", "card", "split", "minimal"];
const NAME_ADVANCE: f64 = 0.55;
const TITLE_ADVANCE: f64 = 0.52;
const GLASS: Css = Css("#0A0A0BCC");

pub fn draw(draw: &Draw) -> Node {
    let slide = draw.props.number("slide", 0.5).max(0.0);
    let arrived = |late: f64| match slide {
        0.0 => 1.0,
        slide => ease_out(draw.share(slide * late, slide)),
    };
    let look = Look {
        draw,
        k: draw.against(900.0, 200.0),
        slide,
        share: arrived(0.0),
        title_share: arrived(0.35),
        name: draw.props.text("name"),
        title: draw.props.text("title"),
        accent: draw.color("accent", draw.accent()),
        ink: draw.fg().color(),
    };
    let nodes = match draw.props.one_of("style", &STYLES) {
        "pill" => look.pill(),
        "underline" => look.underline(),
        "card" => look.card(),
        "split" => look.split(),
        "minimal" => look.minimal(),
        _ => look.bar(),
    };
    draw.whole(nodes)
}

struct Look<'a> {
    draw: &'a Draw<'a>,
    k: f64,
    /// Seconds.
    slide: f64,
    share: f64,
    title_share: f64,
    name: &'a str,
    title: &'a str,
    accent: Css<'a>,
    ink: Color,
}

impl Look<'_> {
    fn name_size(&self, size: f64, width: f64) -> f64 {
        fit_size(self.name, size * self.k, width, NAME_ADVANCE)
    }

    fn name_line(&self, size: f64, width: f64, ink: Color, shadow: Option<Shadow>) -> Option<Node> {
        let words = Words::new(self.name, self.name_size(size, width), 700.0, ink);
        let words = words.line_height(1.05).spaced(-0.01).shaded(shadow);
        (!self.name.is_empty()).then(|| words.node())
    }

    fn title_line(
        &self,
        size: f64,
        width: f64,
        ink: Color,
        shadow: Option<Shadow>,
    ) -> Option<Node> {
        let size = fit_size(self.title, size * self.k, width, TITLE_ADVANCE);
        let words = Words::new(self.title, size, 500.0, ink);
        let words = words.line_height(1.2).shaded(shadow).node();
        let words = words
            .faded(0.78 * self.title_share)
            .shifted((1.0 - self.title_share) * -24.0 * self.k, 0.0);
        (!self.title.is_empty()).then_some(words)
    }

    /// The two lines, sliding in together.
    fn lines(&self, left: f64, right: f64, lines: [Option<Node>; 2]) -> Node {
        let lines = Flex {
            justify: Place::Center,
            ..column(8.0 * self.k, lines.into_iter().flatten().collect())
        };
        Node::flex(lines)
            .at(left, 0.0, self.draw.w - left - right, self.draw.h)
            .shifted((1.0 - self.share) * -40.0 * self.k, 0.0)
            .faded(self.share)
    }

    fn bar(&self) -> Vec<Node> {
        let Self { draw, k, .. } = *self;
        let bar = 14.0 * k;
        let width = draw.w - bar - 72.0 * k;
        let ground = draw.color("background", GLASS).color();
        let shown = [0.0, 0.0, draw.w * self.share, draw.h];
        let grown = [1.0, (self.share * 1.6).min(1.0)];
        vec![
            clipped(shown, 0.0, vec![sheet(draw.area(), 10.0 * k, ground)]),
            sheet([0.0, 0.0, bar, draw.h], 4.0 * k, self.accent.color()).posed_there(
                [0.5, 1.0],
                grown,
                0.0,
            ),
            self.lines(
                bar + 36.0 * k,
                36.0 * k,
                [
                    self.name_line(64.0, width, self.ink, None),
                    self.title_line(34.0, width, self.ink, None),
                ],
            ),
        ]
    }

    fn pill(&self) -> Vec<Node> {
        let Self { draw, k, .. } = *self;
        let (w, h) = (draw.w, draw.h);
        let dot = h * 0.7;
        let left = (h - dot) / 2.0 + dot + 26.0 * k;
        let width = w - left - h * 0.4;
        let ground = draw.color("background", GLASS).color();
        let shown = w - (1.0 - self.share) * (w - h);
        vec![
            sheet([0.0, 0.0, shown, h], h / 2.0, ground),
            self.initial(dot),
            self.lines(
                left,
                h * 0.4,
                [
                    self.name_line(56.0, width, self.ink, None),
                    self.title_line(30.0, width, self.ink, None),
                ],
            ),
        ]
    }

    /// The first letter of the name on a dot.
    fn initial(&self, size: f64) -> Node {
        let start = (self.draw.h - size) / 2.0;
        let area = [start, start, size, size];
        let letter = self.name.trim().chars().next();
        let letter: String = letter.into_iter().flat_map(char::to_uppercase).collect();
        let ink = ink_on(self.accent).color();
        let letter = Words::new(letter, size * 0.44, 800.0, ink).node();
        let whole = [0.0, 0.0, size, size];
        let pop = self.draw.local / (self.slide * self.draw.fps * 0.8).max(1.0);
        Node::group(vec![
            ellipse(whole, self.accent.color()),
            in_the_middle_of(whole, vec![letter]),
        ])
        .at(area[0], area[1], size, size)
        .posed_there(MIDDLE, evenly(back_out(pop).max(0.0)), 0.0)
    }

    fn underline(&self) -> Vec<Node> {
        let Self { draw, k, share, .. } = *self;
        let width = draw.w - 8.0 * k;
        let dark = Some(shadow(2.0, 12.0, 0.45));
        let name = self
            .name_line(64.0, width, self.ink, dark)
            .map(|name| name.faded(share).shifted(0.0, (1.0 - share) * 16.0 * k));
        let under = if self.name.is_empty() {
            200.0 * k
        } else {
            self.name_size(64.0, width) * self.name.chars().count() as f64 * NAME_ADVANCE
        };
        let long = (draw.w * share).min(width.min(under + 20.0 * k));
        let line = [0.0, 2.0 * k, long, 8.0 * k];
        let line = Node::group(vec![sheet(line, 4.0 * k, self.accent.color())]);
        let line = line.sized(long, 14.0 * k);
        let title = self.title_line(32.0, width, self.ink, dark);
        let lines = [name, Some(line), title].into_iter().flatten().collect();
        let lines = Flex {
            justify: Place::Center,
            ..column(6.0 * k, lines)
        };
        vec![Node::flex(lines).at(0.0, 0.0, draw.w, draw.h)]
    }

    fn card(&self) -> Vec<Node> {
        let Self { draw, k, share, .. } = *self;
        let ground = draw.color("background", WHITE).color();
        let (ink, width) = (DARK.color(), draw.w - 72.0 * k);
        let tab = Node::group(vec![sheet(
            [0.0, -8.0 * k, 90.0 * k, 16.0 * k],
            4.0 * k,
            self.accent.color(),
        )]);
        vec![
            sheet(draw.area(), 18.0 * k, ground)
                .shaded(shadow(10.0 * k, 30.0 * k, 0.25))
                .faded(share)
                .shifted(0.0, (1.0 - share) * 20.0 * k),
            clipped([36.0 * k, 0.0, 90.0 * k, 8.0 * k], 0.0, vec![tab]).posed_there(
                [0.0, 0.5],
                [share, 1.0],
                0.0,
            ),
            self.lines(
                36.0 * k,
                36.0 * k,
                [
                    self.name_line(58.0, width, ink, None),
                    self.title_line(30.0, width, ink, None),
                ],
            ),
        ]
    }

    fn split(&self) -> Vec<Node> {
        let Self { draw, k, .. } = *self;
        let name_height = draw.h * if self.title.is_empty() { 1.0 } else { 0.58 };
        let title_height = draw.h - name_height;
        let room = draw.w - 60.0 * k;
        let name_size = fit_size(self.name, name_height * 0.5, room, NAME_ADVANCE);
        let title_size = fit_size(self.title, title_height * 0.56, room, TITLE_ADVANCE);
        let name = Words::new(self.name, name_size, 800.0, ink_on(self.accent).color());
        let title = Words::new(self.title, title_size, 600.0, self.ink);
        let ground = draw.color("background", DARK).color();
        let mut parts = vec![self.strip(name, name_height, self.accent.color(), self.share)];
        if !self.title.is_empty() {
            let strip = self.strip(title, title_height, ground, self.title_share);
            parts.push(strip.moved(0.0, name_height));
        }
        parts
    }

    /// As wide as its words, uncovered from the left.
    fn strip(&self, words: Words, height: f64, ground: Color, share: f64) -> Node {
        let side = 30.0 * self.k;
        let strip = Flex {
            padding: [0.0, side, 0.0, side],
            cut: 1.0 - share,
            ..row(0.0, vec![words.node()])
        };
        Node {
            h: Some(height),
            ..on_a_sheet(strip, 0.0, ground)
        }
    }

    fn minimal(&self) -> Vec<Node> {
        let dark = Some(shadow(2.0, 12.0, 0.5));
        let lines = [
            self.name_line(64.0, self.draw.w, self.ink, dark),
            self.title_line(34.0, self.draw.w, self.ink, dark),
        ];
        vec![self.lines(0.0, 0.0, lines)]
    }
}
