//! `Widget.vue`'s hover actions panel (`hide`, `edit`, `delete`) in the redesign's
//! design system.
//!
//! Upstream's `.actionsPanel` is a `position: absolute` list hanging off the card's right
//! (`left: 100%`) or left (`right: 100%`) edge, top- or bottom-aligned by the widget's anchor,
//! drawn as `rgba(0,0,0,0.4)` with `gray(100)` labels. The port keeps the placement and the
//! hover tracking exactly (a panel must keep the widget's own hover on, or it would vanish as
//! the pointer leaves the card) and redraws the surface as the design system's floating card:
//! the translucent overlay surface, a 1 pt outline, an 8 pt radius, the tighter overlay shadow,
//! 4 pt padding and one rounded 28 pt row per action, with the hover/active fill the rest of the
//! redesign uses. `docs/design/screens/08-widget-menu.html` is the look: a small dark menu card
//! whose rows are `rgba(255,255,255,0.06)` under the pointer.
//!
//! The labels are the caller's: upstream's keys (`hide`, `delete`) are lower case and the
//! reference's translations are too, so the caller capitalises what it shows. This module draws
//! [`Entry::label`] as given, and marks the `delete` row's text [`tokens::red`].

use rune::{El, col, text};

use super::{Overlay, Project};
use crate::theme::ds as tokens;
use crate::ui::ds::list_row;

/// The panel card's corner radius, a little tighter than a window's [`tokens::RADIUS_CARD`].
const RADIUS: f32 = 8.0;
/// The card's padding, as `Widget.vue`'s `padding: 0.25rem`.
const PADDING: f32 = 4.0;
/// One action row's height.
const ROW_HEIGHT: f32 = 28.0;
/// The card's minimum width, so the longest label (`Delete`) does not wrap.
const MIN_WIDTH: f32 = 96.0;

/// One row of the actions panel.
///
/// `name` is the action the press reports (`hide`, `edit`, `delete`, as `Widget.vue`'s buttons
/// name it), `label` what the row shows, and `active` the mode the widget is in (inline
/// editing), which keeps the row's fill on at rest. Moving is the card's own drag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The action's name, which [`actions_panel`]'s `press` receives.
    pub name: &'static str,
    /// The row's text, drawn as given.
    pub label: String,
    /// Whether this action is the widget's current mode.
    pub active: bool,
}

/// `Widget.vue`'s hover actions panel: one row per `entries`, the card positioned off the
/// widget's right or left edge (`on_right`) and its top or bottom (`on_top`).
///
/// The panel's own hover sets [`Overlay::panel_hover`], so a widget stays hovered while the
/// panel hanging outside its card is used; pressing a row runs `press` with the widget's
/// `wm_id` and the entry's name.
#[expect(
    clippy::too_many_arguments,
    clippy::fn_params_excessive_bools,
    reason = "the panel's four placement pieces and the two handlers are what `Widget.vue` itself takes"
)]
pub fn actions_panel<S: 'static>(
    id: u32,
    entries: Vec<Entry>,
    on_right: bool,
    on_top: bool,
    project: Project<S>,
    press: fn(&mut Overlay, u32, &'static str),
) -> El {
    // `.actionsPanel` is `position: absolute` in `Widget.vue`; a zero-width marker after the
    // card is the edge the panel hangs off, and the panel is positioned inside it.
    let mut panel = col()
        .key(format!("widget-{id}-panel"))
        .min_w(MIN_WIDTH)
        .px(PADDING)
        .py(PADDING)
        .radius(RADIUS)
        .fill(tokens::surface_translucent())
        .border(1.0, tokens::border())
        .border_layout()
        .clip_rounded(RADIUS)
        .shadow(8.0, 20.0, tokens::overlay_shadow())
        // Upstream's `.widget:hover` covers its own panel, which hangs outside the card: the
        // pointer over the panel keeps the widget hovered, so the panel stays while it is used.
        .on_hover_change(move |s: &mut S, inside: bool, _tx| {
            project(s).panel_hover = inside.then_some(id);
        });
    for entry in entries {
        let Entry { name, label, active } = entry;
        // `Widget.vue`'s `:class="{ [$style.active]: isEditing }"`: the entry whose mode is on
        // keeps the row fill at rest.
        let key = format!("widget-{id}-{name}");
        panel = panel.child(
            list_row(&key, active)
                .h(ROW_HEIGHT)
                .focusable(true)
                .role("button")
                .label(label.clone())
                .on_press(move |s: &mut S| press(project(s), id, name))
                .child(
                    text(label)
                        .key(format!("widget-{id}-{name}-label"))
                        .font(tokens::type_::BODY)
                        .color(if name == "delete" { tokens::red() } else { tokens::fg_secondary() }),
                ),
        );
    }
    // `left: 100%` hangs off the card's right edge, `right: 100%` off its left; `top: 0` /
    // `bottom: 0` pick the end of the card it starts at.
    match (on_right, on_top) {
        (true, true) => panel.absolute(0.0, 0.0),
        (false, true) => panel.pin(None, Some(0.0), Some(0.0), None),
        (true, false) => panel.pin(Some(0.0), None, None, Some(0.0)),
        (false, false) => panel.pin(None, None, Some(0.0), Some(0.0)),
    }
}

