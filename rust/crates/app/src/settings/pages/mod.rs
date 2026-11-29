//! `SettingsWindow.vue`'s pages: one module per `selectedComponent`, and the row helpers the
//! design's settings card is built from (`docs/design/screens/05-settings-general.html`).

pub mod about;
pub mod chat;
pub mod debug;
pub mod general;
pub mod hotkeys;
pub mod item_check;
pub mod leveling;
pub mod maps;
pub mod price_check;
pub mod ultimatum;

use std::rc::Rc;

use rune::{Align, Color, El, el, row, text};
use serde_json::Value;

use crate::settings::{Field, Page, Project, Settings, t};
use crate::theme::ds;
use crate::ui;
use crate::ui::ds::{select_button, switch};

/// The selected page's content. The page roots are full-width columns; the window's content
/// area supplies the padding.
pub fn view<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    match settings.page {
        Page::Hotkeys => hotkeys::view(settings, project),
        Page::Chat => chat::view(settings, project),
        Page::General => general::view(settings, project),
        Page::PriceCheck => price_check::view(settings, project),
        Page::Maps => maps::view(settings, project),
        Page::Ultimatum => ultimatum::view(settings, project),
        Page::ItemCheck => item_check::view(settings, project),
        Page::Leveling => leveling::view(settings, project),
        Page::Debug => debug::view(settings, project),
        Page::About => about::view(settings, project),
    }
}

/// Every page's column: full width, so the card's own padding decides the rows' width.
pub fn page(key: &str) -> El {
    rune::col().key(key.to_owned()).w_full().min_w(0.0)
}

/// A muted section heading (`Appearance`, `Overlay`, `Chat commands`): 12/500, `14 0 6`.
pub fn section(key: &str, label: &str) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .pt(14.0)
        .pb(6.0)
        .child(text(label.to_owned()).key(format!("{key}-label")).font(ds::type_::LABEL).color(ds::fg_muted()))
}

/// The 1 pt divider between two setting rows.
pub fn rule(key: &str) -> El {
    row().key(key.to_owned()).w_full().h(1.0).fill(ds::divider())
}

/// A setting row without its label: the divider, the height and the gap, for a row whose
/// label carries an extra mark (a required hotkey's `*`).
pub fn row_base(key: &str) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .min_w(0.0)
        .h(40.0)
        .gap(12.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], ds::divider())
        .border_layout()
}

/// A setting row: the label on the left and the caller's control on the right, over a 1 pt
/// divider. The label keeps its own element key (`general-language-label`, ...).
pub fn setting(key: &str, label_key: &str, label: &str) -> El {
    row_base(key).child(
        text(label.to_owned())
            .key(label_key.to_owned())
            .font(ds::type_::BODY)
            .color(ds::fg())
            .grow(1.0)
            .min_w(0.0)
            .truncate(),
    )
}

/// A caption on the right of a row (`Not set`, `checked just now`).
pub fn caption(key: &str, label: &str) -> El {
    text(label.to_owned()).key(key.to_owned()).font(ds::type_::BODY).color(ds::fg_muted())
}

/// A muted explanatory line under a row (the design's hint text).
pub fn hint(key: &str, label: &str) -> El {
    row().key(key.to_owned()).w_full().pb(6.0).child(
        text(label.to_owned())
            .key(format!("{key}-text"))
            .font(ds::type_::CAPTION)
            .color(ds::fg_muted())
            .w_full()
            .min_w(0.0)
            .wrap(),
    )
}

/// A switch row: the label on the left and the design's toggle on the right. `key` is the
/// toggle's own element key, which the page's tests press.
pub fn switch_row<S: 'static>(
    key: &str,
    label_key: &str,
    label: &str,
    on: bool,
    on_press: impl Fn(&mut S) + 'static,
) -> El {
    setting(&format!("{key}-row"), label_key, label).child(switch(key, label, on, on_press))
}

