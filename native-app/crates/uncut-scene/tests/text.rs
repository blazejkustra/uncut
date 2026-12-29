//! Lines of text against Chromium's, and what becomes of letters in a draw list.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use uncut_scene::kurbo::Vec2;
use uncut_scene::{
    Color, Command, DrawList, Fill, FontName, Fonts, Laid, Letters, Node, NodeContent, Panel,
    PictureSource, Resolver, Run, Shadow, Stroke, TextAlign, TextNode, TextPart, TextSpan,
    TextStyle, TextWidth, family_in,
};

const CANVAS: (u32, u32) = (1920, 1080);
const WHITE: Color = Color([1.0; 4]);

fn style(family: &str, size: f64, weight: f64, width: TextWidth) -> TextStyle {
    TextStyle {
        fonts: Arc::new([FontName::named(family), FontName::AnySans]),
        size,
        weight,
        italic: false,
        line_height: 1.2,
        letter_spacing: 0.0,
        tabular: false,
        align: TextAlign::Left,
        width,
        max_lines: None,
    }
}

fn text(content: &str, style: TextStyle) -> TextNode {
    TextNode {
        text: content.into(),
        style,
        spans: Arc::new([]),
        fill: Fill::Solid(WHITE),
        stroke: None,
        shadow: None,
        panel: None,
        parts: Vec::new(),
    }
}

fn plain(content: &str) -> TextNode {
    text(
        content,
        style("DM Sans", 48.0, 400.0, TextWidth::UpTo(900.0)),
    )
}

fn resolver() -> Resolver {
    Resolver::new(Fonts::load(&[]))
}

fn drawn(resolver: &mut Resolver, text: TextNode) -> Arc<DrawList> {
    let node = Node::new(NodeContent::Text(Box::new(text)));
    resolver
        .resolve(&[node], CANVAS)
        .expect("a text can be drawn")
}

fn letters(commands: &[Command]) -> Vec<&Letters> {
    let mut found = Vec::new();
    for command in commands {
        match command {
            Command::Letters { letters, .. } => found.push(letters),
            Command::Layer(layer) => found.extend(self::letters(&layer.commands)),
            _ => {}
        }
    }
    found
}

fn laid(list: &DrawList) -> &Arc<Laid> {
    &letters(&list.commands)[0].laid
}

struct Case<'a> {
    content: &'a str,
    style: TextStyle,
    lines: &'a str,
    widths: Vec<f64>,
}

/// What Chromium made of 40 texts on a Mac.
fn cases() -> Vec<Case<'static>> {
    let number = |text: &str| text.parse::<f64>().expect("a number");
    let cases = include_str!("data/line-breaks.tsv").lines().map(|case| {
        let fields: Vec<&str> = case.split('\t').collect();
        let [family, size, weight, width, content, lines, widths] = fields[..] else {
            panic!("{case}");
        };
        let width = TextWidth::Fixed(number(width));
        Case {
            content,
            style: style(family, number(size), number(weight), width),
            lines,
            widths: widths.split('|').map(number).collect(),
        }
    });
    cases.collect()
}

/// Arabic, Japanese and emoji come from the system's fonts, and a Mac has others than a server.
fn needs_a_font_of_the_system(content: &str) -> bool {
    content.contains(|c| {
        ('\u{600}'..'\u{700}').contains(&c)
            || ('\u{2600}'..'\u{a000}').contains(&c)
            || c >= '\u{1f000}'
    })
}

fn difference(case: &Case, laid: &Laid) -> Option<String> {
    let own: Vec<&str> = laid
        .lines
        .iter()
        .map(|line| case.content[line.text.clone()].trim_end())
        .collect();
    let (own, lines) = (own.join("|"), case.lines);
    if own != lines {
        return Some(format!("{own} for {lines}"));
    }
    let is_japanese = lines.contains(|c| ('\u{3000}'..'\u{a000}').contains(&c));
    let most = if is_japanese { 3.0 } else { 1.0 };
    let widths = laid.lines.iter().zip(&case.widths);
    let differences = widths.map(|(line, expected)| (line.width - expected).abs());
    let largest = differences.fold(0.0, f64::max);
    (largest > most).then(|| format!("{largest} pixels in {lines}"))
}

