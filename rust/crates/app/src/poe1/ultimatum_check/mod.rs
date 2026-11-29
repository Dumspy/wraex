//! The Inscribed Ultimatum check in the item check, modelled on the map check's card
//! ([`crate::poe1::map_check`]). Upstream has no Ultimatum support, so there is no reference.
//!
//! The redesign draws it as `docs/design/screens/04-ultimatum.html`: a scroll tile and verdict
//! badge in the header, the sacrifice / reward / profit summary, one row per rolled modifier
//! with its mark, and the monsters line in the footer.

use rune::{El, col, row, text};
use wraex_poe1::map_check as decisions;
use wraex_poe1::prices::{Prices, display_rounding};
use wraex_poe1::ultimatum::{Ultimatum, UltimatumModifier, UltimatumValue, value};
use wraex_poe1::ultimatum_check::{self as rules, UltimatumCheckConfig, Verdict};

use crate::poe1::i18n;
use crate::poe1::item_check::Project;
use crate::theme::{self, ds as tokens, text as type_};
use crate::ui::ds::{Hint, Mark, card, card_header, footer, mark_tile, segmented};
use crate::ui::{art, icon};

/// The tier numerals the game writes after a modifier's name (`I` is left off).
const TIERS: [&str; 4] = ["I", "II", "III", "IV"];

/// A tier's numeral; tiers outside `I`..`IV` read as `IV`, as the game caps them.
fn tier_numeral(tier: u8) -> &'static str {
    TIERS.get(usize::from(tier.saturating_sub(1)).min(3)).copied().unwrap_or("IV")
}

/// The item check's Ultimatum card.
#[expect(
    clippy::too_many_arguments,
    reason = "the card's parts are the mock's own cells; grouping them in a struct would only rename them"
)]
pub fn view<S: 'static>(
    ultimatum: &Ultimatum,
    config: &UltimatumCheckConfig,
    profile: u32,
    prices: &Prices,
    scene: bool,
    project: Project<S>,
) -> El {
    let card = card("ultimatum-check")
        .w_full()
        .max_w(540.0)
        .focusable(true)
        .autofocus()
        .no_focus_ring()
        .on_key(move |s: &mut S, event: &rune::KeyEvent, _tx: &mut rune::Tx| match &event.key {
            rune::Key::Command('p') => {
                project(s).open_price_check();
                true
            }
            _ => false,
        })
        .child(header(ultimatum, config, profile))
        .child(summary(ultimatum, prices))
        .child(modifiers_section(ultimatum, config, profile, project));
    let card = card.child(footer(
        "ultimatum-check-footer",
        monsters(ultimatum),
        vec![Hint::new("ultimatum-check-hint-price", "Price check", "Ctrl P", true, move |s: &mut S| {
            project(s).open_price_check();
        })],
    ));
    let window = col().key("ultimatum-check-window").w_full();
    if scene { window.h_full().center().fill(tokens::backdrop()).child(card) } else { window.items_start().child(card) }
}

/// The title, the verdict badge, and the challenge and area under it.
fn header(ultimatum: &Ultimatum, config: &UltimatumCheckConfig, profile: u32) -> El {
    let mut subtitle = ultimatum.challenge.label().to_owned();
    if let Some(level) = ultimatum.area_level {
        subtitle = format!("{subtitle} \u{b7} Area Level {level}");
    }
    card_header(
        "ultimatum-check-header",
        Some(header_tile()),
        &i18n::t("ultimatum.title"),
        tokens::fg(),
        Some(&subtitle),
        Some(verdict_badge(rules::verdict(config, profile, ultimatum))),
    )
}

/// A 30 pt rounded tile with a scroll glyph.
fn header_tile() -> El {
    row()
        .size(30.0, 30.0)
        .radius(7.0)
        .fill(tokens::control_fill())
        .center()
        .child(icon::scroll(18.0, tokens::fg_secondary()))
}