/// A disabled switch row: its label muted and its toggle inert.
pub fn switch_row_disabled(key: &str, label_key: &str, label: &str, on: bool) -> El {
    setting(&format!("{key}-row"), label_key, label).child(switch_disabled(key, on))
}

/// The design's toggle, greyed and inert.
pub fn switch_disabled(key: &str, on: bool) -> El {
    row()
        .key(key.to_owned())
        .size(32.0, 18.0)
        .radius(9.0)
        .fill(if on { ds::gold().alpha(0.4) } else { Color::WHITE.alpha(0.06) })
        .items_center()
        .pl(if on { 16.0 } else { 2.0 })
        .child(el().size(14.0, 14.0).radius(7.0).fill(Color::WHITE.alpha(0.5)))
}

/// One choice of a [`segmented_row`]: its element key and the text shown.
#[derive(Debug, Clone)]
pub struct Segment<'a> {
    /// The option's element key (kept from the page's old radio).
    pub key: &'a str,
    /// The segment's text.
    pub label: String,
}

impl<'a> Segment<'a> {
    /// A segment keyed `key`.
    pub fn new(key: &'a str, label: impl Into<String>) -> Self {
        Self { key, label: label.into() }
    }
}

/// A segmented choice: a control-filled track whose active segment is lighter, each segment
/// keeping the page's old radio key.
#[expect(
    clippy::too_many_arguments,
    reason = "one row: its key, its label, the choices, the active one and the picker"
)]
pub fn segmented_row<S: 'static>(
    key: &str,
    label_key: &str,
    label: &str,
    segments: &[Segment<'_>],
    active: &str,
    on_pick: impl Fn(&mut S, &str) + 'static,
) -> El {
    let on_pick = Rc::new(on_pick);
    let mut track =
        row().key(format!("{key}-segments")).padding(2.0).radius(ds::RADIUS_CONTROL).fill(ds::control_fill());
    for segment in segments {
        let id = segment.key.to_owned();
        let pick = Rc::clone(&on_pick);
        let active_segment = segment.key == active;
        track = track.child(
            row()
                .key(segment.key.to_owned())
                .px(8.0)
                .py(1.0)
                .radius(ds::RADIUS_KEYCAP)
                .fill(if active_segment { ds::segment_active() } else { Color::TRANSPARENT })
                .focusable(true)
                .role("radio")
                .a11y_value(if active_segment { "checked" } else { "unchecked" })
                .label(segment.label.clone())
                .on_press(move |s: &mut S| pick(s, &id))
                .child(
                    text(segment.label.clone())
                        .key(format!("{}-label", segment.key))
                        .font(ds::type_::BODY)
                        .color(if active_segment { ds::fg() } else { ds::fg_secondary() }),
                ),
        );
    }
    setting(key, label_key, label).child(track)
}

/// A choice that opens a list (Language, Preferred trade site, Find same price's kind).
///
/// The closed button keeps the page's old `<select>` key, and the list its `{key}-list` and
/// `{key}-option-{value}` keys, so the pages' interaction tests still drive it.
#[derive(Debug, Clone, Copy)]
pub struct SelectField<'a> {
    /// The button's element key; the list is `{key}-list`.
    pub key: &'a str,
    /// The options, in order.
    pub choices: &'a [ui::select::Choice],
    /// The picked value.
    pub value: &'a str,
    /// Whether the list is drawn under the button.
    pub open: bool,
}

