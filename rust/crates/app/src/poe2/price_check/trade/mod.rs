//! `TradeListing.vue` / `TradeBulk.vue`: the listings under the filters block.
//!
//! A search is a [`Query`]: a trade search plus the fetches that turn the matching ids into
//! rows ([`listing`]), or the bulk exchange ([`bulk`]). Where it runs depends on
//! [`crate::trade::Mode`]: the app sends over HTTPS on a worker and lands the answer in
//! `poll`; scenes, headless renders and tests answer from the recorded screenshots on the
//! spot, so a `--snap` shows the finished table.
//!
//! Like the reference, the newest search wins: an answer carries the generation it was
//! started for and is dropped when a newer search replaced it.

pub mod bulk;
pub mod links;
pub mod listing;
pub mod online;

use std::sync::Arc;

use rune::{El, Latest, Waker};
use wraex_core::relative_time::EpochMillis;
use wraex_core::trade::BulkRequest;
use wraex_core::trade::api::{Clock, SearchResult};
use wraex_core::trade::rate_limit::{RateLimiter, RateLimits};
use wraex_poe2::filters::ItemFilters;
use wraex_poe2::parser::item::Item;
use wraex_poe2::prices::Prices;
use wraex_poe2::results::PricingResult;
use wraex_poe2::trade::{Api, TradeRequest, api_to_satisfy_search};

use crate::poe2::price_check::PriceCheck;
use crate::poe2::price_check::view::Project;
use crate::trade::{self, Mode, Shared};

/// What a search needs: the request, sent on the thread that runs it.
///
/// The prices travel with it: the rows' normalised price column is computed from poe.ninja's
/// database, which is small enough to copy per search and keeps the worker free of locks.
#[derive(Debug, Clone)]
pub enum Query {
    /// `requestTradeResultList` + `requestResults`.
    Trade { league: String, request: Result<Box<TradeRequest>, String>, prices: Prices },
    /// `execBulkSearch` with the currencies the item trades for.
    Bulk { league: String, request: BulkRequest },
    /// `TradeBulk.vue`'s lazy load of a currency the optimistic search left out.
    BulkLazy { league: String, request: BulkRequest },
}

/// A finished search: `TradeListing.vue`'s `list` and `fetchResults`, or `TradeBulk.vue`'s
/// three currency groups.
#[derive(Debug, Clone)]
pub enum Outcome {
    Trade {
        list: SearchResult,
        rows: Vec<PricingResult>,
    },
    Bulk(Vec<Option<bulk::BulkSearch>>),
    /// The lazy load of one currency (`have`), whose total replaces the optimistic
    /// guess of another one.
    BulkLazy {
        search: bulk::BulkSearch,
    },
}

/// What a worker hands back.
#[derive(Debug, Clone)]
pub struct Answer {
    pub generation: u64,
    pub outcome: Result<Outcome, String>,
}

/// Which of the three exchange tables is shown (`xchgExalted`/`xchgChaos`/`xchgStable`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkCurrency {
    Exalted,
    Chaos,
    Divine,
}

impl BulkCurrency {
    /// `Exalted Orb`, `Chaos Orb`, `Divine Orb`: the `have` currency each table asks for.
    pub const fn have(self) -> &'static str {
        match self {
            Self::Exalted => "exalted",
            Self::Chaos => "chaos",
            Self::Divine => "divine",
        }
    }

    /// The `/images` file beside the table's total: EE2's `exa.png`, `chaos.png`, `divine.png`
    /// (`TradeBulk.vue`'s three `<img>`s; the exalted orb's art is not called `exalted`).
    pub const fn icon(self) -> &'static str {
        match self {
            Self::Exalted => "exa.png",
            Self::Chaos => "chaos.png",
            Self::Divine => "divine.png",
        }
    }

    /// The `have` tag of an exchange group.
    fn of_tag(tag: &str) -> Self {
        match tag {
            "exalted" => Self::Exalted,
            "divine" => Self::Divine,
            _ => Self::Chaos,
        }
    }

    /// The three tables, in template order.
    pub const ALL: [Self; 3] = [Self::Exalted, Self::Chaos, Self::Divine];
}

/// The price-check window's listings.
pub struct Trade {
    mode: Mode,
    pub(crate) client: Shared,
    pub(super) latency: f64,
    latest: Latest<Answer>,
    generation: u64,
    /// `TradeListing.vue`'s / `TradeBulk.vue`'s `error`.
    pub error: Option<String>,
    /// `searchResult` of a trade search.
    pub list: Option<SearchResult>,
    /// `fetchResults`, in fetch order (before grouping).
    pub rows: Vec<PricingResult>,
    /// `TradeBulk.vue`'s `result`.
    pub bulk: Option<BulkResults>,
    /// `selectedCurr`.
    pub selected: BulkCurrency,
    /// What a currency button rebuilds when its group was not part of the optimistic
    /// search (`TradeBulk.vue`'s `listedLazy`).
    pub lazy_request: Option<LazyBulk>,
}

