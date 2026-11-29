//! `TradeListing.vue` and `TradeItem.vue`: the matched row, the online filter and the
//! listings table (a row is [`TradeItem`](https://github.com/Kvan7/Exiled-Exchange-2)'s
//! `TradeItem.vue`, folded in here).

use rune::{El, Span, col, el, rich, row, text};
use wraex_core::js;
use wraex_poe2::parser::meta::{GEM, GRANTS_REAL_SKILL};
use wraex_poe2::results::{AccountStatus, PricingResult};

use crate::poe2::i18n;
use crate::poe2::price_check::PriceCheck;
use crate::poe2::price_check::view::Project;
use crate::theme::ds;
use crate::ui::ds::{list_row, status_dot};
use crate::ui::icon;

use super::online;

/// `SHOW_RESULTS`: rows a table always shows, empty ones included.
pub const SHOW_RESULTS: usize = 20;

/// The narrow columns' widths (`44px` and `56px` in the reference's screenshots).
const LEVEL_WIDTH: f32 = 44.0;
const GEM_WIDTH: f32 = 44.0;
const QUALITY_WIDTH: f32 = 56.0;
/// A quantity column's width (`90px` in the mock).
const NUMBER_WIDTH: f32 = 90.0;
/// The listed column's width (`100px` in the mock).
const LISTED_WIDTH: f32 = 100.0;

/// A row of the table: a `PricingResult` and how many listings it stands for
/// (`PricingResult & { listedTimes: number }`).
#[derive(Debug, Clone)]
pub struct Grouped {
    pub result: PricingResult,
    pub listed_times: u32,
}

/// `groupedResults`: listings by the same seller at the same price (or one of the last
/// two rows) fold into one, adding up stacks when they have them.
#[expect(
    clippy::float_cmp,
    reason = "`priceAmount === priceAmount`: prices are the JSON numbers the trade site sent and compared exactly, as upstream does"
)]
pub fn grouped(rows: &[PricingResult]) -> Vec<Grouped> {
    let mut out: Vec<Grouped> = Vec::new();
    for result in rows {
        if out.is_empty() {
            out.push(Grouped { result: result.clone(), listed_times: 1 });
            continue;
        }
        let last = out.len();
        let found = out.iter().enumerate().position(|(index, added)| {
            (added.result.account_name == result.account_name
                && added.result.price_currency == result.price_currency
                && added.result.price_amount == result.price_amount)
                // `out.length - idx <= 2`: the last row or the one before it.
                || (added.result.account_name == result.account_name && last.saturating_sub(index) <= 2)
        });
        match found {
            Some(index) => {
                let Some(existing) = out.get_mut(index) else { continue };
                let stack = existing.result.stack_size.as_ref().and_then(json_number).filter(|v| *v != 0.0);
                match stack {
                    Some(stack) => {
                        let added = result.stack_size.as_ref().and_then(json_number).unwrap_or(0.0);
                        existing.result.stack_size = Some(serde_json::Value::from(stack + added));
                    }
                    None => existing.listed_times = existing.listed_times.saturating_add(1),
                }
            }
            None => out.push(Grouped { result: result.clone(), listed_times: 1 }),
        }
    }
    out
}

/// A JSON number as a double (`Value::as_f64`, which the workspace forbids walking a
/// [`serde_json::Value`] with); anything else has no number.
fn json_number(value: &serde_json::Value) -> Option<f64> {
    match value {
        serde_json::Value::Number(number) => number.as_f64(),
        _ => None,
    }
}

/// `TradeListing.vue`: an error box, or the matched row and the table.
pub fn view<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    if let Some(error) = &check.trade.error {
        return super::error_box(error, project);
    }
    col().key("trade-listing").w_full().min_h(0.0).child(matched(check, project)).child(table(check, project))
}

/// The toolbar: `Matched:`, the total, the online/merchant select and the trade-site link.
fn matched<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let total = check.trade.list.as_ref().map(|list| {
        format!("{}{}", js::number_to_string(list.total), if list.inexact == Some(true) { "+" } else { "" })
    });
    let mut counts = row().key("trade-matched-counts").gap(6.0).items_center();
    let label = i18n::fmt("trade_result.matched", &[""]);
    counts =
        counts.child(text(label.trim_end()).key("trade-matched-label").font(ds::type_::CAPTION).color(ds::fg_muted()));
    counts = match total {
        Some(total) => {
            counts.child(text(total).key("trade-matched-total").font(ds::type_::BODY_MEDIUM).color(ds::fg()))
        }
        None => counts.child(text("...").key("trade-matched-total").font(ds::type_::BODY).color(ds::fg_muted())),
    };
    row()
        .key("trade-matched")
        .w_full()
        .h(34.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .child(counts)
        .child(online::select(check, wraex_poe2::trade::Api::Trade, project))
        .child(el().grow(1.0))
        .child(super::links::trade_links(check, project))
}

