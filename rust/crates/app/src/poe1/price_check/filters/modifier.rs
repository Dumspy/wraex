//! `FilterModifier.vue`: one stat row — checkbox, text, tags, tiers, roll fields — with
//! `FilterModifierTiers.vue` and `FilterModifierOptions.vue` folded in.

use rune::{El, col, row, text};
use wraex_core::Rarity;
use wraex_poe1::filters::{FilterTag, StatFilter};
use wraex_poe1::parser::calc_q20::get_trade_max_quality;
use wraex_poe1::parser::item::Item;
use wraex_poe1::parser::meta::ItemCategory;
use wraex_poe1::parser::modifiers::StatSource;

use crate::poe1::i18n;
use crate::poe1::price_check::view::Project;
use crate::poe1::price_check::{InputField, NumericPart, PriceCheck, StatPath};
use crate::theme::ds;
use crate::ui::art;
use crate::ui::ds::check_tile;
use crate::ui::icon;

use super::{
    FieldStyle, NumberField, ROLL_WIDTH, is_mini, modifier_text_colored, number_field, shows_quality, shows_tag,
    stat_text, tag_badge, tag_label,
};

/// `FilterModifier.vue`.
///
/// `expanded` is `Some` for a `FilterGroup`'s own row (with its chevron), `None` otherwise.
/// `input_override` replaces the default min/max slot, as `FilterGroup.vue` does for a
/// mercenary's 6-link row (the gem links).
#[expect(
    clippy::too_many_arguments,
    reason = "one argument per prop FilterModifier.vue takes, plus the view's state projection"
)]
pub fn view<S: 'static>(
    check: &PriceCheck,
    filter: &StatFilter,
    item: &Item,
    grouped: bool,
    expanded: Option<bool>,
    path: StatPath,
    input_override: Option<El>,
    project: Project<S>,
) -> El {
    let key = path.key();
    let mini = is_mini(filter, item);
    let show_inputs = filter.roll.is_some() && filter.oils.is_none();
    let show_bounds = item.rarity == Some(Rarity::Unique);
    let options = roll_options(filter);

    let mut main = col().grow(1.0).min_w(0.0).gap(2.0);
    let mut first = row().key(format!("stat-{key}-line")).w_full().min_w(0.0).items_center().gap(6.0);
    let mut label_area = row().grow(1.0).min_w(0.0).shrink().items_center().gap(4.0);
    label_area = label_area.child(label(filter, mini, path, project));
    if let Some(open) = expanded {
        let group = super::path_group(path);
        label_area = label_area.child(
            row()
                .key(format!("stat-{key}-expand"))
                .size(16.0, 16.0)
                .center()
                .focusable(true)
                .role("button")
                .label("expand")
                .on_press(move |s: &mut S| project(s).toggle_group_expanded(group))
                .child(if open {
                    icon::chevron(9.0, false, ds::fg_muted())
                } else {
                    icon::chevron_right(9.0, ds::fg_muted())
                }),
        );
    }
    first = first.child(label_area);
    if mini && !show_inputs {
        first = first.child(tiers(filter, item, path));
    }
    if let Some(inputs) = input_override {
        first = first.child(inputs);
    } else if show_inputs {
        first = first.child(inputs(check, filter, item, path, project));
    } else if mini && let Some(options) = &options {
        first = first.child(options_view(path, filter, options, false, project));
    }
    main = main.child(first);

    if !mini {
        let mut second = row().key(format!("stat-{key}-meta")).w_full().min_w(0.0).items_center().gap(6.0);
        if filter.hidden.is_some() {
            second = second.child(icon::eye_slash(11.0, ds::fg_muted()));
        }
        let mut tags = row().grow(1.0).min_w(0.0).items_center().gap(4.0).flex_wrap();
        if filter.not == Some(true) {
            tags = tags.child(tag_badge(&i18n::t("filters.tag_not"), FilterTag::PSEUDO));
        }
        if shows_tag(filter, item, grouped) {
            tags = tags.child(tag_badge(&tag_label(filter), filter.tag));
        }
        if !show_bounds {
            tags = tags.child(tiers(filter, item, path));
        }
        if let Some(options) = &options {
            tags = tags.child(options_view(path, filter, options, true, project));
        }
        second = second.child(tags);
        main = main.child(second);
        if let Some(reminder) = &filter.reminder_text {
            main = main.child(
                text(reminder)
                    .key(format!("stat-{key}-reminder"))
                    .font(ds::type_::CAPTION.italic())
                    .color(ds::fg_muted()),
            );
        }
    }

    let mut root = row()
        .key(format!("stat-{key}"))
        .w_full()
        .px(6.0)
        .py(5.0)
        .gap(8.0)
        .items_center()
        .radius(ds::RADIUS_ROW)
        .border_sides([0.0, 0.0, 1.0, 0.0], ds::divider())
        .border_layout()
        .child(check_button(filter, path, project));
    // `FilterModifier.vue`'s `.filter:not(:hover) > .mods { display: none }`: the sources
    // panel is drawn by the block (an anchored overlay) only while this row is hovered.
    if shows_source_info(check, filter) {
        root = root.on_hover_change(move |s: &mut S, inside: bool, _tx: &mut rune::Tx| {
            let check = project(s);
            if inside {
                check.source_hover = Some(path);
            } else if check.source_hover == Some(path) {
                check.source_hover = None;
            }
        });
    }
    if grouped {
        root = root.pl(12.0);
    }
    root = root.child(main);
    if let Some(anointment) = super::anointment::view(filter) {
        root = root.child(row().key(format!("stat-{key}-anointment")).items_center().child(anointment));
    }
    root
}

