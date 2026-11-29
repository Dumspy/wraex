//! `web/price-check/filters/FiltersBlock.vue`: the chips, the preset tabs and the stat rows.
//!
//! One module per component where the component is big enough: [`btn`] is
//! `FilterBtnNumeric.vue`/`FilterBtnLogical.vue`, [`modifier`] is `FilterModifier.vue` (with its
//! tiers and options), [`group`] is `FilterGroup.vue`, and [`source_info`], [`unknown`] and
//! [`anointment`] are the small components the rows mount.
//!
//! Font Awesome is not available (see [`crate::ui::icon`]), so its glyphs are drawn shapes.
//! The images are upstream's: the reference's `/images` files and the items' CDN art, through
//! [`crate::ui::art`].
//!
//! Not ported yet: `StatRollSlider.vue` (a unique's second line keeps its min/max fields but no
//! slider), the hidden row's `hiddenReason` tooltip (the eye is drawn, it opens nothing), the
//! connecting line behind `FilterModifierLinks.vue`'s gem dots, and the anointment oil prices.
//!
//! The Mods toggle shows each row's sources as a hover overlay (`FilterModifier.vue`'s
//! `.mods`): Rune has no `:hover` styling, so the row's `on_hover_change` records the hovered
//! [`StatPath`] and the block draws the anchored panel below it.

pub mod anointment;
pub mod btn;
pub mod group;
pub mod modifier;
pub mod source_info;
pub mod unknown;

use rune::tok::TextStyle;
use rune::{Align, Color, El, col, el, row, text, text_input};
use wraex_core::Rarity;
use wraex_core::num::usize_to_f32;
use wraex_poe1::filters::{FilterOrGroup, FilterTag, ItemFilters, SearchFilter, StatFilter};
use wraex_poe1::parser::item::Item;
use wraex_poe1::parser::meta::ItemCategory;

use crate::poe1::i18n;
use crate::poe1::price_check::view::Project;
use crate::poe1::price_check::{InputField, LogicalToggle, NumericFilter, PriceCheck, StatPath, UltimatumFilterKind};
use crate::theme::ds;
use crate::ui::art;
use crate::ui::{self, icon};

/// A stat row's min/max box: 56 pt wide, 28 pt tall, on the design's control fill
/// (`ds::input_frame`).
const ROLL_WIDTH: f32 = 56.0;
const ROLL_HEIGHT: f32 = 28.0;

