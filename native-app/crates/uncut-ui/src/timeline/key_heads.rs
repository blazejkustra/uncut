//! The heads of the lanes of keys: the property, the keys around the playhead and their easing.

use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};
use uncut_model::{Id, KeyEase};

use super::board::{Board, Lane};
use super::curves::{Curve, ease_name, eases};
use super::geometry::CURVE_LANE;
use super::heads::Heads;
use super::plan::{add_knot, ease_knot, remove_knot};
use crate::assets::Icon;
use crate::desk::Models;
use crate::parts::{Button, Diamond, Entry, Item, Keyed, Popups, words};
use crate::theme;

/// The keys of one open lane around the playhead.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyState {
    /// The item under the playhead, and the playhead's frame in it.
    item: Option<(Id, f64)>,
    here: Option<KeyEase>,
    has_keys: bool,
    before: Option<f64>,
    after: Option<f64>,
}

impl KeyState {
    fn new(lane: &Lane, curve: Curve, frame: f64) -> Self {
        let mut clips = lane.clips.iter();
        let clip = clips.find(|clip| clip.holds(frame));
        let here = clip.and_then(|clip| curve.knot_at(&clip.item, frame - clip.start));
        let keys = lane.clips.iter().flat_map(|clip| {
            let knots = curve.knots(&clip.item).map(|knot| clip.start + knot.frame);
            knots.collect::<Vec<_>>()
        });
        let keys: Vec<f64> = keys.collect();
        let before = keys.iter().copied().filter(|key| *key < frame);
        let after = keys.iter().copied().filter(|key| *key > frame);
        Self {
            item: clip.map(|clip| (clip.item.id.clone(), frame - clip.start)),
            here: here.map(|knot| knot.ease),
            has_keys: clip.is_some_and(|clip| curve.knots(&clip.item).next().is_some()),
            before: before.max_by(f64::total_cmp),
            after: after.min_by(f64::total_cmp),
        }
    }
}

/// The state of every open lane, in their order.
pub fn key_states(models: &Models, cx: &App) -> Vec<KeyState> {
    let stage = models.stage.read(cx);
    if !stage.has_curves() {
        return Vec::new();
    }
    let Some(board) = models.session.read(cx).board() else {
        return Vec::new();
    };
    let frame = models.transport.read(cx).frame().floor();
    let lanes = board.lanes.iter().flat_map(|lane| {
        let curves = stage.curves(lane.id()).iter();
        curves.map(move |curve| KeyState::new(lane, *curve, frame))
    });
    lanes.collect()
}

/// The menu of a track with what can have keys on it.
pub fn curves_menu(models: &Models, board: &Board, lane: usize, cx: &App) -> Vec<Entry> {
    let lane = &board.lanes[lane];
    let open = models.stage.read(cx).curves(lane.id()).to_vec();
    let mut all = Curve::offered(lane.kind).to_vec();
    let used = lane.clips.iter().flat_map(|clip| Curve::of(&clip.item));
    for curve in used.chain(open.iter().copied()) {
        if !all.contains(&curve) {
            all.push(curve);
        }
    }
    let entry = |curve: Curve| {
        let (models, track) = (models.clone(), lane.track.id.clone());
        let is_open = open.contains(&curve);
        Item::new(curve.name(), move |_, cx| {
            let board = models.session.read(cx).board();
            models.stage.update(cx, |stage, cx| {
                stage.show_curve(&track, curve, !is_open, cx);
                if let Some(board) = board.filter(|_| !is_open) {
                    stage.reveal_curves(&board, &track);
                }
            });
        })
        .checked(is_open)
        .into()
    };
    all.into_iter().map(entry).collect()
}

fn capitalised(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().map(|letter| letter.to_ascii_uppercase());
    first.into_iter().chain(letters).collect()
}

fn small(button: Button) -> Button {
    button.height(20.0).icon_size(13.0).colour(theme::TEXT_2)
}

