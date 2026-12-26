//! SVG files. They can't reach other files: every link but a `data:` URL or an id is refused.

use usvg::roxmltree::{Document, Node, ParsingOptions};
use usvg::{FontResolver, ImageHrefResolver, Options, Resolvers, Tree};

use crate::text::{DrawingFonts, Fonts};

/// A parsed SVG in its own pixels.
#[derive(Debug)]
pub struct Drawing {
    tree: Tree,
}

impl Drawing {
    /// With the same fonts as any other text.
    pub fn read(markup: &str, fonts: &Fonts) -> Result<Self, String> {
        Self::parse(markup, &DrawingFonts::new(fonts))
    }

    pub fn parse(markup: &str, fonts: &dyn FontResolver) -> Result<Self, String> {
        // Drawing programs write a document type. No file it names is ever loaded.
        let options = ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        };
        let document = Document::parse_with_options(markup, options).map_err(unreadable)?;
        refuse_links(&document)?;
        let resolvers = Resolvers {
            image_href: ImageHrefResolver {
                resolve_string: Box::new(|_, _, _| None),
                ..Default::default()
            },
            font: fonts,
        };
        let tree = Tree::from_xmltree(&document, &Options::default(), &resolvers);
        Ok(Self {
            tree: tree.map_err(unreadable)?,
        })
    }

    pub fn size(&self) -> [f64; 2] {
        let size = self.tree.size();
        [f64::from(size.width()), f64::from(size.height())]
    }

    pub fn tree(&self) -> &Tree {
        &self.tree
    }
}

fn unreadable(error: impl std::fmt::Display) -> String {
    format!("the SVG can't be read: {error}")
}

/// The parser ignores what it may not load. Whoever wrote the SVG should hear about it.
fn refuse_links(document: &Document) -> Result<(), String> {
    for node in document.descendants() {
        if node.pi().is_some_and(|pi| pi.target == "xml-stylesheet") {
            return Err("the SVG links a style sheet: put the styles in the file".into());
        }
        if is_anchor(&node) {
            continue;
        }
        let links = node
            .attributes()
            .filter(|attribute| matches!(attribute.name(), "href" | "src"));
        for link in links {
            let target = link.value().trim();
            if !is_inside(target) {
                return Err(format!(
                    "the SVG links {target:?}: only data: URLs and #ids work"
                ));
            }
        }
        refuse_style_links(&node)?;
    }
    Ok(())
}

/// Text to click on. It shows without what it links to.
fn is_anchor(node: &Node) -> bool {
    node.tag_name().name() == "a"
}

fn refuse_style_links(node: &Node) -> Result<(), String> {
    let sheet = node
        .text()
        .filter(|_| node.tag_name().name() == "style" || node.is_text());
    let values = node.attributes().map(|attribute| attribute.value());
    for style in values.chain(sheet) {
        let loads_file = style
            .split("url(")
            .skip(1)
            .any(|url| !is_inside(url.trim_start().trim_start_matches(['"', '\''])));
        if loads_file || style.contains("@import") {
            return Err("the SVG's styles load a file: only data: URLs and #ids work".into());
        }
    }
    Ok(())
}

fn is_inside(target: &str) -> bool {
    let scheme = target.get(..5).unwrap_or_default();
    target.is_empty() || target.starts_with('#') || scheme.eq_ignore_ascii_case("data:")
}

#[cfg(test)]
mod tests {
    use usvg::{FontData, FontKey, Group};

    use super::*;

    struct NoFonts;

    impl FontResolver for NoFonts {
        fn select_font(&self, _: &usvg::Font) -> Option<FontKey> {
            None
        }

        fn select_fallback(&self, _: char, _: &usvg::Font, _: &[FontKey]) -> Option<FontKey> {
            None
        }

        fn load(&self, _: FontKey) -> Option<FontData> {
            None
        }
    }

    fn parse(markup: &str) -> Result<Drawing, String> {
        Drawing::parse(markup, &NoFonts)
    }

    fn svg(body: &str) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10">{body}</svg>"#
        )
    }

    fn images(group: &Group) -> usize {
        let count = |node: &usvg::Node| match node {
            usvg::Node::Image(image) => match image.kind() {
                usvg::ImageKind::SVG(tree) => 1 + images(tree.root()),
                _ => 1,
            },
            usvg::Node::Group(group) => images(group),
            _ => 0,
        };
        group.children().iter().map(count).sum()
    }

    #[test]
    fn a_file_on_disk_is_never_read() {
        let folder = tempfile::tempdir().unwrap();
        let secret = folder.path().join("secret.svg");
        let picture = svg(r##"<rect width="10" height="10" fill="#f00"/>"##);
        std::fs::write(&secret, picture).unwrap();
        let path = secret.to_str().unwrap();

        let linked = svg(&format!(r#"<image width="10" height="10" href="{path}"/>"#));
        let by_default =
            Tree::from_str(&linked, &Options::default(), &Resolvers::default()).unwrap();
        assert_eq!(images(by_default.root()), 1, "usvg itself reads the file");

        let file_url = format!("file://{path}");
        let targets = [path, &file_url, "secret.svg", "../a.png", "data.png"];
        let remote = ["https://example.com/a.png", "//example.com/a.png"];
        for target in targets.into_iter().chain(remote) {
            for attribute in ["href", "xlink:href"] {
                let markup = svg(&format!(
                    r#"<image width="10" height="10" {attribute}="{target}"/>"#
                ));
                let refusal = parse(&markup).unwrap_err();
                assert!(refusal.contains("only data: URLs"), "{target}: {refusal}");
            }
        }
    }

    #[test]
    fn styles_and_other_documents_load_nothing() {
        for body in [
            r#"<style>@import url("https://example.com/a.css");</style>"#,
            r#"<style><![CDATA[rect { fill: url(/etc/hosts) }]]></style><rect width="1" height="1"/>"#,
            r#"<use href="other.svg#a"/>"#,
            r#"<rect width="1" height="1" style="fill:url(file:///etc/hosts)"/>"#,
            r#"<rect width="1" height="1" fill="url('other.svg#paint')"/>"#,
        ] {
            assert!(parse(&svg(body)).is_err(), "{body}");
        }
    }

    #[test]
    fn a_nested_document_loads_nothing_either() {
        let nested = svg("<image width='10' height='10' href=\"data:image/svg+xml,\
             %3Csvg xmlns='http://www.w3.org/2000/svg' width='4' height='4'%3E\
             %3Cimage width='4' height='4' href='/etc/hosts'/%3E%3C/svg%3E\"/>");
        assert_eq!(images(parse(&nested).unwrap().tree().root()), 1);
    }

    #[test]
    fn links_inside_the_file_and_a_document_type_work() {
        let body = r##"<defs><rect id="a" width="4" height="4"/></defs><use href="#a"/>
                       <a href="https://example.com"><rect width="1" height="1"/></a>"##;
        assert!(parse(&svg(body)).is_ok());
        let typed = format!(
            "<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \
             \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\">{}",
            svg("")
        );
        assert_eq!(parse(&typed).unwrap().size(), [10.0, 10.0]);
    }
}
