//! The overlay widgets' behaviour: what the menu toggles, what the stopwatch counts, what the
//! image strip draws and what the delve grid lays out.
//!
//! Each scene is also in `crate::SCENES` (`widget-menu`, `poe2-widget-stopwatch`, …), so
//! `cargo run -p wraex-app -- --snap out.png --scene widget-menu` renders the same window; these
//! tests drive the handlers and read the element tree.

#![expect(clippy::disallowed_macros, reason = "expected JSON written as literals")]

use std::time::Duration;

use rune::runtime::ElementInfo;
use rune::text::TextSystem;
use rune::{Env, Runtime};
use wraex_core::GameId;

use crate::widgets::item_search::Tab;
use crate::widgets::{self, Action, Kind, Wants};
use crate::{App, quick_math, theme, view};

/// The PoE1 rates the quick-bar tests convert with: 200 chaos to a divine, freshly loaded.
fn poe1_rates() -> quick_math::Rates {
    quick_math::Rates {
        currencies: quick_math::poe1_currencies(Some(200.0)),
        source: "poe.ninja",
        loaded_at_ms: Some(1_700_000_000_000),
    }
}

fn runtime(kind: Kind) -> Runtime<App> {
    runtime_game(GameId::Poe1, kind)
}

fn runtime_game(game: GameId, kind: Kind) -> Runtime<App> {
    runtime_sized(game, kind, widgets::scene_size(game, kind))
}

/// A scene in a window of `size`, for a state whose card is wider than the default's.
fn runtime_sized(game: GameId, kind: Kind, size: (f32, f32)) -> Runtime<App> {
    let text = TextSystem::new(theme::FONTS, theme::FAMILIES);
    let mut runtime = Runtime::with_text(App::widgets_scene(game, kind), view, size, Env::new(true, 1.0), text);
    runtime.poll = Some(|app: &mut App, clock: f64, _tx: &mut rune::Tx| app.poll(clock));
    runtime.frame(0.0);
    runtime
}

fn element<'a>(elements: &'a [ElementInfo], key: &str) -> Option<&'a ElementInfo> {
    elements.iter().find(|element| element.key.as_deref() == Some(key))
}

fn text_of(runtime: &Runtime<App>, key: &str) -> Option<String> {
    let elements = runtime.elements();
    element(&elements, key)?.text.clone()
}

fn click(runtime: &mut Runtime<App>, key: &str) {
    let (x, y) = runtime.find(key).unwrap_or_else(|| panic!("no element keyed `{key}`"));
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(1.0 / 60.0);
}

/// A scene with room to the right of its card, where `Widget.vue`'s actions panel hangs. A
/// scene's window is the card itself (that is what the screenshots crop), so a test that presses
/// the panel's buttons needs a window that also holds the panel.
fn runtime_panel(kind: Kind) -> Runtime<App> {
    let (width, height) = widgets::scene_size(GameId::Poe1, kind);
    runtime_sized(GameId::Poe1, kind, (width + 200.0, height))
}

/// Move the pointer onto an element, which runs `on_hover_change` on the next frame.
fn hover(runtime: &mut Runtime<App>, key: &str) {
    let (x, y) = runtime.find(key).unwrap_or_else(|| panic!("no element keyed `{key}`"));
    runtime.pointer_move(x, y);
    runtime.frame(1.0 / 60.0);
}

fn overlay(runtime: &Runtime<App>) -> &widgets::Overlay {
    runtime.state.widgets.as_ref().expect("a widget scene")
}

fn overlay_mut(runtime: &mut Runtime<App>) -> &mut widgets::Overlay {
    runtime.state.widgets.as_mut().expect("a widget scene")
}

/// The actions the widgets asked the shell for, emptied.
fn actions(runtime: &mut Runtime<App>) -> Vec<Action> {
    overlay_mut(runtime).take_actions()
}

/// The four chrome widgets this module ports (`Kind::ALL` also holds the item and stash searches
/// and EE2's XP tracker, which have their own tests).
const PORTED: [Kind; 4] = [Kind::Menu, Kind::Stopwatch, Kind::ImageStrip, Kind::DelveGrid];

/// Every widget scene renders its card on both games, at the size its screenshot crops.
#[test]
fn every_widget_scene_draws_its_card() {
    for game in [GameId::Poe1, GameId::Poe2] {
        for kind in PORTED {
            let runtime = runtime_game(game, kind);
            let (width, height) = widgets::scene_size(game, kind);
            let key = match kind {
                Kind::Menu => "widget-menu",
                Kind::Stopwatch => "stopwatch-card",
                Kind::ImageStrip => "image-strip",
                Kind::DelveGrid => "delve-grid",
                Kind::ItemSearch => "item-search",
                Kind::StashSearch => "stash-search",
                Kind::XpTracker => "xp-tracker",
            };
            let elements = runtime.elements();
            let card = element(&elements, key).unwrap_or_else(|| panic!("{game:?}/{kind:?}: no `{key}`"));
            assert!(card.rect[2] > 0.0 && card.rect[3] > 0.0, "{game:?}/{kind:?}: {:?}", card.rect);
            // The window is the card: a card a little narrower than the reference leaves a gap
            // at the window's right edge rather than being stretched.
            assert!((card.rect[2] - width).abs() <= 8.0, "{game:?}/{kind:?}: {} vs {width}", card.rect[2]);
            assert!((card.rect[3] - height).abs() <= 8.0, "{game:?}/{kind:?}: {} vs {height}", card.rect[3]);
            assert!(runtime.find("titlebar").is_none(), "{game:?}/{kind:?}: no title bar");
        }
    }
}

/// The command palette lists every widget instance the config has (`menu::skip` only keeps the
/// menu and the app-drawn exclusive windows out), each with its tile and status.
#[test]
fn the_menu_lists_every_widget() {
    let runtime = runtime(Kind::Menu);
    // The default config's overlay widgets: item search, the two stash searches, the cheat
    // sheets and the delve grid. The settings window (the cog upstream), the price check and
    // the item check are app-drawn, and the menu itself is this card.
    let expected = [
        (3, "Item search", "I", "Hidden"),
        (4, "Stash search \u{b7} Map rolling", "S", "Hidden"),
        (5, "Stash search \u{b7} Dump sorting", "S", "Hidden"),
        (8, "Cheat sheets", "I", "Hidden"),
        (9, "Delve grid", "D", "Hidden"),
    ];
    for (id, title, tile, status) in expected {
        let key = format!("widget-menu-entry-{id}");
        assert!(runtime.find(&key).is_some(), "no entry for widget {id}");
        assert_eq!(text_of(&runtime, &format!("{key}-title")).as_deref(), Some(title));
        assert!(runtime.find(&format!("{key}-tile")).is_some(), "the {tile} tile is drawn");
        assert_eq!(text_of(&runtime, &format!("{key}-status")).as_deref(), Some(status));
        assert!(runtime.find(&format!("{key}-dot")).is_some());
    }
    for id in [1, 2, 6, 7] {
        assert!(runtime.find(&format!("widget-menu-entry-{id}")).is_none(), "widget {id} is not a list row");
    }
    // The search/paste box is the header's input, empty.
    assert_eq!(text_of(&runtime, "widget-menu-paste-input").as_deref(), Some(""));
    assert_eq!(text_of(&runtime, "widget-menu-footer-note").as_deref(), Some("Shift + Space toggles the overlay"));
}

/// Pressing a widget row toggles it (`wm.show`/`wm.hide`) and the row stays, its status
/// following. The settings footer hint opens the existing settings action.
#[test]
fn the_menu_toggles_a_widget_and_opens_settings() {
    let mut runtime = runtime(Kind::Menu);
    click(&mut runtime, "widget-menu-entry-8");
    assert_eq!(actions(&mut runtime), vec![Action::Show(8)]);
    assert_eq!(overlay(&runtime).widget(8).map(|widget| widget.wm_wants), Some(Wants::Show));
    assert_eq!(text_of(&runtime, "widget-menu-entry-8-status").as_deref(), Some("Shown"));

    // A shown widget stays listed: the palette shows every instance, not only the hidden ones.
    click(&mut runtime, "widget-menu-entry-8");
    assert_eq!(actions(&mut runtime), vec![Action::Hide(8)]);
    assert_eq!(overlay(&runtime).widget(8).map(|widget| widget.wm_wants), Some(Wants::Hide));
    assert_eq!(text_of(&runtime, "widget-menu-entry-8-status").as_deref(), Some("Hidden"));

    click(&mut runtime, "widget-menu-hint-settings");
    assert_eq!(actions(&mut runtime), vec![Action::EditInSettings(2)], "Ctrl+, opens settings");
}