#[cfg(test)]
mod tests {
    use rune::runtime::ElementInfo;
    use rune::text::TextSystem;
    use rune::{Cx, Env, Runtime, col};
    use wraex_core::GameId;

    use super::{Entry, actions_panel};
    use crate::theme;
    use crate::theme::ds as tokens;
    use crate::widgets::{Action, Kind, Overlay};

    /// The panel's test state: the overlay the rows edit and nothing else.
    #[derive(Debug)]
    struct State {
        overlay: Overlay,
    }

    /// The `Project` the panel's handlers read.
    fn project(state: &mut State) -> &mut Overlay {
        &mut state.overlay
    }

    /// The panel's press, recording which action and widget it was given the way
    /// `Widget.vue`'s buttons do (`wm.remove` for `delete`, `wm.hide` for the rest).
    fn press(overlay: &mut Overlay, id: u32, name: &'static str) {
        if name == "delete" {
            overlay.actions.push(Action::Remove(id));
        } else {
            overlay.actions.push(Action::Hide(id));
        }
    }

    /// A three-entry panel, keyed for widget `7`, hanging off the card's right and top.
    fn view_panel(_state: &State, _cx: &mut Cx<State>) -> rune::El {
        let entries = vec![
            Entry { name: "hide", label: "Hide".to_owned(), active: false },
            Entry { name: "edit", label: "Edit".to_owned(), active: true },
            Entry { name: "delete", label: "Delete".to_owned(), active: false },
        ];
        col().w_full().h_full().child(actions_panel(7, entries, true, true, project, press))
    }

    /// The panel in a window with room for it, laid out once.
    fn runtime() -> Runtime<State> {
        let text = TextSystem::new(theme::FONTS, theme::FAMILIES);
        let state = State { overlay: Overlay::scene(GameId::Poe1, Kind::Stopwatch) };
        let mut runtime = Runtime::with_text(state, view_panel, (240.0, 160.0), Env::new(true, 1.0), text);
        runtime.frame(0.0);
        runtime
    }

    fn element<'a>(elements: &'a [ElementInfo], key: &str) -> Option<&'a ElementInfo> {
        elements.iter().find(|element| element.key.as_deref() == Some(key))
    }

    /// The panel is one row per entry, keyed for the widget: the press and hover handlers are
    /// the panel's, the labels its texts.
    #[test]
    fn the_panel_draws_one_row_per_entry() {
        let runtime = runtime();
        let elements = runtime.elements();
        assert!(element(&elements, "widget-7-panel").is_some(), "the panel's card");
        for name in ["hide", "edit", "delete"] {
            let row =
                element(&elements, &format!("widget-7-{name}")).unwrap_or_else(|| panic!("no `widget-7-{name}` row"));
            assert_eq!(row.role, "button", "{name}: the row is a button");
            assert!(row.focusable, "{name}: the row takes the keyboard");
            let label = element(&elements, &format!("widget-7-{name}-label"))
                .unwrap_or_else(|| panic!("no `widget-7-{name}-label` text"));
            assert_eq!(row.label.as_deref(), label.text.as_deref(), "{name}: the row is labelled by its text");
        }
        // The design system's colours: secondary labels, except `delete` in the danger red.
        let hide = element(&elements, "widget-7-hide-label").expect("the hide text");
        assert_eq!(hide.text.as_deref(), Some("Hide"));
        assert_eq!(hide.text_color, Some(tokens::fg_secondary()));
        let delete = element(&elements, "widget-7-delete-label").expect("the delete text");
        assert_eq!(delete.text_color, Some(tokens::red()));
        // `active` keeps the row fill at rest.
        let edit = element(&elements, "widget-7-edit").expect("the edit row");
        assert_eq!(edit.fill, tokens::row_hover());
        let hide_row = element(&elements, "widget-7-hide").expect("the hide row");
        assert_ne!(hide_row.fill, tokens::row_hover());
    }

    /// Pressing a row runs `press` with the widget's id and that row's name.
    #[test]
    fn pressing_a_row_reports_its_action() {
        let mut runtime = runtime();
        for (key, action) in [("widget-7-hide", Action::Hide(7)), ("widget-7-delete", Action::Remove(7))] {
            let (x, y) = runtime.find(key).unwrap_or_else(|| panic!("no `{key}`"));
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0 / 60.0);
            assert_eq!(runtime.state.overlay.actions, vec![action], "{key}");
            runtime.state.overlay.actions.clear();
        }
    }

    /// The pointer over the panel keeps its widget hovered (`Overlay::panel_hover`), and leaving
    /// it lets the panel go.
    #[test]
    fn hovering_the_panel_keeps_the_widget_hovered() {
        let mut runtime = runtime();
        let (x, y) = runtime.find("widget-7-hide").expect("the hide row");
        runtime.pointer_move(x, y);
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.state.overlay.panel_hover, Some(7));
        runtime.pointer_move(239.0, 159.0);
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.state.overlay.panel_hover, None);
    }
}