/// The listings table: a heading row and one row per grouped listing.
fn table<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let item = check.item();
    let filters = check.filters();
    let is_gem = item.is_some_and(|item| item.category.as_ref().is_some_and(|c| GEM.contains(c)));
    let grants_skill = item.is_some_and(|item| item.category.as_ref().is_some_and(|c| GRANTS_REAL_SKILL.contains(c)));
    let uncut = item.is_some_and(|item| item.category == Some(wraex_poe2::parser::meta::ItemCategory::UncutGem));
    let stock = item.and_then(|item| item.stack_size.as_ref()).is_some();
    let ilvl = filters.item_level.is_some();
    let quality = filters.quality.as_ref().is_some_and(|quality| !quality.disabled) || is_gem;

    // Template order: price, stock, iLvl, gem level, gem sockets, quality, listed.
    let mut heading = row().key("listing-head").w_full().h(20.0).px(8.0).gap(10.0).items_center().child(heading_cell(
        "listing-head-price",
        "trade_result.price",
        true,
    ));
    for (key, label, shown, width) in [
        ("listing-head-stock", "trade_result.stock", stock, NUMBER_WIDTH),
        ("listing-head-ilvl", "trade_result.item_level", ilvl, NUMBER_WIDTH),
        ("listing-head-level", "trade_result.gem_level", is_gem || uncut, LEVEL_WIDTH),
        ("listing-head-sockets", "trade_result.gem_sockets", is_gem || grants_skill, GEM_WIDTH),
        ("listing-head-quality", "trade_result.quality", quality, QUALITY_WIDTH),
    ] {
        if shown {
            heading = heading.child(heading_cell_width(key, label, width));
        }
    }
    heading = heading.child(heading_cell_width("listing-head-listed", "trade_result.listed", LISTED_WIDTH));

    let grouped = grouped(&check.trade.rows);
    let mut body = col().key("listing-rows").w_full();
    for (index, entry) in grouped.iter().enumerate() {
        let selected = index == check.selected;
        let mut line = row_for(index, selected)
            .on_press(move |s: &mut S| project(s).select_row(index))
            .child(price_cell(index, &entry.result, entry.listed_times));
        for (cell, shown, width) in [
            (Cell::Stock, stock, NUMBER_WIDTH),
            (Cell::ItemLevel, ilvl, NUMBER_WIDTH),
            (Cell::Level, is_gem || uncut, LEVEL_WIDTH),
            (Cell::Sockets, is_gem || grants_skill, GEM_WIDTH),
            (Cell::Quality, quality, QUALITY_WIDTH),
        ] {
            if shown {
                line = line.child(number_cell(index, &entry.result, cell, width));
            }
        }
        body = body.child(line.child(listed_cell(index, &entry.result)));
    }
    col().key("trade-table").w_full().min_h(0.0).child(heading).child(body)
}

/// A column head: 11 pt muted, right-aligned except the price column.
fn heading_cell(key: &str, label: &str, grow: bool) -> El {
    let mut cell = row()
        .key(key)
        .items_center()
        .child(text(i18n::t(label)).key(format!("{key}-text")).font(ds::type_::SMALL).color(ds::fg_muted()).truncate());
    cell = if grow { cell.grow(1.0).min_w(0.0) } else { cell.w(NUMBER_WIDTH).justify_end() };
    cell
}

/// A column head at a fixed width.
fn heading_cell_width(key: &str, label: &str, width: f32) -> El {
    row()
        .key(key)
        .w(width)
        .items_center()
        .justify_end()
        .child(text(i18n::t(label)).key(format!("{key}-text")).font(ds::type_::SMALL).color(ds::fg_muted()).truncate())
}

/// A body row: 32 pt, `list_row`'s radius and hover, and the selected fill.
pub(super) fn row_for(index: usize, selected: bool) -> El {
    list_row(&format!("listing-row-{index}"), selected)
}

