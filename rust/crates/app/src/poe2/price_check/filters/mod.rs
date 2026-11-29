//! `web/price-check/filters/FiltersBlock.vue`: the chips, the preset tabs and the stat rows.
//!
//! EE2's block differs from APT's: the chip list follows PoE2's filters (runes, spirit,
//! ascendancy points, waystone hints), stats are a flat list (no `FilterGroup`), an item
//! editor button sits at the right of the chips, and the Hidden toggle is labelled
//! `Explicit` for maps and waystones. The stat rows themselves are [`modifier`].
//!
//! The redesign (`docs/design/screens/00-price-check-bulk.html`) draws all of it with the
//! shared design system: pill chips, check-tile stat rows, keycap tag/tier pills and the
//! 56×28 min/max boxes.
//!
//! Font Awesome is not available (see [`crate::ui::icon`]), so its glyphs are drawn shapes.
//! The images are upstream's: the reference's `/images` files (the item editor's socket) and
//! the items' CDN art, through [`crate::ui::art`].

pub mod anointment;
pub mod btn;
pub mod modifier;
pub mod slider;
pub mod source_info;
pub mod unknown;

use rune::tok::TextStyle;
use rune::{Align, Color, El, col, el, row, text, text_input};
use wraex_core::Rarity;
use wraex_core::num::usize_to_f32;
use wraex_poe2::filters::{FilterTag, ItemFilters, StatFilter};
use wraex_poe2::parser::item::{Item, ItemInfluence};
use wraex_poe2::parser::meta::{self, ARMOUR, ItemCategory};

use crate::poe2::i18n;
use crate::poe2::price_check::view::Project;
use crate::poe2::price_check::{ElementalOption, InputField, ItemFlag, LogicalToggle, NumericFilter, PriceCheck};
use crate::theme::{self, ds};
use crate::ui::art;
use crate::ui::{self, icon};

/// A stat row's min/max box: 56 pt wide, 28 pt tall, on the design's control fill
/// (`ds::input_frame`).
const ROLL_WIDTH: f32 = 56.0;
const ROLL_HEIGHT: f32 = 28.0;

/// The width of the two roll inputs and the gap between them, for the second line's spacer.
const INPUTS_WIDTH: f32 = 2.0 * ROLL_WIDTH + 4.0;