/// The row's check tile: a [`check_tile`] button, `filter.disabled = !checked`.
fn check_button<S: 'static>(filter: &StatFilter, path: StatPath, project: Project<S>) -> El {
    let checked = !filter.disabled;
    row()
        .key(format!("stat-{}-toggle", path.key()))
        .size(22.0, 22.0)
        .center()
        .shrink()
        .focusable(true)
        .role("button")
        .label(if checked { "checked" } else { "unchecked" })
        .on_press(move |s: &mut S| project(s).toggle_stat(path))
        .child(check_tile(checked))
}

/// The text button: `smartToggle` on a press. A checked row's text is [`ds::fg`], an
/// unchecked one's [`ds::fg_secondary`].
fn label<S: 'static>(filter: &StatFilter, mini: bool, path: StatPath, project: Project<S>) -> El {
    let key = path.key();
    let mut button = row()
        .key(format!("stat-{key}-label"))
        .shrink()
        .min_w(0.0)
        .items_center()
        .gap(4.0)
        .focusable(true)
        .role("button")
        .on_press(move |s: &mut S| project(s).smart_toggle_stat(path));
    if let Some(icon) = filter.mercenary.as_ref().and_then(|mercenary| mercenary.icon.as_deref()) {
        // `<img v-if="filter.mercenary?.icon" :src="filter.mercenary.icon">`
        button = button.child(super::image(&art::Picture::cdn(icon), 14.0));
    }
    if filter.not == Some(true) && mini {
        button = button.child(tag_badge(&i18n::t("filters.tag_not"), FilterTag::PSEUDO));
    }
    let roll = filter.roll.as_ref().map(|roll| roll.value);
    let color = if filter.disabled { ds::fg_secondary() } else { ds::fg() };
    button.child(
        modifier_text_colored(&format!("stat-{key}-text"), &stat_text(filter), roll, ds::type_::BODY, color).truncate(),
    )
}

