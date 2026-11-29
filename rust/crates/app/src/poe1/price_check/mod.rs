//! `web/price-check/PriceCheckWindow.vue`: the PoE1 price-check window.
//!
//! The window frame, the title bar and its exchange-rate popover, the item header
//! (`FilterName.vue`), the trend row (`PriceTrend.vue`), the filters block
//! (`FiltersBlock.vue`) and the listings ([`trade`]) are ported. The prices those rows
//! read come from poe.ninja through [`prices`] (`usePoeninja`).

pub mod filters;
pub mod prices;
pub mod trade;
pub mod view;

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use rune::{TextEdit, Waker};
use serde::{Deserialize, Deserializer};
use wraex_core::Rarity;
use wraex_core::num::f64_to_u32;
use wraex_game::ParseError;
use wraex_poe1::data::{BaseType, Data, source};
use wraex_poe1::filters::create_item_filters::{CreateOptions, category_to_trade_id};
use wraex_poe1::filters::{
    CreatePresetsOptions, FilterError, FilterNumeric, FilterOrGroup, FilterPreset, ItemFilters, Presets, StatFilter,
    UltimatumFilter, UltimatumFilters, create_presets,
};
use wraex_poe1::parser::item::Item;
use wraex_poe1::parser::meta::ItemCategory;
use wraex_poe1::parser::{make_identified_unique, parse_clipboard};
use wraex_poe1::prices::NinjaPrice;
use wraex_poe1::trade::{Api, api_to_satisfy_search, create_bulk_request, create_trade_request};
use wraex_poe1::trends::DetailsId;
use wraex_poe1::ultimatum::{Ultimatum, UltimatumValue};

use crate::trade::Mode;

/// The price-check card's width: the design's 560 pt card
/// (`docs/design/screens/00-price-check-bulk.html`).
pub const WIDTH: f32 = 560.0;

/// The size a `--scene` price check renders at.
///
/// The mock's 600×640 backdrop keeps a 20 pt margin around the 560 pt card, and a scene draws
/// the card alone. The live window is the overlay's full height instead.
pub const SCENE_SIZE: (f32, f32) = (WIDTH, 640.0);

/// The league a fresh install prices in. Upstream fills in `leagues.selectedId` from the trade
/// site's league list; the reference screenshots (`tools/golden/screens`) select Standard.
pub const DEFAULT_LEAGUE: &str = "Standard";

/// `getTradeEndpoint()` for `en` (`poeWebApi`).
pub const TRADE_HOST: &str = "www.pathofexile.com";

/// `PriceCheckWidget.apiLatencySeconds`: every rate-limit window is that much longer.
pub const API_LATENCY_SECONDS: f64 = 2.0;

/// How long the footer says `Copied` after a copy, in seconds.
const COPIED_SECONDS: f64 = 1.5;

/// What the title bar shows before a league is selected (`PriceCheckWindow.vue`'s `title`).
pub const APP_NAME: &str = "Awakened PoE Trade";

/// The `en` game data, loaded once (`init("en")` in the reference).
#[expect(
    clippy::expect_used,
    reason = "the `en` game data ships with the assets: a missing data root is a broken install and must fail loudly at first use"
)]
pub fn data() -> &'static Data {
    static DATA: OnceLock<Data> = OnceLock::new();
    DATA.get_or_init(|| Data::load(&source(), "en").expect("load `en` game data from the assets root"))
}

/// The options `CheckedItem.vue` hands `createPresets`, at a fresh install's defaults.
///
/// `PriceCheckWidget.initInstance`'s `merchantOnly: true`, `collapseListings: 'api'`,
/// `activateStockFilter: false`, `searchStatRange: 10`, `defaultCurrency: null`, plus
/// `AppConfig().useIntlSite` (`false`) and the selected league.
pub fn preset_options() -> CreatePresetsOptions {
    preset_options_for(DEFAULT_LEAGUE)
}

/// [`preset_options`] for a league the app selected from the trade site's list
/// (`useLeagues`), instead of a fresh install's [`DEFAULT_LEAGUE`].
pub fn preset_options_for(league: &str) -> CreatePresetsOptions {
    CreatePresetsOptions {
        filters: CreateOptions {
            league: league.to_owned(),
            merchant_only: true,
            currency: None,
            collapse_listings: "api".to_owned(),
            activate_stock_filter: false,
            exact: false,
            use_en: false,
        },
        search_stat_range: 10.0,
    }
}

/// The `price-check` widget's settings the window reads (`PriceCheckWidget.initInstance`), each
/// leniently: a value of another JSON type is the fallback the old `?.field` reads gave.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WidgetConfig {
    /// `searchStatRange`.
    #[serde(default, deserialize_with = "lenient")]
    search_stat_range: Option<f64>,
    /// `activateStockFilter`.
    #[serde(default, deserialize_with = "lenient")]
    activate_stock_filter: Option<bool>,
    /// `collapseListings`.
    #[serde(default, deserialize_with = "lenient")]
    collapse_listings: Option<String>,
    /// `merchantOnly`.
    #[serde(default, deserialize_with = "lenient")]
    merchant_only: Option<bool>,
    /// `defaultCurrency`.
    #[serde(default, deserialize_with = "lenient")]
    default_currency: Option<String>,
    /// `apiLatencySeconds`.
    #[serde(default, deserialize_with = "lenient")]
    api_latency_seconds: Option<f64>,
}

impl WidgetConfig {
    /// The `price-check` widget of `config`, or the defaults when the config does not list one.
    fn read(config: &serde_json::Value) -> Self {
        crate::settings::widget(config, "price-check")
            .and_then(|widget| Self::deserialize(widget).ok())
            .unwrap_or_default()
    }
}

/// The config fields the window reads outside the widget (`AppConfig()`), each leniently.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfigView {
    /// `useIntlSite`.
    #[serde(default, deserialize_with = "lenient")]
    use_intl_site: Option<bool>,
}

/// One config field read as upstream reads it: a value of another JSON type is the same as a
/// missing one, and the other fields of the same view still read.
fn lenient<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let value: serde_json::Value = Deserialize::deserialize(deserializer)?;
    Ok(T::deserialize(value).ok())
}

/// What a window is built from besides the item: the league it prices in, the client its
/// requests go through, and the settings its filters read.
struct BuildRequest<'a> {
    mode: Mode,
    league: &'a str,
    client: crate::trade::Shared,
    config: &'a serde_json::Value,
}