/// The paste box hands item text to the price check (`MAIN->CLIENT::item-text`) and clears.
#[test]
fn the_menu_paste_box_dispatches_a_price_check() {
    let mut runtime = runtime(Kind::Menu);
    click(&mut runtime, "widget-menu-paste-input");
    runtime.frame(1.0 / 60.0);
    runtime.paste("Rarity: Rare");
    runtime.frame(1.0 / 60.0);
    assert_eq!(actions(&mut runtime), vec![Action::PriceCheck("Rarity: Rare".to_owned())]);
    assert_eq!(text_of(&runtime, "widget-menu-paste-input").as_deref(), Some(""));
}

/// Typing filters both sections by name; a name no row carries empties the card's lists.
#[test]
fn the_menu_search_filters_widgets_and_add_rows() {
    let mut menu = runtime(Kind::Menu);
    click(&mut menu, "widget-menu-paste-input");
    menu.paste("delve");
    menu.frame(1.0 / 60.0);
    assert!(menu.find("widget-menu-entry-9").is_some(), "Delve grid matches");
    assert!(menu.find("widget-menu-entry-3").is_none(), "Item search does not");
    assert!(menu.find("widget-menu-add-timer").is_none(), "no add row matches");

    // "stash": both stash searches, and the add row for a new one.
    let mut stash = runtime(Kind::Menu);
    click(&mut stash, "widget-menu-paste-input");
    stash.paste("stash");
    stash.frame(1.0 / 60.0);
    assert!(stash.find("widget-menu-entry-4").is_some());
    assert!(stash.find("widget-menu-entry-5").is_some());
    assert!(stash.find("widget-menu-add-stash-search").is_some());
    assert!(stash.find("widget-menu-entry-9").is_none());
}

/// ArrowDown/ArrowUp move the selected row and Enter acts on it: a widget row toggles.
#[test]
fn the_menu_arrow_keys_move_the_selection() {
    let mut runtime = runtime(Kind::Menu);
    click(&mut runtime, "widget-menu-paste-input");
    // Empty, the first row is the `Settings` command; the widget rows follow (item search is
    // 3, map rolling 4, dump sorting 5, ...), then the add rows.
    runtime.key(rune::KeyEvent { key: rune::Key::Down, mods: rune::Mods::default() });
    runtime.key(rune::KeyEvent { key: rune::Key::Down, mods: rune::Mods::default() });
    runtime.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    runtime.frame(1.0 / 60.0);
    assert_eq!(actions(&mut runtime), vec![Action::Show(4)], "the second widget row was selected");
}

/// Enter on an "Add widget" row creates that widget (`wm.create`), as the old popover did.
#[test]
fn the_menu_enter_adds_the_selected_widget_type() {
    let mut runtime = runtime(Kind::Menu);
    click(&mut runtime, "widget-menu-paste-input");
    runtime.paste("stopwatch");
    runtime.frame(1.0 / 60.0);
    assert!(runtime.find("widget-menu-add-timer").is_some(), "the add row is the only match");
    runtime.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    runtime.frame(1.0 / 60.0);
    let timer =
        overlay(&runtime).widgets.iter().find(|widget| widget.wm_type == "timer").cloned().expect("the created timer");
    assert_eq!(timer.wm_id, 10, "the config's largest id + 1");
    assert_eq!(timer.wm_wants, Wants::Show, "a new widget shows itself");
    assert_eq!(actions(&mut runtime), vec![Action::Create("timer".to_owned()), Action::Show(10)]);
}

/// Every non-app widget type can be added from the always-visible "Add widget" section.
#[test]
fn the_add_rows_list_the_instantiable_types() {
    let menu = runtime(Kind::Menu);
    assert_eq!(text_of(&menu, "widget-menu-add-timer-label").as_deref(), Some("Stopwatch"));
    assert_eq!(text_of(&menu, "widget-menu-add-stash-search-label").as_deref(), Some("Stash search"));
    assert_eq!(text_of(&menu, "widget-menu-add-image-strip-label").as_deref(), Some("Image strip"));
    assert!(menu.find("widget-menu-add-notepad").is_none(), "PoE1 has no notepad");

    let mut runtime = runtime(Kind::Menu);
    click(&mut runtime, "widget-menu-add-timer");
    assert_eq!(actions(&mut runtime), vec![Action::Create("timer".to_owned()), Action::Show(10)]);
}

/// EE2's add section has its notepad as a fourth entry.
#[test]
fn the_poe2_add_rows_list_the_notepad() {
    let runtime = runtime_game(GameId::Poe2, Kind::Menu);
    assert_eq!(text_of(&runtime, "widget-menu-add-notepad-label").as_deref(), Some("Notepad"));
}

/// The footer's primary hint runs the selected row's action; Ctrl+, opens settings.
#[test]
fn the_menu_footer_hints_act() {
    let mut runtime = runtime(Kind::Menu);
    click(&mut runtime, "widget-menu-paste-input");
    // Empty, the first row is the `Settings` command; one Down selects the first widget.
    runtime.key(rune::KeyEvent { key: rune::Key::Down, mods: rune::Mods::default() });
    click(&mut runtime, "widget-menu-hint-toggle");
    assert_eq!(actions(&mut runtime), vec![Action::Show(3)], "the first widget row shows");

    click(&mut runtime, "widget-menu-paste-input");
    runtime.key(rune::KeyEvent { key: rune::Key::Command(','), mods: rune::Mods::default() });
    runtime.frame(1.0 / 60.0);
    assert_eq!(actions(&mut runtime), vec![Action::EditInSettings(2)]);
}

/// The empty box's primary hint is the selected `Settings` command, which Ctrl+, also opens.
#[test]
fn the_empty_menu_offers_the_settings_command_first() {
    let mut runtime = runtime(Kind::Menu);
    assert!(runtime.find("widget-menu-command-settings").is_some());
    assert_eq!(text_of(&runtime, "widget-menu-hint-toggle-label").as_deref(), Some("Open"));
    click(&mut runtime, "widget-menu-command-settings");
    assert_eq!(actions(&mut runtime), vec![Action::EditInSettings(2)]);
}

/// Typing maths converts with the overlay's rates: the result is the first row, Enter copies
/// the plain value, records the expression and clears the box.
#[test]
fn the_menu_converts_currency_and_copies_the_plain_value() {
    let mut runtime = runtime(Kind::Menu);
    overlay_mut(&mut runtime).rates = Some(poe1_rates());
    overlay_mut(&mut runtime).now_ms = 1_700_000_000_000;
    click(&mut runtime, "widget-menu-paste-input");
    runtime.paste("1d to c");
    runtime.frame(1.0 / 60.0);

    assert_eq!(text_of(&runtime, "widget-menu-result").as_deref(), Some("200 c"));
    assert_eq!(text_of(&runtime, "widget-menu-hint-toggle-label").as_deref(), Some("Copy"), "the result is selected");
    assert_eq!(
        text_of(&runtime, "widget-menu-result-caption").as_deref(),
        Some("1 div = 200 c \u{b7} poe.ninja \u{b7} just now")
    );
    assert!(runtime.find("widget-menu-entry-3").is_none(), "a conversion hides the widget rows");

    runtime.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    runtime.frame(1.0 / 60.0);
    assert_eq!(actions(&mut runtime), vec![Action::CopyText("200".to_owned())]);
    assert_eq!(overlay(&runtime).math_history.recent(5).collect::<Vec<_>>(), ["1d to c"]);
    assert_eq!(text_of(&runtime, "widget-menu-paste-input").as_deref(), Some(""), "the box is cleared");
}

/// `sett` finds the `Settings` command and Enter opens the settings window.
#[test]
fn the_menu_finds_settings_and_opens_it() {
    let mut runtime = runtime(Kind::Menu);
    click(&mut runtime, "widget-menu-paste-input");
    runtime.paste("sett");
    runtime.frame(1.0 / 60.0);
    assert_eq!(text_of(&runtime, "widget-menu-command-settings-title").as_deref(), Some("Settings"));
    assert!(runtime.find("widget-menu-entry-3").is_none(), "no widget matches `sett`");

    runtime.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    runtime.frame(1.0 / 60.0);
    assert_eq!(actions(&mut runtime), vec![Action::EditInSettings(2)]);
}

/// `5 +` is an expression still being typed: a muted `…` row that Enter does nothing with.
#[test]
fn an_unfinished_expression_shows_a_muted_row() {
    let mut runtime = runtime(Kind::Menu);
    click(&mut runtime, "widget-menu-paste-input");
    runtime.paste("5 +");
    runtime.frame(1.0 / 60.0);
    assert_eq!(text_of(&runtime, "widget-menu-result").as_deref(), Some("\u{2026}"));
    assert!(runtime.find("widget-menu-entry-3").is_none(), "a maths text hides the widget rows");

    runtime.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    runtime.frame(1.0 / 60.0);
    assert!(actions(&mut runtime).is_empty(), "Enter on `…` does nothing");
    assert_eq!(overlay(&runtime).math_history.recent(5).count(), 0);
    assert_eq!(text_of(&runtime, "widget-menu-paste-input").as_deref(), Some("5 +"));
}