/// `FiltersBlock.vue`.
#[expect(
    clippy::too_many_lines,
    reason = "line-for-line port of `FiltersBlock.vue`'s template (ref/apt/renderer/src/web/price-check/filters/FiltersBlock.vue)"
)]
pub fn view<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let mut root = col().key("filters").w_full();
    let mut chips = row().key("filters-chips").w_full().flex_wrap().items_center().gap(6.0).pb(8.0);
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
    let Some(filters) = check.item_filters() else { return root.child(chips) };

    if let Some(sub) = active_search(filters).sub.as_deref() {
        let label = sub.name.clone().or_else(|| sub.base_type.clone()).unwrap_or_default();
        chips = chips.child(btn::logical(
            btn::Logical::new("search-sub", &label, sub.disabled != Some(true)),
            move |s: &mut S| {
                project(s).toggle_logical(LogicalToggle::SearchSub);
            },
        ));
    }
    for which in [NumericFilter::LinkedSockets, NumericFilter::MapTier] {
        chips = numeric_chip(check, chips, which, project);
    }
    if let Some(reward) = &filters.map_completion_reward {
        let label = i18n::fmt("item.map_foil_reward", &[&reward.name]);
        chips = chips.child(btn::logical(btn::Logical::new("map-foil", &label, true), |_: &mut S| {}));
    }
    if let Some(ultimatum) = &filters.ultimatum {
        for which in UltimatumFilterKind::ALL {
            let Some(filter) = which.get(ultimatum) else { continue };
            let label = i18n::fmt(which.label_key(), &[&filter.label]);
            chips = chips.child(btn::logical(
                btn::Logical::new(&format!("ultimatum-{}", which.key()), &label, !filter.disabled),
                move |s: &mut S| project(s).toggle_logical(LogicalToggle::Ultimatum(which)),
            ));
        }
    }
    for which in [
        NumericFilter::AreaLevel,
        NumericFilter::SentinelCharge,
        NumericFilter::ItemLevel,
        NumericFilter::StackSize,
        NumericFilter::WhiteSockets,
        NumericFilter::GemLevel,
        NumericFilter::Quality,
    ] {
        chips = numeric_chip(check, chips, which, project);
    }
    if filters.not_catalysed.is_some() {
        chips = chips.child(btn::logical(
            btn::Logical::new(
                "not-catalysed",
                &i18n::t("item.not_catalysed"),
                filters.not_catalysed.as_ref().is_some_and(|filter| !filter.disabled),
            ),
            move |s: &mut S| project(s).toggle_logical(LogicalToggle::NotCatalysed),
        ));
    }
    if let Some(influences) = &filters.influences {
        for (index, influence) in influences.iter().enumerate() {
            let label = influence.value.as_str().to_owned();
            // `:img="`/images/influence-${influence.value}.png`"`
            let picture = art::Picture::local(format!("influence-{}.png", influence.value.as_str()));
            chips = chips.child(btn::logical(
                btn::Logical::new(&format!("influence-{index}"), &label, !influence.disabled).image(picture),
                move |s: &mut S| project(s).toggle_logical(LogicalToggle::Influence(index)),
            ));
        }
    }
    if filters.rarity.as_ref().is_some_and(|rarity| rarity.value == "magic") {
        chips = chips.child(btn::logical(
            btn::Logical::new(
                "rarity-magic",
                &i18n::t("Magic"),
                filters.rarity.as_ref().is_some_and(|rarity| !rarity.disabled),
            ),
            move |s: &mut S| project(s).toggle_logical(LogicalToggle::RarityMagic),
        ));
    }
    if let Some(unidentified) = &filters.unidentified {
        chips = chips.child(btn::logical(
            btn::Logical::new("unidentified", &i18n::t("item.unidentified"), !unidentified.disabled),
            move |s: &mut S| project(s).toggle_logical(LogicalToggle::Unidentified),
        ));
    }
    if let Some(veiled) = &filters.veiled {
        chips = chips.child(btn::logical(
            btn::Logical::new("veiled", &i18n::t("item.veiled"), !veiled.disabled),
            move |s: &mut S| project(s).toggle_logical(LogicalToggle::Veiled),
        ));
    }
    if let Some(foil) = &filters.foil {
        chips = chips.child(btn::logical(
            btn::Logical::new("foil", &i18n::t("item.foil_unique"), !foil.disabled),
            move |s: &mut S| project(s).toggle_logical(LogicalToggle::Foil),
        ));
    }
    if let Some(mirrored) = &filters.mirrored
        && !mirrored.hidden
    {
        let label = i18n::t(if mirrored.disabled { "item.not_mirrored" } else { "item.mirrored" });
        chips =
            chips.child(btn::logical(btn::Logical::new("mirrored", &label, !mirrored.disabled), move |s: &mut S| {
                project(s).toggle_logical(LogicalToggle::Mirrored);
            }));
    }
    if let Some(split) = &filters.split
        && !split.hidden
    {
        let label = i18n::t(if split.disabled { "item.not_split" } else { "item.split" });
        chips = chips.child(btn::logical(btn::Logical::new("split", &label, !split.disabled), move |s: &mut S| {
            project(s).toggle_logical(LogicalToggle::Split);
        }));
    }

    let stats = check.item_stats();
    let unknown = unknown_count(check);
    let preset_count = preset_count(check);
    let has_stats = !stats.is_empty()
        || (unknown > 0 && check.item().is_some_and(|item| item.rarity == Some(Rarity::Unique)))
        || preset_count > 1;
    if has_stats {
        let selected = selected_mods(stats);
        let label = if selected > 0 {
            i18n::fmt("filters.selected_some", &[&selected.to_string(), &stats.len().to_string()])
        } else {
            i18n::t("filters.selected_none")
        };
        chips = chips.child(btn::logical(
            btn::Logical::new("stats", &label, selected > 0).collapse(Some(check.stats_collapsed)),
            move |s: &mut S| project(s).toggle_stats_collapsed(),
        ));
    }
    root = root.child(chips);

    // An Inscribed Ultimatum has no trade stats; what to show below its chips is the count the
    // trade site cannot filter and, once poe.ninja answers, what the deal is worth.
    if let Some(ultimatum) = &check.ultimatum {
        if ultimatum.sacrifice.count.is_some() {
            root = root.child(
                text(i18n::t("ultimatum.sacrifice_note"))
                    .key("ultimatum-note")
                    .font(ds::type_::CAPTION)
                    .color(ds::fg_muted()),
            );
        }
        if let Some(value) = check.ultimatum_value() {
            for line in crate::poe1::ultimatum_check::value_lines("ultimatum", value, check.prices.prices()) {
                root = root.child(line);
            }
        }
    }

    if check.stats_collapsed || !has_stats {
        return root;
    }
    let mut block = col().key("filters-stats").w_full().mb(8.0).mt(if preset_count > 1 { 2.0 } else { 8.0 });
    if preset_count > 1 {
        block = block.child(preset_tabs(check, project));
    }
    let mut list = col().key("filters-list").w_full();
    let Some(item) = check.item() else { return root };
    let filtered: Vec<(StatPath, &FilterOrGroup)> = stats
        .iter()
        .enumerate()
        .filter(|(_, stat)| is_hidden(stat) == check.show_hidden)
        .map(|(index, stat)| match stat {
            FilterOrGroup::Stat(_) => (StatPath::Top(index), stat),
            FilterOrGroup::Group(_) => (StatPath::Meta(index), stat),
        })
        .collect();
    for (path, stat) in &filtered {
        match stat {
            FilterOrGroup::Stat(filter) => {
                list = list.child(modifier::view(check, filter, item, false, None, *path, None, project));
            }
            FilterOrGroup::Group(group) => {
                list = list.child(group::view(check, group, item, path_group(*path), project));
            }
        }
    }
    if filtered.is_empty() && unknown == 0 {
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
    if unknown > 0 {
        for (index, stat) in item.unknown_modifiers.iter().enumerate() {
            list = list.child(unknown::view(&format!("unknown-{index}"), stat));
        }
    }
    block = block.child(list).child(controls(check, filtered.len(), stats.len(), project));
    root = root.child(block);
    // `FilterModifier.vue`'s `.mods`, which CSS shows only while its row is hovered.
    if check.show_sources
        && let Some(path) = check.source_hover
        && let Some(filter) = check.stat(path)
        && modifier::shows_source_info(check, filter)
    {
        root = root.child(sources_overlay(filter, path));
    }
    root
}

