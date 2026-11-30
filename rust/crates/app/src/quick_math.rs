//! The quick bar's maths: currency-aware evaluation, its caption and its history.
//!
//! The overlay key opens the widget menu (`widgets::menu`), which is the quick bar: whatever is
//! typed into its search box is tried as maths first, so `1.5k / 3 + (20 - 2.5) * 4`,
//! `1d to c` and `2.5div - 300c` answer in the palette's first row. This module holds the
//! palette's side of that — the [`Rates`] it converts with, [`evaluate`], the [`format_amount`]
//! it draws, the [`copy_text`] Enter copies and the [`History`] under its empty search. The
//! card itself is `widgets::menu`'s.
//!
//! The evaluator is [`wraex_core::quick_math`]: it knows numbers, `+ - * /`, parentheses, the
//! `k`/`m` suffixes and, through [`evaluate_currency`], currencies. A game's currencies are
//! built here ([`poe1_currencies`], [`poe2_currencies`]) from the rates the shell loaded;
//! without rates only plain maths answers, so `1d` is an unknown unit and `2 + 2` still works.
//!
//! The rates' provenance travels with them ([`Rates::source`], [`Rates::loaded_at_ms`]) so the
//! result's caption can say `1 div = 891 c · poe.ninja · just now` ([`rate_caption`]).

use wraex_core::quick_math::{
    Amount, Currencies, Currency, QuickMathError, evaluate_currency, format_grouped, format_plain,
};

/// The rates the quick bar converts with.
///
/// The shell replaces them when a price fetch lands; a scene or a test sets them directly.
#[derive(Debug, Clone)]
pub struct Rates {
    /// The currencies every amount is evaluated through.
    pub currencies: Currencies,
    /// Where they came from, shown in the caption (`"poe.ninja"`).
    pub source: &'static str,
    /// When they were fetched, in Unix milliseconds; `None` when that is not known.
    pub loaded_at_ms: Option<u64>,
}

/// PoE1's currencies: chaos is the base, and a divine is worth `chaos_per_divine` chaos.
///
/// Without a rate only chaos is known, which is what a fresh install (or an offline one) has:
/// `450c / 12` answers, `1d` is an unknown unit.
pub fn poe1_currencies(chaos_per_divine: Option<f64>) -> Currencies {
    let mut list = vec![currency("c", &["c", "chaos"], 1.0)];
    if let Some(rate) = chaos_per_divine {
        list.push(currency("div", &["d", "div", "divs", "divine", "divines"], rate));
    }
    Currencies { base: "c".to_owned(), list }
}

/// PoE2's currencies: exalted orbs are the base, and the rates are given in exalted orbs.
///
/// Only `("divine", …)` and `("chaos", …)` are known; an id the bar does not have is ignored,
/// so a larger poe.ninja payload can be passed as it is.
pub fn poe2_currencies(rates_in_exalted: &[(&str, f64)]) -> Currencies {
    let mut list = vec![currency("ex", &["ex", "exa", "exalt", "exalts", "exalted"], 1.0)];
    for (id, rate) in rates_in_exalted {
        match *id {
            "divine" => list.push(currency("div", &["d", "div", "divs", "divine", "divines"], *rate)),
            "chaos" => list.push(currency("c", &["c", "chaos"], *rate)),
            _ => {}
        }
    }
    Currencies { base: "ex".to_owned(), list }
}