/// The empty box lists the recent expressions newest first, with their current values; pressing
/// one puts it back in the box.
#[test]
fn the_empty_menu_lists_the_recent_expressions() {
    let mut runtime = runtime(Kind::Menu);
    overlay_mut(&mut runtime).math_history.push("1+1");
    overlay_mut(&mut runtime).math_history.push("2*3");
    runtime.invalidate();
    runtime.frame(1.0 / 60.0);

    assert!(runtime.find("widget-menu-recent-header").is_some());
    assert_eq!(text_of(&runtime, "widget-menu-recent-0-expression").as_deref(), Some("2*3"));
    assert_eq!(text_of(&runtime, "widget-menu-recent-0-value").as_deref(), Some("6"));
    assert_eq!(text_of(&runtime, "widget-menu-recent-1-expression").as_deref(), Some("1+1"));
    assert_eq!(text_of(&runtime, "widget-menu-recent-1-value").as_deref(), Some("2"));

    click(&mut runtime, "widget-menu-recent-0");
    runtime.frame(1.0 / 60.0);
    assert_eq!(text_of(&runtime, "widget-menu-paste-input").as_deref(), Some("2*3"));
    assert_eq!(text_of(&runtime, "widget-menu-result").as_deref(), Some("6"), "the restored expression evaluates");
}

/// The saved snippets of the stash-search widgets: typing an entry's name lists it under
/// `Snippets`, and Enter types its text into the stash search.
#[test]
fn the_menu_lists_a_saved_snippet_and_types_its_text() {
    let mut runtime = runtime(Kind::Menu);
    click(&mut runtime, "widget-menu-paste-input");
    runtime.paste("reflect");
    runtime.frame(1.0 / 60.0);

    assert!(runtime.find("widget-menu-snippets-header").is_some(), "the Snippets heading");
    // Map rolling (widget 4) holds `Reflect` as its second entry (index 1).
    assert_eq!(text_of(&runtime, "widget-menu-snippet-4-1-title").as_deref(), Some("Reflect"));
    assert_eq!(text_of(&runtime, "widget-menu-snippet-4-1-list").as_deref(), Some("Map rolling"));
    assert!(runtime.find("widget-menu-snippet-4-1-text").is_none(), "an unnamed entry's title is its text");
    assert!(runtime.find("widget-menu-entry-4").is_none(), "`reflect` matches no widget name");
    assert_eq!(text_of(&runtime, "widget-menu-hint-toggle-label").as_deref(), Some("Search"));

    runtime.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    runtime.frame(1.0 / 60.0);
    assert_eq!(actions(&mut runtime), vec![Action::StashSearch("Reflect".to_owned())]);
    assert_eq!(text_of(&runtime, "widget-menu-paste-input").as_deref(), Some(""), "the box is cleared");
}

/// A snippet's list title matches too: `rolling` lists all four of "Map rolling"'s searches.
#[test]
fn a_snippet_matches_its_list_title() {
    let mut runtime = runtime(Kind::Menu);
    click(&mut runtime, "widget-menu-paste-input");
    runtime.paste("rolling");
    runtime.frame(1.0 / 60.0);

    for index in 0..4 {
        assert!(runtime.find(&format!("widget-menu-snippet-4-{index}")).is_some(), "Map rolling entry {index}");
    }
    assert!(runtime.find("widget-menu-snippet-4-0-title").is_some());
    assert_eq!(
        text_of(&runtime, "widget-menu-snippet-4-0-title").as_deref(),
        Some("\"Pack Size: +3\""),
        "an unnamed entry shows its text"
    );
    assert!(runtime.find("widget-menu-snippet-5-0").is_none(), "Dump sorting has another title");
}

/// A text that evaluates as maths takes the card over: its snippets are not rows to copy from.
#[test]
fn a_maths_text_shows_no_snippet_rows() {
    let mut runtime = runtime(Kind::Menu);
    click(&mut runtime, "widget-menu-paste-input");
    // `3` is a substring of Map rolling's `"Pack Size: +3"`, but the result wins.
    runtime.paste("3");
    runtime.frame(1.0 / 60.0);
    assert!(runtime.find("widget-menu-result").is_some(), "the maths result");
    assert!(!finds_prefix(&runtime, "widget-menu-snippet-"), "no snippet rows");
    assert!(runtime.find("widget-menu-snippets-header").is_none());
}

/// `save <name> <text>` stores the text in a hidden stash-search widget called `Snippets`; saving
/// the name again replaces its text, and the saved name then finds the snippet in the palette.
#[test]
fn the_menu_saves_a_snippet_and_replaces_it() {
    let mut runtime = runtime(Kind::Menu);
    click(&mut runtime, "widget-menu-paste-input");
    runtime.paste("save maps-good \"!ur|ky\" ");
    runtime.frame(1.0 / 60.0);

    assert_eq!(text_of(&runtime, "widget-menu-save-title").as_deref(), Some("Save snippet \"maps-good\""));
    assert_eq!(text_of(&runtime, "widget-menu-save-text").as_deref(), Some("\"!ur|ky\""));
    assert_eq!(text_of(&runtime, "widget-menu-hint-toggle-label").as_deref(), Some("Save"));
    assert!(runtime.find("widget-menu-entry-4").is_none(), "`save …` hides the other rows");

    runtime.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    runtime.frame(1.0 / 60.0);
    assert_eq!(text_of(&runtime, "widget-menu-paste-input").as_deref(), Some(""), "the box is cleared");
    let snippets = snippets_widget(&runtime);
    assert_eq!(snippets.wm_id, 10, "a new widget, created on first save");
    assert_eq!(snippets.wm_wants, Wants::Hide, "created hidden, so no card pops up");
    assert_eq!(snippets.wm_title, "Snippets");
    let entries = widgets::stash_search::entries(&snippets);
    assert_eq!(entries.len(), 1);
    assert_eq!(
        (entries[0].id, entries[0].name.as_str(), entries[0].text.as_str(), entries[0].hotkey.clone()),
        (1.0, "maps-good", "\"!ur|ky\"", None)
    );
    assert_eq!(
        snippets.config["entries"][0],
        serde_json::json!({ "id": 1.0, "name": "maps-good", "text": "\"!ur|ky\"", "hotkey": null }),
        "the shape `Entry::from_config` reads"
    );
    assert!(overlay(&runtime).config_dirty(), "the shell saves the new snippet");

    // Saving the same name again replaces its text instead of adding a second entry.
    let _created = actions(&mut runtime);
    runtime.paste("save maps-good \"!ur|ky|no\"");
    runtime.frame(1.0 / 60.0);
    runtime.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    runtime.frame(1.0 / 60.0);
    let snippets = snippets_widget(&runtime);
    let entries = widgets::stash_search::entries(&snippets);
    assert_eq!(entries.len(), 1, "one entry, its text replaced");
    assert_eq!((entries[0].id, entries[0].text.as_str()), (1.0, "\"!ur|ky|no\""));

    // The saved name finds it, and Enter types the new text into the stash search.
    let _created = actions(&mut runtime);
    runtime.paste("maps-good");
    runtime.frame(1.0 / 60.0);
    assert!(runtime.find("widget-menu-snippet-10-0").is_some());
    assert_eq!(text_of(&runtime, "widget-menu-snippet-10-0-title").as_deref(), Some("maps-good"));
    assert_eq!(text_of(&runtime, "widget-menu-snippet-10-0-text").as_deref(), Some("\"!ur|ky|no\""));
    assert_eq!(text_of(&runtime, "widget-menu-snippet-10-0-list").as_deref(), Some("\u{b7} Snippets"));
    runtime.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    runtime.frame(1.0 / 60.0);
    assert_eq!(actions(&mut runtime), vec![Action::StashSearch("\"!ur|ky|no\"".to_owned())]);
    assert_eq!(text_of(&runtime, "widget-menu-paste-input").as_deref(), Some(""));
}

/// `save <name>` without a text is only a hint: one muted row that Enter does nothing with.
#[test]
fn a_save_without_a_text_only_shows_a_hint() {
    let mut runtime = runtime(Kind::Menu);
    click(&mut runtime, "widget-menu-paste-input");
    runtime.paste("save maps-good");
    runtime.frame(1.0 / 60.0);

    assert!(runtime.find("widget-menu-save-hint").is_some());
    assert_eq!(text_of(&runtime, "widget-menu-save-hint-text").as_deref(), Some("save <name> <search text>"));
    assert!(runtime.find("widget-menu-save").is_none(), "nothing to save");
    assert!(runtime.find("widget-menu-entry-4").is_none(), "and no other rows");
    runtime.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    runtime.frame(1.0 / 60.0);
    assert!(actions(&mut runtime).is_empty(), "Enter on the hint does nothing");
    assert_eq!(text_of(&runtime, "widget-menu-paste-input").as_deref(), Some("save maps-good"));
}