/// `{ xchgExalted, xchgChaos, xchgStable }`.
#[derive(Debug, Clone, Default)]
pub struct BulkResults {
    pub exalted: Option<bulk::BulkSearch>,
    pub chaos: Option<bulk::BulkSearch>,
    pub divine: Option<bulk::BulkSearch>,
}

impl BulkResults {
    pub const fn get(&self, which: BulkCurrency) -> Option<&bulk::BulkSearch> {
        match which {
            BulkCurrency::Exalted => self.exalted.as_ref(),
            BulkCurrency::Chaos => self.chaos.as_ref(),
            BulkCurrency::Divine => self.divine.as_ref(),
        }
    }

    const fn get_mut(&mut self, which: BulkCurrency) -> Option<&mut bulk::BulkSearch> {
        match which {
            BulkCurrency::Exalted => self.exalted.as_mut(),
            BulkCurrency::Chaos => self.chaos.as_mut(),
            BulkCurrency::Divine => self.divine.as_mut(),
        }
    }

    fn apply_lazy(&mut self, search: bulk::BulkSearch) {
        let which = BulkCurrency::of_tag(&search.have_tag);
        let other = if which == BulkCurrency::Divine { BulkCurrency::Exalted } else { BulkCurrency::Divine };
        if let Some(group) = self.get_mut(other) {
            group.total -= search.total;
        }
        self.set(which, search);
    }

    fn set(&mut self, which: BulkCurrency, search: bulk::BulkSearch) {
        match which {
            BulkCurrency::Exalted => self.exalted = Some(search),
            BulkCurrency::Chaos => self.chaos = Some(search),
            BulkCurrency::Divine => self.divine = Some(search),
        }
    }
}

impl std::fmt::Debug for Trade {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Trade")
            .field("mode", &self.mode)
            .field("generation", &self.generation)
            .field("error", &self.error)
            .field("list", &self.list)
            .field("rows", &self.rows.len())
            .field("bulk", &self.bulk)
            .field("selected", &self.selected)
            .finish_non_exhaustive()
    }
}

impl Trade {
    pub fn new(mode: Mode, client: Shared) -> Self {
        Self {
            mode,
            client,
            latency: super::API_LATENCY_SECONDS,
            latest: Latest::default(),
            generation: 0,
            error: None,
            list: None,
            rows: Vec::new(),
            bulk: None,
            selected: BulkCurrency::Exalted,
            lazy_request: None,
        }
    }

    /// The waker a landed answer uses to run `AppSpec::poll`.
    pub fn set_waker(&self, waker: Waker) {
        self.latest.set_waker(waker);
    }

    /// A `--snap` scene (`…-rate-limited`): fill the search limit as a burst of searches
    /// just did, so the next search is refused with `Retry after 60 seconds` and the app's
    /// real error path draws the error box's Retry/Browser buttons.
    pub fn simulate_search_rate_limit(&mut self) {
        let mut client = trade::lock(&self.client);
        let now = client.clock.now();
        let mut limits = RateLimits::initial();
        limits.limiters = vec![RateLimiter::new(1, 60.0)];
        limits.acquire(now);
        client.limits.search = limits;
    }

    /// Takes a landed answer, if any: `poll` returns true when it applied one.
    pub fn poll(&mut self) -> bool {
        let Some(answer) = self.latest.take() else { return false };
        self.apply(answer);
        true
    }

