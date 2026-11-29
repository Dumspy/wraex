//! `TradeBulk.vue`: the currency exchange table, its toolbar and the market ratio.
//!
//! `useMarketRatioFinder`'s row sits among the offers at its price ([`market_ratio`]).
//! Not ported: the seller column (`showSeller: false` by default in the reference too).

use rune::{El, col, el, row, text};
use wraex_core::js;
use wraex_poe1::results::BulkPricingResult;

use crate::poe1::i18n;
use crate::poe1::price_check::view::Project;
use crate::poe1::price_check::{PriceCheck, trade};
use crate::theme::ds;
use crate::ui::art;
use crate::ui::ds::{list_row, segmented};

use super::online;
use super::{BulkCurrency, listing, market_ratio};

/// The stock column's width (`90px` in the mock).
const STOCK_WIDTH: f32 = 90.0;
/// The listed column's width (`100px` in the mock).
const LISTED_WIDTH: f32 = 100.0;
/// A row's currency icon (`18px` in the mock).
const ICON: f32 = 18.0;

/// `TradeBulk.vue`: error box, or the legacy message, the toolbar and the table.
pub fn view<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    if let Some(error) = &check.trade.error {
        return super::error_box(error, project);
    }
    col()
        .key("trade-bulk")
        .w_full()
        .min_h(0.0)
        .child(listing::legacy_message())
        .child(toolbar(check, project))
        .child(table(check, project))
}

/// The selected currency's offers, with the market ratio among them: the rows the table draws
/// and [`PriceCheck::whisper`](crate::poe1::price_check::PriceCheck::whisper) indexes.
pub(crate) fn table_rows(check: &PriceCheck) -> Vec<market_ratio::Row> {
    let listed = selected_listed(check);
    market_ratio_row(check).map_or_else(
        || (0..listed.len().min(listing::SHOW_RESULTS)).map(market_ratio::Row::Offer).collect(),
        |ratio| market_ratio::merge(listed.get(..listed.len().min(19)).unwrap_or_default(), ratio),
    )
}

/// The offers of the currency the toolbar has selected (`xchgChaos` / `xchgStable`).
pub(crate) fn selected_listed(check: &PriceCheck) -> &[BulkPricingResult] {
    let group = check.trade.bulk.as_ref().and_then(|results| match check.trade.selected {
        BulkCurrency::Chaos => results.chaos.as_ref(),
        BulkCurrency::Stable => results.stable.as_ref(),
    });
    group.map_or(&[], |group| group.listed.as_slice())
}

/// The toolbar (`docs/design/screens/00-price-check-bulk.html`): `N offers`, `pay with` and its
/// segmented currency, the online filter, and the trade-site link.
fn toolbar<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let results = check.trade.bulk.as_ref();
    let total = results.and_then(|results| match check.trade.selected {
        BulkCurrency::Chaos => results.chaos.as_ref(),
        BulkCurrency::Stable => results.stable.as_ref(),
    });
    let count = total.map_or_else(|| "...".to_owned(), |group| js::number_to_string(group.total));
    let selected = match check.trade.selected {
        BulkCurrency::Chaos => "chaos",
        BulkCurrency::Stable => "divine",
    };
    let mut bar = row()
        .key("trade-matched")
        .w_full()
        .h(34.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .child(text(count).key("trade-matched-total").font(ds::type_::BODY_MEDIUM).color(ds::fg()))
        .child(text("offers").key("trade-matched-label").font(ds::type_::CAPTION).color(ds::fg_muted()))
        .child(text("pay with").key("bulk-pay-label").font(ds::type_::CAPTION).color(ds::fg_muted()))
        // A row so the control sizes to its segments instead of the toolbar's full width.
        .child(row().child(segmented(
            "bulk-pay",
            &[("chaos", "Chaos"), ("divine", "Divine")],
            selected,
            move |s: &mut S, id: &str| {
                let which = if id == "divine" { BulkCurrency::Stable } else { BulkCurrency::Chaos };
                project(s).select_currency(which);
            },
        )));
    bar = bar.child(row().key("bulk-online").child(online::select(check, wraex_poe1::trade::Api::Bulk, project)));
    bar.child(el().grow(1.0)).child(trade::links::trade_links(check, project))
}

/// The exchange table: the column heads and one row per offer, the market ratio among them.
fn table<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let stable = check.trade.selected == BulkCurrency::Stable;
    let heading = row()
        .key("bulk-head")
        .w_full()
        .h(20.0)
        .px(8.0)
        .gap(10.0)
        .items_center()
        .child(heading_cell("bulk-head-rate", &i18n::t("trade_result.rate"), true))
        .child(heading_cell("bulk-head-stock", &i18n::t("trade_result.stock"), false))
        .child(heading_cell("bulk-head-listed", &i18n::t("trade_result.listed"), false));

    let rows = table_rows(check);
    let listed = selected_listed(check);
    let mut body = col().key("bulk-rows").w_full();
    for (index, row) in rows.iter().enumerate() {
        let selected = index == check.selected;
        let line = match row {
            market_ratio::Row::Offer(offer) => {
                let Some(result) = listed.get(*offer) else { continue };
                offer_row(index, result, if stable { "divine.png" } else { "chaos.png" }, selected, project)
            }
            market_ratio::Row::Ratio(ratio) => ratio_row(index, ratio, selected, project),
        };
        body = body.child(line);
    }
    col().key("bulk-table").w_full().min_h(0.0).child(heading).child(body)
}

