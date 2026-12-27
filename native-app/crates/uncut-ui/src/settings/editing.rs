//! The pages with a few settings each: General, Editing, Environments, Privacy and Labs.

use gpui::App;
use uncut_core::captions::CAPTION_STYLES;
use uncut_core::release::VERSION;

use super::rows::{Group, Row, fact, row};
use crate::commands::LATER;
use crate::number;
use crate::parts::{Button, Change, NumberField, Select, Switch};
use crate::preferences::{
    PHOTO_SECONDS, Preferences, TEXT_SECONDS, TRANSITION_SECONDS, prefer, preferences,
};
use crate::setup::{SetupOrder, machine, order};
use crate::updates::{check_now, restart, updates};

const PRIVACY: &str = "https://github.com/blazejkustra/uncut#privacy";

fn switch(
    name: &'static str,
    about: &'static str,
    is_on: bool,
    set: fn(&mut Preferences, bool),
) -> Row {
    let switch = Switch::new(name, name, is_on, move |on, _, cx| {
        prefer(cx, |preferences| set(preferences, on));
    });
    row(name, about, switch)
}

fn updates_row(cx: &App) -> Row {
    let updates = updates(cx).read(cx);
    let button = match updates.is_ready() {
        true => Button::primary("restart-to-update", "Restart to update")
            .on_press(|_, _, cx| cx.defer(restart)),
        false => Button::secondary("check-updates", "Check now")
            .named("Check for updates")
            .disabled(updates.locked())
            .on_press(|_, _, cx| check_now(cx)),
    };
    let about = updates.locked().unwrap_or_else(|| updates.status());
    row("Updates", about, button)
}

pub fn general(cx: &App) -> Vec<Group> {
    let reset = Button::secondary("reset-panels", "Reset")
        .named("Reset panel sizes")
        .on_press(|_, _, cx| prefer(cx, |it| it.panels = None));
    vec![
        Group::untitled(vec![
            row(
                "Panel sizes",
                "The library, the Inspector, the chat and the timeline as they were at first.",
                reset,
            ),
            fact("Autosave", "Every change, to project.json"),
        ]),
        Group::new(
            "This copy of Uncut",
            vec![fact("Version", VERSION), updates_row(cx)],
        ),
    ]
}

fn length(
    name: &'static str,
    now: f64,
    (least, usual, most): (f64, f64, f64),
    set: fn(&mut Preferences, f64),
) -> Row {
    let field = NumberField::new(name, name, now, number::seconds(now), move |to, _, cx| {
        if let Change::Set(seconds) = to {
            prefer(cx, |it| set(it, seconds));
        }
    });
    let field = field
        .without_label()
        .step(0.5)
        .range(least, most)
        .default_value(usual)
        .width(72.0);
    row(name, "", field)
}

fn caption_style(now: Option<&str>) -> Row {
    let name = "Default style";
    let styles = CAPTION_STYLES.iter();
    let names = std::iter::once("As chosen when making them").chain(styles.map(|it| it.name));
    let known = |id| CAPTION_STYLES.iter().position(|style| style.id == id);
    let chosen = now.and_then(known).map_or(0, |index| index + 1);
    let select = Select::new(name, name, names, Some(chosen), |index, _, cx| {
        let style = index.checked_sub(1).map(|index| CAPTION_STYLES[index].id);
        prefer(cx, |it| it.caption_style = style.map(str::to_string));
    });
    row(name, "What new captions look like.", select)
}

fn transition_length(now: Option<f64>) -> Row {
    let name = "Transition length";
    let lengths = TRANSITION_SECONDS.map(number::seconds);
    let names = std::iter::once("Each transition's own".to_string()).chain(lengths);
    let known = now.and_then(|now| TRANSITION_SECONDS.iter().position(|it| *it == now));
    let chosen = known.map_or(0, |index| index + 1);
    let select = Select::new(name, name, names, Some(chosen), |index, _, cx| {
        let seconds = index.checked_sub(1).map(|index| TRANSITION_SECONDS[index]);
        prefer(cx, |it| it.transition_seconds = seconds);
    });
    row(name, "", select)
}

pub fn page(cx: &App) -> Vec<Group> {
    let now = preferences(cx);
    vec![
        Group::new(
            "Timeline",
            vec![switch(
                "Snapping",
                "To the playhead, the edges of items and beats. ⌘ turns it around during a drag.",
                now.snapping,
                |it, on| it.snapping = on,
            )],
        ),
        Group::new(
            "New items",
            vec![
                length(
                    "Photo length",
                    now.photo_seconds,
                    PHOTO_SECONDS,
                    |it, to| {
                        it.photo_seconds = to;
                    },
                ),
                length("Text length", now.text_seconds, TEXT_SECONDS, |it, to| {
                    it.text_seconds = to;
                }),
                transition_length(now.transition_seconds),
            ],
        ),
        Group::new(
            "Preview",
            vec![switch(
                "Use proxies",
                "Large footage plays from a small copy. Exports always use the original.",
                now.uses_proxies,
                |it, on| it.uses_proxies = on,
            )],
        ),
        Group::new(
            "Captions",
            vec![caption_style(now.caption_style.as_deref())],
        ),
    ]
}

pub fn environments() -> Vec<Group> {
    let pair = Button::secondary("pair", "Pair…")
        .named("Pair a machine")
        .disabled(Some(LATER));
    let rows = vec![
        fact("This Mac", "In use"),
        row(
            "Another machine",
            "A Mac or a Linux machine that runs the Uncut server.",
            pair,
        ),
    ];
    vec![Group::untitled(rows).note("Edit on another machine while its files stay where they are.")]
}

pub fn privacy(cx: &App) -> Vec<Group> {
    let usage = machine(cx).read(cx).state().usage.clone();
    let name = "Send anonymous usage data";
    let switch = Switch::new("usage", name, usage.is_sent, |on, _, cx| {
        order(SetupOrder::SendUsage(on), cx);
    })
    .disabled(usage.locked.clone());
    let crashes = "Send crash reports";
    let crash_switch = Switch::new("crashes", crashes, usage.are_crashes_sent, |on, _, cx| {
        order(SetupOrder::SendCrashes(on), cx);
    })
    .disabled(usage.locked.clone());
    let about = |what: &str| usage.locked.clone().unwrap_or_else(|| what.to_string());
    let page = Button::quiet("privacy-page", "Read more")
        .named("Read more about privacy")
        .on_press(|_, _, cx| cx.open_url(PRIVACY));
    vec![Group::untitled(vec![
        row(
            name,
            about(
                "Counts, timings and kinds of errors, without anything that points to you. Never \
                 footage, prompts, file names or paths.",
            ),
            switch,
        ),
        row(
            crashes,
            about("What kind of crash it was and where in Uncut's code, at the next start."),
            crash_switch,
        ),
        row(
            "What goes where",
            "Which services get what, and when.",
            page,
        ),
    ])]
}

pub fn labs(cx: &App) -> Vec<Group> {
    let is_on = preferences(cx).shows_environments;
    let environments = switch(
        "Environments",
        "Edit on another machine that runs the Uncut server.",
        is_on,
        |it, on| it.shows_environments = on,
    );
    let group = Group::untitled(vec![environments]);
    vec![group.note("Still being built. Turning one off keeps what it made.")]
}