/// The `Snippets` stash-search widget, once a save created it.
fn snippets_widget(runtime: &Runtime<App>) -> widgets::Widget {
    overlay(runtime)
        .widgets
        .iter()
        .find(|widget| widget.wm_type == widgets::stash_search::WM_TYPE && widget.wm_title == "Snippets")
        .cloned()
        .expect("the Snippets widget")
}

/// Whether any element is keyed with `prefix` (the per-entry rows carry the widget and the
/// entry's index after theirs).
fn finds_prefix(runtime: &Runtime<App>, prefix: &str) -> bool {
    runtime.elements().iter().any(|element| element.key.as_deref().is_some_and(|key| key.starts_with(prefix)))
}

/// `WidgetTimer.vue`: start, tick, pause, reset, on the runtime's clock, and the `paused` badge
/// and `invisible-on-blur` flag that go with each.
#[test]
fn the_stopwatch_counts_up_and_stops() {
    let mut runtime = runtime(Kind::Stopwatch);
    let id = overlay(&runtime).shown;
    assert_eq!(text_of(&runtime, "stopwatch-time-hours").as_deref(), Some("00"));
    assert_eq!(text_of(&runtime, "stopwatch-time-colon-0").as_deref(), Some(":"));
    assert_eq!(text_of(&runtime, "stopwatch-time-minutes").as_deref(), Some("00"));
    assert_eq!(text_of(&runtime, "stopwatch-time-colon-1").as_deref(), Some(":"));
    assert_eq!(text_of(&runtime, "stopwatch-time-seconds").as_deref(), Some("00"));
    assert_eq!(text_of(&runtime, "stopwatch-paused-label").as_deref(), Some("Paused"));
    // The design card always shows its play and reset buttons.
    assert!(runtime.find("stopwatch-controls").is_some());
    assert!(runtime.find("stopwatch-play").is_some());
    assert!(runtime.find("stopwatch-reset").is_some());
    assert!(overlay(&runtime).widget(id).is_some_and(|widget| widget.has_flag("invisible-on-blur")));

    click(&mut runtime, "stopwatch-play");
    assert!(overlay(&runtime).timer(id).expect("the timer").running);
    assert!(
        !overlay(&runtime).widget(id).is_some_and(|widget| widget.has_flag("invisible-on-blur")),
        "it stays while running"
    );
    assert!(runtime.find("stopwatch-paused").is_none());

    // `poll` advances it by the frame's time: one second, then a minute, then an hour.
    runtime.frame(1.0);
    assert_eq!(text_of(&runtime, "stopwatch-time-hours").as_deref(), Some("00"));
    assert_eq!(text_of(&runtime, "stopwatch-time-minutes").as_deref(), Some("00"));
    assert_eq!(text_of(&runtime, "stopwatch-time-seconds").as_deref(), Some("01"));
    runtime.frame(59.0);
    assert_eq!(text_of(&runtime, "stopwatch-time-minutes").as_deref(), Some("01"));
    assert_eq!(text_of(&runtime, "stopwatch-time-seconds").as_deref(), Some("00"));
    runtime.frame(3600.0);
    assert_eq!(text_of(&runtime, "stopwatch-time-hours").as_deref(), Some("01"));
    assert_eq!(text_of(&runtime, "stopwatch-time-minutes").as_deref(), Some("01"));
    assert_eq!(text_of(&runtime, "stopwatch-time-seconds").as_deref(), Some("00"));

    // Pause: the `Paused` badge is back, and the clock stops.
    click(&mut runtime, "stopwatch-pause");
    assert!(!overlay(&runtime).timer(id).expect("the timer").running);
    assert_eq!(text_of(&runtime, "stopwatch-paused-label").as_deref(), Some("Paused"));
    runtime.frame(30.0);
    assert_eq!(text_of(&runtime, "stopwatch-time-hours").as_deref(), Some("01"), "a paused clock does not tick");

    click(&mut runtime, "stopwatch-reset");
    assert_eq!(text_of(&runtime, "stopwatch-time-hours").as_deref(), Some("00"));
    assert_eq!(text_of(&runtime, "stopwatch-time-colon-0").as_deref(), Some(":"));
    assert_eq!(text_of(&runtime, "stopwatch-time-minutes").as_deref(), Some("00"));
    assert_eq!(text_of(&runtime, "stopwatch-time-colon-1").as_deref(), Some(":"));
    assert_eq!(text_of(&runtime, "stopwatch-time-seconds").as_deref(), Some("00"));
    assert!(
        overlay(&runtime).widget(id).is_some_and(|widget| widget.has_flag("invisible-on-blur")),
        "a stopped timer hides with the overlay"
    );
}

/// A running clock asks the window for the frame its next second lands in (`App::poll_with` hands
/// [`widgets::Overlay::next_tick_in`] to Rune's `wake_after`): none while nothing runs, and the
/// remainder of the displayed second while one does.
#[test]
fn a_running_stopwatch_asks_for_its_next_second() {
    let overlay = widgets::Overlay::scene(GameId::Poe1, Kind::Menu);
    assert_eq!(overlay.next_tick_in(0.0), None, "no timer at all");

    let mut overlay = widgets::Overlay::scene(GameId::Poe1, Kind::Stopwatch);
    let id = overlay.shown;
    assert_eq!(overlay.next_tick_in(0.0), None, "a paused clock needs no frame");

    overlay.timer_toggle(id, 0.0);
    // Nothing has advanced it yet, but the clock it is asked about has: a whole second is spent,
    // so the next one is a second away.
    assert_eq!(overlay.next_tick_in(0.0), Some(Duration::from_secs(1)));
    // A quarter of a second in, the displayed second changes in three quarters of one — and the
    // poll reports that second, which is what redraws the card.
    assert!(overlay.poll(1.25), "the displayed second changed");
    assert_eq!(overlay.next_tick_in(1.25), Some(Duration::from_millis(750)));
    assert_eq!(overlay.next_tick_in(1.5), Some(Duration::from_millis(500)), "measured from the clock");

    // A paused clock, and a running one whose widget is hidden, need no frames.
    overlay.timer_toggle(id, 1_500.0);
    assert_eq!(overlay.next_tick_in(1.5), None, "paused");
    overlay.timer_toggle(id, 1_500.0);
    overlay.widget_mut(id).expect("the timer widget").set_wants(Wants::Hide);
    assert_eq!(overlay.next_tick_in(1.5), None, "not drawn");
}

/// A reset while running restarts it at one second (`(isRunning) ? 1000 : 0`), and the hotkeys
/// (`MAIN->CLIENT::widget-action`) start, pause and reset it as the buttons do.
#[test]
fn the_stopwatch_resets_to_one_second_while_running_and_takes_hotkeys() {
    let mut runtime = runtime(Kind::Stopwatch);
    let id = overlay(&runtime).shown;
    overlay_mut(&mut runtime).widget_action(&format!("stopwatch-start-stop:{id}"), 0.0);
    runtime.invalidate();
    runtime.frame(1.0 / 60.0);
    assert!(overlay(&runtime).timer(id).expect("the timer").running);
    runtime.frame(5.0);
    assert_eq!(text_of(&runtime, "stopwatch-time-seconds").as_deref(), Some("05"));

    overlay_mut(&mut runtime).widget_action(&format!("stopwatch-reset:{id}"), 6_000.0);
    runtime.invalidate();
    runtime.frame(1.0 / 60.0);
    assert_eq!(text_of(&runtime, "stopwatch-time-seconds").as_deref(), Some("01"));
    assert!(overlay(&runtime).timer(id).expect("the timer").running, "a reset does not pause it");

    overlay_mut(&mut runtime).widget_action(&format!("stopwatch-start-stop:{id}"), 6_000.0);
    runtime.invalidate();
    runtime.frame(1.0 / 60.0);
    assert!(!overlay(&runtime).timer(id).expect("the timer").running);
}