/// The price-check widget's state.
///
/// Built from the item text the game's copy key produced (`MAIN->CLIENT::item-text` in the
/// reference), so a scene or a test is just [`PriceCheck::from_text`].
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one reactive field of an upstream component: `CheckedItem.vue`'s `doSearch`, `PriceCheckWindow.vue`'s `open`/exchange popover, `FiltersBlock.vue`'s `statsVisibility.disabled`/`showHidden`/`showFilterSources` and `OnlineFilter.vue`'s popover"
)]
#[derive(Debug)]
pub struct PriceCheck {
    /// The clipboard text the window was opened with: the raw block the error view shows.
    pub text: String,
    /// `parseClipboard(text)`.
    pub item: Result<Item, ParseError>,
    /// The parsed Inscribed Ultimatum, when the item is one: the chips, the sacrifice note and
    /// the poe.ninja value estimate all read it (upstream has no Ultimatum support).
    pub ultimatum: Option<Ultimatum>,
    /// `createPresets(item, …)`, one preset per way of searching the item. `None` when the
    /// item did not parse (the reference never reaches `CheckedItem` then).
    pub presets: Option<Result<Presets, FilterError>>,
    /// The options `createPresets` was built with: [`PriceCheck::build`] derives them from the
    /// config once, and [`PriceCheck::identify`] reuses them for the unique it picks.
    options: CreatePresetsOptions,
    /// `doSearch` (`CheckedItem.vue`): the results replace the Search button once set.
    pub do_search: bool,
    /// `leagues.selectedId`: the title bar shows it.
    pub league: String,
    /// poe.ninja prices for the league (`usePoeninja`): the exchange rate, the trend
    /// rows, the market ratio and the stack values all read them.
    pub prices: prices::PriceList,
    /// The widget is shown. Closing it hides the window, as `wm.hide` does upstream.
    pub open: bool,
    /// `FiltersBlock.vue`'s `statsVisibility.disabled`: Collapse hides the stat rows (the chip
    /// that says "N of M, stats" and the Collapse button both flip it).
    pub stats_collapsed: bool,
    /// `FiltersBlock.vue`'s `showHidden`: show the rows whose `hidden` reason usually keeps
    /// them out of the way.
    pub show_hidden: bool,
    /// `FiltersBlock.vue`'s `showFilterSources`: show each modifier's source (`SourceInfo.vue`).
    pub show_sources: bool,
    /// The filter block's text fields, keyed by [`InputField::key`]. Built from the active
    /// preset by [`PriceCheck::sync_inputs`]; the field's text is the source of truth while a
    /// person types, and each change is parsed back into the filters.
    pub inputs: HashMap<String, TextEdit>,
    /// The listings under the filters block (`TradeListing.vue`/`TradeBulk.vue`).
    pub trade: trade::Trade,
    /// `OnlineFilter.vue`'s popover is open.
    pub online_open: bool,
    /// `PriceCheckWindow.vue`'s exchange-rate popover (`UiPopover` on the `⇄ 891` button).
    pub exchange_open: bool,
    /// The selected row of the results table (`TradeListing.vue`'s `selectedIndex`): Up and
    /// Down move it, a press on a row sets it, and Enter copies that listing's whisper.
    pub selected: usize,
    /// `open_actions` was called (Ctrl K): the item-check action list will use it.
    pub actions_open: bool,
    /// The transient footer status (`Copied`), cleared after a moment by [`PriceCheck::tick`].
    copied_until: Option<f64>,
    /// The clock the last [`PriceCheck::tick`] saw, in seconds.
    clock: f64,
    /// When the trade error's `Retry after N seconds` countdown ends.
    retry_deadline: Option<f64>,
    /// The second the footer showed last, so the countdown redraws once a second.
    retry_shown: Option<u32>,
    /// `FilterModifier.vue`'s `.mods`: the row whose sources are shown while the pointer is
    /// on it (only with the Mods toggle on).
    pub source_hover: Option<StatPath>,
    /// The field that held the caret at the last poll. Rune has no focus-lost callback on a
    /// text field, so `poll` compares `TextEdit::focused` from frame to frame and runs the
    /// reference's blur rule for the field that lost it.
    focused_field: Option<String>,
}

impl PriceCheck {
    /// Parse `text` and build the presets the window opens with, searching over HTTPS when
    /// the reference would search by itself.
    pub fn from_text(text: &str) -> Self {
        Self::with_mode(text, Mode::for_run())
    }

    /// [`PriceCheck::from_text`] with the transport chosen: recorded answers for a scene,
    /// test or headless render.
    pub fn with_mode(text: &str, mode: Mode) -> Self {
        Self::with_mode_league(text, mode, DEFAULT_LEAGUE)
    }

    /// [`PriceCheck::with_mode`] in the league the app selected from the trade site's list.
    pub fn with_mode_league(text: &str, mode: Mode, league: &str) -> Self {
        Self::with_client(text, mode, league, Self::new_client(mode), &serde_json::Value::Null)
    }

    pub(crate) fn new_client(mode: Mode) -> crate::trade::Shared {
        crate::trade::shared(mode, TRADE_HOST, API_LATENCY_SECONDS)
    }

    pub(crate) fn with_client(
        text: &str,
        mode: Mode,
        league: &str,
        client: crate::trade::Shared,
        config: &serde_json::Value,
    ) -> Self {
        // Item art follows the window's switch: a live window fetches from the CDN, a
        // replay reads the screenshot harness's recordings.
        crate::ui::art::set_mode(mode);
        let data = data();
        let item = parse_clipboard(data, text).map_err(|fail| ParseError::Rejected { key: fail.0.into() });
        Self::build(text.to_owned(), item, BuildRequest { mode, league, client, config })
    }

    /// `MAIN->CLIENT::item-text` with the item already parsed: what the item search sends when
    /// one of its picked entries is pressed (`WidgetItemSearch.vue`'s `selectedItemClick`, which
    /// builds a `createVirtualItem` and `Host.selfDispatch`es it). `parseClipboard` is skipped;
    /// the text is the virtual item's own `rawText`.
    pub(crate) fn with_item(
        item: Item,
        mode: Mode,
        league: &str,
        client: crate::trade::Shared,
        config: &serde_json::Value,
    ) -> Self {
        crate::ui::art::set_mode(mode);
        let text = item.raw_text.clone();
        Self::build(text, Ok(item), BuildRequest { mode, league, client, config })
    }

    /// A window with no item: the live app's idle state before a hotkey brings one. Nothing is
    /// parsed, so the game data is not loaded either.
    pub fn empty(mode: Mode, league: &str) -> Self {
        crate::ui::art::set_mode(mode);
        Self::build(
            String::new(),
            Err(ParseError::Rejected { key: "no item".into() }),
            BuildRequest { mode, league, client: Self::new_client(mode), config: &serde_json::Value::Null },
        )
    }

    /// The window over a parsed item, whatever produced it.
    fn build(text: String, item: Result<Item, ParseError>, request: BuildRequest<'_>) -> Self {
        let BuildRequest { mode, league, client, config } = request;
        let widget = WidgetConfig::read(config);
        let mut options = preset_options_for(league);
        options.search_stat_range = widget.search_stat_range.unwrap_or(options.search_stat_range);
        options.filters.activate_stock_filter = widget.activate_stock_filter.unwrap_or(false);
        if let Some(collapse) = widget.collapse_listings {
            options.filters.collapse_listings = collapse;
        }
        options.filters.merchant_only = widget.merchant_only.unwrap_or(true);
        options.filters.currency = widget.default_currency;
        options.filters.use_en = ConfigView::deserialize(config).unwrap_or_default().use_intl_site.unwrap_or(false);
        let mut check = Self {
            text,
            item,
            ultimatum: None,
            presets: None,
            options,
            do_search: false,
            league: league.to_owned(),
            prices: prices::PriceList::new(mode),
            open: true,
            stats_collapsed: false,
            show_hidden: false,
            show_sources: false,
            inputs: HashMap::new(),
            trade: trade::Trade::new(mode, client),
            online_open: false,
            exchange_open: false,
            selected: 0,
            actions_open: false,
            copied_until: None,
            clock: 0.0,
            retry_deadline: None,
            retry_shown: None,
            source_hover: None,
            focused_field: None,
        };
        check.trade.latency = widget.api_latency_seconds.unwrap_or(API_LATENCY_SECONDS);
        check.derive_item();
        check.auto_identify();
        check
    }