impl Heads {
    pub(super) fn key_head(
        &self,
        lane: &Lane,
        curve: Curve,
        state: &KeyState,
        top: f32,
        _: &mut Context<Self>,
    ) -> AnyElement {
        let name = format!("{} of {}", curve.name(), lane.track.name);
        let id = |part: &str| SharedString::from(format!("{part}-{}-{}", lane.id(), curve.name()));
        let step = |icon: Icon, name: &'static str, to: Option<f64>| {
            let transport = self.models.transport.clone();
            small(Button::icon(id(name), icon, name))
                .disabled(to.is_none().then_some("There are no more keys that way"))
                .on_press(move |_, _, cx| {
                    if let Some(frame) = to {
                        transport.update(cx, |transport, cx| transport.seek(frame, cx));
                    }
                })
        };
        let (stage, track) = (self.models.stage.clone(), lane.track.id.clone());
        let close = small(Button::icon(id("close"), Icon::Close, "Close this lane"))
            .colour(theme::TEXT_3)
            .on_press(move |_, _, cx| {
                stage.update(cx, |stage, cx| stage.show_curve(&track, curve, false, cx));
            });
        let title = div()
            .flex()
            .items_center()
            .child(
                words(curve.name(), theme::SMALL, theme::TEXT)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .child(close);
        let controls = div()
            .flex()
            .items_center()
            .ml(px(-6.0))
            .child(step(Icon::ChevronLeft, "Previous key", state.before))
            .child(self.key_button(id("key"), curve, state))
            .child(step(Icon::ChevronRight, "Next key", state.after))
            .children(self.ease_button(id("ease"), curve, state));
        div()
            .id(id("keys"))
            .role(Role::RowHeader)
            .aria_label(name)
            .absolute()
            .left_0()
            .right_0()
            .top(px(top))
            .h(px(CURVE_LANE))
            .pl(px(42.0))
            .pr(px(4.0))
            .pt(px(1.0))
            .border_b_1()
            .border_color(theme::HAIRLINE)
            .child(title)
            .child(controls)
            .into_any_element()
    }

    fn key_button(&self, id: SharedString, curve: Curve, state: &KeyState) -> Diamond {
        let keyed = match (state.here, state.has_keys) {
            (Some(_), _) => Keyed::Here,
            (None, true) => Keyed::Elsewhere,
            (None, false) => Keyed::No,
        };
        let (session, item) = (self.models.session.clone(), state.item.clone());
        Diamond::new(id, curve.name().to_lowercase(), keyed, move |window, cx| {
            session.update(cx, |session, cx| {
                let Some(board) = session.kept_board() else {
                    return;
                };
                let plan = match &item {
                    None => Err("Move the playhead over an item to add a key.".to_string()),
                    Some((id, frame)) if keyed == Keyed::Here => {
                        remove_knot(&board, id, curve, *frame)
                    }
                    Some((id, frame)) => add_knot(&board, id, curve, *frame),
                };
                session.edit(plan, window, cx);
            });
        })
    }

    /// Shows while the playhead is on a key whose curve can bend.
    fn ease_button(&self, id: SharedString, curve: Curve, state: &KeyState) -> Option<Button> {
        let now = state.here.filter(|_| !eases(curve).is_empty())?;
        let (item, frame) = state.item.clone()?;
        let session = self.models.session.clone();
        let name = ease_name(curve, now);
        let short = ["Spring, ", "Ease "].iter();
        let short = short.fold(name, |name, word| name.strip_prefix(word).unwrap_or(name));
        let button = Button::quiet(id, capitalised(short))
            .named(format!("Easing, {name}"))
            .size(theme::TINY)
            .height(20.0)
            .padding(5.0)
            .colour(theme::TEXT_2)
            .on_press(move |press, window, cx| {
                let entries = eases(curve).iter().map(|(ease, name)| {
                    let (session, item, ease) = (session.clone(), item.clone(), *ease);
                    Item::new(*name, move |window, cx| {
                        session.update(cx, |session, cx| {
                            if let Some(board) = session.kept_board() {
                                let plan = ease_knot(&board, &item, curve, frame, ease);
                                session.edit(plan, window, cx);
                            }
                        });
                    })
                    .checked(ease == now)
                    .into()
                });
                Popups::menu_under(press, entries.collect(), window, cx);
            });
        Some(button)
    }
}