/// The verdict as an outlined badge: red "Don't run", orange "Careful" or green "Run".
fn verdict_badge(verdict: Verdict) -> El {
    let (label, fill, border, ink): (String, rune::Color, rune::Color, rune::Color) = match verdict {
        Verdict::Deadly => {
            (i18n::t("ultimatum.dont_run"), tokens::red().alpha(0.14), tokens::red().alpha(0.4), tokens::red())
        }
        Verdict::Warning => {
            (i18n::t("ultimatum.careful"), tokens::orange().alpha(0.14), tokens::orange().alpha(0.4), tokens::orange())
        }
        Verdict::Fine => ("Run".to_owned(), tokens::green().alpha(0.12), tokens::green().alpha(0.35), tokens::green()),
    };
    row()
        .key("ultimatum-check-verdict")
        .px(10.0)
        .py(4.0)
        .radius(tokens::RADIUS_CONTROL)
        .border(1.0, border)
        .border_layout()
        .items_center()
        .fill(fill)
        .child(text(label).key("ultimatum-check-verdict-text").font(tokens::type_::BODY_MEDIUM).color(ink))
}

/// The three-column deal: the sacrifice, the reward, and the profit if the trial is won.
fn summary(ultimatum: &Ultimatum, prices: &Prices) -> El {
    let value = value(ultimatum, crate::poe1::price_check::data(), prices);
    let sacrifice_value = value_cell("ultimatum-check-sacrifice-value", value.sacrifice, prices);
    let reward_value = value_cell("ultimatum-check-reward-value", value.reward, prices);
    row()
        .key("ultimatum-check-summary")
        .w_full()
        .gap(12.0)
        .px(16.0)
        .py(14.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], tokens::divider())
        .child(summary_column("sacrifice", "Sacrifice", &sacrifice_text(ultimatum), sacrifice_value))
        .child(summary_column("reward", "Reward", ultimatum.reward.description(), reward_value))
        .child(summary_column("if-you-win", "If you win", "", profit_cell(value.profit(), prices)))
}

/// One column of the deal summary: its muted label, its text and its value line.
fn summary_column(key: &str, label: &str, content: &str, value: El) -> El {
    let mut column = col().key(format!("ultimatum-check-{key}")).grow(1.0).min_w(0.0).gap(4.0).child(
        text(label).key(format!("ultimatum-check-{key}-label")).font(tokens::type_::CAPTION).color(tokens::fg_muted()),
    );
    if !content.is_empty() {
        column = column.child(
            text(content.to_owned())
                .key(format!("ultimatum-check-{key}-text"))
                .font(tokens::type_::BODY)
                .wrap()
                .min_w(0.0),
        );
    }
    column.child(value)
}

/// A muted `87 [chaos]` value line, or the card's dash while poe.ninja has no price for it.
fn value_cell(key: &str, chaos: Option<f64>, prices: &Prices) -> El {
    let cell = row().key(key).gap(4.0).items_center();
    match chaos.filter(|_| !prices.is_empty()) {
        Some(chaos) => {
            let (amount, icon) = price_parts(prices, chaos);
            cell.child(text(amount).key(format!("{key}-text")).font(tokens::type_::BODY).color(tokens::fg_secondary()))
                .child(art::local(wraex_core::GameId::Poe1, icon, 14.0).a11y_hidden())
        }
        None => {
            cell.child(text("\u{2014}").key(format!("{key}-text")).font(tokens::type_::BODY).color(tokens::fg_muted()))
        }
    }
}

