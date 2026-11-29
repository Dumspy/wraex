//! `TradeBulk.vue` and `pathofexile-bulk.ts`: the currency exchange table, its three
//! totals and the lazy load of a currency the optimistic search left out.
//!
//! PoE2's bulk search trades for `exalted`, `chaos` and `divine` (EE2's three tables),
//! and shows eight rows per table.

use rune::{Align, El, Span, col, el, rich, row, text};
use wraex_core::js;
use wraex_core::num::usize_to_f64;
use wraex_core::relative_time::EpochMillis;
use wraex_core::trade::api::ExchangeResult;

use crate::poe2::i18n;
use crate::poe2::price_check::PriceCheck;
use crate::poe2::price_check::view::Project;
use crate::theme::ds;
use crate::ui::art;
use crate::ui::icon;
use wraex_poe2::results::AccountStatus;

use super::online;
use super::{BulkCurrency, listing};

/// The price column's width, from the reference screenshot.
const PRICE_WIDTH: f32 = 57.0;
/// The `exalt / bulk` column: `w-8` either side of the separator.
const EXCHANGE_WIDTH: f32 = 86.0;
const STOCK_WIDTH: f32 = 52.0;
const FULFILL_WIDTH: f32 = 58.0;
/// The listed column's width (`100px` in the mock).
const LISTED_WIDTH: f32 = 100.0;

/// Rows a currency table shows (`SHOW_RESULTS` in `pathofexile-bulk.ts`).
pub const SHOW_RESULTS: usize = 8;
/// Listings the exchange answers with at most (`API_FETCH_LIMIT`).
const API_FETCH_LIMIT: f64 = 100.0;