/// `FilterModifierTiers.vue`: the tier badges a modifier's sources carry.
#[expect(
    clippy::float_cmp,
    reason = "the tier is an integer-valued f64; `===` is what `FilterModifierTiers.vue` compares"
)]
fn tiers(filter: &StatFilter, item: &Item, path: StatPath) -> El {
    let mut tags: Vec<(&'static str, f64)> = Vec::new();
    if let Some(mercenary) = &filter.mercenary
        && let Some(tier) = mercenary.tier
    {
        let kind = match tier {
            4 => "merc-gilded",
            3 => "tier-1",
            _ if mercenary.max_tier == Some(true) => "tier-2",
            _ => "not-tier-1",
        };
        tags.push((kind, f64::from(tier)));
    }
    let jewel_like = matches!(
        item.category,
        Some(ItemCategory::Jewel | ItemCategory::ClusterJewel | ItemCategory::MemoryLine | ItemCategory::Idol)
    );
    let property_like =
        matches!(filter.tag, FilterTag::EXPLICIT | FilterTag::PSEUDO) || filter.tag == FilterTag::Property;
    for source in filter.stat_sources() {
        let Some(tier) = source.modifier.info.tier else { continue };
        if property_like && !jewel_like {
            match tier {
                t if t == 1.0 => tags.push(("tier-1", t)),
                t if t == 2.0 => tags.push(("tier-2", t)),
                _ => {}
            }
        } else if tier >= 2.0 {
            tags.push(("not-tier-1", tier));
        }
    }
    tags.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut out = row().key(format!("stat-{}-tiers", path.key())).items_center().gap(4.0);
    for (index, (kind, tier)) in tags.iter().enumerate() {
        let label = if *kind == "merc-gilded" {
            i18n::t("filters.tier_gilded")
        } else {
            i18n::fmt("filters.tier", &[&wraex_core::js::number_to_string(*tier)])
        };
        out = out.child(tier_badge(index, kind, &label));
    }
    out
}

/// One `.tier-1`, `.tier-2`, `.not-tier-1` or `.merc-gilded` badge: the [`super::tag_badge`]
/// pill with [`ds::gold`] text.
fn tier_badge(index: usize, kind: &'static str, label: &str) -> El {
    row()
        .key(format!("tier-{kind}-{index}"))
        .radius(ds::RADIUS_KEYCAP)
        .px(5.0)
        .py(1.0)
        .center_y()
        .fill(ds::keycap())
        .child(text(label).font(ds::type_::SMALL).color(ds::gold()))
}

/// `FilterModifierOptions.vue`'s `RollOption`.
struct RollOption {
    text: String,
    value: f64,
}

/// `FilterModifier.vue`'s `rollOptions`.
fn roll_options(filter: &StatFilter) -> Option<Vec<RollOption>> {
    if filter.tag == FilterTag::MercenarySupport && filter.option.is_some() {
        return Some(vec![
            RollOption { text: i18n::t("filters.option_merc_required"), value: 1.0 },
            RollOption { text: i18n::t("filters.option_merc_optional"), value: 0.0 },
        ]);
    }
    if filter.first_trade_id() == Some("item.has_empty_modifier") {
        return Some(vec![
            RollOption { text: i18n::t("filters.option_empty_affix"), value: 0.0 },
            RollOption { text: i18n::t("filters.option_empty_prefix"), value: 1.0 },
            RollOption { text: i18n::t("filters.option_empty_suffix"), value: 2.0 },
        ]);
    }
    None
}

/// The roll-option buttons. `always` draws the checked one on the active fill (the second
/// line's style), otherwise the active fill tracks the filter being on.
fn options_view<S: 'static>(
    path: StatPath,
    filter: &StatFilter,
    options: &[RollOption],
    always: bool,
    project: Project<S>,
) -> El {
    let checked = filter.option.as_ref().map(|option| option.value);
    let enabled = !filter.disabled;
    let mut out = row().key(format!("stat-{}-options", path.key())).items_center().gap(4.0);
    for (index, option) in options.iter().enumerate() {
        let value = option.value;
        let is_checked = checked == Some(value);
        let highlighted = if always { is_checked } else { is_checked && enabled };
        out = out.child(
            row()
                .key(format!("stat-{}-option-{index}", path.key()))
                .px(5.0)
                .py(1.0)
                .items_center()
                .justify_center()
                .radius(ds::RADIUS_KEYCAP)
                .fill(if highlighted { ds::segment_active() } else { ds::keycap() })
                .focusable(true)
                .role("button")
                .label(option.text.clone())
                .on_press(move |s: &mut S| project(s).click_stat_option(path, value))
                .child(text(option.text.as_str()).font(ds::type_::SMALL).color(if highlighted {
                    ds::fg()
                } else {
                    ds::fg_secondary()
                })),
        );
    }
    out
}