/// The green (or red) profit, as the mock's 20 pt headline; a muted dash while it is unknown.
fn profit_cell(profit: Option<f64>, prices: &Prices) -> El {
    let headline = || rune::tok::TextStyle::new(20.0, 700.0).lh(24.0);
    let Some(profit) = profit.filter(|_| !prices.is_empty()) else {
        return text("\u{2014}").key("ultimatum-check-profit").font(headline()).color(tokens::fg_muted());
    };
    let (amount, icon) = price_parts(prices, profit.abs());
    let (signed, color) =
        if profit < 0.0 { (format!("-{amount}"), tokens::red()) } else { (format!("+{amount}"), tokens::green()) };
    row()
        .gap(4.0)
        .items_center()
        .child(text(signed).key("ultimatum-check-profit").font(headline()).color(color))
        .child(art::local(wraex_core::GameId::Poe1, icon, 20.0).a11y_hidden())
}

/// The value's amount and its orb icon, as the mock splits them (`87` + a chaos icon).
fn price_parts(prices: &Prices, chaos: f64) -> (String, &'static str) {
    let price = prices.auto_currency(chaos);
    let amount = display_rounding(price.min, false);
    let icon = if price.currency == "div" { "divine.png" } else { "chaos.png" };
    (amount, icon)
}

/// "Trial modifiers" with the profile picker, then one row per rolled modifier.
fn modifiers_section<S: 'static>(
    ultimatum: &Ultimatum,
    config: &UltimatumCheckConfig,
    profile: u32,
    project: Project<S>,
) -> El {
    let mut rows = col().key("ultimatum-check-mods").w_full();
    for (index, modifier) in ultimatum.modifiers.iter().enumerate() {
        rows = rows.child(modifier_row(modifier, index, config, profile, project));
    }
    col()
        .key("ultimatum-check-trial")
        .w_full()
        .pt(6.0)
        .px(8.0)
        .pb(8.0)
        .child(
            row()
                .key("ultimatum-check-trial-header")
                .px(8.0)
                .pt(6.0)
                .pb(4.0)
                .items_center()
                .child(
                    text("Trial modifiers")
                        .key("ultimatum-check-trial-label")
                        .font(tokens::type_::LABEL)
                        .color(tokens::fg_muted())
                        .grow(1.0),
                )
                .child(segmented(
                    "ultimatum-check-profile",
                    &[("1", "I"), ("2", "II"), ("3", "III")],
                    &profile.to_string(),
                    move |s: &mut S, id: &str| {
                        if let Ok(profile) = id.parse::<u32>() {
                            project(s).maps.profile = profile;
                        }
                    },
                )),
        )
        .child(rows)
}

/// One modifier row: the mark tile, the name and tier, and the description under them.
fn modifier_row<S: 'static>(
    modifier: &UltimatumModifier,
    index: usize,
    config: &UltimatumCheckConfig,
    profile: u32,
    project: Project<S>,
) -> El {
    let current = rules::decision(config, profile, &modifier.name, modifier.tier);
    let mark = Mark::of(current);
    let name = modifier.name.clone();
    let tier = modifier.tier;
    let mut line = row()
        .key(format!("ultimatum-mod-{index}"))
        .w_full()
        .px(8.0)
        .py(7.0)
        .gap(10.0)
        .radius(tokens::RADIUS_ROW)
        .items_start()
        .hover(tokens::row_hover())
        .on_press(move |s: &mut S| {
            let check = project(s);
            let profile = check.maps.profile;
            let config = &mut check.ultimatum;
            let current = rules::decision(config, profile, &name, tier).map_or_else(|| "-".to_owned(), String::from);
            let next = decisions::next_decision(&current);
            rules::set_decision(config, profile, &name, tier, next);
        });
    if let Some(tint) = mark.tint() {
        line = line.fill(tint);
    }
    line = line.child(mark_tile(mark).key(format!("ultimatum-mod-{index}-mark")));
    let mut lines = col().key(format!("ultimatum-mod-{index}-text")).grow(1.0).min_w(0.0).gap(2.0);
    let mut title = row().key(format!("ultimatum-mod-{index}-name")).gap(4.0).items_center();
    title = title.child(
        text(modifier.name.clone())
            .key(format!("ultimatum-mod-{index}-name-text"))
            .font(tokens::type_::BODY_MEDIUM)
            .truncate(),
    );
    if modifier.tier > 1 {
        title = title.child(
            text(tier_numeral(modifier.tier))
                .key(format!("ultimatum-mod-{index}-tier"))
                .font(tokens::type_::CAPTION)
                .color(tokens::fg_secondary()),
        );
    }
    lines = lines.child(title);
    for (line, content) in modifier.description.split('\n').enumerate() {
        lines = lines.child(
            text(content.to_owned())
                .key(format!("ultimatum-mod-{index}-description-{line}"))
                .font(tokens::type_::CAPTION)
                .color(tokens::fg_secondary())
                .wrap(),
        );
    }
    let mut row = line.child(lines);
    if config.show_new_mods && current.is_none_or(|value| value == '-') {
        row = row.child(icon::eye_slash(14.0, tokens::fg_muted()).key(format!("ultimatum-mod-{index}-seen-icon")));
    }
    row
}