/// The price cell: `priceAmount priceCurrency (normalizedPrice normalizedPriceCurrency)`.
///
/// The parenthesised part only shows when the row's price was converted, and not for a
/// price already in divines — `TradeItem.vue`'s condition, which the reference screenshot
/// of the Djinn Barya check spells out (`11111 exalted (84 div)`).
fn price_label(result: &PricingResult) -> String {
    let mut label = format!("{} {}", js::number_to_string(result.price_amount), result.price_currency);
    let converted = result
        .normalized_price_currency
        .as_ref()
        .zip(result.normalized_price.as_ref())
        .filter(|(currency, _)| result.price_currency != currency.id && result.price_currency != "divine");
    if let Some((currency, normalized)) = converted {
        label.push_str(" (");
        label.push_str(normalized);
        label.push(' ');
        label.push_str(currency.abbrev);
        label.push(')');
    }
    label
}

fn price_cell(index: usize, result: &PricingResult, listed_times: u32) -> El {
    let label = price_label(result);
    let mut cell = row()
        .key(format!("listing-{index}-price-cell"))
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .child(text(label).key(format!("listing-{index}-price")).font(ds::type_::BODY).color(ds::fg()).truncate());
    if listed_times > 2 {
        // `rounded px-1 text-gray-800 bg-gray-400 ml-1 -mr-2`, the `×` in the sans face.
        cell = cell.child(
            row().px(4.0).radius(4.0).fill(ds::fg_secondary()).child(
                rich(format!("× {listed_times}"), vec![Span::new(0, "×".len()).mono()])
                    .key(format!("listing-{index}-times"))
                    .font(ds::type_::SMALL)
                    .color(ds::surface()),
            ),
        );
    } else if !result.has_note {
        cell = cell.child(icon::question(11.0, ds::fg_muted()).key(format!("listing-{index}-note")));
    }
    cell
}

#[derive(Debug, Clone, Copy)]
enum Cell {
    Stock,
    ItemLevel,
    Level,
    Sockets,
    Quality,
}

/// A JSON value as `{{ value }}` renders it.
fn value_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Number(number) => number.as_f64().map_or_else(|| number.to_string(), js::number_to_string),
        other => other.to_string(),
    }
}

fn number_cell(index: usize, result: &PricingResult, cell: Cell, width: f32) -> El {
    let (key, value, brand) = match cell {
        Cell::Stock => (
            format!("listing-{index}-stock"),
            result.stack_size.as_ref().and_then(json_number).map(js::number_to_string),
            false,
        ),
        Cell::ItemLevel => (format!("listing-{index}-ilvl"), Some(result.item_level.clone()), false),
        Cell::Level => (format!("listing-{index}-level"), result.level.as_ref().map(value_text), false),
        Cell::Sockets => {
            (format!("listing-{index}-sockets"), result.gem_sockets.map(|sockets| sockets.to_string()), false)
        }
        Cell::Quality => (format!("listing-{index}-quality"), result.quality.as_ref().map(value_text), true),
    };
    let mut out = row().w(width).items_center().justify_end();
    if let Some(value) = value {
        let color = if brand { ds::brand() } else { ds::fg_secondary() };
        out = out.child(text(value).key(key).font(ds::type_::BODY).color(color));
    }
    out
}

fn listed_cell(index: usize, result: &PricingResult) -> El {
    let mut cell = row().w(LISTED_WIDTH).gap(6.0).justify_end().items_center();
    let date = result.relative_date.clone();
    cell = cell.child(
        rich(date.clone(), vec![Span::new(0, date.len()).mono()])
            .key(format!("listing-{index}-date"))
            .font(ds::type_::BODY)
            .color(ds::fg_muted()),
    );
    cell = cell.child(account_status(index, result.is_instant_buyout, result.account_status));
    if result.is_mine {
        cell = cell.child(mine_badge(index));
    }
    cell
}

/// `.accountStatus`: the design's 6 pt dot, green online, orange AFK and red offline; an
/// instant buyout has no seller to message and keeps an empty dot.
pub(super) fn account_status(index: usize, instant_buyout: bool, status: AccountStatus) -> El {
    let color = if instant_buyout {
        rune::Color::TRANSPARENT
    } else {
        match status {
            AccountStatus::Offline => ds::red(),
            AccountStatus::Afk => ds::orange(),
            AccountStatus::Online => ds::green(),
        }
    };
    status_dot(color).key(format!("listing-{index}-status"))
}

/// `rounded px-1 text-gray-800 bg-gray-400`: a `You` badge.
pub(super) fn mine_badge(index: usize) -> El {
    row()
        .px(4.0)
        .py(1.0)
        .radius(4.0)
        .fill(ds::fg_secondary())
        .child(text(i18n::t("You")).key(format!("listing-{index}-mine")).font(ds::type_::SMALL).color(ds::surface()))
}

/// Which currency a bulk table's selected side asks for in its trade link.
pub(super) const fn have_for(selected: super::BulkCurrency) -> &'static str {
    selected.have()
}
