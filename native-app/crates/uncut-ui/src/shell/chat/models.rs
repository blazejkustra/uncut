//! Which model works on the next message, and how hard.

use gpui::{App, KeyDownEvent, Window};

use crate::agent::{Effort, Model, Provider};
use crate::desk::Models;
use crate::parts::{Button, Entry, Item, Popups, Press};
use crate::preferences::{prefer, preferences};

const NOTICE: &str = "Not made by or affiliated with Anthropic or OpenAI.";
/// Command with a digit picks as many of them, from the top.
const WITH_KEYS: usize = 4;

/// The newest models as the menu groups them: the favourites, then the rest of each program.
fn groups(models: &Models, cx: &App) -> [Vec<Model>; 3] {
    let favourites = &preferences(cx).favourite_models;
    let all = &models.talk.read(cx).state().models;
    let newest = || all.iter().filter(|it| !it.is_older).cloned();
    let (kept, rest): (Vec<_>, Vec<_>) = newest().partition(|it| favourites.contains(&it.id));
    let (claude, codex) = rest
        .into_iter()
        .partition(|it| it.provider == Provider::Claude);
    [kept, claude, codex]
}

pub fn model_button(models: &Models, cx: &App) -> Button {
    let talk = models.talk.read(cx);
    let model = talk.model().map(|it| it.name.clone()).unwrap_or_default();
    let effort = talk.effort().name();
    let models = models.clone();
    Button::quiet("model", model.clone())
        .named(format!("Model, {model}, {effort} effort"))
        .second(effort)
        .chevron()
        .on_press(move |press, window, cx| models_menu(&models, press, window, cx))
}

pub fn models_menu(models: &Models, press: &Press, window: &mut Window, cx: &mut App) {
    let talk = models.talk.read(cx);
    let current = talk.model().cloned();
    let effort = talk.effort();
    let is_current = |model: &Model| current.as_ref().is_some_and(|it| it.id == model.id);
    let choice = |model: &Model, detail: String| {
        let (talk, id) = (models.talk.clone(), model.id.clone());
        let item = Item::new(model.name.clone(), move |_, cx| {
            talk.update(cx, |talk, cx| talk.set_model(&id, cx));
        });
        Entry::from(item.key(detail).checked(is_current(model)))
    };

    let mut entries = Vec::new();
    let mut place = 0;
    for group in groups(models, cx).iter().filter(|it| !it.is_empty()) {
        for model in group {
            place += 1;
            let key = (place <= WITH_KEYS).then(|| format!("   ⌘{place}"));
            let detail = format!("{}{}", model.detail, key.unwrap_or_default());
            entries.push(choice(model, detail));
        }
        entries.push(Entry::Line);
    }
    let older = talk.state().models.iter().filter(|it| it.is_older);
    let older: Vec<Entry> = older.map(|it| choice(it, it.detail.clone())).collect();
    if let Some(model) = current.as_ref().filter(|it| it.is_older) {
        entries.push(choice(model, model.detail.clone()));
    }
    entries.push(Item::more("Older models", older).into());
    entries.extend(current.as_ref().map(|model| favourite(model, cx)));
    entries.push(Entry::Line);
    for level in Effort::ALL {
        let talk = models.talk.clone();
        let item = Item::new(format!("{} effort", level.name()), move |_, cx| {
            talk.update(cx, |talk, cx| talk.set_effort(level, cx));
        });
        entries.push(item.checked(level == effort).into());
    }
    entries.push(Entry::Note(NOTICE.into()));
    Popups::menu_above(press, entries, window, cx);
}

fn favourite(model: &Model, cx: &App) -> Entry {
    let is_one = preferences(cx).favourite_models.contains(&model.id);
    let id = model.id.clone();
    let item = Item::new(format!("Keep {} at the top", model.name), move |_, cx| {
        prefer(cx, |preferences| {
            preferences.favourite_models.retain(|it| *it != id);
            if !is_one {
                preferences.favourite_models.push(id.clone());
            }
        });
    });
    item.checked(is_one)
        .disabled(model.is_older.then_some("Only for the newest models"))
        .into()
}

/// ⌘1 to ⌘4 in the composer. True when the key picked a model.
pub fn pick_by_key(models: &Models, event: &KeyDownEvent, cx: &mut App) -> bool {
    let held = event.keystroke.modifiers;
    let is_alone = held.platform && !held.shift && !held.alt && !held.control;
    let digit = event.keystroke.key.parse::<usize>().ok();
    let place = digit.filter(|digit| is_alone && (1..=WITH_KEYS).contains(digit));
    let model = place.and_then(|place| groups(models, cx).into_iter().flatten().nth(place - 1));
    let Some(model) = model else {
        return false;
    };
    models
        .talk
        .update(cx, |talk, cx| talk.set_model(&model.id, cx));
    true
}