    /// Starts `query`, replacing whatever was shown (`useTradeApi`'s `search`).
    pub fn begin(&mut self, query: Query) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let latency = self.latency;
        self.error = None;
        // A lazy load fills one currency of the table already on screen.
        if !matches!(query, Query::BulkLazy { .. }) {
            self.list = None;
            self.rows.clear();
            self.bulk = None;
        }
        match self.mode {
            // Scenes and tests: the answers are files, so land them now and the view
            // that follows the click already shows the table.
            Mode::Replay => {
                let answer = execute(self.mode, &self.client, generation, &query, latency);
                self.apply(answer);
            }
            Mode::Live => {
                let client = Arc::clone(&self.client);
                let mode = self.mode;
                self.latest.request((generation, query), move |(generation, query)| {
                    execute(mode, &client, generation, &query, latency)
                });
            }
        }
    }

    fn apply(&mut self, answer: Answer) {
        if answer.generation != self.generation {
            return;
        }
        match answer.outcome {
            Err(error) => {
                self.error = Some(error);
                self.list = None;
                self.rows.clear();
                self.bulk = None;
            }
            Ok(Outcome::Trade { list, rows }) => {
                self.list = Some(list);
                self.rows = rows;
                self.bulk = None;
            }
            Ok(Outcome::Bulk(groups)) => {
                let mut results = BulkResults::default();
                for group in groups.into_iter().flatten() {
                    results.set(BulkCurrency::of_tag(&group.have_tag), group);
                }
                // `watch(result)`: show the currency with more offers, exalted (the core
                // currency) on a tie.
                self.selected = match (results.divine.as_ref(), results.exalted.as_ref()) {
                    (None, _) => BulkCurrency::Exalted,
                    (Some(divine), Some(exalted)) => {
                        if divine.total > exalted.total {
                            BulkCurrency::Divine
                        } else {
                            BulkCurrency::Exalted
                        }
                    }
                    (Some(_), None) => BulkCurrency::Divine,
                };
                self.bulk = Some(results);
                self.list = None;
                self.rows.clear();
            }
            Ok(Outcome::BulkLazy { search }) => {
                let Some(results) = self.bulk.as_mut() else { return };
                results.apply_lazy(search);
            }
        }
    }

    /// `apiToSatisfySearch` for the current item and active preset.
    pub fn api(&self, check: &PriceCheck) -> Api {
        check.item().map_or(Api::Trade, |item| api_to_satisfy_search(item, check.item_stats(), check.filters()))
    }

    /// `TradeBulk.vue`'s click on a currency: switch to it, loading it when the
    /// optimistic search did not ask for it.
    pub fn select_currency(&mut self, which: BulkCurrency) {
        self.selected = which;
        self.load_missing(which);
    }

    /// `listedLazy`: a currency the optimistic search left out (`loadedOnDemand`) is
    /// asked for on its own when its table is shown.
    pub fn load_missing(&mut self, which: BulkCurrency) {
        let missing = self.bulk.as_ref().is_some_and(|results| results.get(which).is_none());
        if missing && let Some(request) = &self.lazy_request {
            self.begin(Query::BulkLazy { league: request.league.clone(), request: request.for_currency(which) });
        }
    }
}

/// The bulk request a cargo-style lazy load rebuilds (`execBulkSearch([have])`).
#[derive(Debug, Clone)]
pub struct LazyBulk {
    pub league: String,
    /// The filters and item, kept so a click can rebuild the request.
    pub filters: ItemFilters,
    pub item: Item,
}

impl LazyBulk {
    fn for_currency(&self, which: BulkCurrency) -> BulkRequest {
        wraex_poe2::trade::create_bulk_request(&self.filters, &self.item, vec![which.have().to_owned()])
    }
}

/// Runs a query: on a worker in the app, on the caller's thread for a replay.
fn execute(mode: Mode, client: &Shared, generation: u64, query: &Query, latency: f64) -> Answer {
    let outcome = run(mode, client, query, latency);
    Answer { generation, outcome }
}

fn run(mode: Mode, client: &Shared, query: &Query, latency: f64) -> Result<Outcome, String> {
    let data = crate::poe2::price_check::data(mode);
    let mut client = trade::lock(client);
    client.latency_seconds = latency;
    let now = client.clock.now().cast_signed();
    match query {
        Query::Trade { league, request, prices } => {
            let request = request.as_ref().map_err(Clone::clone)?;
            let list = client.search(request, league).map_err(|error| error.to_string())?;
            let rows = fetch_rows(&mut client, data, prices, &list, now)?;
            Ok(Outcome::Trade { list, rows })
        }
        Query::Bulk { league, request } => {
            let answer =
                client.exchange::<bulk::ExchangeListing>(request, league).map_err(|error| error.to_string())?;
            Ok(Outcome::Bulk(bulk::searches(&answer, &request.query.have, "", now)))
        }
        Query::BulkLazy { league, request } => {
            let answer =
                client.exchange::<bulk::ExchangeListing>(request, league).map_err(|error| error.to_string())?;
            // The lock is not needed to group the answer; release it before building the rows.
            drop(client);
            let search = bulk::searches(&answer, &request.query.have, "", now)
                .into_iter()
                .flatten()
                .next()
                .ok_or_else(|| "The exchange answer had no offers".to_owned())?;
            Ok(Outcome::BulkLazy { search })
        }
    }
}