    /// Everything the window derives from the item: `createPresets`, the Inscribed Ultimatum,
    /// `CheckedItem.vue`'s initial `doSearch`, the filter block's text fields, the poe.ninja
    /// request and the search the reference starts by itself.
    fn derive_item(&mut self) {
        self.presets = self.item.as_ref().ok().map(|item| create_presets(data(), item, &self.options));
        self.ultimatum = self.item.as_ref().ok().and_then(|item| wraex_poe1::ultimatum::parse(item, data()));
        // `CheckedItem.vue`'s `show` is false while the resolver is up, so its filters and the
        // search watch are not there either: the pick starts the search instead.
        self.do_search = if self.needs_identification() {
            false
        } else {
            match (&self.item, &self.presets) {
                (Ok(item), Some(Ok(presets))) => initial_do_search(item, presets),
                _ => false,
            }
        };
        self.sync_inputs();
        // `PriceCheckWindow.vue`'s `if (item.value.isOk()) queuePricesFetch()`: the trend
        // row, the title bar's rate and the market ratio all need the prices.
        if self.item.is_ok() {
            let league = self.league.clone();
            self.prices.queue(&league, false);
        }
        // `CheckedItem.vue`'s `watch(..., { immediate: true })` starts the search the
        // reference makes by itself (a unique, bulk currency, ...).
        if self.do_search {
            self.search();
        }
    }

    /// `UnidentifiedResolver.vue`'s `if (possible.length === 1) select(possible[0])`: a base
    /// type only one unique uses needs no picker.
    fn auto_identify(&mut self) {
        let candidates = self.identify_candidates();
        if let [only] = candidates.as_slice() {
            self.identify(&only.ref_name);
        }
    }

    /// The waker a landed live answer uses to run `AppSpec::poll`.
    pub fn set_waker(&self, waker: Waker) {
        self.trade.set_waker(Arc::clone(&waker));
        self.prices.set_waker(waker);
    }

    /// `AppSpec::poll`: applies a landed search answer and the blur rule; true when
    /// something changed.
    pub fn poll(&mut self) -> bool {
        let landed = self.trade.poll();
        let priced = self.prices.poll();
        let blurred = self.sync_input_focus();
        landed || priced || blurred
    }

    /// `AppSpec::poll`'s clock: advances the trade error's `Retry in 0:NN` countdown and
    /// expires the `Copied` footer status. True when either changed, so the card redraws.
    pub fn tick(&mut self, clock: f64) -> bool {
        self.clock = clock;
        let mut changed = false;
        if self.retry_deadline.is_none()
            && self.do_search
            && let Some(seconds) = self.trade.error.as_deref().and_then(rate_limit_seconds)
        {
            self.retry_deadline = Some(clock + seconds);
        }
        if let Some(deadline) = self.retry_deadline {
            let shown = f64_to_u32((deadline - clock).max(0.0).ceil());
            if self.retry_shown != Some(shown) {
                self.retry_shown = Some(shown);
                changed = true;
            }
        }
        if self.copied_until.is_some_and(|until| clock >= until) {
            self.copied_until = None;
            changed = true;
        }
        changed
    }

    /// The trade error's `Retry in 0:NN` label while its rate limit stands
    /// (`docs/design/screens/01-price-check-errors.html`).
    pub fn retry_label(&self) -> Option<String> {
        let deadline = self.retry_deadline?;
        let seconds = f64_to_u32((deadline - self.clock).max(0.0).ceil());
        Some(format!("Retry in 0:{seconds:02}"))
    }

    /// `Retry` and Ctrl R are allowed once the rate limit's countdown has run out. An error
    /// that carries no countdown is retryable at once.
    pub fn retry_allowed(&self) -> bool {
        self.do_search
            && self.trade.error.is_some()
            && self.retry_deadline.is_none_or(|deadline| self.clock >= deadline)
    }

    /// Ctrl R: search again when [`PriceCheck::retry_allowed`].
    pub fn retry(&mut self) -> bool {
        if !self.retry_allowed() {
            return false;
        }
        self.start_search();
        true
    }

    /// The footer's transient status: `Copied` for a moment after a copy.
    pub fn status(&self) -> Option<&str> {
        self.copied_until.is_some().then_some("Copied")
    }

    /// Note that the clipboard was written, so the footer says so until [`PriceCheck::tick`]
    /// clears it.
    const fn mark_copied(&mut self) {
        self.copied_until = Some(self.clock + COPIED_SECONDS);
    }

    /// Ctrl K's action list. It only records the request: the item-check action list will use
    /// the flag.
    pub const fn open_actions(&mut self) {
        self.actions_open = true;
    }

    /// A press on a result row (`TradeListing.vue`'s row click).
    pub const fn select_row(&mut self, index: usize) {
        self.selected = index;
    }

    /// Up and Down: move the selected result row, clamped to the table.
    pub fn move_selection(&mut self, delta: isize) -> bool {
        let count = self.row_count();
        if count == 0 {
            return false;
        }
        let last = count.saturating_sub(1);
        let next = self.selected.saturating_add_signed(delta).min(last);
        if next == self.selected {
            return false;
        }
        self.selected = next;
        true
    }

    /// How many rows the results table draws: the selected currency's offers (with the market
    /// ratio among them) for bulk, the grouped listings otherwise.
    pub fn row_count(&self) -> usize {
        match self.trade.api(self) {
            Api::Trade => trade::listing::grouped(&self.trade.rows, self.trade.collapse_merchant).len(),
            Api::Bulk => trade::bulk::table_rows(self).len(),
        }
    }

    /// The whisper for the selected row: what Enter and the footer's `Copy whisper` copy. The
    /// market-ratio row is poe.ninja's own price, not a seller's, so it has none.
    pub fn whisper(&self) -> Option<String> {
        let item = self.item()?;
        let name = item.base_type_or_name();
        let league = &self.item_filters()?.trade.league;
        match self.trade.api(self) {
            Api::Trade => {
                let rows = trade::listing::grouped(&self.trade.rows, self.trade.collapse_merchant);
                let listing = &rows.get(self.selected)?.result;
                let price =
                    format!("{} {}", wraex_core::js::number_to_string(listing.price_amount), listing.price_currency);
                let seller = if listing.ign.is_empty() { &listing.account_name } else { &listing.ign };
                Some(format!("@{seller} Hi, I would like to buy your {name} listed for {price} in {league}"))
            }
            Api::Bulk => {
                let row = *trade::bulk::table_rows(self).get(self.selected)?;
                let trade::market_ratio::Row::Offer(index) = row else { return None };
                let listing = trade::bulk::selected_listed(self).get(index)?;
                let seller = if listing.ign.is_empty() { &listing.account_name } else { &listing.ign };
                let pay = match self.trade.selected {
                    trade::BulkCurrency::Chaos => "Chaos Orb",
                    trade::BulkCurrency::Stable => "Divine Orb",
                };
                Some(format!(
                    "@{seller} Hi, I would like to buy your {} {name} for my {} {pay} in {league}",
                    wraex_core::js::number_to_string(listing.item_amount),
                    wraex_core::js::number_to_string(listing.exchange_amount),
                ))
            }
        }
    }