/// `FiltersBlock.vue`.
pub fn view<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let mut root = col().key("filters").w_full();
    // `flex flex-wrap items-center pb-3 gap-2`, beside the editor button (`justify-between`).
    let mut chips = row().key("filters-chips").grow(1.0).min_w(0.0).flex_wrap().items_center().pb(8.0).gap(6.0);
    // `createPresets` throwing leaves the reference with no `CheckedItem` at all; the port
    // says why instead of drawing an empty block.
    if let Some(Err(error)) = &check.presets {
        chips = chips.child(
            text(format!("Filters unavailable: {error}"))
                .key("filters-error")
                .font(ds::type_::BODY)
                .color(ds::fg_muted()),
        );
        return root.child(chips);
    }
    let Some(filters) = check.active_preset().map(|preset| &preset.filters) else {
        return root.child(chips);
    };

    // The `filter-btn-numeric` list, in template order, then the `filter-btn-logical` one.
    for which in [
        NumericFilter::SocketNumber,
        NumericFilter::LinkedSockets,
        NumericFilter::MapTier,
        NumericFilter::AscendancyPoints,
        NumericFilter::AreaLevel,
        NumericFilter::WingsRevealed,
        NumericFilter::SentinelCharge,
    ] {
        chips = numeric_chip(check, chips, which, project);
    }
    chips = readonly_chips::<S>(filters, chips);
    for which in [NumericFilter::ItemLevel, NumericFilter::RequiresLevel] {
        chips = numeric_chip(check, chips, which, project);
    }
    for which in [
        NumericFilter::StackSize,
        NumericFilter::WhiteSockets,
        NumericFilter::AugmentSockets,
        NumericFilter::GemLevel,
        NumericFilter::Quality,
    ] {
        chips = numeric_chip(check, chips, which, project);
    }
    chips = logical_chips(filters, chips, project);

    let stats = check.item_stats();
    let unknown = unknown_count(check);
    let preset_count = preset_count(check);
    let has_stats = !stats.is_empty()
        || (unknown > 0 && check.item().is_some_and(|item| item.rarity == Some(Rarity::Unique)))
        || preset_count > 1;
    if has_stats {
        let selected = stats.iter().filter(|stat| !stat.disabled).count();
        let label = if selected > 0 {
            i18n::fmt("filters.selected_some", &[&selected.to_string(), &stats.len().to_string()])
        } else {
            i18n::t("filters.selected_none")
        };
        chips = chips.child(btn::logical(
            "stats",
            &label,
            btn::Chip { active: Some(selected > 0), collapse: Some(check.stats_collapsed), ..btn::Chip::default() },
            move |s: &mut S| project(s).toggle_stats_collapsed(),
        ));
    }
    let mut chip_row = row().key("filters-chips-row").w_full().justify_between().child(chips);
    if let Some(editor) = item_editor_button(check, project) {
        chip_row = chip_row.child(editor);
    }
    root = root.child(chip_row);

    if check.stats_collapsed || !has_stats {
        return root;
    }
    let Some(block) = stats_block(check, preset_count, project) else { return root };
    root = root.child(block);
    // `FilterModifier.vue`'s `.mods`, which CSS shows only while its row is hovered.
    if let Some(overlay) = hovered_sources(check) {
        root = root.child(overlay);
    }
    root
}

/// `FiltersBlock.vue`'s `filter-btn-logical` read-only chips: the map state, the rarity and
/// the discriminator, which `:readonly` draws as active and a press does nothing on.
fn readonly_chips<S: 'static>(filters: &ItemFilters, chips: El) -> El {
    let mut chips = chips;
    if let Some(blighted) = &filters.map_blighted {
        chips = chips.child(btn::readonly::<S>("map-blighted", blighted.value));
    }
    if filters.rarity.as_ref().is_some_and(|rarity| rarity.value == "magic") {
        chips = chips.child(btn::readonly::<S>("rarity-magic", &i18n::t("Magic")));
    }
    if filters.rarity.as_ref().is_some_and(|rarity| rarity.value == "normal") {
        chips = chips.child(btn::readonly::<S>("rarity-normal", &i18n::t("Normal")));
    }
    if let Some(discriminator) = filters.discriminator.as_ref().and_then(|disc| disc.value.as_ref()) {
        chips = chips.child(btn::readonly::<S>("discriminator", discriminator));
    }
    chips
}