#[test]
fn lines_break_where_chromium_breaks_them() {
    let mut resolver = resolver();
    let cases = cases();
    assert_eq!(cases.len(), 40);
    let is_mac = cfg!(target_os = "macos");
    let comparable = cases
        .iter()
        .filter(|case| is_mac || !needs_a_font_of_the_system(case.content));
    let wrong: Vec<_> = comparable
        .filter_map(|case| {
            let laid = resolver.lay_out(&text(case.content, case.style.clone()));
            difference(case, &laid)
        })
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Glyph 0 is the box of a font without the letter.
#[test]
fn every_letter_finds_a_font() {
    let mut resolver = resolver();
    for case in cases() {
        let laid = resolver.lay_out(&text(case.content, case.style));
        let glyphs = laid.runs.iter().flat_map(|run| &run.glyphs);
        let missing = glyphs.filter(|glyph| glyph.id == 0).count();
        assert_eq!(missing, 0, "in {}", case.content);
    }
}

/// In Polish, Czech, German, French, Spanish and Turkish.
#[test]
fn letters_of_six_languages_are_of_the_font_itself() {
    let small = "ąćęłńóśźż áčďéěíňóřšťúůýž äöüß àâæçéèêëîïôœùûüÿ áéíñóúü¿¡ çğıöşü";
    let capitals = "ĄĆĘŁŃÓŚŹŻ ÁČĎÉĚÍŇÓŘŠŤÚŮÝŽ ÄÖÜ ÀÂÆÇÉÈÊËÎÏÔŒÙÛÜŸ ÁÉÍÑÓÚÜ ÇĞİÖŞÜ";
    let mut resolver = resolver();
    for family in ["Inter", "DM Sans", "DM Mono", "JetBrains Mono"] {
        for weight in [400.0, 700.0] {
            let style = style(family, 48.0, weight, TextWidth::Unbroken);
            let latin = resolver.lay_out(&text("a", style.clone()));
            let of_font = |run: &Run| run.font.data.as_ref() == latin.runs[0].font.data.as_ref();
            for content in [small, capitals] {
                let laid = resolver.lay_out(&text(content, style.clone()));
                assert!(laid.runs.iter().all(of_font), "{family} {content}");
            }
        }
    }
}

#[test]
fn letters_that_a_font_lacks_are_told_with_the_one_that_stands_in() {
    let fonts = Fonts::load(&[]);
    let named: Arc<[FontName]> = [FontName::named("DM Sans"), FontName::AnySans].into();
    let missing = fonts.stand_ins(&named, "Zażółć, Добрый 🔥");
    let [cyrillic] = missing.as_slice() else {
        panic!("{missing:?}");
    };
    assert_eq!(cyrillic.lacking, "DM Sans");
    assert_eq!(cyrillic.family.as_deref(), Some("Liberation Sans"));
    assert_eq!(cyrillic.letters, ["Д", "о", "б", "р", "ы", "й"]);
    let nowhere = fonts.stand_ins(&named, "\u{e123}");
    assert_eq!(nowhere[0].family, None);
}

#[test]
fn letters_are_as_wide_as_in_a_browser() {
    let size = 33.0871;
    for (letters, thousandths) in [("f", 342.574), ("fy", 930.225), ("me", 1491.740)] {
        let style = style("DM Sans", size, 700.0, TextWidth::Unbroken);
        let laid = resolver().lay_out(&text(&letters.repeat(200), style));
        let width = laid.size[0] / 200.0 / size * 1000.0;
        assert!((width - thousandths).abs() < 0.35, "{letters}: {width}");
    }
}

#[test]
fn a_text_fits_into_the_width_it_was_measured_with() {
    let mut resolver = resolver();
    for content in [
        "1:04:18",
        "Saturday run",
        "me",
        "Get it done, one shot at a time.",
    ] {
        for size in [13.0, 21.5, 33.087, 96.0] {
            let set = |width| text(content, style("DM Sans", size, 700.0, width));
            let measured = resolver.lay_out(&set(TextWidth::Unbroken)).size;
            for width in [TextWidth::Fixed(measured[0]), TextWidth::UpTo(measured[0])] {
                assert_eq!(
                    resolver.lay_out(&set(width)).size,
                    measured,
                    "{content} {size}"
                );
            }
        }
    }
}

/// The numbers are a Mac's. A server gives the same ones.
#[test]
fn bundled_fonts_are_as_wide_on_every_system() {
    let content = "Zażółć gęślą jaźń, 42% off → Straße";
    let mut resolver = resolver();
    let widths = [
        "Inter",
        "JetBrains Mono",
        "DM Sans",
        "DM Mono",
        "sans-serif",
    ]
    .map(|family| {
        let style = style(family, 48.0, 700.0, TextWidth::UpTo(4000.0));
        resolver.lay_out(&text(content, style)).lines[0].width
    });
    let expected = [790.947, 1008.0, 747.189, 1027.2, 813.563];
    for (width, expected) in widths.iter().zip(expected) {
        assert!((width - expected).abs() < 0.01, "{widths:?}");
    }
}

#[test]
fn a_letter_that_is_a_picture_never_goes_with_the_outlines() {
    let mut resolver = resolver();
    let list = drawn(&mut resolver, plain("Go 🚀 now 👩‍💻!"));
    for letters in letters(&list.commands) {
        assert!(!letters.laid.runs[letters.run].has_pictures);
    }
    let pictures = list.commands.iter().filter_map(|command| match command {
        Command::Picture {
            source: PictureSource::Bitmap(bitmap),
            ..
        } => Some(bitmap),
        _ => None,
    });
    let pictures: Vec<_> = pictures.collect();
    assert_eq!(pictures.len(), 2, "two emoji, one of three signs");
    for bitmap in pictures {
        let colours = bitmap.rgba.as_chunks::<4>().0;
        assert!(
            colours
                .iter()
                .any(|[r, g, b, a]| *a == 255 && (r != g || g != b))
        );
    }
}

#[test]
fn alignment_moves_lines_inside_the_box() {
    let mut resolver = resolver();
    let mut starts = |align| {
        let style = TextStyle {
            align,
            ..style("DM Sans", 48.0, 400.0, TextWidth::Fixed(800.0))
        };
        let list = drawn(&mut resolver, text("short", style));
        assert_eq!(laid(&list).size[0], 800.0);
        let line = &laid(&list).lines[0];
        (line.x, line.width)
    };
    let (left, width) = starts(TextAlign::Left);
    assert_eq!(left, 0.0);
    assert!((starts(TextAlign::Center).0 - (800.0 - width) / 2.0).abs() < 0.5);
    assert!((starts(TextAlign::Right).0 - (800.0 - width)).abs() < 0.5);
}

#[test]
fn a_text_without_a_width_is_as_wide_as_its_longest_line() {
    let mut resolver = resolver();
    let list = drawn(&mut resolver, plain("one\nmuch longer"));
    let laid = laid(&list);
    let widest = laid.lines.iter().map(|line| line.width).fold(0.0, f64::max);
    assert!((laid.size[0] - widest).abs() < 0.1);
    assert_eq!(laid.lines.len(), 2);
}

#[test]
fn letter_spacing_counts_in_em() {
    let mut resolver = resolver();
    let mut width = |letter_spacing| {
        let style = TextStyle {
            letter_spacing,
            ..plain("").style
        };
        laid(&drawn(&mut resolver, text("spaced", style))).lines[0].width
    };
    let difference = width(0.1) - width(0.0);
    assert!((difference - 6.0 * 4.8).abs() < 0.5, "{difference}");
}

#[test]
fn a_panel_reserves_its_padding_and_lies_below_the_letters() {
    let mut resolver = resolver();
    let bare = laid(&drawn(&mut resolver, plain("label"))).size;
    let panel = Panel {
        fill: Fill::Solid(Color([0.0, 0.0, 0.0, 1.0])),
        padding: [20.0, 10.0],
        radius: 8.0,
        around_lines: false,
    };
    let node = TextNode {
        panel: Some(panel),
        ..plain("label")
    };
    let list = drawn(&mut resolver, node);
    let size = laid(&list).size;
    assert!((size[0] - bare[0] - 40.0).abs() < 0.1 && (size[1] - bare[1] - 20.0).abs() < 0.1);
    assert!(matches!(list.commands[0], Command::Fill { .. }));
    assert!(matches!(
        list.commands.last(),
        Some(Command::Letters { .. })
    ));
}

/// As Chromium breaks a span with `box-decoration-break: clone`.
#[test]
fn only_the_last_of_the_panels_around_lines_needs_room_at_its_end() {
    let mut resolver = resolver();
    let mut lines = |padding: f64, width: f64| {
        let panel = Panel {
            fill: Fill::Solid(Color([0.0, 0.0, 0.0, 1.0])),
            padding: [padding, 10.0],
            radius: 8.0,
            around_lines: true,
        };
        let style = style("DM Sans", 48.0, 400.0, TextWidth::Fixed(width));
        let node = TextNode {
            panel: Some(panel),
            ..text("one two\nthree four", style)
        };
        drawn(&mut resolver, node)
    };
    let wide = lines(20.0, 900.0);
    let last = laid(&wide).lines[1].width;
    assert_eq!(laid(&lines(20.0, last + 41.0)).lines.len(), 2);
    assert_eq!(laid(&lines(20.0, last + 39.0)).lines.len(), 3);
    let first = laid(&wide).lines[0].width;
    let narrow = lines(20.0, first + 21.0);
    assert_eq!(
        &laid(&narrow).text[laid(&narrow).lines[0].text.clone()],
        "one two\n"
    );
}

#[test]
fn a_shadow_and_a_stroke_lie_below_the_letters() {
    let mut resolver = resolver();
    let node = TextNode {
        stroke: Some(Stroke::new(4.0, Fill::Solid(Color([0.0, 0.0, 0.0, 1.0])))),
        shadow: Some(Shadow {
            x: 0.0,
            y: 2.0,
            blur: 18.0,
            color: Color([0.0, 0.0, 0.0, 0.45]),
        }),
        ..plain("deep")
    };
    let list = drawn(&mut resolver, node);
    let [
        Command::Layer(shadow),
        Command::Letters {
            stroke: Some(4.0), ..
        },
        Command::Letters { stroke: None, .. },
    ] = &list.commands[..]
    else {
        panic!("{:?}", list.commands);
    };
    assert!((shadow.blur - 9.0).abs() < 1e-9 && (shadow.opacity - 0.45).abs() < 1e-6);
    let cast = &shadow.commands[..];
    assert!(matches!(cast, [Command::Letters { stroke: None, .. }]));
}

#[test]
fn words_on_their_way_leave_the_lines_as_they_are() {
    let mut resolver = resolver();
    let content = "one two three";
    let there = drawn(&mut resolver, plain(content));
    let part = TextPart {
        opacity: 0.5,
        scale: 0.8,
        shift: [0.0, 6.0],
        ..TextPart::still(4..7)
    };
    let node = TextNode {
        parts: vec![part],
        ..plain(content)
    };
    let arriving = drawn(&mut resolver, node);
    assert!(Arc::ptr_eq(laid(&there), laid(&arriving)));
    assert_ne!(there.digest, arriving.digest);
    let layers = arriving.commands.iter();
    assert_eq!(
        layers
            .filter(|command| matches!(command, Command::Layer(_)))
            .count(),
        1
    );
}

/// Where the word that grows lies when its text is moved to `x`, `y`.
fn place_of_a_growing_word(x: f64, y: f64, is_on_pixels: bool) -> Vec2 {
    let part = TextPart {
        scale: 1.3,
        ..TextPart::still(4..7)
    };
    let growing = TextNode {
        parts: vec![part],
        ..plain("one two three")
    };
    let node = Node {
        x,
        y,
        is_on_pixels,
        ..Node::new(NodeContent::Text(Box::new(growing)))
    };
    let list = resolver()
        .resolve(&[node], CANVAS)
        .expect("a text can be drawn");
    let mut places = list.commands.iter().filter_map(|command| match command {
        Command::Letters { place, .. } if place.as_coeffs()[0] != 1.0 => Some(place.translation()),
        _ => None,
    });
    places.next_back().expect("a word grows")
}

#[test]
fn a_word_of_a_script_moves_by_parts_of_a_pixel_and_one_of_a_text_item_by_whole_ones() {
    let moved = |is_on_pixels: bool| {
        place_of_a_growing_word(10.3, 20.2, is_on_pixels)
            - place_of_a_growing_word(10.0, 20.0, is_on_pixels)
    };
    assert!((moved(false) - Vec2::new(0.3, 0.2)).hypot() < 1e-6);
    let by_whole = moved(true);
    assert!((by_whole - by_whole.round()).hypot() < 1e-6);
}

#[test]
fn a_span_changes_only_its_own_letters() {
    let mut resolver = resolver();
    let red = Color([1.0, 0.0, 0.0, 1.0]);
    let span = TextSpan {
        range: 4..7,
        color: Some(red),
        weight: Some(800.0),
        italic: None,
        fonts: None,
        scale: 1.0,
        marker: None,
        strike: None,
    };
    let node = TextNode {
        spans: Arc::new([span]),
        ..plain("one two three")
    };
    let list = drawn(&mut resolver, node);
    let colours: Vec<_> = list
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::Letters { paint, .. } => Some(paint.fill.clone()),
            _ => None,
        })
        .collect();
    let white = Fill::Solid(WHITE);
    assert_eq!(colours, [white.clone(), Fill::Solid(red), white]);
}

