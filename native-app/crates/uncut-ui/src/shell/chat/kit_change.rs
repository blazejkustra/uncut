//! What a change of a brand kit would do, before and after side by side.

use gpui::{
    AnyElement, InteractiveElement as _, IntoElement as _, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::dock::LIST;
use crate::agent::BrandChange;
use crate::parts::{parse_hex, words};
use crate::theme;

pub fn kit_change(kit: &str, changes: &[BrandChange]) -> AnyElement {
    let fields = changes.iter().map(field);
    let fields: Vec<_> = fields.collect();
    div()
        .id("brand-changes")
        .role(Role::List)
        .aria_label(format!("Changes of {kit}"))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .max_h(px(LIST))
        .overflow_y_scroll()
        .children(fields)
        .into_any_element()
}

fn field(change: &BrandChange) -> AnyElement {
    let field = &change.field;
    div()
        .flex()
        .gap(px(12.0))
        .child(side(format!("{field} now"), &change.before))
        .child(side(format!("{field} after"), &change.after))
        .into_any_element()
}

fn side(title: String, values: &[String]) -> AnyElement {
    let nothing = ["None".to_owned()];
    let values = match values {
        [] => &nothing[..],
        values => values,
    };
    let id = SharedString::from(title.clone());
    div()
        .id(id)
        .role(Role::ListItem)
        .aria_label(format!("{title}: {}", values.join(", ")))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .flex_1()
        .min_w_0()
        .child(words(title, theme::SMALL, theme::TEXT_3))
        .children(values.iter().map(|value| line(value)))
        .into_any_element()
}

/// A colour as its swatch and what it is for, anything else in words.
fn line(value: &str) -> AnyElement {
    let (first, rest) = value.split_once(' ').unwrap_or((value, ""));
    let colour = first.starts_with('#').then(|| parse_hex(first)).flatten();
    let line = |text: &str| {
        words(text.to_owned(), theme::SMALL, theme::TEXT_2)
            .whitespace_normal()
            .flex_1()
            .min_w_0()
    };
    let Some(colour) = colour else {
        return line(value).into_any_element();
    };
    let swatch = div()
        .size(px(14.0))
        .mt(px(1.0))
        .flex_none()
        .rounded(px(4.0))
        .bg(colour)
        .border_1()
        .border_color(theme::BORDER_STRONG);
    let text = match rest {
        "" => first,
        rest => rest,
    };
    div()
        .flex()
        .gap(px(6.0))
        .child(swatch)
        .child(line(text))
        .into_any_element()
}