    /// Enter and the `Copy whisper` hint: put the selected listing's whisper on the clipboard.
    pub fn copy_whisper(&mut self, tx: &mut rune::Tx) -> bool {
        let Some(whisper) = self.whisper() else { return false };
        tx.copy(whisper);
        self.mark_copied();
        true
    }

    /// Ctrl C on the unknown-item card: its item text, back on the clipboard.
    pub fn copy_item_text(&mut self, tx: &mut rune::Tx) {
        tx.copy(self.text.trim_end().to_owned());
        self.mark_copied();
    }

    /// `Reload trade data` on the unknown-item card: ask poe.ninja for the league again.
    pub fn reload_prices(&mut self) {
        let league = self.league.clone();
        self.prices.queue(&league, true);
    }

    /// `Open in browser` (and Enter over a failed search): the search's trade-site page, back
    /// to the Search row as the reference's Browser button does.
    pub fn open_in_browser(&mut self, tx: &mut rune::Tx) {
        if let Some(url) = self.trade_link()
            && let Err(error) = tx.open_url(&url)
        {
            wraex_platform::log!("could not open {url}: {error}");
        }
        self.reset_search();
    }

    /// Keys the price-check card takes before the overlay's own: Escape closes, Enter copies
    /// the whisper (or opens the failed search), Up/Down move the selection, Ctrl C copies the
    /// unknown item's text, Ctrl R retries and Ctrl K asks for the actions.
    pub fn on_key(&mut self, event: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
        use rune::Key;
        match &event.key {
            Key::Escape => {
                self.close();
                true
            }
            Key::Enter => {
                if self.do_search && self.trade.error.is_some() {
                    self.open_in_browser(tx);
                    true
                } else if self.item.is_err() {
                    self.reload_prices();
                    true
                } else {
                    self.copy_whisper(tx)
                }
            }
            Key::Up => self.move_selection(-1) || self.row_count() > 0,
            Key::Down => self.move_selection(1) || self.row_count() > 0,
            Key::Command('c') if self.item.is_err() => {
                self.copy_item_text(tx);
                true
            }
            Key::Command('r') => self.retry(),
            Key::Command('k') => {
                self.open_actions();
                true
            }
            _ => false,
        }
    }

    /// `FilterBtnNumeric.vue`'s `@blur="inputMinBlur"`: Rune keeps `TextEdit::focused` for
    /// us but has no per-field blur handler, so a change of the focused field between polls
    /// is the blur.
    fn sync_input_focus(&mut self) -> bool {
        let focused = self.inputs.iter().find(|(_, edit)| edit.focused).map(|(key, _)| key.clone());
        let previous = std::mem::replace(&mut self.focused_field, focused.clone());
        match previous {
            Some(previous) if focused.as_deref() != Some(previous.as_str()) => self.blur_input(&previous),
            _ => false,
        }
    }

    /// An empty or non-numeric chip min field shows `0` and turns its filter off.
    fn blur_input(&mut self, key: &str) -> bool {
        let Some(which) =
            NumericFilter::ALL.into_iter().find(|which| InputField::Numeric(*which, NumericPart::Min).key() == key)
        else {
            return false;
        };
        if self.input(key).is_none_or(|edit| parse_number(&edit.text).is_some()) {
            return false;
        }
        if let Some(edit) = self.inputs.get_mut(key) {
            edit.replace_text("0");
        }
        if let Some(filter) = self.numeric_mut(which) {
            filter.value = 0.0;
            filter.disabled = true;
        }
        self.filters_changed();
        true
    }

    /// The current search's trade-site URL (`makeTradeLink`).
    pub fn trade_link(&self) -> Option<String> {
        trade::links::link(self)
    }

    /// `CheckedItem.vue`'s `@reset`: hide the results, back to the Search row.
    pub const fn reset_search(&mut self) {
        self.do_search = false;
    }

    /// `CheckedItem.vue`'s deep watch on `[item, doSearch, itemStats, itemFilters]`: once the
    /// results are up, any change to the stats or the filters hides them again ("force user to
    /// press Search button on change"). A trade-option change is the exception: the next watch
    /// (see [`PriceCheck::after_trade_change`]) starts the search itself.
    const fn filters_changed(&mut self) {
        self.do_search = false;
    }

    /// `OnlineFilter.vue`'s popover.
    pub const fn toggle_online_filter(&mut self) {
        self.online_open = !self.online_open;
    }

    /// `PriceCheckWindow.vue`'s `stableOrbCost`: `Math.round(xchgRate)`, or none before
    /// the prices arrived.
    pub fn stable_orb_cost(&self) -> Option<f64> {
        self.prices.xchg_rate().map(|rate| (rate + 0.5).floor())
    }

    /// The `⇄ 891` button's popover.
    pub const fn toggle_exchange(&mut self) {
        self.exchange_open = !self.exchange_open;
    }

    /// `getDetailsId(item)`: what the item is on poe.ninja.
    pub fn details_id(&self) -> Option<DetailsId> {
        wraex_poe1::trends::get_details_id(self.item()?)
    }

    /// `findPriceByQuery(getDetailsId(item))`: the item's entry in the price blob.
    pub fn price_info(&self) -> Option<NinjaPrice> {
        self.prices.find_price(&self.details_id()?.query())
    }

    /// The Inscribed Ultimatum's sacrifice and reward in chaos, once poe.ninja prices loaded.
    pub fn ultimatum_value(&self) -> Option<UltimatumValue> {
        let ultimatum = self.ultimatum.as_ref()?;
        let prices = self.prices.prices();
        if prices.is_empty() {
            return None;
        }
        Some(wraex_poe1::ultimatum::value(ultimatum, data(), prices))
    }

    /// `OnlineFilterCore.vue`'s offline toggle: it also opens the listed range up.
    pub fn set_offline(&mut self, offline: bool) {
        if let Some(filters) = self.item_filters_mut() {
            filters.trade.offline = offline;
            filters.trade.listed = offline.then(|| "2months".to_owned());
        }
        self.after_trade_change();
    }

    /// `OnlineFilterCore.vue`'s listed-time radio.
    pub fn set_listed(&mut self, listed: Option<&str>) {
        if let Some(filters) = self.item_filters_mut() {
            filters.trade.listed = listed.map(str::to_owned);
        }
        self.after_trade_change();
    }

    /// `OnlineFilterCore.vue`'s merchant-only toggle.
    pub fn toggle_merchant_only(&mut self) {
        if let Some(filters) = self.item_filters_mut() {
            filters.trade.merchant_only = !filters.trade.merchant_only;
        }
        self.after_trade_change();
    }

    /// `OnlineFilterCore.vue`'s in-league toggle (bulk).
    pub fn toggle_online_in_league(&mut self) {
        if let Some(filters) = self.item_filters_mut() {
            filters.trade.online_in_league = !filters.trade.online_in_league;
        }
        self.after_trade_change();
    }

    /// `OnlineFilterCore.vue`'s currency radio.
    pub fn set_currency(&mut self, currency: Option<&str>) {
        if let Some(filters) = self.item_filters_mut() {
            filters.trade.currency = currency.map(str::to_owned);
        }
        self.after_trade_change();
    }