#[test]
fn the_font_of_a_brand_wins_over_a_bundled_one() {
    let mono = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/DMMono-Regular.ttf");
    let folder = tempfile::tempdir().expect("a folder");
    let brand: PathBuf = folder.path().join("Brand.ttf");
    std::fs::copy(mono, &brand).expect("a font");
    let (own, plain) = (Fonts::load(&[brand]), Fonts::load(&[]));
    assert_ne!(own.digest(), plain.digest());
    assert!(plain.has("DM Sans") && plain.has("Inter") && plain.has("JetBrains Mono"));
    assert!(!plain.has("Surely Not Installed"));
}

#[test]
fn a_web_font_draws_by_its_own_name_or_that_of_its_file() {
    let files = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fonts");
    let folder = tempfile::tempdir().expect("a folder");
    let stripped = folder.path().join("Acme_Sans-Medium.woff2");
    std::fs::copy(files.join("nameless.woff2"), &stripped).expect("a font");
    let width = |brand: &[PathBuf], family| {
        let mut resolver = Resolver::new(Fonts::load(brand));
        let style = style(family, 48.0, 500.0, TextWidth::UpTo(900.0));
        laid(&drawn(&mut resolver, text("Wide iii", style))).lines[0].width
    };
    let wanted = width(&[], "DM Mono");
    assert_ne!(width(&[], "Uncut Test Mono"), wanted);
    assert_eq!(width(&[files.join("mono.woff")], "Uncut Test Mono"), wanted);
    assert_eq!(
        width(&[files.join("mono.woff2")], "Uncut Test Mono"),
        wanted
    );
    assert_eq!(width(&[stripped], "Acme Sans"), wanted);
}