/// `requestResults`, first ten and next ten, then `fetchMore` in tens until the table
/// has enough rows (`MIN_NOT_GROUPED`, `MIN_GROUPED`, `API_FETCH_LIMIT`).
fn fetch_rows(
    client: &mut trade::Client,
    data: &wraex_poe2::data::Data,
    prices: &Prices,
    list: &SearchResult,
    now: EpochMillis,
) -> Result<Vec<PricingResult>, String> {
    const MIN_NOT_GROUPED: usize = 7;
    const MIN_GROUPED: usize = 10;
    const API_FETCH_LIMIT: usize = 100;

    let ids = &list.result;
    let mut prices = prices.clone();
    let mut rows = Vec::new();
    let fetch = |client: &mut trade::Client,
                 prices: &mut Prices,
                 rows: &mut Vec<PricingResult>,
                 from: usize,
                 to: usize|
     -> Result<(), String> {
        if from >= to {
            return Ok(());
        }
        let batch =
            ids.get(from..to).ok_or_else(|| format!("result range {from}..{to} is outside {} ids", ids.len()))?;
        let listings = client.fetch(&list.id, batch).map_err(|error| error.to_string())?;
        rows.extend(wraex_poe2::results::pricing_results(data, prices, &listings, "", now));
        Ok(())
    };
    fetch(client, &mut prices, &mut rows, 0, ids.len().min(10))?;
    fetch(client, &mut prices, &mut rows, 10.min(ids.len()), ids.len().min(20))?;

    let mut fetched = 20;
    loop {
        let grouped = listing::grouped(&rows);
        let total_grouped = grouped.len();
        let total_not_grouped = grouped.iter().filter(|row| row.listed_times <= 2).count();
        let short = total_not_grouped < MIN_NOT_GROUPED || total_grouped < MIN_GROUPED;
        if !short || fetched >= ids.len() || fetched >= API_FETCH_LIMIT {
            break;
        }
        let end = ids.len().min(fetched.saturating_add(10));
        fetch(client, &mut prices, &mut rows, fetched, end)?;
        fetched = fetched.saturating_add(10);
    }
    Ok(rows)
}

/// `TradeListing.vue`/`TradeBulk.vue`'s `ui-error-box`, drawn as the design's red-tint panel
/// (`docs/design/screens/01-price-check-errors.html`). Retry and Open in browser are the card
/// footer's hints; the panel states the failure and what it means.
pub(super) fn error_box<S: 'static>(error: &str, _project: Project<S>) -> El {
    let (title, detail) = error.split("Retry after ").nth(1).map_or_else(
        || {
            if error.contains("JSON") {
                (crate::poe2::i18n::t("trade_result.error"), crate::poe2::i18n::t("app.leagues_failed_help"))
            } else {
                (crate::poe2::i18n::t("trade_result.error"), format!("Error: {error}"))
            }
        },
        |seconds| {
            let seconds = seconds.trim_end_matches(|c: char| !c.is_ascii_digit());
            (
                crate::poe2::i18n::t("trade_result.rate_limited"),
                crate::poe2::i18n::fmt("trade_result.rate_limited_help", &[seconds]),
            )
        },
    );
    rune::row()
        .key("trade-error")
        .w_full()
        .my(12.0)
        .px(14.0)
        .py(12.0)
        .gap(12.0)
        .items_center()
        .radius(10.0)
        .fill(crate::theme::ds::red_tint())
        .border(1.0, crate::theme::ds::red().alpha(0.25))
        .border_layout()
        .child(crate::ui::icon::clock(18.0, crate::theme::ds::red()))
        .child(
            rune::col()
                .key("trade-error-text")
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    rune::text(title)
                        .key("trade-error-name")
                        .font(crate::theme::ds::type_::BODY_MEDIUM)
                        .color(crate::theme::ds::fg()),
                )
                .child(
                    rune::text(detail)
                        .key("trade-error-message")
                        .font(crate::theme::ds::type_::BODY)
                        .color(crate::theme::ds::fg_secondary()),
                ),
        )
}

