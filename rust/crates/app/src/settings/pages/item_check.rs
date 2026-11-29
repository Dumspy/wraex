//! `web/item-check/settings-item-check.vue`: the item check's hotkeys, and EE2's "Find same
//! price" choice.

use rune::El;
use wraex_core::GameId;

use crate::settings::pages::hotkeys::{SingleRow, single_row};
use crate::settings::pages::{SelectField, is_english, page, select_row, tr};
use crate::settings::{Field, Project, Settings};
use crate::ui;

pub fn view<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let mut rows = page("page-item-check");

    for (key, label_key, field) in [
        ("item-check-wiki", "item.open_on_wiki", Field::Widget("item-check", "wikiKey")),
        ("item-check-poedb", "item.open_on_poedb", Field::Widget("item-check", "poedbKey")),
        ("item-check-craft-of-exile", "item.open_on_craftofexile", Field::Widget("item-check", "craftOfExileKey")),
        ("item-check-stash-search", "item.find_in_stash", Field::Widget("item-check", "stashSearchKey")),
    ] {
        // `v-if="isEnglish"` on the Craft of Exile row.
        if key == "item-check-craft-of-exile" && !is_english(settings) {
            continue;
        }
        rows = rows.child(single_row(
            settings,
            SingleRow { key, label: &tr(settings, label_key), field, required: false },
            project,
        ));
    }

    // EE2: `item.find_same_price` — the kind select and the hotkey.
    if settings.game == GameId::Poe2 {
        let kinds = vec![
            ui::select::Choice::new("price", tr(settings, "item.price")),
            ui::select::Choice::new("both", tr(settings, "item.price_and_item")),
        ];
        let kind = settings.string(Field::Widget("item-check", "samePricedType"));
        rows = rows.child(select_row(
            "item-check-same-price",
            "item-check-same-price-label",
            &tr(settings, "item.find_same_price"),
            SelectField {
                key: "item-check-same-price-select",
                choices: &kinds,
                value: &kind,
                open: settings.select_open == Some("item-check-same-price-select"),
            },
            move |s: &mut S| {
                let settings = project(s);
                settings.select_open = (settings.select_open != Some("item-check-same-price-select"))
                    .then_some("item-check-same-price-select");
                settings.recording = None;
            },
            move |s: &mut S, value: String| {
                project(s).set_string(Field::Widget("item-check", "samePricedType"), &value);
                project(s).select_open = None;
            },
        ));
        rows = rows.child(single_row(
            settings,
            SingleRow {
                key: "item-check-same-price-hotkey",
                label: "Hotkey",
                field: Field::Widget("item-check", "samePricedKey"),
                required: false,
            },
            project,
        ));
    }
    rows
}