/// `FiltersBlock.vue`'s `filter-btn-logical` toggles: the influences, the unidentified tier
/// or flag, and the item states the preset carries.
fn logical_chips<S: 'static>(filters: &ItemFilters, chips: El, project: Project<S>) -> El {
    let mut chips = chips;
    if let Some(influences) = &filters.influences {
        for (index, influence) in influences.iter().enumerate() {
            let label = influence_name(influence.value);
            // `:img="`/images/influence-${influence.value}.png`"`
            let picture = art::Picture::local(format!("influence-{label}.png"));
            chips = chips.child(btn::logical(
                &format!("influence-{index}"),
                label,
                btn::Chip { active: Some(!influence.disabled), image: Some(picture), ..btn::Chip::default() },
                |_: &mut S| {},
            ));
        }
    }
    if let Some(tier) = &filters.unidentified_tier {
        chips = chips.child(btn::logical(
            "unidentified-tier",
            &i18n::t("item.unidentified_tier"),
            btn::Chip { active: Some(!tier.disabled), ..btn::Chip::default() },
            move |s: &mut S| project(s).toggle_logical(LogicalToggle::UnidentifiedTier),
        ));
    } else if let Some(unidentified) = &filters.unidentified {
        chips = chips.child(btn::logical(
            "unidentified",
            &i18n::t("item.unidentified"),
            btn::Chip { active: Some(!unidentified.disabled), ..btn::Chip::default() },
            move |s: &mut S| project(s).toggle_logical(LogicalToggle::Unidentified),
        ));
    }
    if let Some(veiled) = &filters.veiled {
        chips = chips.child(btn::logical(
            "veiled",
            &i18n::t("item.veiled"),
            btn::Chip { active: Some(!veiled.disabled), ..btn::Chip::default() },
            move |s: &mut S| project(s).set_item_flag(ItemFlag::Veiled),
        ));
    }
    if let Some(foil) = &filters.foil {
        chips = chips.child(btn::logical(
            "foil",
            &i18n::t("item.foil_unique"),
            btn::Chip { active: Some(!foil.disabled), ..btn::Chip::default() },
            move |s: &mut S| project(s).set_item_flag(ItemFlag::Foil),
        ));
    }
    if let Some(mirrored) = &filters.mirrored {
        let label = i18n::t(if mirrored.disabled { "item.not_mirrored" } else { "item.mirrored" });
        chips = chips.child(btn::logical(
            "mirrored",
            &label,
            btn::Chip { active: Some(!mirrored.disabled), ..btn::Chip::default() },
            move |s: &mut S| {
                project(s).set_item_flag(ItemFlag::Mirrored);
            },
        ));
    }
    if let Some(sanctified) = &filters.sanctified {
        let label = i18n::t(if sanctified.disabled { "item.not_sanctified" } else { "item.sanctified" });
        chips = chips.child(btn::logical(
            "sanctified",
            &label,
            btn::Chip { active: Some(!sanctified.disabled), ..btn::Chip::default() },
            move |s: &mut S| {
                project(s).set_item_flag(ItemFlag::Sanctified);
            },
        ));
    }
    if let Some(hint) = &filters.ultimatum_hint {
        let label = i18n::t(&format!("item.{}", hint.value.to_lowercase()));
        chips = chips.child(btn::logical(
            "ultimatum",
            &label,
            btn::Chip { active: Some(!hint.disabled), ..btn::Chip::default() },
            move |s: &mut S| {
                project(s).toggle_logical(LogicalToggle::UltimatumHint);
            },
        ));
    }
    chips
}

/// The preset tabs, the stat rows and the controls row under the block, or nothing when
/// there is no parsed item.
fn stats_block<S: 'static>(check: &PriceCheck, preset_count: usize, project: Project<S>) -> Option<El> {
    let mut block = col().key("filters-stats").w_full().mb(8.0).mt(if preset_count > 1 { 2.0 } else { 8.0 });
    if preset_count > 1 {
        block = block.child(preset_tabs(check, project));
    }
    let mut list = col().key("filters-list").w_full();
    let item = check.item()?;
    let stats = check.item_stats();
    let unknown = unknown_count(check);
    let filtered: Vec<(usize, &StatFilter)> =
        stats.iter().enumerate().filter(|(_, stat)| stat.hidden.is_some() == check.show_hidden).collect();
    for (index, filter) in &filtered {
        list = list.child(modifier::view(check, filter, item, *index, project));
    }
    let show_unknown = unknown > 0;
    if filtered.is_empty() && !show_unknown {
        list = list.child(
            el().key("filters-empty")
                .w_full()
                .py(10.0)
                .px(8.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], ds::divider())
                .border_layout()
                .child(
                    text(i18n::t("filters.empty"))
                        .key("filters-empty-text")
                        .font(ds::type_::BODY)
                        .color(ds::fg_muted()),
                ),
        );
    }
    if show_unknown {
        for (index, stat) in item.unknown_modifiers.iter().enumerate() {
            list = list.child(unknown::view(&format!("unknown-{index}"), stat, &check.text, project));
        }
    }
    Some(block.child(list).child(controls(check, filtered.len(), stats.len(), project)))
}