    /// `TradeBulk.vue`'s currency buttons.
    pub fn select_currency(&mut self, which: trade::BulkCurrency) {
        self.trade.select_currency(which);
    }

    /// A trade filter changed: `CheckedItem.vue`'s second watch
    /// (`watch([item, JSON.stringify(itemFilters.trade)])`) sets `doSearch = true` again, which
    /// the search watch turns into a new search. The deep watch has just hidden the old results
    /// ([`PriceCheck::filters_changed`]); this puts them back with the new options.
    fn after_trade_change(&mut self) {
        self.do_search = true;
        self.search();
    }

    /// `CheckedItem.vue`'s `execSearch`: build the request and hand it to the trade state.
    fn search(&mut self) {
        self.selected = 0;
        self.retry_deadline = None;
        self.retry_shown = None;
        let Some(item) = self.item() else { return };
        let Some(filters) = self.item_filters().cloned() else { return };
        let stats = self.item_stats().to_vec();
        let league = filters.trade.league.clone();
        let query = match api_to_satisfy_search(item, &stats) {
            Api::Trade => {
                self.trade.lazy_request = None;
                let request = create_trade_request(data(), &filters, &stats).map_err(|error| error.to_string());
                trade::Query::Trade { league, request, collapse_merchant: filters.trade.collapse_merchant }
            }
            Api::Bulk => {
                // `TradeBulk.vue`'s optimistic search: at league start many players set the
                // wrong price, so chaos and divine are asked for separately.
                let have = match item.info().ref_name.as_str() {
                    "Chaos Orb" => vec!["divine".to_owned()],
                    "Divine Orb" => vec!["chaos".to_owned()],
                    _ => vec!["divine".to_owned(), "chaos".to_owned()],
                };
                let request = create_bulk_request(&filters, item, have);
                self.trade.lazy_request = Some(trade::LazyBulk { league: league.clone(), filters, item: item.clone() });
                trade::Query::Bulk { league, request }
            }
        };
        self.trade.begin(query);
    }

    /// `PriceCheckWindow.vue`'s `title`: `leagues.selectedId.value || 'Awakened PoE Trade'`.
    pub fn title(&self) -> &str {
        if self.league.is_empty() { APP_NAME } else { &self.league }
    }

    /// The active preset (`CheckedItem.vue`'s `presets.presets.find(p => p.id === active)`).
    pub fn active_preset(&self) -> Option<&FilterPreset> {
        let presets = self.presets.as_ref()?.as_ref().ok()?;
        presets.presets.iter().find(|preset| preset.id == presets.active)
    }

    /// `itemFilters`: the filters of the active preset.
    pub fn item_filters(&self) -> Option<&ItemFilters> {
        Some(&self.active_preset()?.filters)
    }

    /// `itemStats`: the active preset's `stats`.
    pub fn item_stats(&self) -> &[FilterOrGroup] {
        self.active_preset().map_or(&[], |preset| preset.stats.as_slice())
    }

    /// The parsed item, when the text was one.
    pub fn item(&self) -> Option<&Item> {
        self.item.as_ref().ok()
    }

    /// `CheckedItem.vue`'s `show`, inverted: an unidentified unique whose base type does not
    /// say which unique it is yet. The window draws the resolver's picker in place of the
    /// filters (`UnidentifiedResolver.vue`).
    pub fn needs_identification(&self) -> bool {
        self.item().is_some_and(|item| {
            item.rarity == Some(Rarity::Unique) && item.is_unidentified && item.info().unique.is_none()
        })
    }

    /// `UnidentifiedResolver.vue`'s `identifiedVariants`: the uniques the item's base type can
    /// be, in the game data's order. Empty when there is nothing to pick.
    pub fn identify_candidates(&self) -> Vec<BaseType> {
        let Some(item) = self.item().filter(|_| self.needs_identification()) else { return Vec::new() };
        data().unique_variants(&item.info().ref_name)
    }

    /// `PriceCheckWindow.vue`'s `handleIdentification`: the unidentified item becomes
    /// `ref_name`'s unique (`makeIdentifiedUnique`) and everything the item decides is built
    /// again, so the normal check runs on it. False when `ref_name` is not a candidate.
    pub fn identify(&mut self, ref_name: &str) -> bool {
        let Some(unique) = self.identify_candidates().into_iter().find(|unique| unique.ref_name == ref_name) else {
            return false;
        };
        let Ok(unidentified) = &self.item else { return false };
        self.item = Ok(make_identified_unique(unique, unidentified, data()));
        self.derive_item();
        true
    }

    /// [`PriceCheck::identify`] by the candidate's position in [`PriceCheck::identify_candidates`],
    /// which is what a press on the picker's grid knows.
    pub fn identify_index(&mut self, index: usize) -> bool {
        let Some(unique) = self.identify_candidates().get(index).map(|unique| unique.ref_name.clone()) else {
            return false;
        };
        self.identify(&unique)
    }

    /// `FilterName.vue`'s `toggleAccuracy`.
    pub fn toggle_accuracy(&mut self) {
        if let Some(filters) = self.item_filters_mut()
            && let Some(relaxed) = &mut filters.search_relaxed
        {
            relaxed.disabled = Some(!relaxed.disabled.unwrap_or(false));
        }
        self.filters_changed();
    }

    /// `FilterName.vue`'s `toggleCorrupted`.
    pub fn toggle_corrupted(&mut self) {
        if let Some(corrupted) = self.item_filters_mut().and_then(|filters| filters.corrupted.as_mut()) {
            corrupted.value = !corrupted.value;
        }
        self.filters_changed();
    }

    /// The Search button (and Enter in a field): `doSearch = true`, which fetches the
    /// listings instead, and the search itself.
    pub fn start_search(&mut self) {
        self.do_search = true;
        self.search();
    }

    /// The close button (`closePriceCheck`): upstream hides the widget.
    pub const fn close(&mut self) {
        self.open = false;
    }

    /// `FiltersBlock.vue`'s `selectPreset`: switch the active preset, which replaces the rows
    /// (and so their text fields).
    pub fn select_preset(&mut self, id: &str) {
        let Some(Ok(presets)) = self.presets.as_mut() else { return };
        if !presets.presets.iter().any(|preset| preset.id == id) {
            return;
        }
        id.clone_into(&mut presets.active);
        self.sync_inputs();
        // `CheckedItem.vue`'s watch on the active preset: the results belong to the old
        // one, so the Search button comes back.
        self.do_search = false;
    }

    /// `statsVisibility.disabled = !statsVisibility.disabled` (Collapse, and the chip with
    /// "N of M, stats").
    pub const fn toggle_stats_collapsed(&mut self) {
        self.stats_collapsed = !self.stats_collapsed;
    }

    /// `showHidden = !showHidden`.
    pub fn toggle_show_hidden(&mut self) {
        self.show_hidden = !self.show_hidden;
        self.sync_inputs();
    }

    /// `showFilterSources = !showFilterSources`.
    pub const fn toggle_show_sources(&mut self) {
        self.show_sources = !self.show_sources;
    }