/// `WidgetImageStrip.vue`: the default "Cheat sheets" strip with `syndicate.jpg` drawn
/// `object-fit: cover`, and the edit mode's title input, remove button and file card.
#[test]
fn the_image_strip_shows_its_configured_images() {
    let mut runtime = runtime_panel(Kind::ImageStrip);
    let id = overlay(&runtime).shown;
    assert_eq!(id, 8, "the default config's image-strip widget");
    assert_eq!(text_of(&runtime, "image-strip-title-text").as_deref(), Some("Cheat sheets"));
    assert_eq!(text_of(&runtime, "image-strip-count").as_deref(), Some("1 image"));
    let elements = runtime.elements();
    let card = element(&elements, "image-strip-image-0").expect("the first image's card");
    assert_eq!([card.rect[2], card.rect[3]], [200.0, 140.0], "the mock's `200 × 140`");
    let picture = element(&elements, "image-strip-picture-0-img").expect("the picture");
    assert_eq!(picture.role, "img");
    assert_eq!(picture.label.as_deref(), Some("/images/syndicate.jpg"));
    // `object-fit: cover`: the 2536 × 695 picture is scaled to the 200 × 140 box's height and
    // centred, so it is wider than the box and the box's clip crops it.
    assert!(picture.rect[2] > 200.0, "{:?}", picture.rect);
    assert!((picture.rect[3] - 140.0).abs() < 1.0, "{:?}", picture.rect);
    assert!(runtime.find("image-strip-image-1").is_none(), "one image");
    assert!(runtime.find("image-strip-choose-file").is_some(), "the design's add tile is always there");

    // Editing: the title becomes an input, and each card gets its remove button and drag handle.
    hover(&mut runtime, "image-strip");
    click(&mut runtime, &format!("widget-{id}-edit"));
    assert_eq!(overlay(&runtime).editing, Some(id));
    assert_eq!(text_of(&runtime, "image-strip-title-input").as_deref(), Some("Cheat sheets"));
    assert!(runtime.find("image-strip-remove-0").is_some());
    assert!(runtime.find("image-strip-drag-0").is_some());

    click(&mut runtime, "image-strip-remove-0");
    runtime.frame(1.0 / 60.0);
    assert_eq!(
        overlay(&runtime).widget(id).map(|widget| widget.config["images"].clone()),
        Some(serde_json::Value::Array(Vec::new()))
    );
    assert!(runtime.find("image-strip-image-0").is_none(), "the image's card is gone");
    assert_eq!(text_of(&runtime, "image-strip-count").as_deref(), Some("0 images"));

    // The add tile (the mock's "Paste or drop an image") asks the shell for a file.
    click(&mut runtime, "image-strip-choose-file");
    assert_eq!(actions(&mut runtime), vec![Action::ImportImage(id)]);
    // As does the footer's `Paste` hint.
    click(&mut runtime, "image-strip-hint-paste");
    assert_eq!(actions(&mut runtime), vec![Action::ImportImage(id)]);
}

/// A strip with two configured images is two cards, and the window has to be as wide as both
/// (the strip is content-sized, like upstream's).
#[test]
fn a_strip_shows_every_configured_image() {
    let mut runtime = runtime_sized(GameId::Poe1, Kind::ImageStrip, (440.0, 400.0));
    let id = overlay(&runtime).shown;
    overlay_mut(&mut runtime).widget_mut(id).expect("the strip").config["images"] =
        serde_json::json!([{ "id": 1, "url": "syndicate.jpg" }, { "id": 2, "url": "dust.png" }]);
    runtime.invalidate();
    runtime.frame(1.0 / 60.0);
    let elements = runtime.elements();
    let first = element(&elements, "image-strip-image-0").expect("the first card");
    let second = element(&elements, "image-strip-image-1").expect("the second card");
    assert_eq!([first.rect[2], first.rect[3]], [200.0, 140.0]);
    assert_eq!(second.rect[0], first.rect[0] + 200.0 + 8.0, "the mock's 8 pt gap");
    assert_eq!(
        element(&elements, "image-strip-picture-1-img").and_then(|picture| picture.label.as_deref()),
        Some("/images/dust.png")
    );
    assert!(runtime.find("image-strip-image-2").is_none());
}

/// The strip's title input writes `config.wmTitle` (`v-model`).
#[test]
fn the_image_strip_title_input_renames_the_widget() {
    let mut runtime = runtime_panel(Kind::ImageStrip);
    let id = overlay(&runtime).shown;
    hover(&mut runtime, "image-strip");
    click(&mut runtime, &format!("widget-{id}-edit"));
    click(&mut runtime, "image-strip-title-input");
    runtime.frame(1.0 / 60.0);
    runtime.key(rune::KeyEvent { key: rune::Key::Command('a'), mods: rune::Mods::default() });
    runtime.frame(1.0 / 60.0);
    runtime.paste("Delve");
    runtime.frame(1.0 / 60.0);
    assert_eq!(overlay(&runtime).widget(id).map(|widget| widget.wm_title.as_str()), Some("Delve"));
}

/// `WidgetDelveGrid.vue`: 9 × 11 cells of the overlay height's size, centred in an 858 × 673
/// box that crops the overflow, and the hotkey toggles the widget (`menu::skip`, so the menu has
/// no button for it).
#[test]
fn the_delve_grid_draws_nine_by_eleven_cells() {
    let mut runtime = runtime(Kind::DelveGrid);
    let metrics = widgets::delve_grid::Metrics::for_overlay(crate::HEIGHT);
    assert_eq!((metrics.width, metrics.height), (858.0, 673.0), "1030 × 808 of a 1080-tall panel");
    assert_eq!(metrics.cell, 81.0);

    let elements = runtime.elements();
    let mut cells = 0;
    for row in 0..9 {
        for column in 0..11 {
            let cell = element(&elements, &format!("delve-grid-cell-{row}-{column}"))
                .unwrap_or_else(|| panic!("no cell {row}/{column}"));
            assert_eq!([cell.rect[2], cell.rect[3]], [81.0, 81.0]);
            cells += 1;
        }
    }
    assert_eq!(cells, 99);
    assert!(element(&elements, "delve-grid-cell-9-0").is_none(), "nine rows");

    // The cells are centred with the overflow they leave: (858 - 891) / 2 and (673 - 729) / 2.
    let card = element(&elements, "delve-grid-box").expect("the box");
    assert_eq!([card.rect[2], card.rect[3]], [858.0, 673.0]);
    let first = element(&elements, "delve-grid-cell-0-0").expect("the first cell");
    assert_eq!(first.rect[0] - card.rect[0], -16.5);
    assert_eq!(first.rect[1] - card.rect[1], -28.0);

    // The design's pill under the grid names the configured hotkey (none in the default
    // config, so the mock's own word) and pressing it hides the widget.
    let root = element(&elements, "delve-grid").expect("the card");
    assert_eq!(root.rect[3], 673.0 + 14.0 + 30.0);
    assert_eq!(text_of(&runtime, "delve-grid-hint-label").as_deref(), Some("Delve chart grid ·"));
    assert_eq!(text_of(&runtime, "delve-grid-hint-key-label").as_deref(), Some("hotkey"));
    assert_eq!(text_of(&runtime, "delve-grid-hint-tail").as_deref(), Some("hides it"));

    // Its hotkey (`widget-action` target `delve-grid`) shows and hides it.
    let id = overlay(&runtime).shown;
    assert!(overlay(&runtime).widget(id).is_some_and(|widget| widget.has_flag("hide-on-focus")), "`hide-on-focus`");
    overlay_mut(&mut runtime).widget_action("delve-grid", 0.0);
    assert_eq!(overlay(&runtime).widget(id).map(|widget| widget.wm_wants), Some(Wants::Hide));
    overlay_mut(&mut runtime).widget_action("delve-grid", 0.0);
    assert_eq!(overlay(&runtime).widget(id).map(|widget| widget.wm_wants), Some(Wants::Show));

    // The pill is the same toggle.
    click(&mut runtime, "delve-grid-hint");
    assert_eq!(overlay(&runtime).widget(id).map(|widget| widget.wm_wants), Some(Wants::Hide));
}

/// `Widget.vue`'s hover panel: `hide`, `edit` and `delete` as the widget allows them, and
/// `delete` removes the widget (`wm.remove`). Moving is the card's own drag, not a panel entry.
#[test]
fn the_widgets_hover_panel_offers_its_actions() {
    let mut runtime = runtime_panel(Kind::Stopwatch);
    let id = overlay(&runtime).shown;
    assert!(runtime.find(&format!("widget-{id}-panel")).is_none(), "hidden while the pointer is away");

    hover(&mut runtime, "stopwatch");
    assert_eq!(overlay(&runtime).hover, Some(id));
    // `WidgetTimer.vue` is `hideable: false` and edits in the settings window.
    assert_eq!(text_of(&runtime, &format!("widget-{id}-edit-label")).as_deref(), Some("Edit"));
    assert_eq!(text_of(&runtime, &format!("widget-{id}-delete-label")).as_deref(), Some("Delete"));
    assert!(runtime.find(&format!("widget-{id}-hide")).is_none());
    assert!(runtime.find(&format!("widget-{id}-move")).is_none(), "the card itself drags");

    // `edit` on a widget without inline editing opens the settings window on it.
    click(&mut runtime, &format!("widget-{id}-edit"));
    // `wm.setFlag(settings, …)` then `wm.show(settings)`: the show is the recorded manager call,
    // and `EditInSettings` is the port's note of which widget the settings window was pointed at.
    assert_eq!(actions(&mut runtime), vec![Action::Show(2), Action::EditInSettings(id)]);

    click(&mut runtime, &format!("widget-{id}-delete"));
    assert!(overlay(&runtime).widget(id).is_none(), "removed");
    assert_eq!(actions(&mut runtime), vec![Action::Remove(id)]);
}