/// `FilterModifier.vue`'s `.mods` overlay, when a stat row is hovered and Mods is on.
fn hovered_sources(check: &PriceCheck) -> Option<El> {
    if !check.show_sources {
        return None;
    }
    let index = check.source_hover?;
    let filter = check.stat(index)?;
    modifier::shows_source_info(check, filter).then(|| sources_overlay(filter, index))
}

/// `FilterModifier.vue`'s sources overlay: the row's contributing modifiers on the design's
/// floating surface, anchored under the hovered row.
fn sources_overlay(filter: &StatFilter, index: usize) -> El {
    let mut panel = col()
        .key(format!("stat-{index}-sources"))
        .w(super::WIDTH - 32.0)
        .px(10.0)
        .py(6.0)
        .gap(2.0)
        .fill(ds::surface())
        .radius(ds::RADIUS_ROW)
        .border(1.0, ds::border())
        .border_layout()
        .shadow(8.0, 24.0, ds::card_shadow())
        .anchored(format!("stat-{index}"), rune::Side::Bottom, rune::Align::Start, 0.0);
    for (source_index, source) in filter.sources.iter().enumerate() {
        panel = panel.child(
            row().key(format!("stat-{index}-source-{source_index}")).w_full().child(source_info::view(filter, source)),
        );
    }
    panel
}

/// One `filter-btn-numeric`, when the preset has that field.
fn numeric_chip<S: 'static>(check: &PriceCheck, chips: El, which: NumericFilter, project: Project<S>) -> El {
    if check.numeric(which).is_some() { chips.child(btn::numeric(check, which, project)) } else { chips }
}

/// `FiltersBlock.vue`'s item-editor button (`getItemEditorType`): a ring, an amulet or a
/// jewel gets the catalyst editor, a weapon or armour the rune one, and a unique nothing.
fn item_editor_button<S: 'static>(check: &PriceCheck, _project: Project<S>) -> Option<El> {
    let item = check.item()?;
    if item.rarity == Some(Rarity::Unique) {
        return None;
    }
    let category = item.category.as_ref()?;
    let catalyst = matches!(category, ItemCategory::Ring | ItemCategory::Amulet | ItemCategory::Jewel);
    let augment = meta::is_weapon(category) || ARMOUR.contains(category);
    if !catalyst && !augment {
        return None;
    }
    // `FiltersBlock.vue`'s item-editor button. A catalyst's own icon is not ported (the item
    // editor itself is not), so the rune/empty-socket art stands in for its two other states.
    let rune = item.augment_sockets.as_ref().is_some_and(|sockets| sockets.augments.iter().any(Option::is_some));
    let name = if rune { "augments/rune.png" } else { "augments/empty-socket.png" };
    Some(
        row()
            .key("item-editor")
            .size(24.0, 24.0)
            .shrink()
            .radius(ds::RADIUS_CONTROL)
            .fill(ds::control_fill())
            .border(1.0, ds::divider())
            .border_layout()
            .center()
            .focusable(true)
            .role("button")
            .label("item editor")
            .child(art::local(wraex_core::GameId::Poe2, name, 20.0).key("item-editor-icon")),
    )
}

