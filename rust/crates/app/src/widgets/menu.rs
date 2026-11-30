//! The quick bar (`docs/design/screens/08-widget-menu.html`): the widget menu turned command
//! palette, opened by the overlay key.
//!
//! Whatever is typed into its search box is tried as maths first — `1.5k / 3 + 20`,
//! `1d to c`, `450c / 12` — and the result is the first row, copied with Enter. Everything else
//! is found by searching: the `Settings` command, then one row per widget the config has, with
//! the green dot and `Shown`/`Hidden` its `wmWants` picks, and a dashed `+` row per widget type
//! that can be added (`instances: 'multi'`). An empty box lists the recent expressions under
//! those.
//!
//! Enter acts on the selected row: it copies a result (recording the expression in the
//! history), opens settings, toggles a widget (`wm.hide`/`wm.show`), creates one
//! (`wm.create`), or puts a recent expression back in the box. The box is also the price-check
//! paste target (`MAIN->CLIENT::item-text`): pasting item text hands it to the price check, as
//! `WidgetMenu.vue`'s textarea did. Ctrl+, opens the settings window, and the footer names the
//! overlay hotkey.
//!
//! The widget types the "Add widget" section offers are the reference's registry
//! (`widget-registry.ts`) filtered to `instances: 'multi'`, written out here because the port
//! has no component registry.

use rune::tok::TextStyle;
use rune::{Color, El, Key, col, row, text};
use wraex_core::GameId;
use wraex_core::quick_math::{Amount, QuickMathError};

use super::{
    Action, Kind, Overlay, Project, SETTINGS, Wants, Widget, app_drawn, delve_grid, image_strip, item_search,
    stopwatch, xp_tracker,
};
use crate::quick_math;
use crate::theme::ds as tokens;
use crate::ui::ds::{Hint, card, footer, icon_tile, keycap, list_row, section_label, status_dot};

/// `WidgetSpec.type`.
pub const WM_TYPE: &str = "menu";

/// The quick bar's card: 560 pt wide (`docs/design/screens/08-widget-menu.html` draws it 520 in
/// a 600 pt window; the shared 560 pt card keeps the rows' text roomy).
pub const WIDTH: f32 = 560.0;

/// The search box's type: 14/18, as the mock's input.
const SEARCH: TextStyle = TextStyle::new(14.0, 400.0).lh(18.0);
/// The brand tile's `W`: 12/14, weight 700.
const BRAND: TextStyle = TextStyle::new(12.0, 700.0).lh(14.0);
/// The result's value: 20/26 bold, the palette's headline.
const RESULT: TextStyle = TextStyle::new(20.0, 700.0).lh(26.0).features("'tnum' 1");

/// How many recent expressions the empty box lists.
const RECENT: usize = 5;

/// The words the `Settings` command answers to.
const COMMANDS: [&str; 4] = ["settings", "options", "preferences", "config"];

/// The card's own size, which is also the height the menu's scene window uses.
///
/// The rows differ per game (PoE2's config has EE2's XP tracker and its notepad among the add
/// rows), so the height is the card's fixed bars plus the `Settings` command row, one 36 pt
/// widget row and one 34 pt add row per entry. An empty box lists no recent expressions at a
/// scene's start, which is what this accounts for.
pub const fn scene_size(game: GameId) -> (f32, f32) {
    let (widget_rows, add_rows) = match game {
        GameId::Poe2 => (6.0, 4.0),
        GameId::Poe1 => (5.0, 3.0),
    };
    (WIDTH, 34.0_f32.mul_add(add_rows, 36.0_f32.mul_add(widget_rows, 224.0)))
}