/// The image strip's panel has `hide` and edits inline; the delve grid's is `hide` only
/// (`readonly`, `removable: false`), and neither has a `move` entry any more.
#[test]
fn the_panel_follows_each_widgets_props() {
    let mut strip = runtime_panel(Kind::ImageStrip);
    hover(&mut strip, "image-strip");
    let id = overlay(&strip).shown;
    assert!(strip.find(&format!("widget-{id}-hide")).is_some());
    assert!(strip.find(&format!("widget-{id}-edit")).is_some());
    assert!(strip.find(&format!("widget-{id}-move")).is_none());
    assert!(strip.find(&format!("widget-{id}-delete")).is_some());
    click(&mut strip, &format!("widget-{id}-hide"));
    assert_eq!(actions(&mut strip), vec![Action::Hide(id)]);

    let mut grid = runtime_panel(Kind::DelveGrid);
    hover(&mut grid, "delve-grid");
    let id = overlay(&grid).shown;
    assert!(grid.find(&format!("widget-{id}-hide")).is_some());
    assert!(grid.find(&format!("widget-{id}-edit")).is_none(), "readonly");
    assert!(grid.find(&format!("widget-{id}-move")).is_none());
    assert!(grid.find(&format!("widget-{id}-delete")).is_none(), "`removable: false`");
}

/// Dragging the stopwatch's card (anywhere but its own controls) moves the widget the way a
/// window moves: the pointer's travel becomes the card's top-left, the card dims, and the
/// release is one config save.
#[test]
fn dragging_the_stopwatch_card_moves_it_and_asks_to_save() {
    let mut runtime = runtime_sized(GameId::Poe1, Kind::Stopwatch, (1600.0, 1200.0));
    // A scene's window is its card; the drag maths needs the overlay the anchor is a percentage
    // of, which a live window has.
    overlay_mut(&mut runtime).size = (1600.0, 1200.0);
    let id = overlay(&runtime).shown;
    let (x, y) = runtime.find("stopwatch-time").expect("the clock");
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.frame(1.0 / 60.0);
    assert_eq!(overlay(&runtime).moving, None, "a plain press only raises the card");
    overlay_mut(&mut runtime).take_config_dirty(); // the press's `bringToTop`

    // Under the 4 pt threshold the card stays put.
    runtime.pointer_move(x + 2.0, y + 1.0);
    runtime.frame(1.0 / 60.0);
    assert_eq!(overlay(&runtime).moving, None);
    assert_eq!(overlay(&runtime).widget(id).unwrap().anchor(), (50.0, 50.0));

    // Past it, the card follows the pointer: 653.5 + 200 and 575 + 150, centre 1000 × 750 of
    // the 1600 × 1200 overlay.
    runtime.pointer_move(x + 200.0, y + 150.0);
    runtime.frame(1.0 / 60.0);
    assert_eq!(overlay(&runtime).moving, Some(id), "`Widget.vue`'s `isMoving`");
    assert_eq!(overlay(&runtime).widget(id).unwrap().anchor_pos(), "cc");
    assert_eq!(overlay(&runtime).widget(id).unwrap().anchor(), (62.5, 62.5));
    let elements = runtime.elements();
    assert!(
        element(&elements, &format!("widget-{id}")).is_some_and(|frame| frame.opacity < 1.0),
        "`opacity-75` starts as the drag does"
    );
    settle(&mut runtime);
    let elements = runtime.elements();
    let frame = element(&elements, &format!("widget-{id}")).expect("the card's frame");
    assert!((frame.opacity - 0.75).abs() < 0.01, "`opacity-75` while dragged: {}", frame.opacity);

    runtime.pointer_up(x + 200.0, y + 150.0);
    runtime.frame(1.0 / 60.0);
    assert_eq!(overlay(&runtime).moving, None, "the drag ended");
    assert!(overlay_mut(&mut runtime).take_config_dirty(), "the shell has a new anchor to save");
    assert!(!overlay(&runtime).config_dirty(), "one save per gesture");
}

/// A click on the card, or a wobble under the threshold, only raises it: the anchor stays as the
/// config has it, `pos` included, even where a drag would pick another one.
#[test]
fn clicking_the_card_only_raises_it() {
    let mut runtime = runtime_sized(GameId::Poe1, Kind::Stopwatch, (800.0, 600.0));
    overlay_mut(&mut runtime).size = (800.0, 600.0);
    let id = overlay(&runtime).shown;
    // `tl` at the left third's middle height: a drag would write `cl` here.
    overlay_mut(&mut runtime).widget_mut(id).unwrap().set_anchor("tl", 3.0, 40.0);
    runtime.frame(1.0 / 60.0);
    let before = (overlay(&runtime).widget(id).unwrap().anchor_pos(), overlay(&runtime).widget(id).unwrap().anchor());
    let (x, y) = runtime.find("stopwatch-time").expect("the clock");
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.frame(1.0 / 60.0);
    runtime.pointer_move(x + 2.0, y + 1.0);
    runtime.frame(1.0 / 60.0);
    runtime.pointer_up(x + 2.0, y + 1.0);
    runtime.frame(1.0 / 60.0);
    assert_eq!(overlay(&runtime).moving, None);
    assert_eq!(
        (overlay(&runtime).widget(id).unwrap().anchor_pos(), overlay(&runtime).widget(id).unwrap().anchor()),
        before,
        "a click does not move the card"
    );
}

/// The stopwatch's own button keeps its press: a click there runs it and never starts a card
/// drag (Rune hands a press to the deepest element with a handler).
#[test]
fn a_press_on_the_stopwatchs_button_does_not_drag_the_card() {
    let mut runtime = runtime_sized(GameId::Poe1, Kind::Stopwatch, (800.0, 600.0));
    overlay_mut(&mut runtime).size = (800.0, 600.0);
    let id = overlay(&runtime).shown;
    let before = (overlay(&runtime).widget(id).unwrap().anchor_pos(), overlay(&runtime).widget(id).unwrap().anchor());
    let (x, y) = runtime.find("stopwatch-play").expect("the play button");
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.frame(1.0 / 60.0);
    runtime.pointer_up(x, y);
    runtime.frame(1.0 / 60.0);
    assert!(overlay(&runtime).timer(id).expect("the timer").running, "the button ran");
    assert_eq!(overlay(&runtime).moving, None);
    assert_eq!(
        (overlay(&runtime).widget(id).unwrap().anchor_pos(), overlay(&runtime).widget(id).unwrap().anchor()),
        before,
        "the card did not move"
    );
}

/// The gesture behind the frame: `drag_start` keeps the press's anchor, `drag_move` waits for
/// the pointer to travel past the threshold and then follows it, and `drag_end` either restores
/// the anchor (cancelled) or asks the shell to save the new one.
#[test]
fn the_card_drag_writes_the_anchor_and_asks_to_save() {
    let mut app = App::widgets_scene(GameId::Poe1, Kind::Stopwatch);
    let overlay = app.widgets.as_mut().expect("a widget scene");
    let id = overlay.shown;
    let card = widgets::scene_size(GameId::Poe1, Kind::Stopwatch);
    let before = (overlay.widget(id).expect("the timer").anchor_pos(), overlay.widget(id).unwrap().anchor());
    overlay.size = (1600.0, 1200.0);

    overlay.drag_start(id, card);
    assert_eq!(overlay.moving, None, "a press raises without moving the card yet");
    assert!(overlay.take_config_dirty(), "the press raised the widget (`bringToTop`)");

    // Under the threshold: still a click.
    assert!(!overlay.drag_move(id, (2.0, 1.0)));
    assert_eq!(overlay.moving, None);
    assert_eq!((overlay.widget(id).unwrap().anchor_pos(), overlay.widget(id).unwrap().anchor()), before);

    assert!(overlay.drag_move(id, (200.0, 150.0)));
    assert_eq!(overlay.moving, Some(id), "`Widget.vue`'s `isMoving`");
    assert_eq!(overlay.widget(id).unwrap().anchor_pos(), "cc");
    assert_eq!(overlay.widget(id).unwrap().anchor(), (62.5, 62.5));

    // A cancelled drag (Rune takes the pointer away) is not a move.
    overlay.drag_end(id, (200.0, 150.0), true);
    assert_eq!(overlay.moving, None);
    assert_eq!(
        (overlay.widget(id).unwrap().anchor_pos(), overlay.widget(id).unwrap().anchor()),
        before,
        "a cancelled gesture restores the anchor"
    );
    assert!(!overlay.config_dirty());

    // A released one keeps the place, every frame of the drag.
    overlay.drag_start(id, card);
    overlay.drag_move(id, (200.0, 150.0));
    overlay.drag_end(id, (200.0, 150.0), false);
    assert_eq!(overlay.widget(id).unwrap().anchor(), (62.5, 62.5));
    assert!(overlay.take_config_dirty(), "the shell has a new anchor to save");
    assert!(!overlay.config_dirty(), "one save per gesture");
}