/// `FiltersBlock.vue`'s preset row: one tab per preset on the design's segmented track, the
/// active one on [`ds::segment_active`].
fn preset_tabs<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let Some(Ok(presets)) = check.presets.as_ref() else { return el() };
    let mut tabs = row().key("preset-tabs-list").padding(2.0).radius(ds::RADIUS_CONTROL).fill(ds::control_fill());
    for (index, preset) in presets.presets.iter().enumerate() {
        let id = preset.id.clone();
        let active = preset.id == presets.active;
        tabs = tabs.child(
            row()
                .key(format!("preset-{index}"))
                .min_w(48.0)
                .px(8.0)
                .py(1.0)
                .items_center()
                .justify_center()
                .radius(ds::RADIUS_KEYCAP)
                .fill(if active { ds::segment_active() } else { Color::TRANSPARENT })
                .focusable(true)
                .role("button")
                .label(i18n::t(&id))
                .on_press(move |s: &mut S| project(s).select_preset(&id))
                .child(
                    text(i18n::t(&preset.id))
                        .key(format!("preset-{index}-label"))
                        .font(ds::type_::CAPTION)
                        .color(if active { ds::fg() } else { ds::fg_secondary() }),
                ),
        );
    }
    row().key("preset-tabs").w_full().pb(8.0).child(tabs)
}

/// `FiltersBlock.vue`'s row under the form: Collapse, then Hidden (or Explicit) and Mods.
fn controls<S: 'static>(check: &PriceCheck, filtered: usize, total: usize, project: Project<S>) -> El {
    let mut bar = row().key("filters-controls").w_full().pt(6.0).items_center().gap(14.0).child(
        row()
            .key("filters-collapse")
            .gap(4.0)
            .items_center()
            .focusable(true)
            .role("button")
            .label(i18n::t("filters.collapse"))
            .on_press(move |s: &mut S| project(s).toggle_stats_collapsed())
            .child(
                text(i18n::t("filters.collapse"))
                    .key("filters-collapse-label")
                    .font(ds::type_::BODY)
                    .color(ds::fg_secondary()),
            )
            .child(icon::chevron(10.0, true, ds::fg_muted())),
    );
    if filtered != total {
        bar = bar.child(switch_control(
            "show-hidden",
            &i18n::t(hidden_label(check)),
            check.show_hidden,
            move |s: &mut S| project(s).toggle_show_hidden(),
        ));
    }
    bar = bar.child(el().key("filters-controls-spacer").grow(1.0));
    bar.child(switch_control("show-sources", &i18n::t("filters.mods_toggle"), check.show_sources, move |s: &mut S| {
        project(s).toggle_show_sources();
    }))
}

/// A labelled small switch: a gold-on/translucent-off 26×14 pt pill, the row itself pressable
/// so the label reads as the control's name.
fn switch_control<S: 'static>(key: &str, label: &str, on: bool, on_press: impl Fn(&mut S) + 'static) -> El {
    let track = row()
        .size(26.0, 14.0)
        .radius(7.0)
        .fill(if on { ds::gold() } else { Color::WHITE.alpha(0.1) })
        .items_center()
        .pl(if on { 14.0 } else { 2.0 })
        .child(el().size(10.0, 10.0).radius(5.0).fill(Color::WHITE));
    row()
        .key(key)
        .gap(6.0)
        .items_center()
        .focusable(true)
        .role("button")
        .label(label)
        .on_press(on_press)
        .child(track)
        .child(text(label).key(format!("{key}-label")).font(ds::type_::BODY).color(ds::fg_secondary()))
}

/// `filters.hidden_toggle`, or `filters.hidden_explicit_toggle` for maps and waystones.
fn hidden_label(check: &PriceCheck) -> &'static str {
    match check.item().and_then(|item| item.category.as_ref()) {
        Some(ItemCategory::Map | ItemCategory::Waystone) => "filters.hidden_explicit_toggle",
        _ => "filters.hidden_toggle",
    }
}

/// `hasStats`' preset clause.
const fn preset_count(check: &PriceCheck) -> usize {
    match check.presets.as_ref() {
        Some(Ok(presets)) => presets.presets.len(),
        _ => 0,
    }
}

/// `showUnknownMods`: not for Sentinels, and not for a unique map.
fn unknown_count(check: &PriceCheck) -> usize {
    let Some(item) = check.item() else { return 0 };
    if item.category == Some(ItemCategory::Sentinel)
        || (item.category == Some(ItemCategory::Map) && item.rarity == Some(Rarity::Unique))
    {
        return 0;
    }
    item.unknown_modifiers.len()
}