/// `FilterModifier.vue`'s input slot: the q20 notice, roll-source images, minus and plus.
fn inputs<S: 'static>(check: &PriceCheck, filter: &StatFilter, item: &Item, path: StatPath, project: Project<S>) -> El {
    let key = path.key();
    let mut block = row().key(format!("stat-{key}-inputs")).items_center().gap(4.0).shrink();
    if shows_quality(filter.first_trade_id()) {
        block = block.child(
            text(i18n::fmt("item.prop_quality", &[&wraex_core::js::number_to_string(get_trade_max_quality(item))]))
                .key(format!("stat-{key}-quality"))
                .font(ds::type_::SMALL)
                .color(ds::fg_muted()),
        );
    }
    let (volatile, reflecting, increased) = roll_tags(filter);
    if volatile || reflecting {
        // `FilterModifier.vue`'s `rollTags`: `/images/VolatileVaalOrb.png` or
        // `/images/ReflectingMist.png`.
        let name = if volatile { "VolatileVaalOrb.png" } else { "ReflectingMist.png" };
        block = block.child(super::image(&art::Picture::local(name), 14.0));
    }
    if increased {
        block = block.child(super::image(&art::Picture::local("increased.png"), 14.0));
    }
    let min_field = InputField::Stat(path, NumericPart::Min);
    let max_field = InputField::Stat(path, NumericPart::Max);
    block.child(
        row()
            .items_center()
            .gap(4.0)
            .child(number_field(
                check,
                NumberField {
                    field: min_field,
                    width: ROLL_WIDTH,
                    placeholder: "min",
                    label: "min",
                    color: ds::fg(),
                    style: FieldStyle::Roll,
                },
                project,
            ))
            .child(number_field(
                check,
                NumberField {
                    field: max_field,
                    width: ROLL_WIDTH,
                    placeholder: "max",
                    label: "max",
                    color: ds::fg(),
                    style: FieldStyle::Roll,
                },
                project,
            )),
    )
}

/// `FilterModifier.vue`'s `rollTags`: a volatile or reflecting mist, and whether quality (or
/// another increased roll) scales the stat.
fn roll_tags(filter: &StatFilter) -> (bool, bool, bool) {
    use wraex_poe1::parser::stat_translations::RollGeneration;

    let mut volatile = false;
    let mut reflecting = false;
    for source in filter.stat_sources() {
        match source.stat.roll.as_ref().and_then(|roll| roll.generation) {
            Some(RollGeneration::Volatile) => {
                volatile = true;
                break;
            }
            Some(RollGeneration::Reflecting) => {
                reflecting = true;
                break;
            }
            _ => {}
        }
    }
    let increased = filter.stat_sources().any(|source: &StatSource| {
        source.modifier.info.roll_incr.is_some() && source.stat.roll.as_ref().is_some_and(|roll| !roll.unscalable)
    });
    (volatile, reflecting, increased)
}

/// `FilterModifier.vue`'s `showSourceInfo`.
pub(super) fn shows_source_info(check: &PriceCheck, filter: &StatFilter) -> bool {
    if !check.show_sources || filter.sources.is_empty() || filter.option.is_some() {
        return false;
    }
    filter.tag == FilterTag::PSEUDO
        || filter.sources.len() >= 2
        || filter.stat_sources().next().is_some_and(|source| {
            let info = &source.modifier.info;
            info.name.is_some() || info.tier.is_some() || info.rank.is_some()
        })
}