/// One row of the palette: the result, the settings command, a widget instance, an "Add widget"
/// entry or a recent expression.
enum Row {
    /// The maths answer the box's text evaluates to, copied with Enter.
    Result(Amount),
    /// `5 +` or `(1 + 2`: an expression the user is still typing. Enter does nothing.
    Pending,
    /// Text that starts like maths but cannot be evaluated (`5 / 0`). Enter does nothing.
    Error(String),
    /// The `Settings` command.
    Settings,
    /// A widget the config has: `wmId`, its display name, its tile letters and whether it shows.
    Widget { id: u32, name: String, tile: String, shown: bool },
    /// A widget type [`instantiable`] offers, and the type `wm.create` gets.
    Add { wm_type: &'static str, name: String },
    /// A submitted expression, which Enter puts back in the box.
    Recent(String),
}

impl Row {
    /// The section heading this row belongs under; the result has none (it is the headline).
    const fn section(&self) -> Option<&'static str> {
        match self {
            Self::Result(_) | Self::Pending | Self::Error(_) => None,
            Self::Settings => Some("Commands"),
            Self::Widget { .. } => Some("Widgets"),
            Self::Add { .. } => Some("Add widget"),
            Self::Recent(_) => Some("Recent"),
        }
    }

    /// The primary footer hint's label for this row.
    const fn hint_label(&self) -> &'static str {
        match self {
            Self::Result(_) | Self::Pending | Self::Error(_) => "Copy",
            Self::Settings => "Open",
            Self::Widget { .. } => "Show / hide",
            Self::Add { .. } => "Add",
            Self::Recent(_) => "Use",
        }
    }
}

/// The quick bar: the search header, the result, commands, widget rows, add rows, recent
/// expressions and the footer.
pub fn view<S: 'static>(overlay: &Overlay, _widget: &Widget, project: Project<S>) -> El {
    let rows = rows(overlay);
    let selected = overlay.menu_selection.min(rows.len().saturating_sub(1));
    card("widget-menu")
        .w(WIDTH)
        .child(header(overlay, project))
        .child(body(overlay, &rows, selected, project))
        .child(footer_bar(&rows, selected, overlay, project))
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

/// The palette's input: typing filters, pasting an item starts its price check, Up/Down move
/// the selection and Enter acts on it. Ctrl+, opens settings. The field takes the keyboard as
/// soon as the palette is shown.
fn search_input<S: 'static>(overlay: &Overlay, project: Project<S>) -> El {
    let placeholder = "Calculate, convert currency, paste an item, or search\u{2026}";
    rune::text_input(&overlay.menu_search, SEARCH)
        .key("widget-menu-paste-input")
        .grow(1.0)
        .min_w(0.0)
        .h(18.0)
        .single_line()
        .fill(Color::TRANSPARENT)
        .caret(tokens::gold(), tokens::gold().alpha(0.35))
        .color(tokens::fg())
        .label("Quick bar")
        .autofocus()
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

/// Whether the box's text starts like maths: a digit, `.`, `(` or `-`. A search that starts
/// with a letter is a search, even when the evaluator could read it as a unit.
fn looks_like_maths(text: &str) -> bool {
    text.trim_start().chars().next().is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | '(' | '-'))
}

/// Whether the `Settings` command answers to `needle`.
fn command_matches(needle: &str) -> bool {
    COMMANDS.iter().any(|command| command.contains(needle))
}