    /// `FilterModifier.vue`'s `toggleFilter`: the checkbox.
    pub fn toggle_stat(&mut self, path: StatPath) {
        if let Some(filter) = self.stat_mut(path) {
            filter.disabled = !filter.disabled;
        }
        self.filters_changed();
    }

    /// `FilterModifier.vue`'s `smartToggle`: pressing a row's label.
    ///
    /// A group's label collapses an open, enabled group first; otherwise it toggles, and
    /// enabling a collapsed group opens it.
    pub fn smart_toggle_stat(&mut self, path: StatPath) {
        match path {
            StatPath::Meta(group) => {
                let Some(FilterOrGroup::Group(filter_group)) =
                    self.item_stats_mut().and_then(|stats| stats.get_mut(group))
                else {
                    return;
                };
                if !filter_group.meta.disabled && filter_group.expanded {
                    filter_group.expanded = false;
                } else {
                    filter_group.meta.disabled = !filter_group.meta.disabled;
                    if !filter_group.meta.disabled {
                        filter_group.expanded = true;
                    }
                }
            }
            _ => self.toggle_stat(path),
        }
        // The stats are part of the watched array, `expanded` included.
        self.filters_changed();
    }

    /// `FilterModifier.vue`'s `toggleExpanded`.
    pub fn toggle_group_expanded(&mut self, group: usize) {
        if let Some(FilterOrGroup::Group(filter_group)) = self.item_stats_mut().and_then(|stats| stats.get_mut(group)) {
            filter_group.expanded = !filter_group.expanded;
        }
        self.filters_changed();
    }

    /// `FilterModifierOptions.vue`'s `handleOptionClick`: choosing another option enables the
    /// filter, choosing the checked one toggles it.
    #[expect(
        clippy::float_cmp,
        reason = "`===` on the option's value, as `handleOptionClick` does: the values are the preset's own numbers"
    )]
    pub fn click_stat_option(&mut self, path: StatPath, value: f64) {
        let Some(filter) = self.stat_mut(path) else { return };
        if filter.option.as_ref().is_some_and(|option| option.value == value) {
            filter.disabled = !filter.disabled;
        } else {
            filter.option = Some(wraex_poe1::filters::ValueFilter { value });
            filter.disabled = false;
        }
        self.filters_changed();
    }

    /// A modifier's min or max field changed: write the parsed number back into the filter and
    /// enable it, as focusing the input does upstream (`inputFocus` sets `disabled = false`).
    pub fn apply_input(&mut self, field: InputField, text: &str) {
        let value = parse_number(text);
        match field {
            InputField::Numeric(which, NumericPart::Min) => {
                if let Some(filter) = self.numeric_mut(which) {
                    filter.value = value.unwrap_or(0.0);
                    filter.disabled = false;
                }
            }
            InputField::Numeric(which, NumericPart::Max) => {
                if let Some(filter) = self.numeric_mut(which) {
                    filter.max = value;
                    filter.disabled = false;
                }
            }
            InputField::Stat(path, NumericPart::Min) => {
                if let Some(roll) = self.stat_mut(path).and_then(|filter| filter.roll.as_mut()) {
                    roll.min = value;
                }
                if let Some(filter) = self.stat_mut(path) {
                    filter.disabled = false;
                }
            }
            InputField::Stat(path, NumericPart::Max) => {
                if let Some(roll) = self.stat_mut(path).and_then(|filter| filter.roll.as_mut()) {
                    roll.max = value;
                }
                if let Some(filter) = self.stat_mut(path) {
                    filter.disabled = false;
                }
            }
        }
        self.filters_changed();
    }

    /// The numeric field's chip (a `FilterBtnNumeric.vue`).
    pub fn numeric(&self, which: NumericFilter) -> Option<&FilterNumeric> {
        numeric(self.item_filters()?, which)
    }

    /// `FilterBtnNumeric.vue`'s `filter.disabled = !filter.disabled`.
    pub fn toggle_numeric(&mut self, which: NumericFilter) {
        if let Some(filter) = self.numeric_mut(which) {
            filter.disabled = !filter.disabled;
        }
        self.filters_changed();
    }

    /// `FilterBtnLogical.vue`'s `toggle`.
    pub fn toggle_logical(&mut self, which: LogicalToggle) {
        let Some(filters) = self.item_filters_mut() else { return };
        match which {
            LogicalToggle::SearchSub => {
                let relaxed = filters.search_relaxed.as_ref().is_some_and(|filter| filter.disabled != Some(true));
                let search = if relaxed { filters.search_relaxed.as_mut() } else { Some(&mut filters.search_exact) };
                if let Some(sub) = search.and_then(|search| search.sub.as_mut()) {
                    sub.disabled = Some(!sub.disabled.unwrap_or(false));
                }
            }
            LogicalToggle::NotCatalysed => flip(filters.not_catalysed.as_mut().map(|filter| &mut filter.disabled)),
            LogicalToggle::Foil => flip(filters.foil.as_mut().map(|filter| &mut filter.disabled)),
            LogicalToggle::Unidentified => {
                flip(filters.unidentified.as_mut().map(|filter| &mut filter.disabled));
            }
            LogicalToggle::Veiled => flip(filters.veiled.as_mut().map(|filter| &mut filter.disabled)),
            LogicalToggle::Mirrored => flip(filters.mirrored.as_mut().map(|filter| &mut filter.disabled)),
            LogicalToggle::Split => flip(filters.split.as_mut().map(|filter| &mut filter.disabled)),
            LogicalToggle::RarityMagic => flip(filters.rarity.as_mut().map(|filter| &mut filter.disabled)),
            LogicalToggle::Influence(index) => {
                if let Some(influence) = filters.influences.as_mut().and_then(|list| list.get_mut(index)) {
                    influence.disabled = !influence.disabled;
                }
            }
            LogicalToggle::Ultimatum(which) => {
                if let Some(filter) = filters.ultimatum.as_mut().and_then(|ultimatum| which.get_mut(ultimatum)) {
                    filter.disabled = !filter.disabled;
                }
            }
        }
        self.filters_changed();
    }

    /// The active preset's stat at `path`.
    pub fn stat(&self, path: StatPath) -> Option<&StatFilter> {
        let stats = self.item_stats();
        match path {
            StatPath::Top(index) => match stats.get(index)? {
                FilterOrGroup::Stat(filter) => Some(filter),
                FilterOrGroup::Group(_) => None,
            },
            StatPath::Meta(group) => match stats.get(group)? {
                FilterOrGroup::Group(filter_group) => Some(&filter_group.meta),
                FilterOrGroup::Stat(_) => None,
            },
            StatPath::Child(group, index) => match stats.get(group)? {
                FilterOrGroup::Group(filter_group) => filter_group.stats.get(index),
                FilterOrGroup::Stat(_) => None,
            },
        }
    }

    /// The text field keyed `key`, when the active preset built one.
    pub fn input(&self, key: &str) -> Option<&TextEdit> {
        self.inputs.get(key)
    }

    /// The text field keyed `key`, to hand Rune's `.on_edit(..)`.
    pub fn input_mut(&mut self, key: &str) -> &mut TextEdit {
        self.inputs.entry(key.to_owned()).or_default()
    }

    /// Create a text field for every number the active preset shows, seeded from the filters,
    /// and drop the ones another preset or a smaller filter list left behind. Called when the
    /// window opens and when the preset changes; typing then keeps the field's own text.
    pub fn sync_inputs(&mut self) {
        let mut wanted: Vec<(String, String)> = Vec::new();
        if let Some(filters) = self.item_filters() {
            for which in NumericFilter::ALL {
                if let Some(filter) = numeric(filters, which) {
                    wanted.push((InputField::Numeric(which, NumericPart::Min).key(), number(filter.value)));
                    if filter.max.is_some() {
                        wanted.push((
                            InputField::Numeric(which, NumericPart::Max).key(),
                            filter.max.map(number).unwrap_or_default(),
                        ));
                    }
                }
            }
        }
        for (path, filter) in stats_with_paths(self.item_stats()) {
            if let Some(roll) = &filter.roll {
                wanted.push((InputField::Stat(path, NumericPart::Min).key(), roll.min.map(number).unwrap_or_default()));
                wanted.push((InputField::Stat(path, NumericPart::Max).key(), roll.max.map(number).unwrap_or_default()));
            }
        }
        self.inputs.retain(|key, _| wanted.iter().any(|(wanted, _)| wanted == key));
        for (key, text) in wanted {
            self.inputs.entry(key).or_insert_with(|| TextEdit::new(text));
        }
    }

    fn active_preset_mut(&mut self) -> Option<&mut FilterPreset> {
        let presets = self.presets.as_mut()?.as_mut().ok()?;
        let active = presets.active.clone();
        presets.presets.iter_mut().find(|preset| preset.id == active)
    }

    fn item_stats_mut(&mut self) -> Option<&mut Vec<FilterOrGroup>> {
        Some(&mut self.active_preset_mut()?.stats)
    }

    fn stat_mut(&mut self, path: StatPath) -> Option<&mut StatFilter> {
        let stats = self.item_stats_mut()?;
        match path {
            StatPath::Top(index) => match stats.get_mut(index)? {
                FilterOrGroup::Stat(filter) => Some(filter),
                FilterOrGroup::Group(_) => None,
            },
            StatPath::Meta(group) => match stats.get_mut(group)? {
                FilterOrGroup::Group(filter_group) => Some(&mut filter_group.meta),
                FilterOrGroup::Stat(_) => None,
            },
            StatPath::Child(group, index) => match stats.get_mut(group)? {
                FilterOrGroup::Group(filter_group) => filter_group.stats.get_mut(index),
                FilterOrGroup::Stat(_) => None,
            },
        }
    }

    fn numeric_mut(&mut self, which: NumericFilter) -> Option<&mut FilterNumeric> {
        let filters = self.item_filters_mut()?;
        match which {
            NumericFilter::LinkedSockets => filters.linked_sockets.as_mut(),
            NumericFilter::WhiteSockets => filters.white_sockets.as_mut(),
            NumericFilter::Quality => filters.quality.as_mut(),
            NumericFilter::GemLevel => filters.gem_level.as_mut(),
            NumericFilter::MapTier => filters.map_tier.as_mut(),
            NumericFilter::ItemLevel => filters.item_level.as_mut(),
            NumericFilter::StackSize => filters.stack_size.as_mut(),
            NumericFilter::AreaLevel => filters.area_level.as_mut(),
            NumericFilter::SentinelCharge => filters.sentinel_charge.as_mut(),
        }
    }

    fn item_filters_mut(&mut self) -> Option<&mut ItemFilters> {
        Some(&mut self.active_preset_mut()?.filters)
    }
}

