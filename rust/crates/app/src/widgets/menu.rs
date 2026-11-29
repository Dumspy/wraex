//! The widget menu (`docs/design/screens/08-widget-menu.html`): a command palette over the
//! config's widgets, replacing upstream's row of widget buttons.
//!
//! One row per widget the config has, with the green dot and `Shown`/`Hidden` its `wmWants`
//! picks; a dashed `+` row per widget type that can be added (`instances: 'multi'`); and a
//! search box that filters both lists. Enter acts on the selected row: it toggles a widget
//! (`wm.hide`/`wm.show`) or creates one (`wm.create`). The box is also the price-check paste
//! target (`MAIN->CLIENT::item-text`): pasting item text hands it to the price check, as
//! `WidgetMenu.vue`'s textarea did. Ctrl+, opens the settings window, and the footer names the
//! overlay hotkey.
//!
//! The widget types the "Add widget" section offers are the reference's registry
//! (`widget-registry.ts`) filtered to `instances: 'multi'`, written out here because the port
//! has no component registry.

use rune::tok::TextStyle;
use rune::{Color, El, Key, col, row, text};
use wraex_core::GameId;

use super::{
    Action, Kind, Overlay, Project, SETTINGS, Wants, Widget, app_drawn, delve_grid, image_strip, item_search,
    stopwatch, xp_tracker,
};
use crate::theme::ds as tokens;
use crate::ui::ds::{Hint, card, footer, icon_tile, keycap, list_row, section_label, status_dot};

/// `WidgetSpec.type`.
pub const WM_TYPE: &str = "menu";

/// The redesign's command-palette card: 560 pt wide (`docs/design/screens/08-widget-menu.html`
/// draws it 520 in a 600 pt window; the shared 560 pt card keeps the rows' text roomy).
pub const WIDTH: f32 = 560.0;

/// The search box's type: 14/18, as the mock's input.
const SEARCH: TextStyle = TextStyle::new(14.0, 400.0).lh(18.0);
/// The brand tile's `W`: 12/14, weight 700.
const BRAND: TextStyle = TextStyle::new(12.0, 700.0).lh(14.0);

/// The card's own size, which is also the height the menu's scene window uses.
///
/// The rows differ per game (PoE2's config has EE2's XP tracker and its notepad among the add
/// rows), so the height is the card's fixed bars plus one 36 pt widget row and one 34 pt add
/// row per entry.
pub const fn scene_size(game: GameId) -> (f32, f32) {
    let (widget_rows, add_rows) = match game {
        GameId::Poe2 => (6.0, 4.0),
        GameId::Poe1 => (5.0, 3.0),
    };
    (WIDTH, 34.0_f32.mul_add(add_rows, 36.0_f32.mul_add(widget_rows, 164.0)))
}

/// One row of the palette: a widget instance or an "Add widget" entry.
enum Row {
    /// A widget the config has: `wmId`, its display name, its tile letters and whether it shows.
    Widget { id: u32, name: String, tile: String, shown: bool },
    /// A widget type [`instantiable`] offers, and the type `wm.create` gets.
    Add { wm_type: &'static str, name: String },
}

/// The menu: the search header, the widget and add rows, and the footer.
pub fn view<S: 'static>(overlay: &Overlay, _widget: &Widget, project: Project<S>) -> El {
    let rows = rows(overlay);
    let selected = overlay.menu_selection.min(rows.len().saturating_sub(1));
    card("widget-menu")
        .w(WIDTH)
        .child(header(overlay, project))
        .child(body(&rows, selected, project))
        .child(footer_bar(overlay, project))
}

/// The search header: the brand tile, the search/paste box and the `Ctrl V` keycap.
fn header<S: 'static>(overlay: &Overlay, project: Project<S>) -> El {
    row()
        .key("widget-menu-search")
        .h(52.0)
        .px(14.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], tokens::divider())
        .child(brand())
        .child(search_input(overlay, project))
        .child(keycap("Ctrl V").key("widget-menu-paste-keycap"))
}