/// A column head: 11 pt muted, right-aligned except the rate column.
fn heading_cell(key: &str, label: &str, grow: bool) -> El {
    let mut cell = row()
        .key(key)
        .items_center()
        .child(text(label).key(format!("{key}-text")).font(ds::type_::SMALL).color(ds::fg_muted()));
    cell = match key {
        "bulk-head-stock" => cell.w(STOCK_WIDTH).justify_end(),
        "bulk-head-listed" => cell.w(LISTED_WIDTH).justify_end(),
        _ => cell,
    };
    if grow { cell.grow(1.0).min_w(0.0) } else { cell }
}

/// One offer: its currency icon and rate, the stock and when it was listed.
fn offer_row<S: 'static>(
    index: usize,
    result: &BulkPricingResult,
    currency_icon: &'static str,
    selected: bool,
    project: Project<S>,
) -> El {
    let price = rate(result.exchange_amount, result.item_amount);
    list_row(&format!("listing-row-{index}"), selected)
        .on_press(move |s: &mut S| project(s).select_row(index))
        .child(
            row()
                .key(format!("bulk-{index}-rate"))
                .grow(1.0)
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .child(
                    art::local(wraex_core::GameId::Poe1, currency_icon, ICON)
                        .key(format!("bulk-{index}-currency-icon")),
                )
                .child(text(price).key(format!("bulk-{index}-price")).font(ds::type_::BODY_MEDIUM).color(ds::fg()))
                .child(text("per 1").key(format!("bulk-{index}-per")).font(ds::type_::BODY).color(ds::fg_muted())),
        )
        .child(
            row().w(STOCK_WIDTH).justify_end().child(
                text(crate::poe1::price_check::view::grouped(result.stock))
                    .key(format!("bulk-{index}-stock"))
                    .font(ds::type_::BODY)
                    .color(ds::fg_secondary()),
            ),
        )
        .child(
            row()
                .w(LISTED_WIDTH)
                .gap(6.0)
                .justify_end()
                .items_center()
                .child(
                    text(result.relative_date.clone())
                        .key(format!("bulk-{index}-date"))
                        .font(ds::type_::BODY)
                        .color(ds::fg_muted()),
                )
                .child(listing::account_status(index, result.account_status)),
        )
}

/// `Number((exchangeAmount / itemAmount).toFixed(4))`.
fn rate(exchange_amount: f64, item_amount: f64) -> String {
    let price = exchange_amount / item_amount;
    js::to_fixed(price, 4).parse::<f64>().map_or_else(|_| js::number_to_string(price), js::number_to_string)
}

/// `useMarketRatioFinder`'s row: poe.ninja's price among the offers, tinted so it never reads as
/// a seller's offer.
fn ratio_row<S: 'static>(index: usize, ratio: &market_ratio::MarketRatio, selected: bool, project: Project<S>) -> El {
    list_row(&format!("listing-row-{index}"), selected)
        .fill(ds::control_fill())
        .on_press(move |s: &mut S| project(s).select_row(index))
        .child(
            row()
                .key(format!("bulk-{index}-rate"))
                .grow(1.0)
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .child(
                    text(rate(ratio.exchange_amount, ratio.item_amount))
                        .key(format!("bulk-{index}-price"))
                        .font(ds::type_::BODY_MEDIUM)
                        .color(ds::fg()),
                )
                .child(
                    text(i18n::t("trade_result.market_ratio"))
                        .key(format!("bulk-{index}-market-ratio"))
                        .font(ds::type_::BODY)
                        .color(ds::fg_muted()),
                ),
        )
        .child(row().w(STOCK_WIDTH))
        .child(row().w(LISTED_WIDTH))
}

/// `useMarketRatioFinder`'s row for the open item, when the league and the price data allow one.
fn market_ratio_row(check: &PriceCheck) -> Option<market_ratio::MarketRatio> {
    let item = check.item()?;
    let filters = check.item_filters()?;
    // `if (filters.trade.league !== defaultLeague.value?.id) return`
    if filters.trade.league != check.league {
        return None;
    }
    let rows = market_ratio::find(check.prices.prices(), item);
    market_ratio::for_currency(rows, check.trade.selected == BulkCurrency::Stable)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rate is `exchangeAmount / itemAmount`, rounded off like the reference.
    #[test]
    fn a_rate_is_the_exchange_over_the_item() {
        assert_eq!(rate(800.0, 1.0), "800");
        assert_eq!(rate(890.9, 1.0), "890.9");
        assert_eq!(rate(2.0, 2.0), "1");
    }
}