/// `FilterModifier.vue`'s sources overlay: the row's contributing modifiers on the design's
/// floating surface, anchored under the hovered row.
fn sources_overlay(filter: &StatFilter, path: StatPath) -> El {
    let mut panel = col()
        .key(format!("stat-{}-sources", path.key()))
        .w(super::WIDTH - 32.0)
        .px(10.0)
        .py(6.0)
        .gap(2.0)
        .fill(ds::surface())
        .radius(ds::RADIUS_ROW)
        .border(1.0, ds::border())
        .border_layout()
        .shadow(8.0, 24.0, ds::card_shadow())
        .anchored(format!("stat-{}", path.key()), rune::Side::Bottom, rune::Align::Start, 0.0);
    for (index, source) in filter.stat_sources().enumerate() {
        panel = panel.child(
            row().key(format!("stat-{}-source-{index}", path.key())).w_full().child(source_info::view(filter, source)),
        );
    }
    panel
}

/// One `filter-btn-numeric`, when the preset has that field.
fn numeric_chip<S: 'static>(check: &PriceCheck, chips: El, which: NumericFilter, project: Project<S>) -> El {
    if check.numeric(which).is_some() { chips.child(btn::numeric(check, which, project)) } else { chips }
}

/// `FilterGroup.vue`'s key index: the group's position in `stats`.
const fn path_group(path: StatPath) -> usize {
    match path {
        StatPath::Meta(group) | StatPath::Top(group) | StatPath::Child(group, _) => group,
    }
}

/// `FiltersBlock.vue`'s `hasStats` without the unknown-modifier clause's item lookup.
const fn preset_count(check: &PriceCheck) -> usize {
    match check.presets.as_ref() {
        Some(Ok(presets)) => presets.presets.len(),
        _ => 0,
    }
}

/// `showUnknownMods`: the unknown rows are for craftable items, not maps or Sentinels — and an
/// Inscribed Ultimatum's lines are the encounter's modifiers, which no trade filter takes.
fn unknown_count(check: &PriceCheck) -> usize {
    let Some(item) = check.item() else { return 0 };
    if matches!(item.category, Some(ItemCategory::Sentinel | ItemCategory::Map))
        || wraex_poe1::ultimatum::is_ultimatum(item)
    {
        return 0;
    }
    item.unknown_modifiers.len()
}

/// A `FilterOrGroup`'s `hidden`.
pub(super) const fn is_hidden(stat: &FilterOrGroup) -> bool {
    match stat {
        FilterOrGroup::Stat(filter) => filter.hidden.is_some(),
        FilterOrGroup::Group(group) => group.meta.hidden.is_some(),
    }
}

/// `totalSelectedMods`: the rows whose filter is on.
pub(super) fn selected_mods(stats: &[FilterOrGroup]) -> usize {
    stats
        .iter()
        .filter(|stat| match stat {
            FilterOrGroup::Stat(filter) => !filter.disabled,
            FilterOrGroup::Group(group) => !group.meta.disabled,
        })
        .count()
}