/// The `ds::brand` tile with the white `W`.
fn brand() -> El {
    row()
        .key("widget-menu-brand")
        .size(22.0, 22.0)
        .radius(6.0)
        .fill(tokens::brand())
        .center()
        .child(text("W").font(BRAND).color(Color::WHITE))
}

/// The palette's filter: typing filters, pasting an item starts its price check, Up/Down move
/// the selection and Enter acts on it. Ctrl+, opens settings.
fn search_input<S: 'static>(overlay: &Overlay, project: Project<S>) -> El {
    let placeholder = "Paste an item to price check, or search widgets\u{2026}";
    rune::text_input(&overlay.menu_search, SEARCH)
        .key("widget-menu-paste-input")
        .grow(1.0)
        .min_w(0.0)
        .h(18.0)
        .single_line()
        .fill(Color::TRANSPARENT)
        .caret(tokens::gold(), tokens::gold().alpha(0.35))
        .color(tokens::fg())
        .label("Search widgets")
        .placeholder(placeholder, tokens::fg_muted())
        .placeholder_font(SEARCH)
        .on_edit(move |s: &mut S| &mut project(s).menu_search)
        .on_input_change(move |s: &mut S, _tx: &mut rune::Tx| {
            let overlay = project(s);
            let typed = overlay.menu_search.text.clone();
            overlay.menu_selection = 0;
            if is_item_text(&typed) {
                // `MAIN->CLIENT::item-text`: the price check opens on the pasted item.
                overlay.menu_search.replace_text("");
                overlay.actions.push(Action::PriceCheck(typed));
            }
        })
        .on_input_key(move |s: &mut S, event: &rune::KeyEvent, _tx: &mut rune::Tx| {
            let overlay = project(s);
            // `Ctrl ,` off macOS (where it is the primary ⌘ chord), and a bare Ctrl+, on macOS,
            // which arrives as typed text with the modifier still held.
            let ctrl_comma =
                event.is_command(',') || (event.mods.ctrl && matches!(&event.key, Key::Text(text) if text == ","));
            if ctrl_comma {
                open_settings(overlay);
                return true;
            }
            let count = rows(overlay).len();
            if count == 0 {
                return false;
            }
            match event.key {
                Key::Up => {
                    overlay.menu_selection = overlay.menu_selection.min(count.saturating_sub(1)).saturating_sub(1);
                    true
                }
                Key::Down => {
                    overlay.menu_selection = overlay.menu_selection.saturating_add(1).min(count.saturating_sub(1));
                    true
                }
                _ => false,
            }
        })
        .on_submit(move |s: &mut S, _tx: &mut rune::Tx| {
            let overlay = project(s);
            activate(overlay, overlay.menu_selection);
        })
}

/// Whether freshly typed text is a copied item rather than a search. A paste of item text is
/// multi-line or carries the `Rarity:`/`Item Class:` header the game copies; a search is not.
fn is_item_text(text: &str) -> bool {
    text.contains('\n')
        || text.contains('\r')
        || text.contains("Rarity:")
        || text.contains("Item Class:")
        || text.contains("Item Level:")
}

/// The rows the current filter leaves, widget instances first and "Add widget" entries second.
fn rows(overlay: &Overlay) -> Vec<Row> {
    let needle = overlay.menu_search.text.trim().to_lowercase();
    let mut rows = Vec::new();
    for widget in &overlay.widgets {
        if !is_listed(widget) {
            continue;
        }
        let name = widget_name(overlay.game, widget);
        if matches(&needle, &name) {
            rows.push(Row::Widget {
                id: widget.wm_id,
                tile: tile_label(&widget.wm_type, &name),
                shown: widget.wm_wants == Wants::Show,
                name,
            });
        }
    }
    for (wm_type, name_key) in instantiable(overlay.game) {
        let name = crate::settings::t(overlay.game, name_key);
        if matches(&needle, &name) {
            rows.push(Row::Add { wm_type, name });
        }
    }
    rows
}