/// `Vaal Orb ×20`; a unique has no stack count.
fn sacrifice_text(ultimatum: &Ultimatum) -> String {
    ultimatum
        .sacrifice
        .count
        .map_or_else(|| ultimatum.sacrifice.name.clone(), |count| format!("{} \u{d7}{count}", ultimatum.sacrifice.name))
}

/// The worth line, "Sacrifice worth 87c · Reward worth 174c", and under it the profit if the
/// encounter is won, green or red.
///
/// The price check draws it too (the item check's redesigned card has its own three columns);
/// `prefix` keys the elements. Empty until the price list has loaded.
pub fn value_lines(prefix: &str, value: UltimatumValue, prices: &Prices) -> Vec<El> {
    if prices.is_empty() {
        return Vec::new();
    }
    let part = |key: &str, chaos: Option<f64>| chaos.map(|chaos| i18n::fmt(key, &[&compact_price(prices, chaos)]));
    let parts: Vec<String> =
        [part("ultimatum.value_sacrifice", value.sacrifice), part("ultimatum.value_reward", value.reward)]
            .into_iter()
            .flatten()
            .collect();
    let mut lines = Vec::new();
    if !parts.is_empty() {
        lines.push(
            text(parts.join(" \u{b7} "))
                .key(format!("{prefix}-value"))
                .font(type_::SM)
                .color(theme::gray(400))
                .py(theme::rem(0.125)),
        );
    }
    if let Some(profit) = value.profit() {
        let amount = compact_price(prices, profit.abs());
        let (signed, color) = if profit < 0.0 {
            (format!("-{amount}"), theme::red(400))
        } else {
            (format!("+{amount}"), theme::green(500))
        };
        lines.push(
            text(i18n::fmt("ultimatum.profit", &[&signed]))
                .key(format!("{prefix}-profit"))
                .font(type_::SM)
                .color(color)
                .py(theme::rem(0.125)),
        );
    }
    lines
}

/// `compact_price`: the value in the orb poe.ninja prices it in (`87c`, `2.4div`).
pub fn compact_price(prices: &Prices, chaos: f64) -> String {
    let price = prices.auto_currency(chaos);
    let amount = display_rounding(price.min, false);
    match price.currency {
        "div" => format!("{amount}div"),
        _ => format!("{amount}c"),
    }
}

/// "Monsters: 10% increased damage, 30% more life": the encounter's own multiplier, display only.
fn monsters(ultimatum: &Ultimatum) -> Option<El> {
    let parts: Vec<String> = [
        ultimatum.monster_damage.map(|value| i18n::fmt("ultimatum.monster_damage", &[&value.to_string()])),
        ultimatum.monster_life.map(|value| i18n::fmt("ultimatum.monster_life", &[&value.to_string()])),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() {
        return None;
    }
    Some(
        text(i18n::fmt("ultimatum.monsters", &[&parts.join(", ")]))
            .key("ultimatum-check-monsters-text")
            .font(tokens::type_::BODY)
            .color(tokens::fg_secondary()),
    )
}
