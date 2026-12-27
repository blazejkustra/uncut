//! What every page is made of: groups of named rows.

use gpui::{
    AnyElement, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use crate::parts::{Look as _, words};
use crate::theme;

pub struct Row {
    pub name: SharedString,
    /// What finds it besides its name.
    words: String,
    view: AnyElement,
}

impl Row {
    pub fn draw(self) -> AnyElement {
        self.view
    }

    /// Something of the row on a line of its own.
    pub fn under(mut self, more: AnyElement) -> Self {
        let line = std::mem::replace(&mut self.view, div().into_any_element());
        self.view = div()
            .flex()
            .flex_col()
            .child(line)
            .child(more)
            .into_any_element();
        self
    }
}

pub struct Group {
    title: Option<SharedString>,
    note: Option<SharedString>,
    pub rows: Vec<Row>,
}

impl Group {
    pub fn new(title: impl Into<SharedString>, rows: Vec<Row>) -> Self {
        Self {
            title: Some(title.into()),
            note: None,
            rows,
        }
    }

    pub fn untitled(rows: Vec<Row>) -> Self {
        Self {
            title: None,
            note: None,
            rows,
        }
    }

    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }

    /// Only the rows with every one of the words, counting the words of the title.
    pub fn matching(mut self, wanted: &[String]) -> Option<Self> {
        let title = self.title.clone().unwrap_or_default();
        self.rows.retain(|row| {
            let text = format!("{title} {} {}", row.name, row.words).to_lowercase();
            wanted.iter().all(|word| text.contains(word.as_str()))
        });
        (!self.rows.is_empty()).then_some(self)
    }

    pub fn draw(self) -> AnyElement {
        let place = self.title.clone().unwrap_or_default();
        let title = self.title.map(heading);
        let note = self.note.map(|note| {
            words(note.clone(), theme::SMALL, theme::TEXT_3)
                .id(note.clone())
                .role(Role::Note)
                .aria_label(note)
                .whitespace_normal()
                .pb(px(6.0))
        });
        div()
            .id(place)
            .flex()
            .flex_col()
            .children(title)
            .children(note)
            .children(self.rows.into_iter().map(Row::draw))
            .into_any_element()
    }
}

fn heading(title: impl Into<SharedString>) -> impl IntoElement {
    let title = title.into();
    words(title.clone(), theme::BODY, theme::TEXT)
        .id(title.clone())
        .role(Role::Heading)
        .aria_label(title)
        .font_weight(theme::SEMIBOLD)
        .pb(px(4.0))
}

/// A name with its control at the end of the line, and what it means under the name.
pub fn row(
    name: impl Into<SharedString>,
    about: impl Into<SharedString>,
    control: impl IntoElement,
) -> Row {
    let (name, about) = (name.into(), about.into());
    let text = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(words(name.clone(), theme::BODY, theme::TEXT).truncate())
        .children(
            (!about.is_empty())
                .then(|| words(about.clone(), theme::SMALL, theme::TEXT_3).whitespace_normal()),
        );
    let view = div()
        .flex()
        .items_center()
        .gap(px(16.0))
        .min_h(px(36.0))
        .py(px(5.0))
        .child(text)
        .child(control);
    Row {
        name,
        words: about.to_string(),
        view: view.into_any_element(),
    }
}

/// A row of its own look, found by its name and these words.
pub fn free(name: impl Into<SharedString>, words: impl Into<String>, view: AnyElement) -> Row {
    Row {
        name: name.into(),
        words: words.into(),
        view,
    }
}

/// A value that can only be read.
pub fn fact(name: impl Into<SharedString>, value: impl Into<SharedString>) -> Row {
    let (name, value) = (name.into(), value.into());
    let shown = words(value.clone(), theme::BODY, theme::TEXT_2)
        .figures()
        .id(name.clone())
        .role(Role::Label)
        .aria_label(format!("{name}, {value}"));
    row(name, "", shown)
}

/// A question or a problem in the middle of a page, with its answers.
pub fn strip(
    id: &'static str,
    text: impl Into<SharedString>,
    answers: Vec<AnyElement>,
) -> AnyElement {
    let text = text.into();
    div()
        .id(id)
        .role(Role::Alert)
        .aria_label(text.clone())
        .flex()
        .items_center()
        .gap(px(8.0))
        .my(px(4.0))
        .pl(px(12.0))
        .pr(px(6.0))
        .py(px(6.0))
        .rounded(theme::RADIUS_ROW)
        .bg(theme::RAISED)
        .child(
            words(text, theme::SMALL, theme::TEXT)
                .whitespace_normal()
                .flex_1()
                .min_w_0(),
        )
        .children(answers)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_keeps_the_rows_with_all_of_its_words() {
        let group = || {
            Group::untitled(vec![
                fact("Autosave", "On"),
                row("Snapping", "To the playhead and edges", div()),
            ])
        };
        let find = |text: &str| {
            let wanted: Vec<String> = text.split(' ').map(str::to_string).collect();
            let found = group().matching(&wanted)?;
            Some(found.rows[0].name.to_string())
        };
        assert_eq!(find("playhead snap").as_deref(), Some("Snapping"));
        assert_eq!(find("auto").as_deref(), Some("Autosave"));
        assert_eq!(find("auto snap"), None);
    }
}