/// Whether a configured widget gets a row: the menu itself and the app-drawn exclusive windows
/// (settings, the price check, the item check) do not, and neither do unported widget types
/// (EE2's library) that the port cannot draw.
fn is_listed(widget: &Widget) -> bool {
    widget.wm_type != WM_TYPE
        && !app_drawn(&widget.wm_type)
        && (Kind::from_wm_type(&widget.wm_type).is_some() || widget.wm_type == "notepad")
}

/// A case-insensitive substring match, and everything for an empty needle.
fn matches(needle: &str, name: &str) -> bool {
    needle.is_empty() || name.to_lowercase().contains(needle)
}

/// The name a row shows: the config's title, or the widget type's own name when it has none.
/// A stash search also names its type, since its title is the instance's ("Map rolling").
fn widget_name(game: GameId, widget: &Widget) -> String {
    let (title, _) = widget.title_and_icon();
    match widget.wm_type.as_str() {
        stopwatch::WM_TYPE => crate::settings::t(game, "stopwatch.name"),
        super::stash_search::WM_TYPE => title.map_or_else(
            || crate::settings::t(game, "stash_search.name"),
            |title| format!("{} \u{b7} {title}", crate::settings::t(game, "stash_search.name")),
        ),
        delve_grid::WM_TYPE => "Delve grid".to_owned(),
        xp_tracker::WM_TYPE => "XP tracker".to_owned(),
        item_search::WM_TYPE => crate::settings::t(game, "item_search.name"),
        "notepad" => crate::settings::t(game, "notepad.name"),
        _ => title.unwrap_or_else(|| widget.wm_type.clone()),
    }
}

/// The 22 pt tile's letter(s): the mock's `T`, `S`, `I`, `D` and `XP`.
fn tile_label(wm_type: &str, name: &str) -> String {
    match wm_type {
        stopwatch::WM_TYPE => "T".to_owned(),
        super::stash_search::WM_TYPE => "S".to_owned(),
        image_strip::WM_TYPE => "I".to_owned(),
        delve_grid::WM_TYPE => "D".to_owned(),
        xp_tracker::WM_TYPE => "XP".to_owned(),
        "notepad" => "N".to_owned(),
        _ => name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default(),
    }
}

/// The card's body: the `Widgets` section, then the `Add widget` one, each hidden when the
/// filter leaves it empty.
fn body<S: 'static>(rows: &[Row], selected: usize, project: Project<S>) -> El {
    let mut body = col().key("widget-menu-body").pt(6.0).px(8.0).pb(8.0);
    let has_widgets = rows.iter().any(|row| matches!(row, Row::Widget { .. }));
    let first_add = rows.iter().position(|row| matches!(row, Row::Add { .. }));
    if has_widgets {
        body = body.child(section_label("Widgets").key("widget-menu-widgets-header"));
    }
    for (index, entry) in rows.iter().enumerate() {
        if Some(index) == first_add {
            body = body.child(section_label("Add widget").key("widget-menu-add-header").pt(10.0));
        }
        body = match entry {
            Row::Widget { id, name, tile, shown } => {
                body.child(widget_row(*id, name, tile, *shown, index == selected, index, project))
            }
            Row::Add { wm_type, name } => body.child(add_row(wm_type, name, index == selected, project)),
        };
    }
    body
}

/// One widget instance: its tile, name and a right-aligned status dot and `Shown`/`Hidden`.
#[expect(
    clippy::too_many_arguments,
    clippy::fn_params_excessive_bools,
    reason = "a row's cells and its two states (shown, selected) are the mock's own"
)]
fn widget_row<S: 'static>(
    id: u32,
    name: &str,
    tile: &str,
    shown: bool,
    selected: bool,
    index: usize,
    project: Project<S>,
) -> El {
    let key = format!("widget-menu-entry-{id}");
    list_row(&key, selected)
        .h(36.0)
        .focusable(true)
        .role("button")
        .label(name.to_owned())
        .on_press(move |s: &mut S| {
            let overlay = project(s);
            overlay.menu_selection = index;
            overlay.toggle(id);
        })
        .child(icon_tile(tile).key(format!("{key}-tile")))
        .child(
            text(name).key(format!("{key}-title")).font(tokens::type_::BODY).color(tokens::fg()).grow(1.0).truncate(),
        )
        .child(
            row()
                .gap(6.0)
                .items_center()
                .child(
                    status_dot(if shown { tokens::green() } else { Color::WHITE.alpha(0.2) }).key(format!("{key}-dot")),
                )
                .child(
                    text(if shown { "Shown" } else { "Hidden" })
                        .key(format!("{key}-status"))
                        .font(tokens::type_::BODY)
                        .color(if shown { tokens::fg() } else { tokens::fg_muted() }),
                ),
        )
}

