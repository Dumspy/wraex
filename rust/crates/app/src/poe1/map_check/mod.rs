//! `ref/apt/renderer/src/web/map-check/MapCheck.vue` and `MapStatButton.vue` in Rune.
//!
//! The map check is the item check's other half (`WidgetItemCheck.vue`): for a map-like item
//! (a map, a heist contract or blueprint, an invitation, a chart, a logbook) it shows the map's
//! name, a summary of its marks, every explicit modifier with its mark, and the "wording has
//! changed" notice for a decided stat the game data no longer has.
//!
//! The decisions themselves are [`wraex_poe1::map_check`]'s (`common.ts`, `prepare-map-stats.ts`);
//! this module is only the widget. Clicking a row cycles its mark for the current profile, and
//! the three roman numerals switch profile. The redesign draws it as the mock's card
//! (`docs/design/screens/03-map-check.html`): a mark tile per row, a summary line and a footer.

use rune::{El, col, el, row, spacer, text};
use wraex_core::Rarity;
use wraex_core::js::number_to_string;
use wraex_poe1::map_check::{self, MapCheckConfig, PreparedStat};
use wraex_poe1::parser::item::Item;
use wraex_poe1::parser::modifiers::ModifierType;

use crate::poe1::i18n;
use crate::poe1::item_check::Project;
use crate::theme::ds as tokens;
use crate::ui::ds::{Hint, Mark, card, card_header, footer, list_row, mark_tile, segmented, switch};
use crate::ui::{art, icon};

/// `MapCheck.vue`'s `MEMORY_MAPS`: the maps Maven's Invitation needs a witness from.
const MEMORY_MAPS: [&str; 3] = ["Courtyard of Wasting", "Chambers of Impurity", "Theatre of Lies"];

/// `MapCheck.vue`: the map check card.
pub fn view<S: 'static>(item: &Item, config: &MapCheckConfig, scene: bool, project: Project<S>) -> El {
    let data = crate::poe1::price_check::data();
    let outdated = config.selected_stats.iter().any(|stat| map_check::is_outdated(data, config.profile, stat));
    let stats = map_check::map_stats(item);

    let card = card("map-check")
        .w_full()
        .max_w(520.0)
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
        .child(header(item, config, project))
        .child(summary(&stats, config))
        .child(body(item, &stats, config, project));
    let card = if outdated {
        card.child(
            row()
                .key("map-check-outdated")
                .px(16.0)
                .py(8.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], tokens::divider())
                .child(
                    text(i18n::t("map_check.has_outdated"))
                        .key("map-check-outdated-text")
                        .font(tokens::type_::CAPTION)
                        .color(tokens::fg_muted())
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                ),
        )
    } else {
        card
    };
    let card = card.child(footer(
        "map-check-footer",
        Some(new_mod_toggle(config, project)),
        vec![Hint::new("map-check-hint-price", "Price check", "Ctrl P", true, move |s: &mut S| {
            project(s).open_price_check();
        })],
    ));
    window(card, scene)
}

/// The card in its scene's backdrop, or over the game.
fn window(card: El, scene: bool) -> El {
    let window = col().key("map-check-window").w_full();
    if scene { window.h_full().center().fill(tokens::backdrop()).child(card) } else { window.items_start().child(card) }
}

/// The header: a map tile, the map's name and its base, and the I/II/III profile picker.
fn header<S: 'static>(item: &Item, config: &MapCheckConfig, project: Project<S>) -> El {
    card_header(
        "map-check-header",
        Some(header_tile()),
        &item.name,
        rarity_color(item),
        Some(&subtitle(item)),
        Some(row().child(segmented(
            "map-check-profile",
            &[("1", "I"), ("2", "II"), ("3", "III")],
            &config.profile.to_string(),
            move |s: &mut S, id: &str| {
                if let Ok(profile) = id.parse::<u32>() {
                    project(s).maps.profile = profile;
                }
            },
        ))),
    )
}

/// A 30 pt rounded tile with a map glyph.
fn header_tile() -> El {
    row()
        .size(30.0, 30.0)
        .radius(7.0)
        .fill(tokens::control_fill())
        .center()
        .child(icon::map(18.0, tokens::fg_secondary()))
}

/// A rare map's name in the rare colour, a unique's in the unique colour, else the card's text.
fn rarity_color(item: &Item) -> rune::Color {
    match item.rarity {
        Some(Rarity::Unique) => tokens::unique(),
        Some(Rarity::Rare) => tokens::rare(),
        _ => tokens::fg(),
    }
}

/// `Map (Tier 16) · Corrupted`.
fn subtitle(item: &Item) -> String {
    let base = item.base_type.clone().unwrap_or_else(|| item.info().name.clone());
    let mut text = match item.map_tier {
        Some(tier) => format!("{base} (Tier {})", number_to_string(tier)),
        None => base,
    };
    if item.is_corrupted.is_some() {
        text.push_str(" \u{b7} Corrupted");
    }
    text
}