/// A labelled [`SelectField`]: the design's select button, with its dark option list anchored
/// under it while open.
#[expect(
    clippy::too_many_arguments,
    reason = "one row: its key, its label, the field, and the toggle and picker handlers"
)]
pub fn select_row<S: 'static>(
    row_key: &str,
    label_key: &str,
    label: &str,
    field: SelectField<'_>,
    toggle: impl Fn(&mut S) + 'static,
    pick: impl Fn(&mut S, String) + 'static,
) -> El {
    let SelectField { key, choices, value, open } = field;
    let current = choices
        .iter()
        .find(|choice| choice.value == value)
        .map_or_else(|| value.to_owned(), |choice| choice.label.clone());
    let mut label_row_out = setting(row_key, label_key, label)
        .child(select_button(key, &current, toggle).fill(ds::control_fill()).radius(ds::RADIUS_CONTROL));
    if !open {
        return label_row_out;
    }
    let pick = Rc::new(pick);
    let mut options = rune::col().gap(1.0).min_w(160.0);
    for choice in choices {
        let id = choice.value.clone();
        let pick = Rc::clone(&pick);
        let selected = choice.value == value;
        options = options.child(
            row()
                .key(format!("{key}-option-{}", choice.value))
                .h(28.0)
                .px(8.0)
                .radius(ds::RADIUS_KEYCAP)
                .items_center()
                .hover(ds::row_hover())
                .focusable(true)
                .role("option")
                .a11y_value(if selected { "selected" } else { "not selected" })
                .label(choice.label.clone())
                .on_press(move |s: &mut S| pick(s, id.clone()))
                .child(
                    text(choice.label.clone())
                        .key(format!("{key}-option-{}-label", choice.value))
                        .font(ds::type_::BODY)
                        .color(if selected { ds::fg() } else { ds::fg_secondary() }),
                ),
        );
    }
    label_row_out = label_row_out.child(
        row()
            .key(format!("{key}-list"))
            .padding(4.0)
            .radius(ds::RADIUS_CONTROL)
            .fill(ds::surface())
            .border(1.0, ds::border())
            .border_layout()
            .shadow(8.0, 24.0, Color::BLACK.alpha(0.45))
            .child(options)
            .anchored(key, rune::Side::Bottom, Align::End, 4.0),
    );
    label_row_out
}

/// A text field's element key, the config field it binds and its input class.
#[derive(Debug, Clone, Copy)]
pub struct TextField<'a> {
    /// The element key; the state's edit handle carries the same key.
    pub key: &'a str,
    /// The config field the text is written back to.
    pub field: Field,
    /// Which input class it copies.
    pub kind: ui::field::Kind,
    /// A fixed width, or the column's own for `None`.
    pub width: Option<f32>,
    /// The empty text's placeholder, or `""` for none.
    pub placeholder: &'a str,
}

impl<'a> TextField<'a> {
    /// A full-width text field of `kind`.
    pub const fn new(key: &'a str, field: Field, kind: ui::field::Kind) -> Self {
        Self { key, field, kind, width: None, placeholder: "" }
    }

    /// A fixed width.
    #[must_use]
    pub const fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// The empty text's placeholder.
    #[must_use]
    pub const fn placeholder(mut self, placeholder: &'a str) -> Self {
        self.placeholder = placeholder;
        self
    }
}

/// The design's input box around an existing text field.
fn style_input(input: El) -> El {
    crate::ui::ds::input_frame(input).color(ds::fg())
}

/// A text field bound to `field`, writing its (trimmed, `v-model.trim`) text back.
pub fn text_field<S: 'static>(settings: &Settings, props: TextField<'_>, project: Project<S>) -> El {
    let TextField { key, field, kind, width, placeholder } = props;
    let Some(edit) = settings.edit(key) else {
        return el().key(key).h(32.0);
    };
    let edit_key = key.to_owned();
    let change_key = key.to_owned();
    let input = ui::field::text_field(
        &ui::field::TextFieldProps { edit, key, kind, width, placeholder },
        move |s: &mut S| project(s).edit_mut(&edit_key),
        move |s: &mut S, _tx: &mut rune::Tx| {
            let text = project(s).edit_text(&change_key);
            project(s).set_string(field, text.trim());
        },
    );
    style_input(input)
}