#[test]
fn a_font_file_that_cant_be_unpacked_says_why() {
    let folder = tempfile::tempdir().expect("a folder");
    let problem = |font: &[u8]| {
        let file = folder.path().join("font.woff2");
        std::fs::write(&file, font).expect("a file");
        family_in(&file, "font.woff2")
            .expect_err("a problem")
            .to_string()
    };
    let font = include_bytes!("fonts/mono.woff2");
    assert_eq!(problem(&font[..3000]), "the font file is damaged");
    assert_eq!(problem(b"not a font"), "the font file is damaged");
    let mut huge = font.to_vec();
    huge[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(problem(&huge), "the font is over 64 MB when it is unpacked");
}

#[test]
fn a_text_with_too_many_lines_ends_in_an_ellipsis() {
    let mut resolver = resolver();
    let content = "one two three four five six seven eight nine ten";
    let mut lines = |max_lines| {
        let style = TextStyle {
            max_lines,
            ..style("DM Sans", 48.0, 400.0, TextWidth::Fixed(300.0))
        };
        Arc::clone(laid(&drawn(&mut resolver, text(content, style))))
    };
    assert!(lines(None).lines.len() > 3);
    let short = lines(Some(2));
    assert_eq!(short.lines.len(), 2);
    let end = short.lines[1].text.end;
    assert!(
        end < content.len() && short.lines[1].width <= 300.0,
        "{end}"
    );
}

#[test]
fn capitals_are_taller_than_small_letters() {
    let heights = resolver().letter_heights(&plain("Ax"));
    assert!((heights.capital - 0.7 * 48.0).abs() < 1.0, "{heights:?}");
    assert!((heights.small - 0.5 * 48.0).abs() < 2.0, "{heights:?}");
}