/// `OverlayWindow.vue`'s `bringToTop`: the pressed widget gets one `wmZorder` above the topmost
/// numbered one, an already-topmost one is left alone (upstream returns early), and an exclusive
/// widget keeps its own place. Every change is what the shell saves.
#[test]
fn pressing_a_widget_raises_it_and_marks_the_config() {
    let mut app = App::widgets_scene(GameId::Poe1, Kind::Menu);
    let overlay = app.widgets.as_mut().expect("a widget scene");
    let menu = overlay.shown;
    let strip = overlay
        .widgets
        .iter()
        .find(|widget| widget.wm_type == Kind::ImageStrip.wm_type())
        .expect("the config's image strip")
        .wm_id;
    let settings = overlay
        .widgets
        .iter()
        .find(|widget| widget.wm_type == widgets::SETTINGS)
        .expect("the config's settings widget")
        .wm_id;
    assert_eq!(overlay.widget(menu).unwrap().zorder(), Some(1.0), "the menu's own zorder");
    assert_eq!(overlay.widget(strip).unwrap().zorder(), None, "CSS `auto`");

    // `wm.show` does not raise; `Widget.vue`'s mousedown does.
    overlay.show(strip);
    overlay.take_actions();
    assert!(!overlay.config_dirty());
    overlay.bring_to_top(strip);
    assert_eq!(overlay.widget(strip).unwrap().zorder(), Some(2.0));
    assert!(overlay.take_config_dirty(), "the shell saves the new paint order");

    overlay.bring_to_top(strip);
    assert!(!overlay.config_dirty(), "already the topmost: nothing to save");
    overlay.bring_to_top(menu);
    assert_eq!(overlay.widget(menu).unwrap().zorder(), Some(3.0), "the lower card came to the front");
    assert!(overlay.take_config_dirty(), "the menu's new order is saved");

    // `wmZorder: 'exclusive'` already wins the whole overlay.
    overlay.bring_to_top(settings);
    assert_eq!(overlay.widget(settings).unwrap().zorder(), None, "not a number");
    assert!(!overlay.config_dirty());
}

/// Let animated values (a layout change's spring) land: the first frame only starts them.
fn settle(runtime: &mut Runtime<App>) {
    for _ in 0..60 {
        runtime.frame(1.0 / 60.0);
    }
}

/// Focus a field and paste `text` over its contents.
fn type_query(runtime: &mut Runtime<App>, key: &str, text: &str) {
    click(runtime, key);
    runtime.key(rune::KeyEvent { key: rune::Key::Command('a'), mods: rune::Mods::default() });
    runtime.frame(1.0 / 60.0);
    for ch in text.chars() {
        runtime.key(rune::KeyEvent { key: rune::Key::Text(ch.to_string()), mods: rune::Mods::default() });
    }
    // The keys land in the field over the next frames, and the card grows around the results;
    // let the layout land before a press reads its rect.
    settle(runtime);
}

/// Press a key on the focused widget and let the frame commit.
fn press(runtime: &mut Runtime<App>, key: rune::Key) {
    runtime.key(rune::KeyEvent { key, mods: rune::Mods::default() });
    runtime.frame(1.0 / 60.0);
}

/// The highlighted result row, for the item search's `↑`/`↓`.
fn highlight(runtime: &Runtime<App>) -> Option<usize> {
    overlay(runtime).item_search.as_ref().and_then(|state| state.highlight)
}

/// The design's footer `Edit` hint opens the stash search's settings page.
#[test]
fn the_stash_search_footer_opens_settings() {
    let mut runtime = runtime(Kind::StashSearch);
    let id = overlay(&runtime).shown;
    assert_eq!(text_of(&runtime, "stash-search-footer-label").as_deref(), Some("Types it into the stash search"));
    click(&mut runtime, "stash-search-hint-edit");
    assert_eq!(actions(&mut runtime), vec![Action::Show(2), Action::EditInSettings(id)]);
}

/// `WidgetStashSearch.vue`: the config's entries as buttons, one `CLIENT->MAIN::user-action` per
/// press, and the "Keys" switch only when an entry has a hotkey.
#[test]
fn the_stash_search_buttons_send_their_text() {
    let mut runtime = runtime(Kind::StashSearch);
    assert_eq!(text_of(&runtime, "stash-search-title").as_deref(), Some("Map rolling"));
    assert_eq!(text_of(&runtime, "stash-search-entry-0-text").as_deref(), Some("\"Pack Size: +3\""));
    assert_eq!(text_of(&runtime, "stash-search-entry-3-text").as_deref(), Some("\"Cannot Leech Mana\""));
    // `hasHotkeys`: the default entries carry none, so the switch is not drawn.
    assert!(runtime.find("stash-search-keys").is_none());

    // One press is one action, with the entry's exact text.
    click(&mut runtime, "stash-search-entry-0");
    assert_eq!(actions(&mut runtime), [Action::StashSearch("\"Pack Size: +3\"".to_owned())]);
    assert!(actions(&mut runtime).is_empty(), "nothing runs by itself");

    // A hotkey label shows the switch; it hides the labels when it is off. The entries are the
    // widget's own config object, which is what the settings window's editor writes.
    let id = overlay(&runtime).shown;
    if let Some(widget) = overlay_mut(&mut runtime).widget_mut(id)
        && let serde_json::Value::Object(object) = &mut widget.config
        && let Some(serde_json::Value::Array(entries)) = object.get_mut("entries")
        && let Some(serde_json::Value::Object(entry)) = entries.first_mut()
    {
        entry.insert("hotkey".to_owned(), serde_json::Value::String("Ctrl+Shift+1".to_owned()));
    }
    // A press re-runs the view, which is what draws from the edited config.
    click(&mut runtime, "stash-search-entry-3");
    assert_eq!(actions(&mut runtime), [Action::StashSearch("\"Cannot Leech Mana\"".to_owned())]);
    assert!(runtime.find("stash-search-keys").is_some(), "the Keys switch");
    assert_eq!(text_of(&runtime, "stash-search-entry-0-hotkey-text").as_deref(), Some("Ctrl+Shift+1"));
    // The card grows to fit the switch; Rune springs the layout change, so let it land.
    settle(&mut runtime);
    assert_eq!(text_of(&runtime, "stash-search-title").as_deref(), Some("Map rolling"));
    click(&mut runtime, "stash-search-keys");
    assert_eq!(overlay(&runtime).shown_widget().unwrap().config["enableHotkeys"], serde_json::Value::Bool(false));
    assert!(runtime.find("stash-search-entry-0-hotkey").is_none(), "the labels follow the switch");
    click(&mut runtime, "stash-search-keys");
    assert!(runtime.find("stash-search-entry-0-hotkey").is_some());
}

