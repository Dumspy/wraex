//! `TradeListing.vue`: the search's totals, the online/merchant label and the trade link, and
//! the listings table (`docs/design/screens/00-price-check-bulk.html`).

use rune::{El, Span, col, el, rich, row, text};
use wraex_core::js;
use wraex_poe1::parser::meta::ItemCategory;
use wraex_poe1::results::{AccountStatus, PricingResult};

use crate::poe1::i18n;
use crate::poe1::price_check::PriceCheck;
use crate::poe1::price_check::view::Project;
use crate::theme::ds;
use crate::ui::art;
use crate::ui::ds::{list_row, status_dot};

/// `SHOW_RESULTS`: rows a table always shows at most.
pub const SHOW_RESULTS: usize = 20;

/// A quantity column's width (`90px` in the mock).
const NUMBER_WIDTH: f32 = 90.0;
/// The listed column's width (`100px` in the mock).
const LISTED_WIDTH: f32 = 100.0;

/// A row of the table: a `PricingResult` and how many listings it stands for.
#[derive(Debug, Clone)]
pub struct Grouped {
    pub result: PricingResult,
    pub listed_times: u32,
}

/// `groupedResults`: listings by the same seller at the same price (or one of the last
/// two rows) fold into one, adding up stacks when they have them.
#[expect(
    clippy::float_cmp,
    reason = "`===` on the price, as `groupedResults` does: the same listing price arrives as the same f64"
)]
pub fn grouped(rows: &[PricingResult], collapse_merchant: bool) -> Vec<Grouped> {
    let mut out: Vec<Grouped> = Vec::new();
    for result in rows {
        if out.is_empty() || (result.has_fee && !collapse_merchant) {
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
                match existing.result.stack_size.filter(|stack| *stack != 0.0) {
                    Some(stack) => existing.result.stack_size = Some(stack + result.stack_size.unwrap_or(0.0)),
                    None => existing.listed_times = existing.listed_times.saturating_add(1),
                }
            }
            None => out.push(Grouped { result: result.clone(), listed_times: 1 }),
        }
    }
    out
}

/// `TradeListing.vue`: an error box, or the matched row and the table.
pub fn view<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    if let Some(error) = &check.trade.error {
        return super::error_box(error, project);
    }
    let mut root = col().key("trade-listing").w_full().min_h(0.0);
    if check.item().is_some_and(|item| item.info().exchangeable == Some(true)) {
        root = root.child(legacy_message());
    }
    root.child(matched(check, project)).child(table(check, project))
}

/// `:legacy_bulk_xchg_msg`: the item also trades on the Currency Exchange.
pub(super) fn legacy_message() -> El {
    row()
        .key("legacy-message")
        .w_full()
        .my(6.0)
        .px(10.0)
        .py(6.0)
        .justify_center()
        .radius(8.0)
        .fill(ds::control_fill())
        .child(
            text(i18n::t("trade_result.legacy_bulk_xchg_msg"))
                .key("legacy-message-text")
                .font(ds::type_::BODY)
                .color(ds::fg_secondary()),
        )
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
        .child(super::online::select(check, wraex_poe1::trade::Api::Trade, project))
        .child(el().grow(1.0))
        .child(super::links::trade_links(check, project))
}