/// `influence.value` as the chip's text (`ItemInfluence` serialises as `Shaper`, ...).
pub(super) const fn influence_name(influence: ItemInfluence) -> &'static str {
    match influence {
        ItemInfluence::Crusader => "Crusader",
        ItemInfluence::Elder => "Elder",
        ItemInfluence::Hunter => "Hunter",
        ItemInfluence::Redeemer => "Redeemer",
        ItemInfluence::Shaper => "Shaper",
        ItemInfluence::Warlord => "Warlord",
    }
}

/// A `#`-text with its roll, via the shared `ItemModifierText`, in the caller's colour.
pub(super) fn modifier_text_colored(key: &str, text: &str, roll: Option<f64>, style: TextStyle, color: Color) -> El {
    ui::item_modifier_text_colored(key, text, roll, style, color)
}

/// One of the reference's small tags (`pseudo x 2`, `Tier 1`): a keycap pill whose text keeps
/// the tag's colour (`corrupted` red, `fractured` gold, a `desecrated` tag green, ...).
pub(super) fn tag_badge(label: &str, tag: FilterTag) -> El {
    use wraex_poe2::parser::modifiers::ModifierType as T;

    // `.tag` has no colour of its own; each tag class adds one (`FilterModifier.vue`'s style
    // module, which EE2 changed from APT's). The redesign draws the tags as keycap pills, so
    // the colour moves to the text.
    let color = match tag {
        FilterTag::Corrupted => ds::red(),
        FilterTag::Type(T::Fractured) | FilterTag::Variant => ds::gold(),
        FilterTag::Type(T::Crafted | T::Augment | T::Enchant | T::AddedAugment) | FilterTag::Synthesised => ds::brand(),
        FilterTag::Type(T::Desecrated) => ds::green(),
        FilterTag::Mutated | FilterTag::Type(T::Scourge) => ds::orange(),
        _ => ds::fg_secondary(),
    };
    row()
        .key(format!("tag-{}", slug(label)))
        .radius(ds::RADIUS_KEYCAP)
        .px(5.0)
        .py(1.0)
        .center_y()
        .fill(ds::keycap())
        .child(text(label).key(format!("tag-{}-text", slug(label))).font(ds::type_::SMALL).color(color))
}

/// Lower case, non-alphanumerics collapsed to `-`, for element keys.
pub(super) fn slug(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut dash = false;
    for c in label.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// Where a min/max field sits: `FilterBtnNumeric.vue`'s chip input and
/// `FilterModifier.vue`'s `.rollInput` are styled differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FieldStyle {
    /// A numeric chip's value: no box of its own, 12 pt text inside the pill.
    Chip,
    /// A stat row's `.rollInput`: the design's [`crate::ui::ds::input_frame`] box, 56×28.
    Roll,
}

impl FieldStyle {
    const fn height(self) -> f32 {
        match self {
            // The pill is 18 pt tall with a 1 pt padding; the value takes the 16 pt line.
            Self::Chip => 16.0,
            Self::Roll => ROLL_HEIGHT,
        }
    }

    fn fill(self, focused: bool) -> Color {
        match self {
            Self::Chip => Color::TRANSPARENT,
            Self::Roll if focused => ds::keycap(),
            Self::Roll => ds::control_fill(),
        }
    }

    fn placeholder_color() -> Color {
        ds::fg_muted()
    }

    const fn font(self) -> TextStyle {
        match self {
            Self::Chip => ds::type_::CAPTION,
            Self::Roll => ds::type_::BODY,
        }
    }
}

