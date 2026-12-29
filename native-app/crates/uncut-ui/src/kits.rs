//! What the open project may be made with: brand kits, skills and templates.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString, Window, WindowId,
};
use uncut_core::plan::{BrandLook, Planned};
use uncut_engine::{has_names, is_font_file, read_font};
use uncut_model::ItemType;
use uncut_protocol::{
    BrandActive, BrandGet, BrandKit, BrandSaveKit, BrandScope, BrandSetActive, BrandState, Method,
    Nothing, Refusal, SaveKit, TemplateInfo, TemplatesList, call,
};

use crate::agent::Chip;
use crate::desk::Models;
use crate::parts::{Named, Popups, Toast, go_home, parse_hex};
use crate::session::{Session, Switched};

/// The project's kit changed what its film looks like.
pub struct Repaint;

/// The kits came from the disk, where an agent may have written them.
pub struct ReadAgain;
/// Other skills and templates are there than before.
pub struct OtherSkills;

/// Something for the message that is being written, which the chat shows.
pub struct ToChat {
    pub text: String,
    pub chips: Vec<Chip>,
}

pub struct Kits {
    session: Entity<Session>,
    window: WindowId,
    state: Option<BrandState>,
    templates: Vec<TemplateInfo>,
    refused: Option<SharedString>,
    /// The project's skills that the user looks at later.
    put_off: Option<String>,
    /// Font files the interface knows already.
    loaded: HashSet<PathBuf>,
    turn: usize,
}

impl EventEmitter<Repaint> for Kits {}
impl EventEmitter<ReadAgain> for Kits {}
impl EventEmitter<OtherSkills> for Kits {}
impl EventEmitter<ToChat> for Kits {}

/// The colours and fonts of each window's kit, for the pickers.
#[derive(Default)]
struct Offers(HashMap<WindowId, Offer>);

#[derive(Clone, Default)]
pub struct Offer {
    pub colours: Vec<Named>,
    pub fonts: Vec<SharedString>,
}

impl Global for Offers {}

pub fn offer(window: &Window, cx: &App) -> Offer {
    let id = window.window_handle().window_id();
    let offers = cx.try_global::<Offers>();
    let offer = offers.and_then(|offers| offers.0.get(&id));
    offer.cloned().unwrap_or_default()
}

fn offer_of(kit: &BrandKit) -> Offer {
    let colours = kit.colors.iter().filter_map(|colour| {
        let own = colour.name.as_ref().or(Some(&colour.role));
        let own = own.filter(|name| !name.is_empty());
        let name = own.cloned().unwrap_or_else(|| colour.hex.to_uppercase());
        Some(Named {
            name: name.into(),
            value: colour.hex.clone(),
            colour: parse_hex(&colour.hex)?,
        })
    });
    let mut fonts: Vec<SharedString> = Vec::new();
    for font in &kit.fonts {
        let family = SharedString::from(font.family.clone());
        if !family.is_empty() && !fonts.contains(&family) {
            fonts.push(family);
        }
    }
    Offer {
        colours: colours.collect(),
        fonts,
    }
}

pub fn look_of(kit: &BrandKit) -> BrandLook {
    let colours = kit.colors.iter();
    let colours: Vec<_> = colours
        .map(|colour| (colour.hex.as_str(), colour.role.as_str()))
        .collect();
    let fonts = kit.fonts.iter();
    let fonts: Vec<_> = fonts
        .map(|font| (font.family.as_str(), font.role.as_str()))
        .collect();
    BrandLook::new(&colours, &fonts)
}

/// What of the active kit the player reads from the disk.
fn drawn_files(state: Option<&BrandState>) -> Option<(String, Vec<String>)> {
    let kit = state?.active_kit()?;
    let logos = [&kit.logos.light, &kit.logos.dark, &kit.logos.mark];
    let logos = logos
        .into_iter()
        .map(|name| name.clone().unwrap_or_default());
    let fonts = kit.fonts.iter().filter_map(|font| font.file.clone());
    Some((kit.id.clone(), logos.chain(fonts).collect()))
}

impl Kits {
    pub fn new(session: &Entity<Session>, window: &Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe(session, |this, _, _: &Switched, cx| {
            this.state = None;
            this.read(cx);
        })
        .detach();
        Self {
            session: session.clone(),
            window: window.window_handle().window_id(),
            state: None,
            templates: Vec::new(),
            refused: None,
            put_off: None,
            loaded: HashSet::new(),
            turn: 0,
        }
    }

