//! The Ultimatum page: every modifier the player has a decision for, its four tiers, and Remove.
//!
//! There is no static list of Ultimatum modifiers, so a row exists only once the item check (or
//! this page) created one, and each chip sets that one tier for the current profile.

use rune::{El, col, row, text};
use serde::Deserialize;
use serde_json::Value;
use wraex_poe1::map_check;
use wraex_poe1::ultimatum_check::{self, UltimatumCheckConfig, UltimatumModDecision};

use crate::settings::pages::{page, tr};
use crate::settings::{Field, Project, Settings};
use crate::theme;
use crate::ui;

/// The four tier numerals, `I`..`IV`.
const TIERS: [&str; 4] = ["I", "II", "III", "IV"];

/// The `maps.profile` both checks decide for.
fn profile(settings: &Settings) -> u32 {
    u32::deserialize(Field::Maps("profile").read(&settings.config)).unwrap_or(1)
}

/// The parts of the `item-check` widget this page reads.
#[derive(Debug, Default, Deserialize)]
struct WidgetView {
    #[serde(default)]
    ultimatum: Option<UltimatumCheckConfig>,
}

/// The item check widget's `ultimatum`, or the defaults when it has none yet.
fn config(settings: &Settings) -> UltimatumCheckConfig {
    crate::settings::widget(&settings.config, "item-check")
        .and_then(|widget| WidgetView::deserialize(widget).ok())
        .and_then(|view| view.ultimatum)
        .unwrap_or_default()
}

/// Write the working copy's `ultimatum`, creating the key an old config lacks.
fn store(settings: &mut Settings, config: &UltimatumCheckConfig) {
    let Ok(value) = serde_json::to_value(config) else { return };
    if let Some(Value::Object(object)) = crate::settings::widget_mut(&mut settings.config, "item-check") {
        object.insert("ultimatum".to_owned(), value);
    }
}

pub fn view<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let profile = profile(settings);
    let config = config(settings);

    let numeral = TIERS.get(usize::try_from(profile.saturating_sub(1)).unwrap_or(0).min(3)).copied().unwrap_or("I");
    let toolbar = row()
        .key("ultimatum-toolbar")
        .w_full()
        .h(48.0)
        .gap(12.0)
        .items_center()
        .child(
            text(tr(settings, "ultimatum.settings_hint"))
                .key("ultimatum-hint")
                .font(theme::ds::type_::CAPTION)
                .color(theme::ds::fg_muted())
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
        )
        .child(
            text(format!("{} {numeral}", tr(settings, "map_check.profile")))
                .key("ultimatum-profile")
                .font(theme::ds::type_::BODY)
                .color(theme::ds::fg_secondary()),
        );

    let mut root = col().key("page-ultimatum").w_full().child(toolbar);
    if config.selected_mods.is_empty() {
        root = root.child(
            row().key("ultimatum-empty").w_full().py(10.0).child(
                text(tr(settings, "ultimatum.settings_empty"))
                    .key("ultimatum-empty-text")
                    .font(theme::ds::type_::BODY)
                    .color(theme::ds::fg_muted())
                    .wrap(),
            ),
        );
    } else {
        let mut list = col().key("ultimatum-list").w_full();
        for (index, modifier) in config.selected_mods.iter().enumerate() {
            list = list.child(entry(settings, modifier, index, profile, project));
        }
        root = root.child(list);
    }
    page("page-ultimatum").child(root)
}

/// One modifier: its name, the four tier chips and Remove.
fn entry<S: 'static>(
    settings: &Settings,
    modifier: &UltimatumModDecision,
    index: usize,
    profile: u32,
    project: Project<S>,
) -> El {
    let mut chips = row().key(format!("ultimatum-{index}-tiers")).gap(theme::rem(0.25)).items_center();
    for tier in 0..TIERS.len() {
        chips = chips.child(chip(modifier, tier, profile, index, project));
    }

    let name = modifier.name.clone();
    let remove = row()
        .key(format!("ultimatum-{index}-remove"))
        .mx(theme::rem(0.25))
        .py(theme::rem(0.25))
        .focusable(true)
        .role("button")
        .label(tr(settings, "Remove"))
        .on_press(move |s: &mut S| {
            let mut config = config(project(s));
            ultimatum_check::remove(&mut config, &name);
            store(project(s), &config);
        })
        .child(ui::icon::times(12.0, theme::ds::fg_muted()));

    row()
        .key(format!("ultimatum-{index}"))
        .w_full()
        .h(32.0)
        .items_center()
        .hover(theme::ds::row_hover())
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::ds::divider())
        .border_layout()
        .child(
            text(modifier.name.clone())
                .key(format!("ultimatum-{index}-name"))
                .font(theme::ds::type_::BODY)
                .color(theme::ds::fg())
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(chips)
        .child(remove)
}

/// One tier's chip: its numeral on the decision's colour, cycling that tier alone.
fn chip<S: 'static>(
    modifier: &UltimatumModDecision,
    tier: usize,
    profile: u32,
    index: usize,
    project: Project<S>,
) -> El {
    let set = modifier.tiers.get(tier).map_or("---", String::as_str);
    let at =
        usize::try_from(profile.saturating_sub(1)).ok().and_then(|profile| set.chars().nth(profile)).unwrap_or('-');
    let (fill, ink) = match at {
        'd' => (theme::ds::red().alpha(0.16), theme::ds::red()),
        'w' => (theme::ds::orange().alpha(0.16), theme::ds::orange()),
        'g' => (theme::ds::green().alpha(0.16), theme::ds::green()),
        's' => (theme::ds::segment_active(), theme::ds::fg_secondary()),
        _ => (theme::ds::control_fill(), theme::ds::fg_muted()),
    };
    let numeral = TIERS.get(tier).copied().unwrap_or("I");
    let key = format!("ultimatum-{index}-tier-{}", tier.saturating_add(1));
    let name = modifier.name.clone();
    let mut chip = row()
        .key(key.clone())
        .w(24.0)
        .h(22.0)
        .justify_center()
        .items_center()
        .radius(5.0)
        .fill(fill)
        .focusable(true)
        .role("button")
        .label(format!("{numeral} {}", decision_label(at)))
        .on_press(move |s: &mut S| {
            let mut config = config(project(s));
            let next = map_check::next_decision(&at.to_string());
            ultimatum_check::set_tier_decision(
                &mut config,
                profile,
                &name,
                u8::try_from(tier).unwrap_or(0).saturating_add(1),
                next,
            );
            store(project(s), &config);
        })
        .child(text(numeral).key(format!("{key}-text")).font(theme::ds::type_::SMALL).color(ink));
    if at == '-' {
        chip = chip.border(1.0, theme::ds::border()).border_layout();
    }
    chip
}

/// The chip's own words, for the accessibility label only.
const fn decision_label(at: char) -> &'static str {
    match at {
        'd' => "deadly",
        'w' => "warning",
        'g' => "good",
        's' => "seen",
        _ => "undecided",
    }
}