/// `WidgetItemSearch.vue` on APT: the gem tab's list is empty at this pin, the Replicas tab
/// finds a replica, and pressing its strip entry reopens the price check on the virtual item.
#[test]
fn the_item_search_prices_a_picked_replica() {
    let mut runtime = runtime(Kind::ItemSearch);
    // APT opens on the gem tab, which has no names at this pin: the query finds nothing.
    type_query(&mut runtime, "item-search-input", "headhunter");
    assert_eq!(
        text_of(&runtime, "item-search-not-found-label").as_deref(),
        Some("No items found."),
        "the gem tab is empty"
    );
    // The design's segmented control: short names, no `Heist target:` label.
    assert_eq!(text_of(&runtime, "item-search-tab-gem-label").as_deref(), Some("Gems"));
    assert_eq!(text_of(&runtime, "item-search-tab-replica-label").as_deref(), Some("Replicas"));

    // The tab press itself is the same handler the button runs; `update` re-runs the view as a
    // press does, without a click landing on a result that is still sliding into place.
    click(&mut runtime, "item-search-tab-replica");
    settle(&mut runtime);
    assert_eq!(text_of(&runtime, "item-search-result-0-name-text").as_deref(), Some("Replica Headhunter"));
    assert_eq!(text_of(&runtime, "item-search-count").as_deref(), Some("1 replica"));

    click(&mut runtime, "item-search-result-0-star");
    settle(&mut runtime);
    // The query stays, and the starred pick joins the pill row with its price.
    assert_eq!(text_of(&runtime, "item-search-input").as_deref(), Some("headhunter"));
    assert_eq!(text_of(&runtime, "item-search-selected-0-name").as_deref(), Some("Replica Headhunter"));
    // The recorded poe.ninja blob prices it at six divines.
    assert_eq!(text_of(&runtime, "item-search-price-min").as_deref(), Some("6"));
    let elements = runtime.elements();
    let currency = element(&elements, "item-search-price-currency-icon").expect("the divine's art");
    assert_eq!(currency.role, "img");
    assert_eq!(currency.label.as_deref(), Some("/images/divine.png"));

    // `selectedItemClick`: the app reopens the price check on the virtual item.
    click(&mut runtime, "item-search-selected-0");
    settle(&mut runtime);
    assert!(
        runtime
            .state
            .widgets
            .as_ref()
            .is_none_or(|overlay| { overlay.shown_widget().is_some_and(|widget| widget.wm_wants == Wants::Hide) }),
        "the price check replaced the widget"
    );
    let item = runtime.state.price_check.item().expect("the virtual item");
    assert_eq!(item.info().name, "Replica Headhunter");
    assert_eq!(item.raw_text, "VIRTUAL_ITEM");
    assert_eq!(item.rarity, Some(wraex_core::Rarity::Unique));
    assert_eq!(text_of(&runtime, "filter-name-text").as_deref(), Some("Replica Headhunter"));
}

/// EE2's copy: a query lists the base types, a unique's row names its base beside it, and the
/// strip entry opens the PoE2 price check on the virtual item.
#[test]
fn the_poe2_item_search_prices_a_picked_unique() {
    let mut runtime = runtime_game(GameId::Poe2, Kind::ItemSearch);
    assert_eq!(text_of(&runtime, "item-search-tab-gem-label").as_deref(), Some("Gems"));
    assert_eq!(text_of(&runtime, "item-search-tab-unique-label").as_deref(), Some("Uniques"));
    assert_eq!(text_of(&runtime, "item-search-tab-base_item-label").as_deref(), Some("Bases"));

    // The base-item tab is the one it opens on.
    type_query(&mut runtime, "item-search-input", "divine orb");
    assert_eq!(text_of(&runtime, "item-search-result-0-name-text").as_deref(), Some("Divine Orb"));

    // The unique tab: a unique's row names its base beside it (`item.name + ' ' + item.unique.base`).
    runtime.update(|app, _tx| {
        app.item_search(|state| {
            state.set_tab(Tab::Unique);
            state.set_query("Mageblood");
        });
    });
    settle(&mut runtime);
    // The design puts the unique's base on the muted second line.
    assert_eq!(text_of(&runtime, "item-search-result-0-name-text").as_deref(), Some("Mageblood"));
    assert_eq!(text_of(&runtime, "item-search-result-0-subtitle").as_deref(), Some("Utility Belt"));

    click(&mut runtime, "item-search-result-0-star");
    settle(&mut runtime);
    assert_eq!(text_of(&runtime, "item-search-selected-0-name").as_deref(), Some("Mageblood"));
    // The screenshots' recorded price database has no uniques, so it shows the reference's `?`.
    assert_eq!(text_of(&runtime, "item-search-price-min").as_deref(), Some("?"));
    assert!(runtime.find("item-search-price-currency-icon").is_none(), "no currency to draw");

    // Pressing the strip entry reopens the PoE2 price check on the virtual item.
    click(&mut runtime, "item-search-selected-0");
    settle(&mut runtime);
    let check = runtime.state.poe2.as_ref().expect("the PoE2 price check");
    let item = check.item().expect("the virtual item");
    assert_eq!(item.info().name.as_deref(), Some("Mageblood"));
    assert_eq!(item.raw_text, "VIRTUAL_ITEM");
    assert_eq!(text_of(&runtime, "filter-name-text").as_deref(), Some("Mageblood"));
}

/// The design's keyboard: `↑`/`↓` walk the results, `↵` stars (and unstars) the highlighted one,
/// and `Ctrl ⌫` resets the query and the starred strip.
#[test]
fn the_item_search_keys_walk_star_and_reset() {
    let mut runtime = runtime_game(GameId::Poe2, Kind::ItemSearch);
    type_query(&mut runtime, "item-search-input", "divine");
    assert_eq!(highlight(&runtime), Some(0), "a fresh result list highlights its first row");

    press(&mut runtime, rune::Key::Down);
    assert_eq!(highlight(&runtime), Some(1));
    press(&mut runtime, rune::Key::Up);
    assert_eq!(highlight(&runtime), Some(0));

    press(&mut runtime, rune::Key::Enter);
    settle(&mut runtime);
    assert_eq!(text_of(&runtime, "item-search-input").as_deref(), Some("divine"), "the query stays");
    assert_eq!(text_of(&runtime, "item-search-selected-0-name").as_deref(), Some("Divine Crown"));

    // A second Enter unstars the same row.
    press(&mut runtime, rune::Key::Enter);
    settle(&mut runtime);
    assert!(runtime.find("item-search-selected-0").is_none(), "unstarred");

    // `Ctrl ⌫` clears the query, the results and the starred strip in one go.
    press(&mut runtime, rune::Key::Enter);
    settle(&mut runtime);
    assert!(runtime.find("item-search-selected-0").is_some());
    runtime.key(rune::KeyEvent { key: rune::Key::Backspace, mods: rune::Mods { ctrl: true, ..rune::Mods::default() } });
    settle(&mut runtime);
    assert_eq!(text_of(&runtime, "item-search-input").as_deref(), Some(""));
    assert_eq!(text_of(&runtime, "item-search-count").as_deref(), Some("0 bases"));
    assert!(runtime.find("item-search-selected-0").is_none());
}

/// The card's footer hints do what their keys do: `Star` stars the highlighted row, `Reset`
/// clears the search.
#[test]
fn the_item_search_footer_hints_star_and_reset() {
    // `divine` matches three base items, so the card is taller than the scene's window; the
    // footer has to be inside the window for its press to land.
    let mut runtime = runtime_sized(GameId::Poe2, Kind::ItemSearch, (500.0, 320.0));
    type_query(&mut runtime, "item-search-input", "divine");
    assert_eq!(text_of(&runtime, "item-search-footer-label").as_deref(), Some("poe.ninja prices"));

    click(&mut runtime, "item-search-hint-star");
    settle(&mut runtime);
    assert_eq!(text_of(&runtime, "item-search-selected-0-name").as_deref(), Some("Divine Crown"));

    click(&mut runtime, "item-search-hint-reset");
    settle(&mut runtime);
    assert_eq!(text_of(&runtime, "item-search-input").as_deref(), Some(""));
    assert!(runtime.find("item-search-selected-0").is_none());
}

/// `WidgetXpTracker.vue`: the scene's fixed level 72 / area 80 state prints a `98.3%`
/// penalty, `Over ideal -1`, the untested-range asterisk, and the level in its input.
#[test]
fn the_xp_tracker_shows_the_logs_levels_and_penalty() {
    let runtime = runtime_game(GameId::Poe2, Kind::XpTracker);
    assert_eq!(text_of(&runtime, "xp-tracker-level").as_deref(), Some("72"));
    assert_eq!(text_of(&runtime, "xp-tracker-level-label").as_deref(), Some("Level"));
    assert_eq!(text_of(&runtime, "xp-tracker-exp-label").as_deref(), Some("Experience"));
    assert_eq!(text_of(&runtime, "xp-tracker-exp-value").as_deref(), Some("98.3%*"));
    assert_eq!(text_of(&runtime, "xp-tracker-over-label").as_deref(), Some("Over ideal"));
    assert_eq!(text_of(&runtime, "xp-tracker-over-value").as_deref(), Some("-1"));

    // The design's card (the mock's 8/14 padding and two-line columns), measured at 206.4 × 60.
    let elements = runtime.elements();
    let card = element(&elements, "xp-tracker").expect("the card");
    assert!((card.rect[2] - 206.375).abs() <= 2.0, "width {}", card.rect[2]);
    assert!((card.rect[3] - 60.0).abs() <= 2.0, "height {}", card.rect[3]);

    // APT has no experience tracker, so its scenes cannot open one.
    assert!(widgets::scene("widget-xp-tracker").is_none(), "PoE1 has no client-log widget");
    assert!(widgets::scene("poe2-widget-xp-tracker").is_some());
}