/// An exchange listing (`FetchResult` of `pathofexile-bulk.ts`).
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct ExchangeListing {
    pub id: String,
    pub listing: ExchangeOffers,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct ExchangeOffers {
    pub indexed: String,
    pub offers: Vec<Offer>,
    pub account: Account,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct Offer {
    pub exchange: OfferExchange,
    pub item: OfferItem,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct OfferExchange {
    pub currency: String,
    pub amount: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct OfferItem {
    pub amount: f64,
    pub stock: f64,
}

/// `Account` of `common.ts`: only the online status is optional.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub name: String,
    pub last_character_name: Option<String>,
    pub online: Option<Online>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Online {
    pub status: Option<String>,
}

/// A bulk row (`PricingResult` of `pathofexile-bulk.ts`).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkPricingResult {
    pub id: String,
    pub relative_date: String,
    pub exchange_amount: f64,
    pub item_amount: f64,
    pub stock: f64,
    pub account_status: AccountStatus,
    pub is_mine: bool,
    pub account_name: String,
    pub ign: String,
}

/// The listings paid in one currency (`BulkSearch`).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkSearch {
    pub query_id: String,
    pub have_tag: String,
    pub total: f64,
    pub listed: Vec<BulkPricingResult>,
}

/// `execBulkSearch` after the request: one group per `have` currency, cheapest first.
/// A table that would need loading on demand is `None`.
pub fn searches(
    query: &ExchangeResult<ExchangeListing>,
    have: &[String],
    account_name: &str,
    now: EpochMillis,
) -> Vec<Option<BulkSearch>> {
    let results: Vec<&ExchangeListing> = query.result.values().filter(|r| r.listing.offers.len() == 1).collect();

    have.iter()
        .map(|trade_tag| {
            let mut tagged: Vec<&ExchangeListing> = results
                .iter()
                .copied()
                .filter(|r| r.listing.offers.first().is_some_and(|offer| &offer.exchange.currency == trade_tag))
                .collect();

            let loaded_on_demand =
                trade_tag == "exalted" && tagged.len() < SHOW_RESULTS && query.total > API_FETCH_LIMIT;
            if loaded_on_demand {
                return None;
            }

            // Every offer list has one offer: the filter above kept just those. A stray
            // empty list would sort as `NaN` (`Array.prototype.sort` leaves it in place).
            let ratio = |r: &ExchangeListing| {
                r.listing.offers.first().map_or(f64::NAN, |offer| offer.exchange.amount / offer.item.amount)
            };
            // Stable, like `Array.prototype.sort`.
            tagged.sort_by(|a, b| ratio(a).partial_cmp(&ratio(b)).unwrap_or(std::cmp::Ordering::Equal));
            let listed = tagged
                .iter()
                .take(SHOW_RESULTS)
                .filter_map(|r| {
                    let offer = r.listing.offers.first()?;
                    let account = &r.listing.account;
                    Some(BulkPricingResult {
                        id: r.id.clone(),
                        relative_date: wraex_core::relative_time::iso_to_relative_short(&r.listing.indexed, now)
                            .unwrap_or_default(),
                        exchange_amount: offer.exchange.amount,
                        item_amount: offer.item.amount,
                        stock: offer.item.stock,
                        account_status: match &account.online {
                            Some(online) if online.status.as_deref() == Some("afk") => AccountStatus::Afk,
                            Some(_) => AccountStatus::Online,
                            None => AccountStatus::Offline,
                        },
                        is_mine: account.name == account_name,
                        account_name: account.name.clone(),
                        ign: account.last_character_name.clone().unwrap_or_default(),
                    })
                })
                .collect::<Vec<_>>();

            let chaos_is_loaded = trade_tag == "divine"
                && tagged.len() < results.len()
                && (results.len().saturating_sub(tagged.len()) >= SHOW_RESULTS || query.total <= API_FETCH_LIMIT);

            Some(BulkSearch {
                query_id: query.id.clone(),
                have_tag: trade_tag.clone(),
                // A best guess when the request asked for several `have` currencies.
                total: if chaos_is_loaded {
                    usize_to_f64(tagged.len())
                } else {
                    query.total - usize_to_f64(results.len().saturating_sub(tagged.len()))
                },
                listed,
            })
        })
        .collect()
}

/// `TradeBulk.vue`: error box, or the toolbar and the table.
pub fn view<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    if let Some(error) = &check.trade.error {
        return super::error_box(error, project);
    }
    col().key("trade-bulk").w_full().min_h(0.0).child(toolbar(check, project)).child(table(check, project))
}

/// The toolbar (`docs/design/screens/00-price-check-bulk.html`): the selected currency's
/// `N offers`, the pay currencies, the online filter and the trade-site link.
fn toolbar<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let results = check.trade.bulk.as_ref();
    let selected = results.and_then(|results| results.get(check.trade.selected));
    let count = selected.map_or_else(|| "...".to_owned(), |group| js::number_to_string(group.total));
    let mut counts = row()
        .key("bulk-matched-counts")
        .gap(6.0)
        .items_center()
        .child(text(count).key("trade-matched-total").font(ds::type_::BODY_MEDIUM).color(ds::fg()));
    // The reference names the count under a `Matched:` label; the design's bulk toolbar
    // says what the number counts.
    counts = counts.child(text("offers").key("trade-matched-label").font(ds::type_::CAPTION).color(ds::fg_muted()));
    let mut bar = row()
        .key("trade-matched")
        .w_full()
        .h(34.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .child(counts)
        .child(text("pay with").key("bulk-pay-label").font(ds::type_::CAPTION).color(ds::fg_muted()));
    for which in BulkCurrency::ALL {
        bar = bar.child(currency_button(check, which, project));
    }
    bar =
        bar.child(row().key("bulk-online").px(4.0).child(online::select(check, wraex_poe2::trade::Api::Bulk, project)));
    bar.child(el().grow(1.0)).child(super::links::trade_links(check, project))
}

/// One of the three currency pills: its icon and how many offers it has (`?` until the lazy
/// load asks for it), on the design's active fill while selected.
fn currency_button<S: 'static>(check: &PriceCheck, which: BulkCurrency, project: Project<S>) -> El {
    let total = check.trade.bulk.as_ref().and_then(|results| results.get(which));
    let label = total.map_or_else(|| "?".to_owned(), |group| js::number_to_string(group.total));
    let selected = check.trade.selected == which;
    row()
        .key(format!("bulk-currency-{}", which.have()))
        .h(22.0)
        .px(6.0)
        .gap(4.0)
        .items_center()
        .radius(ds::RADIUS_CONTROL)
        .fill(if selected { ds::segment_active() } else { ds::control_fill() })
        .focusable(true)
        .role("button")
        .label(format!("{} {label}", which.have()))
        .on_press(move |s: &mut S| project(s).select_currency(which))
        // `$style.currencyIcon`: `grayscale(1)`, as the reference draws the three totals.
        .child(
            art::local_grey(wraex_core::GameId::Poe2, which.icon(), 16.0)
                .key(format!("bulk-currency-{}-icon", which.have())),
        )
        .child(
            text(label).key(format!("bulk-currency-{}-total", which.have())).font(ds::type_::BODY).color(if selected {
                ds::fg()
            } else {
                ds::fg_secondary()
            }),
        )
}