    pub fn state(&self) -> Option<&BrandState> {
        self.state.as_ref()
    }

    pub fn templates(&self) -> &[TemplateInfo] {
        &self.templates
    }

    /// Skills of the project wait for an answer, and the user didn't say "Not now".
    pub fn asks_for_skills(&self) -> bool {
        let asked = self.state.as_ref();
        let asked = asked.and_then(|state| state.project_skills_ask.as_ref());
        asked.is_some_and(|asked| self.put_off.as_ref() != Some(&asked.key))
    }

    pub fn put_off(&mut self, key: String, cx: &mut Context<Self>) {
        self.put_off = Some(key);
        cx.notify();
    }

    pub fn refused(&self) -> Option<&SharedString> {
        self.refused.as_ref()
    }

    pub fn active(&self) -> Option<&BrandKit> {
        self.state.as_ref()?.active_kit()
    }

    /// Where a file of a kit is on the disk.
    pub fn file(&self, kit: &str, name: &str) -> Option<PathBuf> {
        let files = self.state.as_ref()?.files.get(kit)?;
        files.get(name).map(PathBuf::from)
    }

    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.turn += 1;
        let turn = self.turn;
        let client = self.session.read(cx).client.clone();
        let brand = call::<BrandGet>(&client, Nothing {});
        let templates = call::<TemplatesList>(&client, Nothing {});
        cx.spawn(async move |this, cx| {
            let (brand, templates) = (brand.await, templates.await);
            this.update(cx, |this, cx| {
                if this.turn != turn {
                    return;
                }
                if let Ok(templates) = templates {
                    this.take_templates(templates, cx);
                }
                match brand {
                    Ok(state) => {
                        this.take(state, cx);
                        cx.emit(ReadAgain);
                    }
                    Err(refusal) => this.refused = Some(refusal.message.into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn take_templates(&mut self, templates: Vec<TemplateInfo>, cx: &mut Context<Self>) {
        if self.templates != templates {
            self.templates = templates;
            cx.emit(OtherSkills);
            cx.notify();
        }
    }

    pub fn take(&mut self, state: BrandState, cx: &mut Context<Self>) {
        self.refused = None;
        let before = self.state.as_ref();
        let has_other_files = drawn_files(before) != drawn_files(Some(&state));
        let has_other_skills = before.is_none_or(|before| {
            before.skills != state.skills || before.claude_skills != state.claude_skills
        });
        self.load_fonts(&state, cx);
        let offer = state.active_kit().map(offer_of);
        let offers = &mut cx.default_global::<Offers>().0;
        offers.insert(self.window, offer.unwrap_or_default());
        self.state = Some(state);
        if has_other_files {
            cx.emit(Repaint);
        }
        if has_other_skills {
            cx.emit(OtherSkills);
        }
        cx.notify();
    }

    /// The lists set each family in its own letters.
    fn load_fonts(&mut self, state: &BrandState, cx: &mut Context<Self>) {
        let files = state.files.values().flat_map(|files| files.values());
        let fonts = files.map(PathBuf::from).filter(|path| is_font_file(path));
        let new: Vec<_> = fonts.filter(|path| !self.loaded.contains(path)).collect();
        if new.is_empty() {
            return;
        }
        self.loaded.extend(new.iter().cloned());
        let read = cx.background_spawn(async move {
            let read = new.iter().filter_map(|path| read_font(path).ok());
            read.filter(|font| has_names(font))
                .map(Cow::Owned)
                .collect()
        });
        cx.spawn(async move |this, cx| {
            let fonts = read.await;
            this.update(cx, |_, cx| {
                cx.text_system().add_fonts(fonts).ok();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Asks for a change and shows what is there after it. A refusal is said.
    pub fn ask<M: Method>(
        &mut self,
        input: M::Input,
        then: impl FnOnce(&mut Self, M::Output, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_or::<M>(
            input,
            move |this, answer, window, cx| match answer {
                Ok(output) => then(this, output, window, cx),
                Err(refusal) => complain(&refusal, window, cx),
            },
            window,
            cx,
        );
    }

    pub fn ask_or<M: Method>(
        &mut self,
        input: M::Input,
        then: impl FnOnce(&mut Self, Result<M::Output, Refusal>, &mut Window, &mut Context<Self>)
        + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.turn += 1;
        let answer = call::<M>(&self.session.read(cx).client, input);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| then(this, answer, window, cx))
                .ok();
        })
        .detach();
    }

    /// Keeps a kit that is being written. A refusal shows on the page.
    pub fn save_kit(&mut self, input: SaveKit, cx: &mut Context<Self>) {
        self.turn += 1;
        let answer = call::<BrandSaveKit>(&self.session.read(cx).client, input);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| match answer {
                Ok(state) => this.take(state, cx),
                Err(refusal) => {
                    this.refused = Some(refusal.message.into());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn change<M: Method<Output = BrandState>>(
        &mut self,
        input: M::Input,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let take = |this: &mut Self, state, _: &mut Window, cx: &mut Context<Self>| {
            this.take(state, cx);
        };
        self.ask::<M>(input, take, window, cx);
    }

    /// The project uses this kit from now on, or none.
    pub fn choose(&mut self, kit: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.as_ref();
        let skills = state.map(|state| state.active.skills.clone());
        let active = BrandActive {
            kit,
            skills: skills.unwrap_or_default(),
        };
        self.change::<BrandSetActive>(active, window, cx);
    }

    /// A free id for a new kit or skill of this name.
    pub fn free_id(&self, name: &str) -> String {
        let state = self.state.as_ref();
        let kits = state
            .iter()
            .flat_map(|it| it.kits.iter().map(|kit| &kit.id));
        let skills = state
            .iter()
            .flat_map(|it| it.skills.iter().map(|skill| &skill.id));
        let templates = self.templates.iter().map(|template| &template.id);
        let taken: HashSet<_> = kits.chain(skills).chain(templates).cloned().collect();
        let plain = |letter: char| match letter.is_ascii_alphanumeric() {
            true => letter.to_ascii_lowercase(),
            false => '-',
        };
        let slug: String = name.chars().map(plain).collect();
        let parts = slug.split('-').filter(|part| !part.is_empty());
        let slug = parts.collect::<Vec<_>>().join("-");
        let slug = slug.chars().take(40).collect::<String>();
        let slug = match slug.is_empty() {
            true => "kit".to_string(),
            false => slug,
        };
        let numbered = (2..).map(|number| format!("{slug}-{number}"));
        let mut all = std::iter::once(slug.clone()).chain(numbered);
        all.find(|id| !taken.contains(id)).unwrap_or(slug)
    }
}

pub fn complain(refusal: &Refusal, window: &mut Window, cx: &mut App) {
    let text = refusal.message.clone();
    window.defer(cx, move |window, cx| {
        Popups::toast(Toast::error(text), window, cx);
    });
}

pub fn scope_name(scope: BrandScope) -> &'static str {
    match scope {
        BrandScope::Global => "On this Mac",
        BrandScope::Project => "In this project",
    }
}

/// None without an open project.
pub fn plan_of_kit(models: &Models, kit: &BrandKit, cx: &App) -> Option<Planned> {
    let board = models.session.read(cx).kept_board()?;
    let elements = models.elements.read(cx);
    let props_of = |item: &uncut_model::Item| {
        if item.item_type != ItemType::Graphic {
            return None;
        }
        let found = elements.props(&board.project, item)?;
        Some(found.clone())
    };
    Some(board.desk().apply_brand(&look_of(kit), &props_of))
}

/// Colours and fonts of the edit become those of a kit, as one edit that can be undone.
pub fn apply_kit(models: &Models, kit: &BrandKit, window: &mut Window, cx: &mut App) {
    let Some(planned) = plan_of_kit(models, kit, cx) else {
        return;
    };
    // Undo belongs to the edit now, and no longer to the field that was written in.
    go_home(window, cx);
    models.session.update(cx, |session, cx| {
        session.edit(planned.map(Into::into), window, cx);
    });
}

/// The project uses the kit from now on, and what is on the timeline takes its look.
pub fn use_kit(models: &Models, kit: &BrandKit, window: &mut Window, cx: &mut App) {
    let id = Some(kit.id.clone());
    models
        .kits
        .update(cx, |kits, cx| kits.choose(id, window, cx));
    if plan_of_kit(models, kit, cx).is_some_and(|planned| planned.is_ok()) {
        apply_kit(models, kit, window, cx);
    }
}