/// A text setting row: the label on the left and a framed input on the right.
pub fn text_setting<S: 'static>(settings: &Settings, label: &str, props: TextField<'_>, project: Project<S>) -> El {
    let width = props.width.unwrap_or(220.0);
    let row_key = format!("{}-row", props.key);
    let label_key = format!("{}-label", props.key);
    setting(&row_key, &label_key, label).child(text_field(settings, TextField { width: Some(width), ..props }, project))
}

/// A [`NumberField`]: the element key, the config field it binds and what its setter does.
#[derive(Debug, Clone, Copy)]
pub struct NumberField<'a> {
    /// The element key; the state's edit handle carries the same key.
    pub key: &'a str,
    /// The config field the number is written back to.
    pub field: Field,
    /// The input's fixed width.
    pub width: f32,
    /// What the setter does with a parsed value.
    pub limit: Limit,
}

impl<'a> NumberField<'a> {
    /// A 4 rem number field.
    pub fn new(key: &'a str, field: Field, limit: Limit) -> Self {
        Self { key, field, width: 4.0 * crate::theme::REM, limit }
    }
}

/// A number field (`v-model.number`): written back only while the text parses, clamped to
/// `range` where the template's computed setter clamps (or which it ignores).
pub fn number_field<S: 'static>(settings: &Settings, props: NumberField<'_>, project: Project<S>) -> El {
    let NumberField { key, field, width, limit } = props;
    let Some(edit) = settings.edit(key) else {
        return el().key(key).h(32.0);
    };
    let edit_key = key.to_owned();
    let change_key = key.to_owned();
    let input = ui::field::text_field(
        &ui::field::TextFieldProps { edit, key, kind: ui::field::Kind::Number, width: Some(width), placeholder: "" },
        move |s: &mut S| project(s).edit_mut(&edit_key),
        move |s: &mut S, _tx: &mut rune::Tx| {
            let text = project(s).edit_text(&change_key);
            let Ok(value) = text.trim().parse::<f64>() else { return };
            if let Some(value) = limit.apply(value) {
                project(s).set_f64(field, value);
            }
        },
    );
    style_input(input).w(width)
}

/// The number at `field` as a float (`v-model.number`'s parsed value).
fn number_at(settings: &Settings, field: Field) -> f64 {
    match field.read(&settings.config) {
        Value::Number(number) => number.as_f64().unwrap_or_default(),
        Value::String(text) => text.trim().parse().unwrap_or_default(),
        _ => 0.0,
    }
}

/// A number setting as the design's stepper: `−` and `+` buttons around the editable value.
///
/// The middle stays a text field, so a number can still be typed; `step` is what the two
/// buttons move it by, through the field's own [`Limit`].
pub fn number_setting<S: 'static>(
    settings: &Settings,
    label: &str,
    props: NumberField<'_>,
    step: f64,
    project: Project<S>,
) -> El {
    let NumberField { key, field, limit, .. } = props;
    let edit_key = key.to_owned();
    let row_key = format!("{key}-row");
    let label_key = format!("{key}-label");
    let step_key = format!("{key}-step");
    let change = Rc::new(move |s: &mut S, delta: f64| {
        let settings = project(s);
        let next = number_at(settings, field) + delta;
        let Some(next) = limit.apply(next) else { return };
        settings.set_f64(field, next);
        settings.edit_mut(&edit_key).text = wraex_core::js::number_to_string(next);
        settings.recording = None;
    });
    let dec_key = format!("{step_key}-dec");
    let dec_change = Rc::clone(&change);
    let inc_key = format!("{step_key}-inc");
    let inc_change = change;
    setting(&row_key, &label_key, label).child(
        row()
            .key(step_key)
            .radius(ds::RADIUS_CONTROL)
            .fill(ds::control_fill())
            .items_center()
            .child(
                row()
                    .key(dec_key)
                    .size(28.0, 26.0)
                    .center()
                    .focusable(true)
                    .role("button")
                    .label("Smaller")
                    .on_press(move |s: &mut S| dec_change(s, -step))
                    .child(text("−").font(ds::type_::BODY).color(ds::fg_secondary())),
            )
            .child(number_field(settings, NumberField { width: 44.0, ..props }, project).fill(Color::TRANSPARENT))
            .child(
                row()
                    .key(inc_key)
                    .size(28.0, 26.0)
                    .center()
                    .focusable(true)
                    .role("button")
                    .label("Larger")
                    .on_press(move |s: &mut S| inc_change(s, step))
                    .child(text("+").font(ds::type_::BODY).color(ds::fg_secondary())),
            ),
    )
}