/// The summary line: how many dangerous, warning and good marks, and how to change one.
fn summary(stats: &[PreparedStat], config: &MapCheckConfig) -> El {
    let count = |wanted: Mark| {
        stats.iter().filter(|stat| Mark::of(decision(config, &stat.matcher)) == wanted).count().to_string()
    };
    row()
        .key("map-check-summary")
        .w_full()
        .gap(14.0)
        .px(16.0)
        .py(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], tokens::divider())
        .child(summary_count(tokens::red(), &count(Mark::Dangerous), "dangerous"))
        .child(summary_count(tokens::orange(), &count(Mark::Warning), "warning"))
        .child(summary_count(tokens::green(), &count(Mark::Good), "good"))
        .child(spacer())
        .child(
            text("Click a mod to change its mark")
                .key("map-check-summary-hint")
                .font(tokens::type_::CAPTION)
                .color(tokens::fg_secondary()),
        )
}

/// One `● 2 dangerous` reading.
fn summary_count(color: rune::Color, count: &str, label: &str) -> El {
    row()
        .gap(6.0)
        .items_center()
        .child(el().size(8.0, 8.0).radius(2.0).fill(color))
        .child(text(format!("{count} {label}")).font(tokens::type_::CAPTION).color(tokens::fg_secondary()))
}

/// The Maven reminder, then the rows (or "Item has no modifiers.").
fn body<S: 'static>(item: &Item, stats: &[PreparedStat], config: &MapCheckConfig, project: Project<S>) -> El {
    let mut body = col().key("map-check-body").w_full().pt(6.0).px(8.0).pb(8.0);
    if has_maven_reminder(item) {
        let mut reminder = row()
            .key("map-check-maven")
            .w_full()
            .px(8.0)
            .pb(4.0)
            .gap(8.0)
            .items_center()
            .child(art::local(wraex_core::GameId::Poe1, "maven-witness.png", 24.0).key("map-check-maven-icon"));
        let mut lines = col().key("map-check-maven-lines").grow(1.0).min_w(0.0);
        for (index, line) in i18n::t("map_check.maven_reminder").split('\n').enumerate() {
            lines = lines.child(
                text(line.to_owned())
                    .key(format!("map-check-maven-text-{index}"))
                    .font(tokens::type_::CAPTION)
                    .color(tokens::fg_muted())
                    .wrap(),
            );
        }
        reminder = reminder.child(lines);
        body = body.child(reminder);
    }
    if stats.is_empty() {
        return body.child(
            row()
                .key("map-check-no-mods")
                .px(8.0)
                .py(4.0)
                .child(text(i18n::t("map_check.no_mods")).key("map-check-no-mods-text").font(tokens::type_::BODY)),
        );
    }
    let mut rows = col().key("map-check-stats").w_full();
    for (index, stat) in stats.iter().enumerate() {
        rows = rows.child(stat_row(stat, index, config, project));
    }
    for (index, unknown) in
        item.unknown_modifiers.iter().filter(|modifier| modifier.kind == ModifierType::Explicit).enumerate()
    {
        rows = rows.child(unknown_modifier(&unknown.text, index));
    }
    body.child(rows)
}

/// Whether Maven's Invitation needs a witness from the map's area.
fn has_maven_reminder(item: &Item) -> bool {
    let Some(area) = item.map_area.as_ref() else { return false };
    MEMORY_MAPS.contains(&area.ref_name.as_str())
}

/// One modifier row: the mark tile and the stat's text, tinted by the mark.
fn stat_row<S: 'static>(stat: &PreparedStat, index: usize, config: &MapCheckConfig, project: Project<S>) -> El {
    let marked = decision(config, &stat.matcher);
    let mark = Mark::of(marked);
    let (text_color, unseen) = match mark {
        Mark::None => (tokens::fg_secondary(), true),
        Mark::Seen => (tokens::fg_secondary(), false),
        _ => (tokens::fg(), false),
    };
    let matcher = stat.matcher.clone();
    let mut row = list_row(&format!("stat-{index}"), false).h(34.0).on_press(move |s: &mut S| {
        let config = &mut project(s).maps;
        let current = decision(config, &matcher).map_or_else(|| "-".to_owned(), String::from);
        let next = map_check::next_decision(&current);
        set_decision(config, &matcher, next);
    });
    if let Some(tint) = mark.tint() {
        row = row.fill(tint);
    }
    row = row.child(mark_tile(mark).key(format!("stat-{index}-mark"))).child(
        text(crate::ui::item_modifier_text::render(&stat.matcher, stat.roll).0)
            .key(format!("stat-{index}-text"))
            .font(tokens::type_::BODY)
            .color(text_color)
            .grow(1.0)
            .min_w(0.0)
            .truncate(),
    );
    if config.show_new_stats && unseen {
        row = row.child(icon::eye_slash(14.0, tokens::fg_muted()).key(format!("stat-{index}-seen-icon")));
    }
    row
}