/// The exchange table: the column heads and one row per offer.
fn table<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let heading = row()
        .key("bulk-head")
        .w_full()
        .h(20.0)
        .px(8.0)
        .gap(10.0)
        .items_center()
        .child(heading_cell("bulk-head-price", &i18n::t("trade_result.price"), PRICE_WIDTH, false))
        .child(exchange_heading(check.trade.selected))
        .child(heading_cell("bulk-head-stock", &i18n::t("trade_result.stock"), STOCK_WIDTH, true))
        .child(heading_cell("bulk-head-fulfill", &i18n::t("trade_result.fulfill"), FULFILL_WIDTH, true))
        .child(heading_cell("bulk-head-listed", &i18n::t("trade_result.listed"), LISTED_WIDTH, true));

    let rows: &[BulkPricingResult] = check
        .trade
        .bulk
        .as_ref()
        .and_then(|results| results.get(check.trade.selected))
        .map_or(&[], |group| group.listed.as_slice());

    let mut body = col().key("bulk-rows").w_full();
    for (index, result) in rows.iter().enumerate() {
        let selected = index == check.selected;
        body = body.child(
            listing::row_for(index, selected)
                .on_press(move |s: &mut S| project(s).select_row(index))
                .child(price_cell(index, result))
                .child(exchange_cell(index, result))
                .child(number_cell(result.stock, &format!("bulk-{index}-stock"), STOCK_WIDTH, true))
                .child(fulfill_cell(index, result))
                .child(listed_cell(index, result)),
        );
    }
    col().key("bulk-table").w_full().min_h(0.0).child(heading).child(body)
}

/// A column head: 11 pt muted, right-aligned except the price and exchange columns.
fn heading_cell(key: &str, label: &str, width: f32, right: bool) -> El {
    let mut cell = row().key(key).w(width).items_center().child(
        text(label.to_owned()).key(format!("{key}-text")).font(ds::type_::SMALL).color(ds::fg_muted()).truncate(),
    );
    cell = if right { cell.justify_end() } else { cell };
    cell
}

/// The `exalt / bulk` heading: a thin-space slash between the paid currency and `bulk`.
fn exchange_heading(selected: BulkCurrency) -> El {
    let currency = match selected {
        BulkCurrency::Exalted => "exalt",
        BulkCurrency::Chaos => "chaos",
        BulkCurrency::Divine => "div",
    };
    row()
        .key("bulk-head-exchange")
        .w(EXCHANGE_WIDTH)
        .items_center()
        .gap(2.0)
        .child(
            text(currency)
                .key("bulk-head-exchange-left")
                .font(ds::type_::SMALL)
                .color(ds::fg_muted())
                .w(32.0)
                .align(Align::End),
        )
        .child(text("\u{2009}/\u{2009}").key("bulk-head-exchange-sep").font(ds::type_::SMALL).color(ds::fg_muted()))
        .child(
            text(i18n::t("trade_result.bulk"))
                .key("bulk-head-exchange-right")
                .font(ds::type_::SMALL)
                .color(ds::fg_muted())
                .w(32.0),
        )
}

/// `Number((exchangeAmount / itemAmount).toFixed(4))`.
fn price_cell(index: usize, result: &BulkPricingResult) -> El {
    let price = result.exchange_amount / result.item_amount;
    let label =
        js::to_fixed(price, 4).parse::<f64>().map_or_else(|_| js::number_to_string(price), js::number_to_string);
    row()
        .w(PRICE_WIDTH)
        .items_center()
        .child(text(label).key(format!("bulk-{index}-price")).font(ds::type_::BODY).color(ds::fg()))
}

/// `exchangeAmount` over a thin-space slash over `itemAmount`, as sent.
fn exchange_cell(index: usize, result: &BulkPricingResult) -> El {
    row()
        .key(format!("bulk-{index}-exchange"))
        .w(EXCHANGE_WIDTH)
        .items_center()
        .gap(2.0)
        .child(
            text(js::number_to_string(result.exchange_amount))
                .key(format!("bulk-{index}-exchange-left"))
                .font(ds::type_::BODY)
                .color(ds::fg_secondary())
                .w(32.0)
                .align(Align::End),
        )
        .child(
            text("\u{2009}/\u{2009}")
                .key(format!("bulk-{index}-exchange-sep"))
                .font(ds::type_::BODY)
                .color(ds::fg_muted()),
        )
        .child(
            text(js::number_to_string(result.item_amount))
                .key(format!("bulk-{index}-exchange-right"))
                .font(ds::type_::BODY)
                .color(ds::fg_secondary())
                .w(32.0),
        )
}

