//! `web/settings/hotkeys.vue` and `HotkeysGeneric.vue`: the hotkey list and the stash-scroll
//! choice, laid out as the design's sections of label/keycap rows.

use rune::{El, row, text};

use crate::settings::hotkey::{HotkeyInput, Recording, hotkey_input, modifier_button};
use crate::settings::pages::{Segment, page, section, segmented_row, setting, tr};
use crate::settings::{Field, Project, Settings};
use crate::theme::ds;

/// A hotkey row's height (`38` in the mock).
const ROW: f32 = 38.0;

pub fn view<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let mut page = page("page-hotkeys");

    page = page.child(section("hotkeys-price-check-section", &tr(settings, "price_check.name")));
    page = page.child(split_row(
        settings,
        SplitRow {
            key: "hotkeys-price-check",
            label_key: "price_check.hotkey",
            mod_field: Field::Widget("price-check", "hotkeyHold"),
            key_field: Field::Widget("price-check", "hotkey"),
            required: false,
        },
        project,
    ));
    page = page.child(single_row(
        settings,
        SingleRow {
            key: "hotkeys-price-check-locked",
            label: &tr(settings, "price_check.hotkey_locked"),
            field: Field::Widget("price-check", "hotkeyLocked"),
            required: false,
        },
        project,
    ));

    page = page.child(section("hotkeys-overlay-section", &tr(settings, "settings.overlay")));
    // Upstream lists the item check's one hotkey twice, as `map_check.name` and `item.info`
    // (APT and EE2 alike): two rows that always change together. The port shows it once, under
    // both names (decided with the user after the first in-game test).
    let item_check = format!("{} / {}", tr(settings, "map_check.name"), tr(settings, "item.info"));
    for (key, label, field, required) in [
        ("hotkeys-overlay", tr(settings, "settings.overlay"), Field::Root("overlayKey"), true),
        ("hotkeys-item-check", item_check, Field::Widget("item-check", "hotkey"), false),
        // Wraex's own quick-math bar (issue #6). The label is an English literal: the bar has no
        // i18n key in either reference, and translating it is out of this issue's scope.
        ("hotkeys-quick-math", "Quick math".to_owned(), Field::Root("quickMathKey"), false),
        ("hotkeys-delve-grid", tr(settings, "settings.delve_grid"), Field::Widget("delve-grid", "toggleKey"), false),
    ] {
        page = page.child(single_row(settings, SingleRow { key, label: &label, field, required }, project));
    }

    // Stash tab scrolling: Ctrl + MouseWheel, or Disabled.
    let stash_scroll = settings.bool(Field::Root("stashScroll"));
    let segments = [
        Segment::new("hotkeys-stash-scroll-wheel", "Ctrl + MouseWheel"),
        Segment::new("hotkeys-stash-scroll-disabled", tr(settings, "Disabled")),
    ];
    page = page.child(segmented_row(
        "hotkeys-stash-scroll",
        "hotkeys-stash-scroll-label",
        &tr(settings, "settings.stash_scroll"),
        &segments,
        if stash_scroll { "hotkeys-stash-scroll-wheel" } else { "hotkeys-stash-scroll-disabled" },
        move |s: &mut S, value: &str| project(s).set_bool(Field::Root("stashScroll"), value.ends_with("wheel")),
    ));

    // The chat commands' own hotkeys, as the mock lists them under Chat commands.
    if !settings.commands().is_empty() {
        page = page.child(section("hotkeys-chat-section", "Chat commands"));
        for index in 0..settings.commands().len() {
            let command = settings.command(index);
            let label = command.text().to_owned();
            if label.is_empty() {
                continue;
            }
            let field = Field::Command(index, "hotkey");
            let value = command.hotkey().map(str::to_owned);
            let key = format!("hotkeys-chat-{index}");
            page =
                page.child(setting(&format!("{key}-row"), &format!("{key}-label"), &label).h(ROW).child(hotkey_input(
                    HotkeyInput {
                        key: &format!("{key}-input"),
                        value: value.as_deref(),
                        placeholder: "Not set",
                        recording: is_recording(settings, field),
                    },
                    move |s: &mut S| start(project(s), Recording { field, required: false, no_mod_keys: false }),
                )));
        }
    }
    page
}