/// `MapCheck.vue`'s unknown-modifier line: the orange label, the em dash, then the text.
pub fn unknown_modifier(text_: &str, index: usize) -> El {
    let label = format!("{} \u{2014} ", i18n::t("Not recognized modifier"));
    let content = format!("{label}{text_}");
    let span = rune::Span::new(0, label.len()).color(tokens::orange());
    col().key(format!("map-check-unknown-{index}")).w_full().px(8.0).py(4.0).child(
        rune::rich(content, vec![span])
            .key(format!("map-check-unknown-{index}-text"))
            .font(tokens::type_::CAPTION)
            .color(tokens::fg_secondary())
            .wrap(),
    )
}

/// The footer's "New-mod icons" switch: the same setting the maps settings page writes.
fn new_mod_toggle<S: 'static>(config: &MapCheckConfig, project: Project<S>) -> El {
    let on = config.show_new_stats;
    row()
        .key("map-check-show-new")
        .gap(8.0)
        .items_center()
        .child(text("New-mod icons").font(tokens::type_::BODY).color(tokens::fg_secondary()))
        .child(switch("map-check-show-new-switch", "New-mod icons", on, move |s: &mut S| {
            let config = &mut project(s).maps;
            config.show_new_stats = !config.show_new_stats;
        }))
}

/// `config.selectedStats.find(({ matcher }) => matcher === stat.matcher)` and the profile's
/// character in its decision set.
pub fn decision(config: &MapCheckConfig, matcher: &str) -> Option<char> {
    let entry = config.selected_stats.iter().find(|entry| entry.matcher == matcher)?;
    entry.decision.chars().nth(usize::try_from(config.profile.checked_sub(1)?).ok()?)
}

/// `decision.value = …`: `decisionCreate` into the entry, pushing a new one when there is none.
pub fn set_decision(config: &mut MapCheckConfig, matcher: &str, value: &str) {
    let profile = config.profile;
    let update =
        config.selected_stats.iter().find(|entry| entry.matcher == matcher).map(|entry| entry.decision.clone());
    let next = map_check::decision_create(value, profile, update.as_deref().unwrap_or("---"));
    match config.selected_stats.iter_mut().find(|entry| entry.matcher == matcher) {
        Some(entry) => entry.decision = next,
        None => config
            .selected_stats
            .push(wraex_poe1::map_check::MapCheckStat { matcher: matcher.to_owned(), decision: next }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> MapCheckConfig {
        MapCheckConfig {
            profile: 1,
            show_new_stats: false,
            selected_stats: vec![
                wraex_poe1::map_check::MapCheckStat {
                    matcher: "Players have #% to all maximum Resistances".to_owned(),
                    decision: "w--".to_owned(),
                },
                wraex_poe1::map_check::MapCheckStat {
                    matcher: "#% increased Monster Movement Speed".to_owned(),
                    decision: "d--".to_owned(),
                },
            ],
        }
    }

    #[test]
    fn a_profiles_decision_comes_from_its_character() {
        let config = config();
        assert_eq!(decision(&config, "Players have #% to all maximum Resistances"), Some('w'));
        assert_eq!(decision(&config, "#% increased Monster Movement Speed"), Some('d'));
        assert_eq!(decision(&config, "not selected"), None);
    }

    #[test]
    fn clicking_cycles_and_creates_an_entry() {
        let mut config = config();
        set_decision(&mut config, "#% increased Monster Movement Speed", "g");
        assert_eq!(config.selected_stats[1].decision, "g--");
        // A stat with no entry is pushed with the default `---` set patched.
        set_decision(&mut config, "Area contains two Unique Bosses", "g");
        let entry = config.selected_stats.last().unwrap();
        assert_eq!((entry.matcher.as_str(), entry.decision.as_str()), ("Area contains two Unique Bosses", "g--"));
        // The second profile writes its own character.
        config.profile = 2;
        set_decision(&mut config, "#% increased Monster Movement Speed", "w");
        assert_eq!(config.selected_stats[1].decision, "gw-");
    }

    /// The subtitle carries the base, its tier and corruption; the title is the item's name.
    #[test]
    fn the_subtitle_names_the_base_tier_and_corruption() {
        let parse = |slug: &str| {
            wraex_poe1::parser::parse_clipboard(crate::poe1::price_check::data(), &crate::corpus(slug)).unwrap()
        };
        let normal = parse("map-normal-t16");
        assert_eq!(subtitle(&normal), "Map (Tier 16)");
        let corrupted = parse("map-rare-t16-corrupted");
        assert_eq!(subtitle(&corrupted), "Map (Tier 16) \u{b7} Corrupted");
    }
}