/// The listings table: a heading row and one row per grouped listing.
fn table<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let item = check.item();
    let filters = check.item_filters();
    let stock = item.and_then(|item| item.stack_size.as_ref()).is_some();
    let ilvl = filters.and_then(|filters| filters.item_level.as_ref()).is_some();
    let gem = item.is_some_and(|item| item.category == Some(ItemCategory::Gem));
    let quality = filters.and_then(|filters| filters.quality.as_ref()).is_some() || gem;

    // Template order: price, stock, iLvl, gem level, quality, listed.
    let mut heading = row().key("listing-head").w_full().h(20.0).px(8.0).gap(10.0).items_center().child(heading_cell(
        "listing-head-price",
        "trade_result.price",
        true,
    ));
    for (key, label, shown) in [
        ("listing-head-stock", "trade_result.stock", stock),
        ("listing-head-ilvl", "trade_result.item_level", ilvl),
        ("listing-head-level", "trade_result.gem_level", gem),
        ("listing-head-quality", "trade_result.quality", quality),
    ] {
        if shown {
            heading = heading.child(heading_cell(key, label, false));
        }
    }
    heading = heading.child(heading_cell("listing-head-listed", "trade_result.listed", false));

    let grouped = grouped(&check.trade.rows, check.trade.collapse_merchant);
    let mut body = col().key("listing-rows").w_full();
    for (index, entry) in grouped.iter().enumerate() {
        let selected = index == check.selected;
        let mut line = row_for(index, selected).on_press(move |s: &mut S| project(s).select_row(index)).child(
            row().key(format!("listing-{index}-price-cell")).grow(1.0).min_w(0.0).items_center().child(price_cell(
                index,
                &entry.result,
                entry.listed_times,
            )),
        );
        for (cell, shown) in
            [(Cell::Stock, stock), (Cell::ItemLevel, ilvl), (Cell::Level, gem), (Cell::Quality, quality)]
        {
            if shown {
                line = line.child(number_cell(index, &entry.result, cell));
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
    if key == "listing-head-listed" { cell.w(LISTED_WIDTH).justify_end() } else { cell }
}

/// A body row: 32 pt, `list_row`'s radius and hover, and the selected fill.
pub(super) fn row_for(index: usize, selected: bool) -> El {
    list_row(&format!("listing-row-{index}"), selected)
}

fn price_cell(index: usize, result: &PricingResult, listed_times: u32) -> El {
    let label = format!("{} {}", js::number_to_string(result.price_amount), result.price_currency);
    let mut price =
        text(label.clone()).key(format!("listing-{index}-price")).font(ds::type_::BODY).color(ds::fg()).truncate();
    if result.price_currency == "exalted" {
        price = price.strike(0, label.len(), None);
    }
    let mut cell = row().gap(6.0).items_center().child(price);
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
    } else if !result.has_fee {
        // `stashListing`: the stash icon, and a `?` when the listing has no note.
        cell = cell.child(
            art::local_grey(wraex_core::GameId::Poe1, "stash.png", 20.0)
                .opacity(0.5)
                .key(format!("listing-{index}-stash-icon")),
        );
        if !result.has_note {
            cell = cell.child(text("?").font(ds::type_::SMALL).color(ds::fg_muted()));
        }
    }
    cell
}

#[derive(Clone, Copy)]
enum Cell {
    Stock,
    ItemLevel,
    Level,
    Quality,
}

fn number_cell(index: usize, result: &PricingResult, cell: Cell) -> El {
    let (key, value, blue) = match cell {
        Cell::Stock => (format!("listing-{index}-stock"), result.stack_size.map(js::number_to_string), false),
        Cell::ItemLevel => (format!("listing-{index}-ilvl"), Some(result.item_level.clone()), false),
        Cell::Level => (format!("listing-{index}-level"), result.level.clone(), false),
        Cell::Quality => (format!("listing-{index}-quality"), result.quality.clone(), true),
    };
    let mut out = row().w(NUMBER_WIDTH).items_center().justify_end();
    if let Some(value) = value {
        let color = if blue { ds::brand() } else { ds::fg_secondary() };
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
    cell = cell.child(account_status(index, result.account_status));
    if result.is_mine {
        cell = cell.child(mine_badge(index));
    }
    cell
}

/// `.accountStatus`: the design's 6 pt dot, green online and muted otherwise.
pub(super) fn account_status(index: usize, status: AccountStatus) -> El {
    let color = if status == AccountStatus::Online { ds::green() } else { ds::fg_muted() };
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
    match selected {
        super::BulkCurrency::Chaos => "chaos",
        super::BulkCurrency::Stable => "divine",
    }
}