/// A [`single_row`]: `SettingsHotkey.vue`'s one hotkey row.
#[derive(Debug, Clone, Copy)]
pub struct SingleRow<'a> {
    /// The row's element key; the input's is `{key}-input`.
    pub key: &'a str,
    /// The row's label.
    pub label: &'a str,
    /// The hotkey field (`schema.config`).
    pub field: Field,
    /// `schema.required`: Backspace can't clear it.
    pub required: bool,
}

/// `SettingsHotkey.vue`'s `'value' in schema.config` branch: a label and one hotkey.
pub(super) fn single_row<S: 'static>(settings: &Settings, props: SingleRow<'_>, project: Project<S>) -> El {
    let SingleRow { key, label, field, required } = props;
    let value = settings.string(field);
    let value = (!value.is_empty()).then_some(value);
    let mut label_line = row()
        .grow(1.0)
        .min_w(0.0)
        .items_center()
        .gap(4.0)
        .child(text(label.to_owned()).key(format!("{key}-label")).font(ds::type_::BODY).truncate());
    if required {
        label_line = label_line.child(text("*").key(format!("{key}-required")).font(ds::type_::BODY).color(ds::red()));
    }
    super::row_base(&format!("{key}-row")).h(ROW).child(label_line).child(hotkey_input(
        HotkeyInput {
            key: &format!("{key}-input"),
            value: value.as_deref(),
            placeholder: "Not set",
            recording: is_recording(settings, field),
        },
        move |s: &mut S| start(project(s), Recording { field, required, no_mod_keys: false }),
    ))
}

/// A [`split_row`]: `Ctrl`/`Alt` + key row.
#[derive(Debug, Clone, Copy)]
pub struct SplitRow<'a> {
    /// The row's element key; the parts' keys are `{key}-ctrl`, `{key}-alt` and `{key}-input`.
    pub key: &'a str,
    /// The row's label's i18n key.
    pub label_key: &'a str,
    /// `schema.mod`: the held modifier (`hotkeyHold`).
    pub mod_field: Field,
    /// `schema.config`: the key without modifiers (`hotkey`).
    pub key_field: Field,
    /// `schema.required`: Backspace can't clear it.
    pub required: bool,
}

/// `SettingsHotkey.vue`'s split branch: `Ctrl`/`Alt` keycaps, then the bare key's keycaps.
pub(super) fn split_row<S: 'static>(settings: &Settings, props: SplitRow<'_>, project: Project<S>) -> El {
    let SplitRow { key, label_key, mod_field, key_field, required } = props;
    let mod_key = settings.string(mod_field);
    let mod_key = (!mod_key.is_empty()).then_some(mod_key);
    let non_mod = settings.string(key_field);
    let non_mod = (!non_mod.is_empty()).then_some(non_mod);

    let mut label_line = row()
        .grow(1.0)
        .min_w(0.0)
        .items_center()
        .gap(4.0)
        .child(text(tr(settings, label_key)).key(format!("{key}-label")).font(ds::type_::BODY).truncate());
    if required {
        label_line = label_line.child(text("*").key(format!("{key}-required")).font(ds::type_::BODY).color(ds::red()));
    }

    let split = row()
        .key(format!("{key}-split"))
        .gap(4.0)
        .items_center()
        .child(modifier_button(&format!("{key}-ctrl"), "Ctrl", mod_key.as_deref() == Some("Ctrl"), move |s: &mut S| {
            project(s).set_string(mod_field, "Ctrl");
        }))
        .child(modifier_button(&format!("{key}-alt"), "Alt", mod_key.as_deref() == Some("Alt"), move |s: &mut S| {
            project(s).set_string(mod_field, "Alt");
        }))
        .child(hotkey_input(
            HotkeyInput {
                key: &format!("{key}-input"),
                value: non_mod.as_deref(),
                placeholder: "Not set",
                recording: is_recording(settings, key_field),
            },
            move |s: &mut S| start(project(s), Recording { field: key_field, required, no_mod_keys: true }),
        ));

    super::row_base(&format!("{key}-row")).h(ROW).child(label_line).child(split)
}

/// Whether `field` is the hotkey the window is capturing.
pub(super) fn is_recording(settings: &Settings, field: Field) -> bool {
    settings.recording.is_some_and(|recording| recording.field == field)
}

/// A press on a hotkey field: `HotkeyInput.vue`'s focused input, which the window's root hears
/// releases for (`hotkey::record`).
const fn start(settings: &mut Settings, recording: Recording) {
    settings.recording = Some(recording);
    settings.select_open = None;
}