/// What a number field's setter does with a value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Limit {
    /// Any number (`v-model.number`).
    Any,
    /// Ignored outside `min..=max` (`searchStatRange`).
    Within(f64, f64),
    /// Clamped to `min..=max` (`apiLatencySeconds`, `initialDelay`).
    Clamp(f64, f64),
}

impl Limit {
    fn apply(self, value: f64) -> Option<f64> {
        match self {
            Self::Any => Some(value),
            Self::Within(min, max) => (min..=max).contains(&value).then_some(value),
            Self::Clamp(min, max) => Some(value.clamp(min, max)),
        }
    }
}

/// A boolean field as a switch row.
pub fn switch_setting<S: 'static>(
    settings: &Settings,
    key: &str,
    label: &str,
    field: Field,
    project: Project<S>,
) -> El {
    let on = settings.bool(field);
    let label_key = format!("{key}-label");
    switch_row(key, &label_key, label, on, move |s: &mut S| {
        let on = project(s).bool(field);
        project(s).set_bool(field, !on);
    })
}

/// A file path setting: the path (or a muted `Not set`) and a button that opens the native
/// picker. The path is still saved in the config as the page's text field did.
pub fn file_setting<S: 'static>(settings: &Settings, key: &str, label: &str, field: Field, project: Project<S>) -> El {
    let path = settings.string(field);
    let title = label.to_owned();
    let row_key = format!("{key}-row");
    let label_key = format!("{key}-label");
    let shown = if path.is_empty() { "Not set".to_owned() } else { path.clone() };
    let key_owned = key.to_owned();
    setting(&row_key, &label_key, label)
        .key(key.to_owned())
        .child(
            text(shown)
                .key(format!("{key}-value"))
                .font(ds::type_::BODY)
                .color(if path.is_empty() { ds::fg_muted() } else { ds::fg_secondary() })
                .max_w(300.0)
                .truncate(),
        )
        .child(
            row()
                .key(format!("{key}-choose"))
                .px(10.0)
                .py(4.0)
                .radius(ds::RADIUS_CONTROL)
                .fill(ds::control_fill())
                .focusable(true)
                .role("button")
                .label("Choose…")
                .on_press_tx(move |_s: &mut S, tx: &mut rune::Tx| {
                    let options = rune::FileDialogOptions {
                        title: title.clone(),
                        directory: None,
                        file_name: None,
                        filters: Vec::new(),
                    };
                    let field = field;
                    tx.open_file(options, move |s: &mut S, result, _tx: &mut rune::Tx| {
                        if let Ok(Some(path)) = result {
                            project(s).set_string(field, &path.to_string_lossy());
                        }
                    });
                })
                .child(text("Choose…").key(format!("{key_owned}-choose-label")).font(ds::type_::BODY).color(ds::fg())),
        )
}

/// `t(key)` for the page's game.
pub fn tr(settings: &Settings, key: &str) -> String {
    t(settings.game, key)
}

/// `t(key, args)`.
pub fn tr_fmt(settings: &Settings, key: &str, args: &[&str]) -> String {
    crate::settings::fmt(settings.game, key, args)
}

/// `AppConfig().language === 'en'` style checks the item check's Craft of Exile row makes.
pub fn is_english(settings: &Settings) -> bool {
    settings.string(Field::Root("language")) == "en"
}