/// The rows the current text leaves, in the palette's order.
fn rows(overlay: &Overlay) -> Vec<Row> {
    let text = overlay.menu_search.text.trim();
    let needle = text.to_lowercase();
    let maths = looks_like_maths(text);
    let mut rows = Vec::new();
    match quick_math::evaluate(text, overlay.rates.as_ref()) {
        Ok(amount) => rows.push(Row::Result(amount)),
        // Mid-expression is not an error yet: the row shows `…` and does nothing.
        Err(QuickMathError::UnexpectedEnd | QuickMathError::UnclosedParen { .. }) if maths => {
            rows.push(Row::Pending);
        }
        Err(error) if maths => rows.push(Row::Error(error.to_string())),
        _ => {}
    }
    // A maths text that evaluates (or nearly does) is not a widget search: Enter was going to
    // copy the result, so the widget rows would only get in the way.
    let maths_takes_over = matches!(rows.first(), Some(Row::Result(_) | Row::Pending));
    if command_matches(&needle) {
        rows.push(Row::Settings);
    }
    if !maths_takes_over {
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
    }
    if text.is_empty() {
        for expression in overlay.math_history.recent(RECENT) {
            rows.push(Row::Recent(expression.to_owned()));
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

/// The card's body: the result, then the `Commands`, `Widgets`, `Add widget` and `Recent`
/// sections, each hidden when the text leaves it empty.
fn body<S: 'static>(overlay: &Overlay, rows: &[Row], selected: usize, project: Project<S>) -> El {
    let mut body = col().key("widget-menu-body").pt(6.0).px(8.0).pb(8.0);
    let mut last_section: Option<&'static str> = None;
    let mut recent_rank = 0_usize;
    for (index, entry) in rows.iter().enumerate() {
        if let Some(section) = entry.section()
            && last_section != Some(section)
        {
            let mut label = section_label(section).key(section_key(section));
            if section == "Add widget" {
                label = label.pt(10.0);
            }
            body = body.child(label);
            last_section = Some(section);
        }
        body = match entry {
            Row::Result(amount) => body.child(result_row(amount, overlay, selected == index, index, project)),
            Row::Pending => body.child(pending_row(selected == index)),
            Row::Error(message) => body.child(error_row(message, selected == index)),
            Row::Settings => body.child(settings_row(selected == index, index, project)),
            Row::Widget { id, name, tile, shown } => {
                body.child(widget_row(*id, name, tile, *shown, selected == index, index, project))
            }
            Row::Add { wm_type, name } => body.child(add_row(wm_type, name, selected == index, project)),
            Row::Recent(expression) => {
                let rank = recent_rank;
                recent_rank = recent_rank.saturating_add(1);
                body.child(recent_row(rank, expression, selected == index, overlay, project))
            }
        };
    }
    body
}

/// The section heading's element key, for the tests and the snapshots.
fn section_key(section: &str) -> &'static str {
    match section {
        "Commands" => "widget-menu-commands-header",
        "Widgets" => "widget-menu-widgets-header",
        "Add widget" => "widget-menu-add-header",
        _ => "widget-menu-recent-header",
    }
}

/// The maths answer: its grouped value and the rate caption under it. Enter copies it.
fn result_row<S: 'static>(amount: &Amount, overlay: &Overlay, selected: bool, index: usize, project: Project<S>) -> El {
    let value = quick_math::format_amount(amount);
    let caption = quick_math::rate_caption(amount, overlay.rates.as_ref(), overlay.now_ms)
        .unwrap_or_else(|| "= result".to_owned());
    let label = value.clone();
    list_row("widget-menu-result-row", selected)
        .h(56.0)
        .px(12.0)
        .focusable(true)
        .role("button")
        .label(label)
        .on_press(move |s: &mut S| activate(project(s), index))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(text(value).key("widget-menu-result").font(RESULT).color(tokens::fg()).truncate())
                .child(
                    text(caption)
                        .key("widget-menu-result-caption")
                        .font(tokens::type_::BODY)
                        .color(tokens::fg_muted())
                        .truncate(),
                ),
        )
}

/// `5 +` or `(1 + 2`: the muted `…` row of an expression still being typed. Enter does nothing.
fn pending_row(selected: bool) -> El {
    list_row("widget-menu-result-row", selected)
        .h(36.0)
        .px(12.0)
        .child(text("\u{2026}").key("widget-menu-result").font(RESULT).color(tokens::fg_muted()))
}

/// Text that starts like maths but does not evaluate: the error in red. Enter does nothing.
fn error_row(message: &str, selected: bool) -> El {
    list_row("widget-menu-result-row", selected)
        .h(36.0)
        .px(12.0)
        .child(text(message).key("widget-menu-result").font(tokens::type_::BODY).color(tokens::red()).truncate())
}