/// A row's position in the active preset's `stats` (`FilterOrGroup`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatPath {
    /// A plain `StatFilter`.
    Top(usize),
    /// A `FilterGroup`'s own row (`group.meta`).
    Meta(usize),
    /// One of a `FilterGroup`'s rows (`group.stats[i]`).
    Child(usize, usize),
}

impl StatPath {
    /// The key the view names the row's elements with: `0`, `1m` (the second group's own row)
    /// or `1-0` (its first child).
    pub fn key(self) -> String {
        match self {
            Self::Top(index) => index.to_string(),
            Self::Meta(group) => format!("{group}m"),
            Self::Child(group, index) => format!("{group}-{index}"),
        }
    }
}

/// Which `FilterNumeric` of `ItemFilters` a chip edits; `FiltersBlock.vue`'s
/// `filter-btn-numeric` list, in template order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumericFilter {
    LinkedSockets,
    MapTier,
    AreaLevel,
    SentinelCharge,
    ItemLevel,
    StackSize,
    WhiteSockets,
    GemLevel,
    Quality,
}

impl NumericFilter {
    /// The template's order.
    pub const ALL: [Self; 9] = [
        Self::LinkedSockets,
        Self::MapTier,
        Self::AreaLevel,
        Self::SentinelCharge,
        Self::ItemLevel,
        Self::StackSize,
        Self::WhiteSockets,
        Self::GemLevel,
        Self::Quality,
    ];

    /// The key its chip and fields are named with (upstream's `item.*` label key).
    pub const fn key(self) -> &'static str {
        match self {
            Self::LinkedSockets => "linked_sockets",
            Self::MapTier => "map_tier",
            Self::AreaLevel => "area_level",
            Self::SentinelCharge => "sentinel_charge",
            Self::ItemLevel => "item_level",
            Self::StackSize => "stock",
            Self::WhiteSockets => "white_sockets",
            Self::GemLevel => "gem_level",
            Self::Quality => "quality",
        }
    }
}

/// `FiltersBlock.vue`'s `filter-btn-logical` list (minus the stats chip's own collapse state).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogicalToggle {
    /// The active search's `sub` (`searchSub`).
    SearchSub,
    NotCatalysed,
    /// `filters.influences[i]`.
    Influence(usize),
    /// `filters.rarity`, shown as "Magic" when its value is `magic`.
    RarityMagic,
    Unidentified,
    Veiled,
    Foil,
    Mirrored,
    Split,
    /// `filters.ultimatum`: an Inscribed Ultimatum's challenge, reward, input or output.
    Ultimatum(UltimatumFilterKind),
}

/// The four `filters.ultimatum` chips. Upstream has no Inscribed Ultimatum support, so the
/// order, keys and labels are the port's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UltimatumFilterKind {
    Challenge,
    Reward,
    Input,
    Output,
}

impl UltimatumFilterKind {
    /// The order the block draws them in.
    pub const ALL: [Self; 4] = [Self::Challenge, Self::Reward, Self::Input, Self::Output];

    /// The key its chip is named with (`ultimatum_challenge` in the trade request).
    pub const fn key(self) -> &'static str {
        match self {
            Self::Challenge => "challenge",
            Self::Reward => "reward",
            Self::Input => "input",
            Self::Output => "output",
        }
    }

    /// The i18n key of the chip's label; the output is a reward too.
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Challenge => "ultimatum.challenge",
            Self::Reward | Self::Output => "ultimatum.reward",
            Self::Input => "ultimatum.sacrifice",
        }
    }

    /// This kind's filter, when the preset has it.
    pub const fn get(self, filters: &UltimatumFilters) -> Option<&UltimatumFilter> {
        match self {
            Self::Challenge => filters.challenge.as_ref(),
            Self::Reward => filters.reward.as_ref(),
            Self::Input => filters.input.as_ref(),
            Self::Output => filters.output.as_ref(),
        }
    }

    const fn get_mut(self, filters: &mut UltimatumFilters) -> Option<&mut UltimatumFilter> {
        match self {
            Self::Challenge => filters.challenge.as_mut(),
            Self::Reward => filters.reward.as_mut(),
            Self::Input => filters.input.as_mut(),
            Self::Output => filters.output.as_mut(),
        }
    }
}