fn number_cell(value: f64, key: &str, width: f32, right: bool) -> El {
    let mut cell = row().w(width).items_center();
    cell = if right { cell.justify_end() } else { cell };
    cell.child(text(js::number_to_string(value)).key(key).font(ds::type_::BODY).color(ds::fg_secondary()))
}

/// `Math.floor(stock / itemAmount)`, with the warning icon when the stock is short.
fn fulfill_cell(index: usize, result: &BulkPricingResult) -> El {
    let mut cell = row().w(FULFILL_WIDTH).items_center().justify_end().gap(4.0);
    if result.stock < result.item_amount {
        cell = cell.child(icon::warning(11.0, ds::orange()));
    }
    cell.child(
        text(js::number_to_string((result.stock / result.item_amount).floor()))
            .key(format!("bulk-{index}-fulfill"))
            .font(ds::type_::BODY)
            .color(ds::fg_secondary()),
    )
}

fn listed_cell(index: usize, result: &BulkPricingResult) -> El {
    let mut cell = row().w(LISTED_WIDTH).gap(6.0).justify_end().items_center();
    let date = result.relative_date.clone();
    cell = cell.child(
        rich(date.clone(), vec![Span::new(0, date.len()).mono()])
            .key(format!("bulk-{index}-date"))
            .font(ds::type_::BODY)
            .color(ds::fg_muted()),
    );
    cell = cell.child(listing::account_status(index, false, result.account_status));
    if result.is_mine {
        cell = cell.child(listing::mine_badge(index));
    }
    cell
}

#[cfg(test)]
#[expect(clippy::disallowed_macros, reason = "expected JSON written as literals")]
mod tests {
    use super::*;
    use serde_json::json;

    fn listing(id: &str, currency: &str, exchange: f64, item: f64, stock: f64) -> serde_json::Value {
        json!({
            "id": id,
            "listing": {
                "indexed": "2026-11-24T08:00:00Z",
                "offers": [{ "exchange": { "currency": currency, "amount": exchange },
                             "item": { "amount": item, "stock": stock } }],
                "account": { "name": "someone", "lastCharacterName": "Someone" }
            }
        })
    }

    fn answer(entries: Vec<(&str, serde_json::Value)>, total: f64) -> ExchangeResult<ExchangeListing> {
        let result = entries.into_iter().map(|(id, value)| (id.to_owned(), value)).collect::<serde_json::Map<_, _>>();
        serde_json::from_value(json!({ "id": "query", "total": total, "result": result })).expect("an exchange answer")
    }

    /// `execBulkSearch`: one group per `have` currency, cheapest first, and the divine
    /// table's total corrected for the currencies the optimistic search lumped together.
    #[test]
    fn exchange_offers_group_by_currency_cheapest_first() {
        let answer = answer(
            vec![
                ("a", listing("a", "divine", 2.0, 1.0, 40.0)),
                ("b", listing("b", "divine", 1.0, 1.0, 9.0)),
                ("c", listing("c", "chaos", 300.0, 1.0, 500.0)),
            ],
            3.0,
        );
        let groups = searches(&answer, &["divine".into(), "exalted".into(), "chaos".into()], "", 0);
        let divine = groups[0].as_ref().expect("a divine table");
        assert_eq!(divine.have_tag, "divine");
        // Cheapest first, and the total is the offers it found: the chaos offer isn't one.
        assert_eq!(divine.listed.iter().map(|row| row.exchange_amount).collect::<Vec<_>>(), [1.0, 2.0]);
        assert_eq!(divine.total, 2.0);
        // Eight rows is `SHOW_RESULTS`: three offers here, so nothing else is listed.
        assert_eq!(divine.listed.len(), 2);
        assert_eq!(divine.listed[0].exchange_amount / divine.listed[0].item_amount, 1.0);
        assert_eq!(groups[2].as_ref().expect("a chaos table").listed.len(), 1);
    }

    /// The exalt table is loaded on demand once an answer it would have to page through is
    /// long enough (`loadedOnDemand`).
    #[test]
    fn a_long_answer_defers_the_exalt_table() {
        let answer = answer(
            vec![("a", listing("a", "divine", 1.0, 1.0, 9.0)), ("b", listing("b", "chaos", 300.0, 1.0, 500.0))],
            150.0,
        );
        let groups = searches(&answer, &["divine".into(), "exalted".into(), "chaos".into()], "", 0);
        assert!(groups[1].is_none(), "the exalt table waits for its own search");
        // The divine table's total is the answer's, less the offers paying another currency.
        assert_eq!(groups[0].as_ref().unwrap().total, 149.0);
    }
}