/// One "Add widget" entry: the dashed `+` tile and the type's name.
fn add_row<S: 'static>(wm_type: &'static str, name: &str, selected: bool, project: Project<S>) -> El {
    let key = format!("widget-menu-add-{wm_type}");
    list_row(&key, selected)
        .h(34.0)
        .focusable(true)
        .role("button")
        .label(name.to_owned())
        .on_press(move |s: &mut S| {
            let overlay = project(s);
            overlay.create(wm_type);
            overlay.menu_selection = 0;
        })
        .child(plus_tile(&key))
        .child(text(name).key(format!("{key}-label")).font(tokens::type_::BODY).color(tokens::fg_secondary()).grow(1.0))
}

/// The add rows' `+`: a 22 pt tile with a dashed `rgba(255,255,255,0.18)` outline.
fn plus_tile(key: &str) -> El {
    row()
        .key(format!("{key}-plus"))
        .size(22.0, 22.0)
        .radius(6.0)
        .border(1.0, Color::WHITE.alpha(0.18))
        .border_dash(3.0, 2.0)
        .center()
        .child(text("+").font(tokens::type_::BODY).color(tokens::fg_secondary()))
}

/// The footer: the overlay hotkey on the left, then the selected row's action and settings.
fn footer_bar<S: 'static>(overlay: &Overlay, project: Project<S>) -> El {
    let hotkey = overlay.overlay_key.as_deref().unwrap_or("Shift + Space");
    footer(
        "widget-menu-footer",
        Some(
            text(format!("{hotkey} toggles the overlay"))
                .key("widget-menu-footer-note")
                .font(tokens::type_::BODY)
                .color(tokens::fg_secondary()),
        ),
        vec![
            Hint::new("widget-menu-hint-toggle", "Show / hide", "\u{21b5}", true, move |s: &mut S| {
                let overlay = project(s);
                activate(overlay, overlay.menu_selection);
            }),
            Hint::new("widget-menu-hint-settings", "Settings", "Ctrl ,", false, move |s: &mut S| {
                open_settings(project(s));
            }),
        ],
    )
}

/// Enter/the footer hint on the selected row: toggle a widget, or create the add entry.
fn activate(overlay: &mut Overlay, selected: usize) {
    let rows = rows(overlay);
    match rows.get(selected) {
        Some(Row::Widget { id, .. }) => overlay.toggle(*id),
        Some(Row::Add { wm_type, .. }) => {
            overlay.create(wm_type);
            overlay.menu_selection = 0;
        }
        None => {}
    }
}

/// The settings window's existing action: `EditInSettings` is the config's settings widget, and
/// the shell opens the settings window for it (`dispatch::widget_request`).
fn open_settings(overlay: &mut Overlay) {
    let id = overlay.widgets.iter().find(|widget| widget.wm_type == SETTINGS).map_or(0, |widget| widget.wm_id);
    overlay.actions.push(Action::EditInSettings(id));
}

/// `registry.widgets.filter(({ widget }) => widget.instances === 'multi')`, in registry order:
/// `(wmType, trNameKey ?? type)`. EE2's registry has the notepad too.
const fn instantiable(game: GameId) -> &'static [(&'static str, &'static str)] {
    match game {
        GameId::Poe2 => &[
            ("timer", "stopwatch.name"),
            ("stash-search", "stash_search.name"),
            ("image-strip", "image_strip.name"),
            ("notepad", "notepad.name"),
        ],
        GameId::Poe1 => {
            &[("timer", "stopwatch.name"), ("stash-search", "stash_search.name"), ("image-strip", "image_strip.name")]
        }
    }
}