/// Which half of a min/max pair an input edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumericPart {
    Min,
    Max,
}

impl NumericPart {
    const fn key(self) -> &'static str {
        match self {
            Self::Min => "min",
            Self::Max => "max",
        }
    }
}

/// A text field in the filter block. Its key both names the element (`stat-0-min`,
/// `btn-item_level-min`) and finds the [`TextEdit`] in [`PriceCheck::inputs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputField {
    /// A chip's number (`FilterBtnNumeric.vue`).
    Numeric(NumericFilter, NumericPart),
    /// A modifier row's roll (`FilterModifier.vue`'s `.rollInput`).
    Stat(StatPath, NumericPart),
}

impl InputField {
    /// The element key and the [`PriceCheck::inputs`] key.
    pub fn key(self) -> String {
        match self {
            Self::Numeric(which, part) => format!("btn-{}-{}", which.key(), part.key()),
            Self::Stat(path, part) => format!("stat-{}-{}", path.key(), part.key()),
        }
    }
}

/// `numeric`: the field the chip edits, when the preset has it.
const fn numeric(filters: &ItemFilters, which: NumericFilter) -> Option<&FilterNumeric> {
    match which {
        NumericFilter::LinkedSockets => filters.linked_sockets.as_ref(),
        NumericFilter::MapTier => filters.map_tier.as_ref(),
        NumericFilter::AreaLevel => filters.area_level.as_ref(),
        NumericFilter::SentinelCharge => filters.sentinel_charge.as_ref(),
        NumericFilter::ItemLevel => filters.item_level.as_ref(),
        NumericFilter::StackSize => filters.stack_size.as_ref(),
        NumericFilter::WhiteSockets => filters.white_sockets.as_ref(),
        NumericFilter::GemLevel => filters.gem_level.as_ref(),
        NumericFilter::Quality => filters.quality.as_ref(),
    }
}

/// Every row with a min/max field, groups included, in the order the block draws them.
fn stats_with_paths(stats: &[FilterOrGroup]) -> Vec<(StatPath, &StatFilter)> {
    let mut out = Vec::new();
    for (index, stat) in stats.iter().enumerate() {
        match stat {
            FilterOrGroup::Stat(filter) => out.push((StatPath::Top(index), filter)),
            FilterOrGroup::Group(group) => {
                out.push((StatPath::Meta(index), &group.meta));
                for (child, filter) in group.stats.iter().enumerate() {
                    out.push((StatPath::Child(index, child), filter));
                }
            }
        }
    }
    out
}

/// `!disabled` on an optional field.
const fn flip(disabled: Option<&mut bool>) {
    if let Some(disabled) = disabled {
        *disabled = !*disabled;
    }
}

/// The field text upstream seeds an input with: `String(number)` (so `84`, not `84.0`).
fn number(value: f64) -> String {
    wraex_core::js::number_to_string(value)
}

/// `v-model.number`'s parse: an empty or non-numeric field has no number.
fn parse_number(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    text.parse::<f64>().ok().filter(|value| value.is_finite())
}

/// The seconds a trade error asks the caller to wait (`Retry after 60 seconds`), for the
/// error footer's `Retry in 0:60` countdown.
fn rate_limit_seconds(error: &str) -> Option<f64> {
    let rest = error.split("Retry after ").nth(1)?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// `CheckedItem.vue`'s first `doSearch`, with the widget's defaults (`smartInitialSearch: true`,
/// `lockedInitialSearch: true`) and the reference's `focusOverlay: false` (`advancedCheck`).
///
/// Anything the trade site can't search by name alone, and anything whose active preset is the
/// bulk exchange, searches straight away; a rare that searches by category waits for the button.
fn initial_do_search(item: &Item, presets: &Presets) -> bool {
    let bulk = presets.active == "filters.preset_bulk";
    let special = matches!(
        item.category.as_ref(),
        Some(
            ItemCategory::HeistContract
                | ItemCategory::HeistBlueprint
                | ItemCategory::SanctumRelic
                | ItemCategory::Charm
                | ItemCategory::Idol
        )
    );
    // `!CATEGORY_TO_TRADE_ID.has(item.category) && refName !== 'Mercenary Warrant'`
    let no_trade_category =
        item.category.as_ref().and_then(category_to_trade_id).is_none() && !item.ref_name_is("Mercenary Warrant");
    item.rarity == Some(Rarity::Unique)
        || bulk
        || item.map_completion_reward.is_some()
        || special
        || item.ref_name_is("Viscera")
        || no_trade_category
        || item.is_unidentified
        || item.is_veiled == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An unidentified unique whose base type ten uniques use: the picker is up, nothing is
    /// searched and the filters behind it are not what the window shows.
    #[test]
    fn an_unidentified_unique_waits_for_a_pick() {
        let check = PriceCheck::with_mode(crate::UNIDENTIFIED_UNIQUE_TEXT, Mode::Replay);
        assert!(check.needs_identification());
        assert_eq!(check.identify_candidates().len(), 10);
        assert!(!check.do_search, "the resolver is up: `CheckedItem.vue`'s watch is not");
        assert!(check.trade.error.is_none() && check.trade.rows.is_empty(), "no search ran");
        // The presets exist behind the picker, as they do in `CheckedItem.vue`'s setup.
        assert!(check.presets.as_ref().is_some_and(Result::is_ok));
    }

    /// `handleIdentification`: the item is the picked unique with its base type kept, and the
    /// unique's own check runs (a unique searches by itself).
    #[test]
    fn a_pick_rebuilds_the_unique_check() {
        let mut check = PriceCheck::with_mode(crate::UNIDENTIFIED_UNIQUE_TEXT, Mode::Replay);
        assert!(check.identify("Emberwake"));
        assert!(!check.needs_identification());
        let item = check.item().expect("the identified item");
        assert_eq!(item.info().ref_name, "Emberwake");
        assert_eq!(item.unique_base.as_ref().map(|base| base.ref_name.as_str()), Some("Ruby Ring"));
        assert!(check.presets.as_ref().is_some_and(Result::is_ok), "presets are built again");
        assert!(check.item_filters().is_some());
        assert!(check.do_search, "a unique searches by itself");
        assert!(!check.identify("Not A Unique"), "only the base type's uniques are candidates");
    }

    /// `UnidentifiedResolver.vue`'s `possible.length === 1`: a base type only one unique uses
    /// is picked without showing the grid.
    #[test]
    fn a_single_candidate_identifies_itself() {
        let check = PriceCheck::with_mode(
            include_str!("../../../../poe1/testdata/unidentified/champion-kite-shield.txt"),
            Mode::Replay,
        );
        assert!(!check.needs_identification());
        let item = check.item().expect("the identified item");
        assert_eq!(item.info().ref_name, "Aegis Aurora");
        assert_eq!(item.unique_base.as_ref().map(|base| base.ref_name.as_str()), Some("Champion Kite Shield"));
        assert!(check.do_search);
    }
}