/// `searchSub`: the active search's `sub` (`searchRelaxed` unless it is disabled).
fn active_search(filters: &ItemFilters) -> &SearchFilter {
    match &filters.search_relaxed {
        Some(relaxed) if relaxed.disabled != Some(true) => relaxed,
        _ => &filters.search_exact,
    }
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

/// `FiltersBlock.vue`'s row under the form: Collapse, then the Hidden and Mods switches.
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
            &i18n::t("filters.hidden_toggle"),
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

/// A `#`-text with its roll, in a caller's colour (a checked filter row is [`ds::fg`], an
/// unchecked one [`ds::fg_secondary`]).
pub(super) fn modifier_text_colored(key: &str, text: &str, roll: Option<f64>, style: TextStyle, color: Color) -> El {
    ui::item_modifier_text_colored(key, text, roll, style, color)
}

/// One of the reference's small tags (`pseudo`, `crafted`, …, the tier badges' pill style):
/// [`ds::keycap`] fill and [`ds::fg_secondary`] text, as the redesign draws a tag list.
pub(super) fn tag_badge(label: &str, _tag: FilterTag) -> El {
    row()
        .key(format!("tag-{}", slug(label)))
        .radius(ds::RADIUS_KEYCAP)
        .px(5.0)
        .py(1.0)
        .center_y()
        .fill(ds::keycap())
        .child(text(label).font(ds::type_::SMALL).color(ds::fg_secondary()))
}

/// `MILLISECONDS`-free slug for element keys: lower case, non-alphanumerics collapsed to `-`.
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
    /// A numeric chip's value: no box of its own, 12 pt [`ds::fg`] text inside the pill.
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
pub(super) fn number_field<S: 'static>(check: &PriceCheck, field: NumberField<'_>, project: Project<S>) -> El {
    let NumberField { field, width, placeholder, label, color, style } = field;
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
    reason = "`(1.2 + chars) * 7.8 + 2` is the reference's CSS width formula; `mul_add` would round differently"
)]
pub(super) fn number_width(text: &str) -> f32 {
    let chars = usize_to_f32(text.chars().count().max(2));
    (1.2 + chars) * 7.8 + 2.0
}

/// A `StatFilter`'s display text: internal trade ids are the app's own labels, with the number
/// placeholders left for [`ui::item_modifier_text`] to fill.
pub(super) fn stat_text(filter: &StatFilter) -> String {
    match filter.first_trade_id() {
        Some(id) if wraex_poe1::filters::INTERNAL_TRADE_IDS.contains(&id) => i18n::fmt(id, &["#", "#"]),
        _ => filter.text.clone(),
    }
}

/// `FilterModifier.vue`'s `showQ20Notice` set.
pub(super) fn shows_quality(trade_id: Option<&str>) -> bool {
    matches!(
        trade_id,
        Some(
            "item.armour"
                | "item.evasion_rating"
                | "item.energy_shield"
                | "item.ward"
                | "item.total_dps"
                | "item.physical_dps"
        )
    )
}

/// `FilterModifier.vue`'s `showTag`.
pub(super) fn shows_tag(filter: &StatFilter, item: &Item, grouped: bool) -> bool {
    filter.tag != FilterTag::Property
        && filter.tag != FilterTag::MercenarySupport
        && filter.first_trade_id() != Some("item.has_empty_modifier")
        && !item.ref_name_is("Chronicle of Atzoatl")
        && !item.ref_name_is("Mirrored Tablet")
        && !item.ref_name_is("Filled Coffin")
        && !item.ref_name_is("Viscera")
        && item.category != Some(ItemCategory::Gem)
        && !(item.rarity == Some(Rarity::Unique)
            && filter.tag == FilterTag::EXPLICIT
            && (filter.roll.as_ref().is_some_and(|roll| roll.bounds.is_some()) || filter.hidden.is_some())
            && !grouped)
}

/// `FilterModifier.vue`'s `miniFilter`.
pub(super) fn is_mini(filter: &StatFilter, item: &Item) -> bool {
    filter.hidden.is_none()
        && (filter.tag == FilterTag::MercenarySupport
            || (filter.tag == FilterTag::Property && item.ref_name_is("Mercenary Warrant"))
            || item.ref_name_is("Mirrored Tablet")
            || item.ref_name_is("Filled Coffin")
            || item.category == Some(ItemCategory::Gem))
}

/// The `filters.tag_<tag>` label plus `x N` when several sources make it up.
pub(super) fn tag_label(filter: &StatFilter) -> String {
    let tag = filter.tag.as_str().replace('-', "_");
    let mut label = i18n::t(&format!("filters.tag_{tag}"));
    if filter.sources.len() > 1 {
        label.push_str(" x ");
        label.push_str(&filter.sources.len().to_string());
    }
    label
}

/// The item's or currency's image (`FilterModifier.vue`'s mercenary icon, the roll markers
/// and the influence badges): the reference's own `/images` art, or an item's CDN icon.
pub(super) fn image(picture: &art::Picture, size: f32) -> El {
    art::picture(wraex_core::GameId::Poe1, picture, (size, size))
}