/// The divine and chaos values in exalted orbs from EE2's poe.ninja overviews (`(type, body)`,
/// as the startup worker fetched them), for [`poe2_currencies`].
///
/// Every overview's `core.rates` is the same table: how many of each core currency one
/// `core.primary` (poe.ninja uses the divine orb) is worth. The first overview that parses and prices the
/// exalted orb answers; `None` when none does.
pub fn poe2_rates_in_exalted(overviews: &[(&'static str, String)]) -> Option<Vec<(String, f64)>> {
    #[derive(serde::Deserialize)]
    struct Overview {
        core: wraex_poe2::prices::OverviewCore,
    }
    overviews.iter().find_map(|(_, body)| {
        let core = serde_json::from_str::<Overview>(body).ok()?.core;
        // How many of `id` one primary currency is worth; the primary itself is 1.
        let per_primary = |id: &str| {
            if id == core.primary { Some(1.0) } else { core.rates.get(id).copied().filter(|rate| *rate > 0.0) }
        };
        let exalted = per_primary("exalted")?;
        let rates: Vec<(String, f64)> = ["divine", "chaos"]
            .into_iter()
            .filter_map(|id| Some((id.to_owned(), exalted / per_primary(id)?)))
            .collect();
        Some(rates)
    })
}

/// One [`Currency`] of a game's list.
fn currency(short: &str, aliases: &[&str], value: f64) -> Currency {
    Currency { short: short.to_owned(), aliases: aliases.iter().map(|alias| (*alias).to_owned()).collect(), value }
}

/// The bar's evaluation: [`evaluate_currency`] with the rates' currencies, or with none.
///
/// Without rates the currencies are empty, so a currency word is an unknown unit and plain
/// maths still answers.
pub fn evaluate(text: &str, rates: Option<&Rates>) -> Result<Amount, QuickMathError> {
    let none = Currencies::default();
    let currencies = rates.map_or(&none, |rates| &rates.currencies);
    evaluate_currency(text, currencies)
}

/// How the result row shows an amount: the grouped value and, when it is in one, its unit
/// (`200 c`, `1,234.5 div`).
pub fn format_amount(amount: &Amount) -> String {
    let value = format_grouped(amount.value);
    match &amount.unit {
        Some(unit) => format!("{value} {unit}"),
        None => value,
    }
}

/// What Enter copies: the plain value, without grouping or unit, as a trade site's field wants.
pub fn copy_text(amount: &Amount) -> String {
    format_plain(amount.value)
}

/// The result's caption: the conversion rate the answer used and where it came from.
///
/// `None` for a plain number (no unit, no rate to show). Otherwise the first non-base currency's
/// rate, e.g. `1 div = 891 c · poe.ninja · 4 min ago`; the age is left out when the rates have
/// no fetch time.
pub fn rate_caption(amount: &Amount, rates: Option<&Rates>, now_ms: u64) -> Option<String> {
    amount.unit.as_deref()?;
    let rates = rates?;
    let base = rates.currencies.base.as_str();
    let currency = rates.currencies.list.iter().find(|currency| currency.short != base)?;
    let rate = format_grouped(currency.value);
    let mut caption = format!("1 {} = {rate} {base}", currency.short);
    caption.push_str(" \u{b7} ");
    caption.push_str(rates.source);
    if let Some(loaded_at_ms) = rates.loaded_at_ms {
        caption.push_str(" \u{b7} ");
        caption.push_str(&age_label(loaded_at_ms, now_ms));
    }
    Some(caption)
}

/// How old `loaded_at_ms` is at `now_ms`, in the caption's own words.
fn age_label(loaded_at_ms: u64, now_ms: u64) -> String {
    let elapsed = now_ms.saturating_sub(loaded_at_ms);
    if elapsed < 60_000 {
        "just now".to_owned()
    } else if elapsed < 3_600_000 {
        let minutes = elapsed.checked_div(60_000).unwrap_or_default();
        format!("{minutes} min ago")
    } else {
        let hours = elapsed.checked_div(3_600_000).unwrap_or_default();
        format!("{hours} h ago")
    }
}

/// The submitted expressions the palette's Recent section lists: oldest first, consecutive
/// duplicates collapsed and capped at [`HISTORY`].
#[derive(Debug, Clone, Default)]
pub struct History {
    entries: Vec<String>,
}

impl History {
    /// Record a submitted expression. An empty one, or the same as the newest, changes nothing.
    pub fn push(&mut self, expression: &str) {
        let expression = expression.trim();
        if expression.is_empty() || self.entries.last().is_some_and(|last| last == expression) {
            return;
        }
        if self.entries.len() >= HISTORY {
            self.entries.remove(0);
        }
        self.entries.push(expression.to_owned());
    }

    /// The newest `count` expressions, newest first.
    pub fn recent(&self, count: usize) -> impl Iterator<Item = &str> {
        self.entries.iter().rev().take(count).map(String::as_str)
    }

    /// How many expressions are kept.
    pub const fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether nothing was submitted yet.
    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// How many submitted expressions the history keeps; older ones fall off the front.
pub const HISTORY: usize = 20;

#[cfg(test)]
mod tests {
    use super::*;

    /// The PoE1 rates every caption test starts from.
    fn rates(chaos_per_divine: f64, loaded_at_ms: Option<u64>) -> Rates {
        Rates { currencies: poe1_currencies(Some(chaos_per_divine)), source: "poe.ninja", loaded_at_ms }
    }

    #[test]
    fn poe1_currencies_know_chaos_and_divines() {
        let currencies = poe1_currencies(Some(200.0));
        assert_eq!(currencies.base, "c");
        assert_eq!(currencies.find("c").map(|currency| currency.value), Some(1.0));
        assert_eq!(currencies.find("CHAOS").map(|currency| currency.value), Some(1.0));
        for alias in ["d", "div", "divs", "divine", "divines"] {
            assert_eq!(currencies.find(alias).map(|currency| currency.value), Some(200.0), "{alias}");
        }
        assert_eq!(currencies.find("ex"), None);
        // Without a rate only chaos is known.
        let offline = poe1_currencies(None);
        assert_eq!(offline.list.len(), 1);
        assert_eq!(offline.find("c").map(|currency| currency.value), Some(1.0));
        assert_eq!(offline.find("div"), None);
    }

    #[test]
    fn poe2_currencies_are_in_exalted() {
        let currencies = poe2_currencies(&[("divine", 30.0), ("chaos", 0.4), ("mirror", 10_000.0)]);
        assert_eq!(currencies.base, "ex");
        for alias in ["ex", "exa", "exalt", "exalts", "exalted"] {
            assert_eq!(currencies.find(alias).map(|currency| currency.value), Some(1.0), "{alias}");
        }
        assert_eq!(currencies.find("div").map(|currency| currency.value), Some(30.0));
        assert_eq!(currencies.find("c").map(|currency| currency.value), Some(0.4));
        assert_eq!(currencies.find("mirror"), None, "an unknown id is ignored");
    }

    #[test]
    fn poe2_rates_come_from_the_overviews_core_table() {
        let body = r#"{"core":{"rates":{"exalted":132.4,"chaos":1.86},"primary":"divine","secondary":"chaos"},"lines":[],"items":[]}"#;
        let rates = poe2_rates_in_exalted(&[("Broken", "not json".to_owned()), ("Currency", body.to_owned())])
            .expect("the second overview parses");
        assert_eq!(rates.first(), Some(&("divine".to_owned(), 132.4)));
        let chaos = rates.get(1).map(|(id, value)| (id.as_str(), (value * 100.0).round() / 100.0));
        assert_eq!(chaos, Some(("chaos", 71.18)));
        assert_eq!(poe2_rates_in_exalted(&[]), None);
    }

    #[test]
    fn evaluate_uses_the_rates_and_survives_without_them() {
        let rates = rates(200.0, Some(1_000));
        assert_eq!(evaluate("1d to c", Some(&rates)), Ok(Amount { value: 200.0, unit: Some("c".to_owned()) }));
        assert_eq!(evaluate("450c / 12", Some(&rates)), Ok(Amount { value: 37.5, unit: Some("c".to_owned()) }));
        assert_eq!(evaluate("2.5div - 300c", Some(&rates)), Ok(Amount { value: 200.0, unit: Some("c".to_owned()) }));
        assert_eq!(evaluate("1.5k / 3", Some(&rates)), Ok(Amount { value: 500.0, unit: None }));
        // Without rates a currency word is unknown, and plain maths still answers.
        assert_eq!(evaluate("1d", None), Err(QuickMathError::UnknownUnit { at: 1, word: "d".to_owned() }));
        assert_eq!(evaluate("2 * 3", None), Ok(Amount { value: 6.0, unit: None }));
    }

    #[test]
    fn formatting_keeps_the_unit_for_the_row_and_drops_it_for_the_clipboard() {
        let chaos = Amount { value: 1_234.5, unit: Some("c".to_owned()) };
        assert_eq!(format_amount(&chaos), "1,234.5 c");
        assert_eq!(copy_text(&chaos), "1234.5");
        let plain = Amount { value: 500.0, unit: None };
        assert_eq!(format_amount(&plain), "500");
        assert_eq!(copy_text(&plain), "500");
    }

    #[test]
    fn the_caption_names_the_rate_its_source_and_its_age() {
        let amount = evaluate("1d to c", Some(&rates(891.0, Some(0)))).expect("the conversion evaluates");
        assert_eq!(
            rate_caption(&amount, Some(&rates(891.0, Some(0))), 30_000).as_deref(),
            Some("1 div = 891 c \u{b7} poe.ninja \u{b7} just now")
        );
        assert_eq!(
            rate_caption(&amount, Some(&rates(891.0, Some(0))), 4 * 60_000).as_deref(),
            Some("1 div = 891 c \u{b7} poe.ninja \u{b7} 4 min ago")
        );
        assert_eq!(
            rate_caption(&amount, Some(&rates(891.0, Some(0))), 2 * 3_600_000).as_deref(),
            Some("1 div = 891 c \u{b7} poe.ninja \u{b7} 2 h ago")
        );
        assert_eq!(
            rate_caption(&amount, Some(&rates(891.0, None)), 0).as_deref(),
            Some("1 div = 891 c \u{b7} poe.ninja")
        );
        // Plain numbers have no rate to name, and no rates mean no caption.
        assert_eq!(rate_caption(&Amount { value: 500.0, unit: None }, Some(&rates(891.0, Some(0))), 0), None);
        assert_eq!(rate_caption(&amount, None, 0), None);
    }

    #[test]
    fn history_lists_the_newest_first_without_consecutive_duplicates() {
        let mut history = History::default();
        for expression in ["1+1", "1+1", " 2+2 ", "1+1"] {
            history.push(expression);
        }
        assert_eq!(history.recent(10).collect::<Vec<_>>(), ["1+1", "2+2", "1+1"]);
        assert_eq!(history.recent(2).collect::<Vec<_>>(), ["1+1", "2+2"]);
        assert_eq!(history.len(), 3);
        history.push("   ");
        assert_eq!(history.len(), 3, "an empty expression is not recorded");
        assert!(!history.is_empty());
        assert!(History::default().is_empty());
    }

    #[test]
    fn history_is_capped_at_its_limit() {
        let mut history = History::default();
        for n in 0..HISTORY + 5 {
            history.push(&format!("{n}+0"));
        }
        assert_eq!(history.len(), HISTORY);
        let newest = format!("{}+0", HISTORY + 4);
        assert_eq!(history.recent(1).collect::<Vec<_>>(), [newest.as_str()]);
        let oldest = format!("{}+0", 5);
        assert_eq!(history.recent(HISTORY).last(), Some(oldest.as_str()), "the oldest five fell off");
    }
}