/// `CheckedItem.vue`'s `trade-listing`/`trade-bulk`: the table for the active API.
///
/// It sits in the listing's own scroll viewport (`TradeListing.vue`'s `layout-column
/// overflow-y-auto`), so a long table scrolls inside the card instead of drawing past its
/// background.
pub fn view<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let content = match check.trade.api(check) {
        Api::Trade => listing::view(check, project),
        Api::Bulk => bulk::view(check, project),
    };
    rune::col()
        .key("trade-scroll")
        .w_full()
        .shrink()
        .min_h(0.0)
        .scroll(rune::ScrollSpec { stick_bottom: false })
        .child(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lazy_results_adjust_only_the_matching_optimistic_total() {
        let group = |tag: &str, total| bulk::BulkSearch {
            have_tag: tag.into(),
            query_id: String::new(),
            total,
            listed: vec![],
        };
        for (tag, expected) in [("exalted", [3., 20., 27.]), ("chaos", [10., 3., 27.]), ("divine", [7., 20., 3.])] {
            let mut groups = BulkResults {
                exalted: Some(group("exalted", 10.)),
                chaos: Some(group("chaos", 20.)),
                divine: Some(group("divine", 30.)),
            };
            groups.apply_lazy(group(tag, 3.));
            assert_eq!(BulkCurrency::ALL.map(|which| groups.get(which).unwrap().total), expected);
        }
    }

    #[test]
    fn selecting_a_loaded_group_keeps_the_existing_search() {
        let mut check = PriceCheck::with_mode(&crate::corpus_poe2("ee2-uncut-skill-gem"), Mode::Replay);
        check.start_search();
        assert!(check.trade.lazy_request.is_some());
        let group =
            bulk::BulkSearch { have_tag: "exalted".into(), query_id: "saved".into(), total: 7., listed: vec![] };
        check.trade.bulk = Some(BulkResults { exalted: Some(group), ..Default::default() });
        let generation = check.trade.generation;
        check.trade.select_currency(BulkCurrency::Exalted);
        assert_eq!(check.trade.generation, generation);
        check.trade.select_currency(BulkCurrency::Divine);
        assert_eq!(check.trade.generation, generation + 1);
    }

    /// The searches the reference screenshots recorded are the searches this app sends.
    /// The replay keys on a hash of the body, so a difference here is a parity bug — and
    /// because EE2's key order is not the port's struct order, it is a byte comparison,
    /// not a JSON one.
    #[test]
    fn the_recorded_searches_are_the_requests_this_app_sends() {
        let proxy = std::path::Path::new(crate::replay::CORPUS).join("poe2/proxy");
        let cases = [
            ("currency-djinn-barya", "filters.preset_exact"),
            ("ee2-rare-item", "filters.preset_pseudo"),
            ("ee2-unique-item", "filters.preset_pseudo"),
            ("ee2-rare-map", "filters.preset_pseudo"),
        ];
        for (slug, preset) in cases {
            let check = PriceCheck::with_mode(&crate::corpus_poe2(slug), Mode::Replay);
            assert_eq!(check.active_preset().map(|preset| preset.id.as_str()), Some(preset), "{slug}");
            let request = wraex_poe2::trade::create_trade_request(
                crate::poe2::price_check::data(Mode::Replay),
                check.filters(),
                check.item_stats(),
                check.item().expect("the item"),
            )
            .expect("a trade request");
            let body = wraex_core::js::stringify(&request);
            let name = crate::replay::proxy_file_name("www.pathofexile.com/api/trade2/search/Standard", Some(&body));
            let file = proxy.join(format!("{name}.POST.json"));
            assert!(file.is_file(), "{slug}: no recording for {name}\n{body}");
        }
    }

    /// The app's path: a request runs on a worker and `poll` applies the newest answer.
    #[test]
    fn a_background_search_lands_in_poll() {
        let check = PriceCheck::with_mode(&crate::corpus_poe2("ee2-rare-item"), Mode::Replay);
        let request = wraex_poe2::trade::create_trade_request(
            crate::poe2::price_check::data(Mode::Replay),
            check.filters(),
            check.item_stats(),
            check.item().expect("the item"),
        )
        .expect("a trade request");
        let client = crate::trade::shared_site(Mode::Replay, "www.pathofexile.com", crate::trade::Site::Poe2, 2.0);
        let mut trade = Trade::new(Mode::Live, client);
        trade.begin(Query::Trade { league: "Standard".into(), request: Ok(Box::new(request)), prices: check.prices });

        let mut landed = false;
        for _ in 0..300 {
            if trade.poll() {
                landed = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(landed, "the worker's answer reached poll");
        assert_eq!(trade.list.as_ref().map(|list| list.total), Some(10000.0));
        assert_eq!(trade.rows.len(), 20);
        assert!(trade.error.is_none(), "{:?}", trade.error);
    }

    #[test]
    fn a_trade_query_reports_a_request_error() {
        let client = crate::trade::shared_site(Mode::Replay, "www.pathofexile.com", crate::trade::Site::Poe2, 2.0);
        let answer = execute(
            Mode::Replay,
            &client,
            1,
            &Query::Trade { league: "Standard".into(), request: Err("no trade id".into()), prices: Prices::default() },
            2.0,
        );
        assert_eq!(answer.outcome.unwrap_err(), "no trade id");
    }
}