/// The per-call half of a [`number_field`]: which filter field it edits and how
/// `FilterBtnNumeric.vue`'s chip or `FilterModifier.vue`'s `.rollInput` styles it.
#[derive(Clone, Copy)]
pub(super) struct NumberField<'a> {
    /// The [`InputField`] whose [`TextEdit`](rune::TextEdit) the field binds.
    pub field: InputField,
    /// `w-12`-sized box for a roll, the measured label for a chip.
    pub width: f32,
    /// The placeholder text (`min`, `max`, `…` or empty).
    pub placeholder: &'a str,
    /// The name a screen reader says for the field (`Item Level:`, `min`, `max`).
    pub label: &'a str,
    /// The value's colour: a chip follows its own on/off state, a roll is always [`ds::fg`].
    pub color: Color,
    pub style: FieldStyle,
}

/// A chip or row's min/max field: a Rune text field bound to the state, `text-center`, styled
/// by its [`FieldStyle`].
pub(super) fn number_field<S: 'static>(check: &PriceCheck, field: &NumberField<'_>, project: Project<S>) -> El {
    let NumberField { field, width, placeholder, label, color, style } = *field;
    let key = field.key();
    let Some(edit) = check.input(&key) else {
        return el().key(key).size(width, style.height());
    };
    let edit_key = key.clone();
    let change_key = key.clone();
    let focused = edit.focused;
    // A stat row's box centres its roll; a chip's value reads on from its label.
    let align = match style {
        FieldStyle::Chip => Align::Start,
        FieldStyle::Roll => Align::Center,
    };
    let mut input = text_input(edit, style.font()).key(key).size(width, style.height()).align(align).single_line();
    if style == FieldStyle::Roll {
        // Rune draws an input's line at the top of its box, so the padding centres it.
        let pad = ((ROLL_HEIGHT - style.font().line_px()) / 2.0).max(0.0);
        input = crate::ui::ds::input_frame(input).size(width, ROLL_HEIGHT).px(6.0).py(pad);
    }
    input
        .label(label)
        .fill(style.fill(focused))
        .border(0.0, Color::TRANSPARENT)
        .caret(ds::fg_secondary(), ds::segment_active())
        .color(color)
        .placeholder(placeholder, FieldStyle::placeholder_color())
        .placeholder_font(style.font())
        .on_edit(move |s: &mut S| project(s).input_mut(&edit_key))
        .on_input_change(move |s: &mut S, _| {
            let text = project(s).input(&change_key).map(|edit| edit.text.clone()).unwrap_or_default();
            project(s).apply_input(field, &text);
        })
        .on_submit(move |s: &mut S, _| project(s).start_search())
        .on_input_key(|_s: &mut S, event: &rune::KeyEvent, _tx: &mut rune::Tx| match &event.key {
            // `<input type="number">` never takes a letter.
            rune::Key::Text(text) => !text.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '-'),
            _ => false,
        })
}

/// The width `FilterBtnNumeric.vue` gives its input: `${1.2 + Math.max(String(value).length, 2)}ch`.
#[expect(
    clippy::suboptimal_flops,
    reason = "`(1.2 + chars) * 7.8 + 2` from `FilterBtnNumeric.vue`'s `width`; `mul_add` rounds differently"
)]
pub(super) fn number_width(text: &str) -> f32 {
    let chars = usize_to_f32(text.chars().count().max(2));
    (1.2 + chars) * 7.8 + 2.0
}

