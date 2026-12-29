//! Pictures of SVG files, which ffmpeg can't read.

use std::path::Path;
use std::sync::Arc;

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{ImageHrefResolver, Options, Resolvers, Tree};
use uncut_ui::host::Pixels;

/// The room a drawing gets, twice the size of the largest tile.
const ROOM: (f32, f32) = (480.0, 270.0);

pub fn is_svg(file: &Path) -> bool {
    let extension = file.extension();
    extension.is_some_and(|it| it.eq_ignore_ascii_case("svg"))
}

pub fn draw(file: &Path) -> Option<Pixels> {
    draw_text(&std::fs::read_to_string(file).ok()?)
}

fn draw_text(source: &str) -> Option<Pixels> {
    let resolvers = Resolvers {
        image_href: ImageHrefResolver {
            resolve_data: ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _, _| None),
        },
        ..Resolvers::default()
    };
    let tree = Tree::from_str(source, &Options::default(), &resolvers).ok()?;
    let size = tree.size();
    let scale = (ROOM.0 / size.width()).min(ROOM.1 / size.height());
    let side = |length: f32| ((length * scale).round() as u32).max(1);
    let mut picture = Pixmap::new(side(size.width()), side(size.height()))?;
    resvg::render(
        &tree,
        Transform::from_scale(scale, scale),
        &mut picture.as_mut(),
    );
    let bytes = picture.pixels().iter().flat_map(|pixel| {
        let pixel = pixel.demultiply();
        [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]
    });
    Some(Pixels {
        width: picture.width(),
        height: picture.height(),
        bytes: Arc::new(bytes.collect()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_logo_fills_the_room_and_keeps_its_ground_clear() {
        let logo = r#"<svg xmlns="http://www.w3.org/2000/svg" width="128" height="25">
            <rect x="0" y="0" width="64" height="25" fill="white" fill-opacity="0.5"/></svg>"#;
        let drawn = draw_text(logo).unwrap();
        assert_eq!((drawn.width, drawn.height), (480, 94));
        let pixel = |x: u32| {
            let at = ((drawn.height / 2 * drawn.width + x) * 4) as usize;
            drawn.bytes[at..at + 4].to_vec()
        };
        assert_eq!(pixel(10), [255, 255, 255, 128]);
        assert_eq!(pixel(400)[3], 0);
    }

    #[test]
    fn a_broken_file_has_no_picture() {
        assert!(draw_text("<svg").is_none());
    }

    #[test]
    fn other_files_stay_unread() {
        let folder = tempfile::tempdir().unwrap();
        let inner = folder.path().join("inner.svg");
        let red = r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9">
            <rect width="9" height="9" fill="red"/></svg>"#;
        std::fs::write(&inner, red).unwrap();
        let outer = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9">
                <image href="{}" width="9" height="9"/></svg>"#,
            inner.display()
        );
        let drawn = draw_text(&outer).unwrap();
        assert!(drawn.bytes.iter().all(|byte| *byte == 0));
    }
}