/// The `Settings` command: its tile and name.
fn settings_row<S: 'static>(selected: bool, index: usize, project: Project<S>) -> El {
    let key = "widget-menu-command-settings";
    list_row(key, selected)
        .h(34.0)
        .focusable(true)
        .role("button")
        .label("Settings")
        .on_press(move |s: &mut S| {
            let overlay = project(s);
            overlay.menu_selection = index;
            open_settings(overlay);
        })
        .child(icon_tile("S").key(format!("{key}-tile")))
        .child(
            text("Settings")
                .key(format!("{key}-title"))
                .font(tokens::type_::BODY)
                .color(tokens::fg())
                .grow(1.0)
                .truncate(),
        )
        .child(
            text("Options, preferences, config")
                .key(format!("{key}-subtitle"))
                .font(tokens::type_::BODY)
                .color(tokens::fg_muted()),
        )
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

/// One recent expression: the expression on the left, its current value on the right. Pressing
/// it puts the expression back in the box.
fn recent_row<S: 'static>(rank: usize, expression: &str, selected: bool, overlay: &Overlay, project: Project<S>) -> El {
    let key = format!("widget-menu-recent-{rank}");
    let value = quick_math::evaluate(expression, overlay.rates.as_ref())
        .map(|amount| quick_math::format_amount(&amount))
        .unwrap_or_default();
    let label = expression.to_owned();
    let restored = expression.to_owned();
    list_row(&key, selected)
        .h(34.0)
        .focusable(true)
        .role("button")
        .label(label)
        .on_press(move |s: &mut S| {
            let overlay = project(s);
            overlay.menu_search.replace_text(&restored);
            overlay.menu_selection = 0;
        })
        .child(
            text(expression)
                .key(format!("{key}-expression"))
                .font(tokens::type_::BODY)
                .color(tokens::fg_secondary())
                .grow(1.0)
                .truncate(),
        )
        .child(text(value).key(format!("{key}-value")).font(tokens::type_::BODY).color(tokens::fg_secondary()))
}

/// The footer: the overlay hotkey on the left, then the selected row's action and settings.
fn footer_bar<S: 'static>(rows: &[Row], selected: usize, overlay: &Overlay, project: Project<S>) -> El {
    let hotkey = overlay.overlay_key.as_deref().unwrap_or("Shift + Space");
    let label = rows.get(selected).map_or("Select", Row::hint_label);
    footer(
        "widget-menu-footer",
        Some(
            text(format!("{hotkey} toggles the overlay"))
                .key("widget-menu-footer-note")
                .font(tokens::type_::BODY)
                .color(tokens::fg_secondary()),
        ),
        vec![
            Hint::new("widget-menu-hint-toggle", label, "\u{21b5}", true, move |s: &mut S| {
                let overlay = project(s);
                activate(overlay, overlay.menu_selection);
            }),
            Hint::new("widget-menu-hint-settings", "Settings", "Ctrl ,", false, move |s: &mut S| {
                open_settings(project(s));
            }),
        ],
    )
}

/// Enter/the footer hint on the selected row.
fn activate(overlay: &mut Overlay, selected: usize) {
    let rows = rows(overlay);
    match rows.get(selected) {
        Some(Row::Result(amount)) => submit_result(overlay, amount),
        Some(Row::Settings) => open_settings(overlay),
        Some(Row::Widget { id, .. }) => overlay.toggle(*id),
        Some(Row::Add { wm_type, .. }) => {
            overlay.create(wm_type);
            overlay.menu_selection = 0;
        }
        Some(Row::Recent(expression)) => {
            overlay.menu_search.replace_text(expression);
            overlay.menu_selection = 0;
        }
        Some(Row::Pending | Row::Error(_)) | None => {}
    }
}

/// Enter on a result: record the expression, hand the plain value to the shell's clipboard and
/// clear the box for the next calculation.
fn submit_result(overlay: &mut Overlay, amount: &Amount) {
    let expression = overlay.menu_search.text.trim().to_owned();
    overlay.math_history.push(&expression);
    overlay.actions.push(Action::CopyText(quick_math::copy_text(amount)));
    overlay.menu_search.replace_text("");
    overlay.menu_selection = 0;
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