/// The element buttons of an `item.elemental_dps` row (`FilterModifierItemIsElemental.vue`).
pub(super) fn elemental_options<S: 'static>(filter: &StatFilter, index: usize, project: Project<S>) -> Option<El> {
    if filter.trade_id.as_deref().and_then(|ids| ids.first()).map(String::as_str) != Some("item.elemental_dps") {
        return None;
    }
    let info = filter.additional_info.as_ref()?.elemental_info.as_ref()?;
    let selected = filter.option.and_then(|option| option.value);
    let mut out = row().key(format!("stat-{index}-elements")).gap(6.0);
    for option in ElementalOption::ALL {
        if !info.contains_key(option.stat_ref()) {
            continue;
        }
        let is_selected = selected == Some(option.value());
        let color = match option {
            ElementalOption::Any => ds::fg(),
            ElementalOption::Fire => theme::fire(),
            ElementalOption::Cold => theme::cold(),
            ElementalOption::Lightning => theme::lightning(),
        };
        out = out.child(
            row()
                .key(format!("stat-{index}-element-{}", option.label()))
                .h(18.0)
                .px(6.0)
                .items_center()
                .justify_center()
                .radius(ds::RADIUS_CONTROL)
                .fill(if is_selected { ds::segment_active() } else { ds::control_fill() })
                .focusable(true)
                .role("button")
                .label(i18n::t(option.label()))
                .on_press(move |s: &mut S| project(s).select_element(index, option))
                .child(text(i18n::t(option.label())).font(ds::type_::CAPTION).color(if is_selected {
                    color
                } else {
                    ds::fg_secondary()
                })),
        );
    }
    Some(out)
}

/// The item's or currency's image (`FiltersBlock.vue`'s influence badges, `FilterModifier.vue`):
/// the reference's own `/images` art, or an item's CDN icon.
pub(super) fn image(picture: &art::Picture, size: f32) -> El {
    art::picture(wraex_core::GameId::Poe2, picture, (size, size))
}

/// `Quality: {0}` and friends: the stat filter's own text, with internal trade ids
/// replaced by the app's label.
pub(super) fn stat_text(filter: &StatFilter) -> String {
    match filter.trade_id.as_deref().and_then(|ids| ids.first()) {
        Some(id) if wraex_poe2::filters::INTERNAL_TRADE_IDS.contains(&id.as_str()) => i18n::fmt(id, &["#", "#"]),
        _ => filter.text.clone(),
    }
}

/// `FilterModifier.vue`'s `showQ20Notice`.
pub(super) fn shows_quality(trade_id: Option<&str>, item: &Item) -> bool {
    matches!(
        trade_id,
        Some("item.armour" | "item.evasion_rating" | "item.energy_shield" | "item.total_dps" | "item.physical_dps")
    ) && item.is_modifiable()
}

/// `FilterModifier.vue`'s `showTag`.
pub(super) fn shows_tag(filter: &StatFilter, item: &Item) -> bool {
    let first = filter.trade_id.as_deref().and_then(|ids| ids.first()).map(String::as_str);
    if filter.tag == FilterTag::Property || first == Some("item.has_empty_modifier") {
        return false;
    }
    if item.ref_name_is("Chronicle of Atzoatl")
        || item.ref_name_is("Mirrored Tablet")
        || item.ref_name_is("Filled Coffin")
    {
        return false;
    }
    !(item.rarity == Some(Rarity::Unique) && matches!(filter.tag, FilterTag::EXPLICIT | FilterTag::PSEUDO))
}

/// The `filters.tag_<tag>` label plus `x N` when several sources make it up.
pub(super) fn tag_label(filter: &StatFilter) -> String {
    let tag = tag_key(filter.tag).replace('-', "_");
    let mut label = i18n::t(&format!("filters.tag_{tag}"));
    if filter.sources.len() > 1 {
        label.push_str(" x ");
        label.push_str(&filter.sources.len().to_string());
    }
    label
}

/// `FilterTag`'s `filters.tag_<tag>` key: the modifier type's name, or the tag's own.
const fn tag_key(tag: FilterTag) -> &'static str {
    match tag {
        FilterTag::Type(kind) => kind.as_str(),
        FilterTag::Corrupted => "corrupted",
        FilterTag::Synthesised => "synthesised",
        FilterTag::Eldritch => "eldritch",
        FilterTag::Variant => "variant",
        FilterTag::Property => "property",
        FilterTag::Delve => "explicit-delve",
        FilterTag::Unveiled => "explicit-veiled",
        FilterTag::Incursion => "explicit-incursion",
        FilterTag::Mutated => "mutated",
    }
}
