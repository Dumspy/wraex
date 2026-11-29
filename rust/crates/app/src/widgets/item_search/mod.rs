//! `ref/apt/renderer/src/web/item-search/WidgetItemSearch.vue` and EE2's copy: the name
//! search that prices a base type nobody has to hover.
//!
//! Type a name and the widget lists the matches — APT's heist target's skill gems and
//! replica uniques, EE2's skill gems, uniques and base items — one button each. Picking a
//! match puts it in the strip at the top with its poe.ninja price; pressing a strip entry
//! dispatches `MAIN->CLIENT::item-text` with a `createVirtualItem` of it, which reopens the
//! price check on it without any clipboard text. The matching itself is
//! [`wraex_poe1::item_search`]/[`wraex_poe2::item_search`]; this module is the widget.
//!
//! The design's card (`docs/design/screens/11-item-search.html`) puts the search field and a
//! `Gems`/`Uniques`/`Bases` segmented control in its header, a `Starred` strip of pills under
//! them, the matches with their poe.ninja prices and a star per row, and `Star ↵` / `Reset
//! Ctrl ⌫` hints in the footer.
//!
//! What the port does not draw: the 4 s `UiTimeout` that makes the card invisible to the
//! overlay's clicks again (`wmFlags` is the shell's), the strip's enter animation, the row
//! hover's gradient (a flat fill stands in for it) and the magnifier glyph of the "too many"
//! message (the header's search glyph stands in).
//!
//! The picked item's dispatch is recorded as [`crate::widgets::Action::PriceCheckItem`] and
//! applied by [`crate::App::poll`], the shell's half of upstream's `Host.selfDispatch`.

use rune::tok::TextStyle;
use rune::{Color, El, Key, TextEdit, col, row, text, text_input};
use wraex_core::GameId;
use wraex_poe1::item_search as poe1_search;
use wraex_poe1::parser::item::Item as Poe1Item;
use wraex_poe1::prices::{CurrencyValue as Poe1Price, DbQuery as Poe1Query};
use wraex_poe2::item_search as poe2_search;
use wraex_poe2::parser::item::Item as Poe2Item;
use wraex_poe2::prices::{CurrencyValue as Poe2Price, DbQuery as Poe2Query};

use crate::poe1::price_check::{self as poe1_check, prices::PriceList};
use crate::theme::ds;
use crate::trade::Mode;
use crate::ui::ds::{Hint, card, footer, list_row, segmented};
use crate::ui::{art, icon};
use crate::widgets::{Action, Overlay, Project, Widget};

/// The card's width: the mock's `width: 500px`.
const WIDTH: f32 = 500.0;

/// The search field's 15 pt text (the mock's `font-size: 15px`).
const SEARCH: TextStyle = TextStyle::new(15.0, 400.0).lh(20.0);

/// `WidgetItemSearch.vue`'s `widget.type`.
pub const WM_TYPE: &str = "item-search";

/// `useSelectedItems`'s limit: a sixth pick replaces the strip.
pub const MAX_SELECTED: usize = 5;

/// `typeFilter`'s tabs. APT has the gem and replica ones, EE2 the gem, unique and base-item
/// ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Gem,
    Replica,
    Unique,
    BaseItem,
}

impl Tab {
    /// `typeFilter.value`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gem => "gem",
            Self::Replica => "replica",
            Self::Unique => "unique",
            Self::BaseItem => "base_item",
        }
    }

    /// The tab's label key: `t(':target_gem')` and friends, which `useI18nNs('item_search')`
    /// prefixes with `item_search.`.
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Gem => "item_search.target_gem",
            Self::Replica => "item_search.target_replica",
            Self::Unique => "item_search.target_unique",
            Self::BaseItem => "item_search.target_base_item",
        }
    }

    /// The design's short label for the header's segmented control (`Gems`, `Uniques`, `Bases`),
    /// where the reference's sentence-length names do not fit.
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Gem => "Gems",
            Self::Replica => "Replicas",
            Self::Unique => "Uniques",
            Self::BaseItem => "Bases",
        }
    }

    /// The tab a segmented control's id names.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tab| tab.as_str() == id)
    }

    /// Every tab, for [`Self::from_id`].
    const ALL: [Self; 4] = [Self::Gem, Self::Replica, Self::Unique, Self::BaseItem];

    /// The noun its results are counted by (`2 uniques`): singular, then plural.
    const fn noun(self) -> (&'static str, &'static str) {
        match self {
            Self::Gem => ("gem", "gems"),
            Self::Replica => ("replica", "replicas"),
            Self::Unique => ("unique", "uniques"),
            Self::BaseItem => ("base", "bases"),
        }
    }
}

/// The tabs a game's widget draws, in the template's order.
pub const fn tabs(game: GameId) -> &'static [Tab] {
    match game {
        GameId::Poe2 => &[Tab::Gem, Tab::Unique, Tab::BaseItem],
        GameId::Poe1 => &[Tab::Gem, Tab::Replica],
    }
}

/// `typeFilter`'s initial value: APT's `'gem'`, EE2's `'base_item'`.
pub const fn default_tab(game: GameId) -> Tab {
    match game {
        GameId::Poe2 => Tab::BaseItem,
        GameId::Poe1 => Tab::Gem,
    }
}

/// A base type a search matched. The two games' `BaseType` differ (EE2's `name` and
/// `refName` are optional), so a result carries whichever record it came from.
#[derive(Debug, Clone, PartialEq)]
pub enum Record {
    Poe1(wraex_poe1::data::BaseType),
    Poe2(wraex_poe2::data::BaseType),
}

impl Record {
    /// `info.name`; empty for the nameless uniques EE2 ships (upstream renders `undefined`).
    pub fn name(&self) -> &str {
        match self {
            Self::Poe1(info) => &info.name,
            Self::Poe2(info) => info.name.as_deref().unwrap_or_default(),
        }
    }

    /// `info.refName`: what a price query searches by.
    pub fn ref_name(&self) -> &str {
        match self {
            Self::Poe1(info) => &info.ref_name,
            Self::Poe2(info) => info.ref_name.as_deref().unwrap_or_default(),
        }
    }

    /// `info.icon`: the CDN URL.
    pub fn icon(&self) -> &str {
        match self {
            Self::Poe1(info) => &info.icon,
            Self::Poe2(info) => &info.icon,
        }
    }

    /// `info.namespace`, as a price query's `ns`.
    pub const fn namespace(&self) -> &'static str {
        match self {
            Self::Poe1(info) => info.namespace.as_str(),
            Self::Poe2(info) => info.namespace.as_str(),
        }
    }

    /// `info.unique.base`: a price query's variant.
    pub fn unique_base(&self) -> Option<&str> {
        match self {
            Self::Poe1(info) => info.unique.as_ref().map(|unique| unique.base.as_str()),
            Self::Poe2(info) => info.unique.as_ref().map(|unique| unique.base.as_str()),
        }
    }

    pub fn is_gem(&self) -> bool {
        self.namespace() == "GEM"
    }

    pub fn is_unique(&self) -> bool {
        self.namespace() == "UNIQUE"
    }

    /// `createVirtualItem`'s props for this record: the gem/unique/base-item constructor.
    fn virtual_item(&self) -> Picked {
        match self {
            Self::Poe1(info) if self.is_gem() => Picked::Poe1(Box::new(Poe1Item::virtual_gem(info.clone()))),
            Self::Poe1(info) => Picked::Poe1(Box::new(Poe1Item::virtual_unique(info.clone()))),
            Self::Poe2(info) if self.is_gem() => Picked::Poe2(Box::new(Poe2Item::virtual_gem(info.clone()))),
            Self::Poe2(info) if self.is_unique() => Picked::Poe2(Box::new(Poe2Item::virtual_unique(info.clone()))),
            Self::Poe2(info) => Picked::Poe2(Box::new(Poe2Item::virtual_normal(info.clone()))),
        }
    }
}

/// `findItems`'s answer: `false` is [`Results::TooMany`] (the "too many" message), an empty
/// list the "not found" one.
#[derive(Debug, Clone, PartialEq)]
pub enum Results {
    TooMany,
    Found(Vec<Record>),
}

impl Results {
    /// The matches, when the query found any.
    pub fn items(&self) -> &[Record] {
        match self {
            Self::TooMany => &[],
            Self::Found(items) => items,
        }
    }
}

/// A price in the game's own currency names: what a strip entry shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Price {
    pub min: f64,
    pub max: f64,
    /// `chaos`, `div`, or EE2's `exalted`.
    pub currency: &'static str,
}

/// One entry of the strip at the top: `useSelectedItems`'s `SelectedItem`.
#[derive(Debug, Clone, PartialEq)]
pub struct Selected {
    pub record: Record,
    /// `discr`: the alternate quality an OCR pick adds (`Anomalous`, ...), which the ported
    /// searches never produce.
    pub discr: Option<String>,
    /// `chaos`/`primaryValue`: the sort key, and what `autoCurrency` priced.
    pub value: Option<f64>,
    pub price: Option<Price>,
}

/// The item a strip press dispatches: the two games parse items into different types.
#[derive(Debug, Clone, PartialEq)]
pub enum Picked {
    Poe1(Box<Poe1Item>),
    Poe2(Box<Poe2Item>),
}

/// `usePoeninja` for this widget: the prices a picked base type shows.
enum Prices {
    Poe1(PriceList),
    Poe2(wraex_poe2::prices::Prices),
}

impl std::fmt::Debug for Prices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Poe1(prices) => f.debug_tuple("Poe1").field(prices).finish(),
            Self::Poe2(prices) => f.debug_tuple("Poe2").field(&prices.xchg_rate).finish(),
        }
    }
}

/// `WidgetItemSearch.vue`'s state.
pub struct State {
    pub game: GameId,
    /// `searchValue`, the search field's `v-model`.
    pub search: TextEdit,
    /// `searchValue` as the results read it. Rune writes a text field's model back from the
    /// element when the field loses focus, and that write can land empty, so the widget keeps
    /// the query of its own and re-seeds the field from it.
    pub query: String,
    /// `typeFilter`.
    pub tab: Tab,
    /// `results`: recomputed when the query or the tab changes, as the `computed` does.
    pub results: Results,
    /// `selected` (`useSelectedItems`, the design's *starred*): at most [`MAX_SELECTED`], most
    /// valuable first.
    pub selected: Vec<Selected>,
    /// The result row `↑`/`↓` moved to and `↵` stars: the design's keyboard highlight. The
    /// first match of a fresh result list.
    pub highlight: Option<usize>,
    /// `wm.active`: the search half of the card is shown. A scene's widget is active; the
    /// reference hides it while the overlay is shown over the game rather than focused.
    pub active: bool,
    /// A key reached the field since the last change: the edit is the user's, not a write-back.
    user_editing: bool,
    prices: Prices,
    market: Option<wraex_core::leagues::SelectedLeague>,
    mode: Mode,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("game", &self.game)
            .field("search", &self.search)
            .field("query", &self.query)
            .field("tab", &self.tab)
            .field("results", &self.results)
            .field("selected", &self.selected)
            .field("highlight", &self.highlight)
            .field("active", &self.active)
            .field("user_editing", &self.user_editing)
            .field("prices", &self.prices)
            .field("market", &self.market)
            .field("mode", &self.mode)
            .finish()
    }
}

impl State {
    /// The widget on `game`, reading the prices `mode` answers.
    pub fn new(game: GameId, mode: Mode) -> Self {
        let mut prices = match game {
            GameId::Poe2 => Prices::Poe2(crate::poe2::price_check::prices::load(mode)),
            GameId::Poe1 => Prices::Poe1(PriceList::new(mode)),
        };
        // The design prints a price per result row, so the poe.ninja blob is kept at hand from
        // the start: a replay reads its recording now, and a live widget's first poll asks for
        // the league's (`poll_market`).
        if let Prices::Poe1(list) = &mut prices
            && mode == Mode::Replay
        {
            list.queue(poe1_check::DEFAULT_LEAGUE, false);
        }
        Self {
            game,
            search: TextEdit::default(),
            query: String::new(),
            tab: default_tab(game),
            results: Results::Found(Vec::new()),
            selected: Vec::new(),
            highlight: None,
            active: true,
            user_editing: false,
            prices,
            market: None,
            mode,
        }
    }

    pub(crate) fn poll_market(&mut self, league: Option<wraex_core::leagues::SelectedLeague>) -> bool {
        let Prices::Poe1(prices) = &mut self.prices else { return false };
        if self.market != league {
            *prices = PriceList::new(self.mode);
            self.market = league;
            prices.queue_selected(self.market.as_ref(), false);
        }
        prices.poll()
    }

    /// `v-model="searchValue"`: the query, then the `computed` results.
    pub fn set_query(&mut self, query: &str) {
        query.clone_into(&mut self.query);
        self.search.replace_text(query);
        self.recompute();
    }

    /// `v-model="searchValue"`, after an edit: the field's text is the query.
    ///
    /// Only an edit to a *focused* field counts. Rune writes a blurred field's model back
    /// through `on_input_change`, and that write can land empty (the focus went to a button, not
    /// another field); the widget keeps the query and [`Self::sync_field`] puts it back.
    pub fn edited(&mut self) {
        // Only an edit a key caused counts; a write-back has no key (`edited_on_key`).
        if !self.user_editing {
            return;
        }
        self.user_editing = false;
        self.query = self.search.text.clone();
        self.recompute();
    }

    /// `on_input_key`: a key reached the field, so the change that follows is the user's.
    pub const fn edited_on_key(&mut self) {
        self.user_editing = true;
    }

    /// Keep the field showing the query: a blurred field's model can come back empty, and the
    /// view rebuilds the element from it.
    pub fn sync_field(&mut self) -> bool {
        if self.search.focused || self.search.text == self.query {
            return false;
        }
        self.search.replace_text(&self.query);
        true
    }

    /// `typeFilter = ...`: another tab, then the results again.
    pub fn set_tab(&mut self, tab: Tab) {
        if tab == self.tab {
            return;
        }
        self.tab = tab;
        self.recompute();
    }

    /// `results`: the game's `findItems` over the tab's name list. A fresh list highlights its
    /// first row, as the mock shows.
    pub fn recompute(&mut self) {
        let query = self.query.clone();
        self.results = match self.game {
            GameId::Poe1 => {
                let data = crate::poe1::price_check::data();
                match self.tab {
                    Tab::Gem => poe1_results(poe1_search::find_gems(data, "en", &query)),
                    _ => poe1_results(poe1_search::find_replicas(data, "en", &query)),
                }
            }
            GameId::Poe2 => {
                let data = crate::poe2::price_check::data(self.mode);
                let which = match self.tab {
                    Tab::Unique => poe2_search::TypeFilter::Unique,
                    Tab::BaseItem => poe2_search::TypeFilter::BaseItem,
                    _ => poe2_search::TypeFilter::Gem,
                };
                poe2_results(poe2_search::find(data, "en", &query, which))
            }
        };
        self.highlight = (!self.results.items().is_empty()).then_some(0);
    }

    /// `selectItem(item, …)`: price it and star it.
    ///
    /// The query stays, unlike upstream's `searchValue = ''`: the design keeps the list on
    /// screen so several matches can be starred from one search.
    pub fn select(&mut self, index: usize) {
        let Some(record) = self.results.items().get(index).cloned() else { return };
        let (value, price) = self.price_for(&record);
        self.add(Selected { record, discr: None, value, price });
    }

    /// The row's star: star a result, or unstar it when it is already in the strip.
    pub fn toggle_star(&mut self, index: usize) {
        let Some(record) = self.results.items().get(index).cloned() else { return };
        let discr: Option<String> = None;
        if let Some(position) =
            self.selected.iter().position(|item| item.record.name() == record.name() && item.discr == discr)
        {
            self.selected.remove(position);
            return;
        }
        let (value, price) = self.price_for(&record);
        self.add(Selected { record, discr, value, price });
    }

    /// Whether a result is already in the starred strip.
    pub fn is_starred(&self, record: &Record) -> bool {
        self.selected.iter().any(|item| item.record.name() == record.name() && item.discr.is_none())
    }

    /// `↑`/`↓`: move the highlight through the results, stopping at the ends.
    pub fn move_highlight(&mut self, delta: i32) {
        let count = self.results.items().len();
        if count == 0 {
            self.highlight = None;
            return;
        }
        let last = i32::try_from(count).unwrap_or(i32::MAX).saturating_sub(1);
        let current = self.highlight.map_or(0, |index| i32::try_from(index).unwrap_or(0));
        self.highlight = Some(usize::try_from(current.saturating_add(delta).clamp(0, last)).unwrap_or(0));
    }

    /// `↵`: star or unstar the highlighted result.
    pub fn star_highlighted(&mut self) {
        if let Some(index) = self.highlight {
            self.toggle_star(index);
        }
    }

    /// The footer's `Reset` (`Ctrl ⌫`): the query, its results and the starred strip all go.
    pub fn reset(&mut self) {
        self.query.clear();
        self.search.clear();
        self.user_editing = false;
        self.selected.clear();
        self.recompute();
    }

    /// `useSelectedItems`'s `addItem`: a duplicate is not added; a full strip starts over with
    /// the new item; otherwise the strip stays sorted by value, descending.
    pub fn add(&mut self, new: Selected) {
        if self.selected.iter().any(|item| item.record.name() == new.record.name() && item.discr == new.discr) {
            return;
        }
        if self.selected.len() < MAX_SELECTED {
            self.selected.push(new);
            // `(b.chaos ?? 0) - (a.chaos ?? 0)`, with `total_cmp` so a NaN cannot panic.
            self.selected.sort_by(|a, b| b.value.unwrap_or(0.0).total_cmp(&a.value.unwrap_or(0.0)));
        } else {
            self.selected = vec![new];
        }
    }

    /// `clearSelectedItems`: the Reset button.
    pub fn clear_selected(&mut self) {
        self.selected.clear();
    }

    /// `findPriceByQuery` + `autoCurrency` for a record: the value its sort key uses and the
    /// price the row or pill prints.
    fn lookup(&self, record: &Record) -> Option<(f64, Price)> {
        let variant = record.unique_base();
        match (&self.prices, record) {
            (Prices::Poe1(prices), Record::Poe1(_)) => {
                let query = Poe1Query { ns: record.namespace(), name: record.ref_name(), variant };
                let found = prices.find_price(&query)?;
                let value = found.info.chaos;
                let price: Poe1Price = prices.prices().auto_currency(value);
                Some((value, Price { min: price.min, max: price.max, currency: price.currency }))
            }
            (Prices::Poe2(prices), Record::Poe2(_)) => {
                let query = Poe2Query {
                    ns: record.namespace().to_owned(),
                    name: record.ref_name().to_owned(),
                    variant: variant.map(str::to_owned),
                };
                let found = prices.find_price(&query)?;
                let value = found.info.primary_value;
                let price: Poe2Price = prices.auto_currency(value, false);
                Some((value, Price { min: price.min, max: price.max, currency: price.currency }))
            }
            // The state's prices and its records always come from the same game.
            _ => None,
        }
    }

    /// A record's price as its row prints it, without touching the price cache (a view may run
    /// every frame).
    pub fn price_of(&self, record: &Record) -> Option<Price> {
        self.lookup(record).map(|(_, price)| price)
    }

    /// `findPriceByQuery` + `autoCurrency` for a picked record, keeping the blob fresh first.
    fn price_for(&mut self, record: &Record) -> (Option<f64>, Option<Price>) {
        if let Prices::Poe1(prices) = &mut self.prices {
            // `queuePricesFetch()`: the blob the lookup reads.
            if self.mode == Mode::Replay {
                prices.queue(poe1_check::DEFAULT_LEAGUE, false);
            } else {
                prices.queue_selected(self.market.as_ref(), false);
            }
        }
        self.lookup(record).map_or((None, None), |(value, price)| (Some(value), Some(price)))
    }

    /// `selectedItemClick`: the virtual item a strip entry dispatches to the price check.
    pub fn picked(&self, index: usize) -> Option<Picked> {
        self.selected.get(index).map(|item| item.record.virtual_item())
    }
}

/// PoE1's `findItems` answer as this widget's.
fn poe1_results(results: poe1_search::SearchResults) -> Results {
    match results {
        poe1_search::SearchResults::TooMany => Results::TooMany,
        poe1_search::SearchResults::Found(items) => Results::Found(items.into_iter().map(Record::Poe1).collect()),
    }
}

/// EE2's `findItems` answer as this widget's.
fn poe2_results(results: poe2_search::SearchResults) -> Results {
    match results {
        poe2_search::SearchResults::TooMany => Results::TooMany,
        poe2_search::SearchResults::Found(items) => Results::Found(items.into_iter().map(Record::Poe2).collect()),
    }
}

/// The shell's half of a strip press: takes the [`Action::PriceCheckItem`] the widget recorded,
/// so [`crate::App::poll`] can reopen the price check on it.
pub fn take_picked(overlay: &mut Overlay) -> Option<Picked> {
    let index = overlay.actions.iter().position(|action| matches!(action, Action::PriceCheckItem(_)))?;
    match overlay.actions.remove(index) {
        Action::PriceCheckItem(picked) => Some(picked),
        _ => None,
    }
}

/// `WidgetItemSearch.vue`: the design's card — the search field with its tabs, the starred
/// strip, the results and the footer's key hints.
pub fn view<S: 'static>(overlay: &Overlay, _widget: &Widget, project: Project<S>) -> El {
    let Some(state) = overlay.item_search.as_ref() else { return rune::el().key("item-search") };
    // The window is the card: the scene's window is the mock's 500 pt card and the card fills it.
    let mut card = card("item-search").w(WIDTH);
    // `v-else` on `wm.active`: the search half is only there while the overlay has the pointer
    // (a scene's widget does; the reference's 4 s `UiTimeout` then hides the card's own clicks).
    if state.active {
        card = card.child(search_header(state, project));
    }
    if !state.selected.is_empty() {
        card = card.child(selected_strip(state, project));
    }
    if state.active {
        card = card.child(results_body(state, project)).child(search_footer(state, project));
    }
    // The card's own key handler for `↑`/`↓`/`↵`/`Ctrl ⌫` when the pointer is on a row rather
    // than in the field (a focused field routes its keys to the input instead).
    card.on_key(move |s: &mut S, event: &rune::KeyEvent, _tx: &mut rune::Tx| {
        let Some(state) = project(s).item_search.as_mut() else { return false };
        handle_key(state, event)
    })
}

/// The `↑`/`↓`/`↵`/`Ctrl ⌫` keys the card binds.
fn handle_key(state: &mut State, event: &rune::KeyEvent) -> bool {
    match (&event.key, event.mods) {
        (Key::Up, _) => state.move_highlight(-1),
        (Key::Down, _) => state.move_highlight(1),
        (Key::Enter, _) => state.star_highlighted(),
        (Key::Backspace, rune::Mods { ctrl: true, .. }) => state.reset(),
        _ => return false,
    }
    true
}

/// The mock's header: a search glyph, the field and the tabs' segmented control.
#[expect(
    clippy::expect_used,
    reason = "the card is only drawn for an overlay whose item-search state `Overlay::ensure_state` built"
)]
fn search_header<S: 'static>(state: &State, project: Project<S>) -> El {
    let game = state.game;
    let placeholder = crate::settings::t(game, "item_search.input");
    let input = text_input(&state.search, SEARCH)
        .key("item-search-input")
        .h(20.0)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .px(0.0)
        .border(0.0, Color::TRANSPARENT)
        .fill(Color::TRANSPARENT)
        .caret(ds::fg_secondary(), Color::WHITE.alpha(0.2))
        .color(ds::fg())
        .label(placeholder.clone())
        .placeholder(&placeholder, ds::fg_muted())
        .placeholder_font(SEARCH)
        .on_edit(move |s: &mut S| &mut project(s).item_search.as_mut().expect("an item-search scene").search)
        .on_input_key(move |s: &mut S, event: &rune::KeyEvent, _tx: &mut rune::Tx| {
            let Some(state) = project(s).item_search.as_mut() else { return false };
            // A key the card owns is not an edit: marking it as one would let the field's blur
            // write-back overwrite the query with the field's (empty) text.
            if handle_key(state, event) {
                return true;
            }
            state.edited_on_key();
            false
        })
        .on_input_change(move |s: &mut S, _tx| {
            if let Some(state) = project(s).item_search.as_mut() {
                state.edited();
            }
        });

    let options: &[(&str, &str)] = match game {
        GameId::Poe2 => &[
            (Tab::Gem.as_str(), Tab::Gem.short_label()),
            (Tab::Unique.as_str(), Tab::Unique.short_label()),
            (Tab::BaseItem.as_str(), Tab::BaseItem.short_label()),
        ],
        GameId::Poe1 => {
            &[(Tab::Gem.as_str(), Tab::Gem.short_label()), (Tab::Replica.as_str(), Tab::Replica.short_label())]
        }
    };
    row()
        .key("item-search-header")
        .h(52.0)
        .pl(16.0)
        .pr(12.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], ds::divider())
        .child(super::icon::search(16.0, ds::fg_secondary()).key("item-search-search-icon"))
        .child(input)
        .child(segmented("item-search-tab", options, state.tab.as_str(), move |s: &mut S, id: &str| {
            if let Some(tab) = Tab::from_id(id)
                && let Some(state) = project(s).item_search.as_mut()
            {
                state.set_tab(tab);
            }
        }))
}

/// `transition-group.selectedItems`: the starred strip, a pill per picked entry.
fn selected_strip<S: 'static>(state: &State, project: Project<S>) -> El {
    let mut strip = row()
        .key("item-search-selected")
        .px(12.0)
        .py(8.0)
        .gap(6.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], ds::divider())
        .child(
            text("Starred").key("item-search-selected-label").mr(4.0).font(ds::type_::CAPTION).color(ds::fg_muted()),
        );
    for (index, item) in state.selected.iter().enumerate() {
        strip = strip.child(selected_pill(state, index, item, project));
    }
    strip
}

/// One starred pill: art, the name and the price with its currency.
fn selected_pill<S: 'static>(state: &State, index: usize, item: &Selected, project: Project<S>) -> El {
    let mut pill = row()
        .key(format!("item-search-selected-{index}"))
        .h(26.0)
        .pl(4.0)
        .pr(8.0)
        .gap(6.0)
        .radius(ds::RADIUS_CONTROL)
        .fill(ds::control_fill())
        .hover(ds::row_hover())
        .items_center()
        .focusable(true)
        .role("button")
        .label(item.record.name().to_owned())
        .on_press(move |s: &mut S| open_selected(project(s), index))
        .child(record_art(state.game, &item.record, 20.0))
        .child(
            text(item.record.name().to_owned())
                .key(format!("item-search-selected-{index}-name"))
                .font(ds::type_::BODY)
                .color(ds::fg())
                .max_w(112.0)
                .truncate(),
        );
    if let Some(discr) = &item.discr {
        pill = pill.child(
            text(crate::settings::t(state.game, discr))
                .key(format!("item-search-selected-{index}-discr"))
                .font(ds::type_::BODY)
                .color(ds::fg_secondary())
                .max_w(112.0)
                .truncate(),
        );
    }
    pill.child(price_chip(state.game, item.price, 14.0, ds::fg_secondary()).key("item-search-price"))
}

/// The item's art at `size` points. `UiItemImg.vue` draws `404.png` for an item the data has no
/// icon for (EE2's only).
fn record_art(game: GameId, record: &Record, size: f32) -> El {
    let box_size = (size, size);
    if game == GameId::Poe2 && (record.icon().is_empty() || record.icon() == "%NOT_FOUND%") {
        art::local_sized(game, "404.png", box_size)
    } else {
        art::cdn(game, record.icon(), box_size)
    }
}

/// A price with its currency's art (`15 ¤`), or the reference's `?` when nothing priced it.
fn price_chip(game: GameId, price: Option<Price>, icon_size: f32, color: Color) -> El {
    let (label, currency) = price.map_or_else(
        || ("?".to_owned(), None),
        |price| {
            let (min, max) = match game {
                GameId::Poe2 => (
                    wraex_poe2::prices::display_rounding(price.min, false, false),
                    wraex_poe2::prices::display_rounding(price.max, false, false),
                ),
                GameId::Poe1 => (
                    wraex_poe1::prices::display_rounding(price.min, false),
                    wraex_poe1::prices::display_rounding(price.max, false),
                ),
            };
            (if min == max { min } else { format!("{min}–{max}") }, Some(price.currency))
        },
    );
    let mut chip = row()
        .items_center()
        .gap(4.0)
        .child(text(label).key("item-search-price-min").font(ds::type_::BODY).color(color));
    if let Some(currency) = currency {
        chip = chip.child(currency_art(game, currency, icon_size));
    }
    chip
}

/// The currency's picture (`chaos.png`, `divine.png`, `exa.png`), keyed for the tests.
fn currency_art(game: GameId, currency: &str, size: f32) -> El {
    let file = match currency {
        "div" => "divine.png",
        "exalted" => "exa.png",
        _ => "chaos.png",
    };
    art::local(game, file, size).key("item-search-price-currency-icon")
}

/// The body under the header: the count of matches and their rows (6/8/8 padding, the mock's).
fn results_body<S: 'static>(state: &State, project: Project<S>) -> El {
    col().key("item-search-body").pt(6.0).px(8.0).pb(8.0).child(count_label(state)).child(results_list(state, project))
}

/// The muted heading over the results: `2 uniques`.
fn count_label(state: &State) -> El {
    let count = state.results.items().len();
    let (singular, plural) = state.tab.noun();
    let noun = if count == 1 { singular } else { plural };
    text(format!("{count} {noun}"))
        .key("item-search-count")
        .px(8.0)
        .pt(6.0)
        .pb(4.0)
        .font(ds::type_::LABEL)
        .color(ds::fg_muted())
}

/// The results list: the note, or one row per match of the tab's name search.
fn results_list<S: 'static>(state: &State, project: Project<S>) -> El {
    let game = state.game;
    let mut results = col().key("item-search-results").w_full();
    match &state.results {
        Results::TooMany => {
            // APT spells the key `:too_many`, EE2 `:too_many_`.
            let key = if game == GameId::Poe2 { "item_search.too_many_" } else { "item_search.too_many" };
            results = results.child(search_message("item-search-too-many", key, game, message_glyph()));
        }
        Results::Found(items) if items.is_empty() => {
            results =
                results.child(search_message("item-search-not-found", "item_search.not_found", game, message_glyph()));
        }
        Results::Found(items) => {
            for (index, record) in items.iter().enumerate() {
                results = results.child(result_row(state, record, index, project));
            }
        }
    }
    results
}

/// The message rows' glyph: `fa-exclamation-triangle` (the design's `fa-search` is the header's).
fn message_glyph() -> El {
    icon::warning(14.0, ds::fg_muted())
}

/// `.searchMessage`: the centred note, its glyph and its text.
fn search_message(key: &str, label_key: &str, game: GameId, glyph: El) -> El {
    col().key(key).padding(24.0).max_w(320.0).child(
        row().key(format!("{key}-line")).gap(6.0).items_center().child(glyph).child(
            text(crate::settings::t(game, label_key))
                .key(format!("{key}-label"))
                .font(ds::type_::BODY)
                .color(ds::fg_secondary()),
        ),
    )
}

/// The design's result row: art, the name over its subtitle, the price and the star toggle.
fn result_row<S: 'static>(state: &State, record: &Record, index: usize, project: Project<S>) -> El {
    let game = state.game;
    let starred = state.is_starred(record);
    let highlighted = state.highlight == Some(index);
    let subtitle = subtitle(record);
    let mut details = col().key(format!("item-search-result-{index}-details")).grow(1.0).min_w(0.0).child(
        text(record.name().to_owned())
            .key(format!("item-search-result-{index}-name-text"))
            .font(ds::type_::BODY_MEDIUM)
            .color(name_color(record))
            .truncate(),
    );
    if !subtitle.is_empty() {
        details = details.child(
            text(subtitle)
                .key(format!("item-search-result-{index}-subtitle"))
                .font(ds::type_::CAPTION)
                .color(ds::fg_secondary())
                .truncate(),
        );
    }
    list_row(&format!("item-search-result-{index}"), highlighted)
        .h(44.0)
        .radius(8.0)
        .gap(10.0)
        .child(record_art(game, record, 30.0))
        .child(details)
        .child(price_chip(game, state.price_of(record), 16.0, ds::fg()))
        .child(
            row()
                .key(format!("item-search-result-{index}-star"))
                .size(24.0, 24.0)
                .radius(ds::RADIUS_CONTROL)
                .hover(ds::row_hover())
                .center()
                .focusable(true)
                .role("button")
                .label(if starred { "Unstar" } else { "Star" })
                .on_press(move |s: &mut S| {
                    if let Some(state) = project(s).item_search.as_mut() {
                        state.toggle_star(index);
                    }
                })
                .child(
                    text(if starred { "★" } else { "☆" })
                        .key(format!("item-search-result-{index}-star-glyph"))
                        .font(TextStyle::new(14.0, 400.0).lh(18.0))
                        .color(if starred { ds::gold() } else { ds::fg_muted() }),
                ),
        )
}

/// The muted second line of a row: a unique's base, or what the tab searches.
fn subtitle(record: &Record) -> String {
    if let Some(base) = record.unique_base() {
        return base.to_owned();
    }
    if record.is_gem() {
        "Skill Gem".to_owned()
    } else if record.is_unique() {
        "Unique".to_owned()
    } else {
        "Base Item".to_owned()
    }
}

/// A record's name colour: a unique's, a gem's or the body text's.
fn name_color(record: &Record) -> Color {
    if record.is_unique() {
        ds::unique()
    } else if record.is_gem() {
        ds::gem()
    } else {
        ds::fg()
    }
}

/// The card's footer: the price source on the left, the star and reset hints on the right.
fn search_footer<S: 'static>(_state: &State, project: Project<S>) -> El {
    footer(
        "item-search-footer",
        Some(
            text("poe.ninja prices").key("item-search-footer-label").font(ds::type_::CAPTION).color(ds::fg_secondary()),
        ),
        vec![
            Hint::new("item-search-hint-star", "Star", "↵", true, move |s: &mut S| {
                if let Some(state) = project(s).item_search.as_mut() {
                    state.star_highlighted();
                }
            }),
            Hint::new("item-search-hint-reset", "Reset", "Ctrl ⌫", false, move |s: &mut S| {
                if let Some(state) = project(s).item_search.as_mut() {
                    state.reset();
                }
            }),
        ],
    )
}

/// `selectedItemClick`: record the dispatch the shell turns into a price check.
fn open_selected(overlay: &mut Overlay, index: usize) {
    let Some(picked) = overlay.item_search.as_ref().and_then(|state| state.picked(index)) else { return };
    overlay.actions.push(Action::PriceCheckItem(picked));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::Kind;
    use wraex_core::num::usize_to_f64;

    fn state(game: GameId) -> State {
        State::new(game, Mode::Replay)
    }

    fn names(results: &Results) -> Vec<&str> {
        results.items().iter().map(Record::name).collect()
    }

    /// APT opens on the gem tab, which its pinned data has no entries for (it ships no
    /// alt-quality gems), so a query there finds nothing; the Replicas tab searches replicas.
    #[test]
    fn apt_searches_replica_uniques() {
        let mut apt = state(GameId::Poe1);
        assert_eq!(apt.tab, Tab::Gem);
        apt.set_query("headhunter");
        assert_eq!(names(&apt.results), Vec::<&str>::new());
        apt.set_tab(Tab::Replica);
        assert_eq!(names(&apt.results), ["Replica Headhunter"]);
        apt.set_tab(Tab::Gem);
        assert_eq!(apt.results, Results::Found(Vec::new()), "the tab recomputes the results");
        assert_eq!(tabs(GameId::Poe1), [Tab::Gem, Tab::Replica]);
    }

    /// EE2 opens on base items, and its three tabs search gems, uniques and base types.
    #[test]
    fn ee2_searches_three_tabs() {
        let mut poe2 = state(GameId::Poe2);
        assert_eq!(poe2.tab, Tab::BaseItem);
        poe2.set_query("divine");
        assert_eq!(names(&poe2.results), ["Divine Crown", "Divine Orb", "Runeforged Divine Crown"]);
        poe2.set_tab(Tab::Unique);
        poe2.set_query("Mageblood");
        assert_eq!(names(&poe2.results), ["Mageblood"]);
        poe2.set_tab(Tab::Gem);
        poe2.set_query("empower");
        assert_eq!(names(&poe2.results), ["Empowered Sparks I", "Empowered Sparks II"]);
        assert_eq!(tabs(GameId::Poe2), [Tab::Gem, Tab::Unique, Tab::BaseItem]);
    }

    /// Starring a match prices it and puts it in the strip; the design keeps the query so more
    /// matches can be starred from one search.
    #[test]
    fn a_pick_fills_the_strip() {
        let mut poe2 = state(GameId::Poe2);
        poe2.set_query("divine");
        poe2.select(1);
        assert_eq!(poe2.search.text, "divine", "the query stays");
        assert_eq!(poe2.selected.len(), 1);
        let orb = &poe2.selected[0];
        assert_eq!(orb.record.name(), "Divine Orb");
        assert_eq!(orb.discr, None);
        // The recorded EE2 price database prices currency; `autoCurrency` names the core one.
        assert_eq!(orb.value, Some(1.0), "a divine is the primary currency");
        assert!(orb.price.is_some());

        // The recording has no uniques, so a unique shows the reference's `?`.
        let mut uniques = state(GameId::Poe2);
        uniques.set_tab(Tab::Unique);
        uniques.set_query("Mageblood");
        uniques.select(0);
        assert_eq!(uniques.selected[0].record.name(), "Mageblood");
        assert_eq!(uniques.selected[0].value, None);
        assert_eq!(uniques.selected[0].price, None);
    }

    /// The star toggles a result in and out, `↑`/`↓` walk the highlight, and `reset` clears the
    /// query, its results and the strip.
    #[test]
    fn the_star_and_the_highlight_walk_the_results() {
        let mut poe2 = state(GameId::Poe2);
        poe2.set_query("divine");
        assert_eq!(poe2.highlight, Some(0), "a fresh list highlights its first row");
        poe2.move_highlight(1);
        assert_eq!(poe2.highlight, Some(1));
        poe2.move_highlight(-1);
        poe2.move_highlight(-1);
        assert_eq!(poe2.highlight, Some(0), "stops at the first row");

        poe2.star_highlighted();
        assert_eq!(poe2.selected.len(), 1);
        assert!(poe2.is_starred(poe2.results.items().first().expect("a match")));
        poe2.star_highlighted();
        assert_eq!(poe2.selected.len(), 0, "the same key unstars it");

        poe2.star_highlighted();
        poe2.reset();
        assert_eq!(poe2.query, "");
        assert_eq!(poe2.search.text, "");
        assert_eq!(poe2.selected, Vec::new());
        assert_eq!(poe2.results.items(), Vec::new());
        assert_eq!(poe2.highlight, None);
    }

    /// `useSelectedItems`: no duplicates, at most five, sorted by value, and a full strip starts
    /// over.
    #[test]
    fn the_strip_holds_five_sorted_items() {
        fn record(index: usize) -> Record {
            Record::Poe2(wraex_poe2::data::BaseType {
                name: Some(format!("Item {index}")),
                ref_name: Some(format!("Item {index}")),
                namespace: wraex_poe2::data::Namespace::Item,
                icon: String::new(),
                w: None,
                h: None,
                trade_tag: None,
                trade_disc: None,
                disc: None,
                craftable: None,
                unique: None,
                map: None,
                gem: None,
                armour: None,
                augment: None,
                tags: Vec::new(),
            })
        }
        let mut widget = state(GameId::Poe2);
        for index in 0..7 {
            widget.add(Selected { record: record(index), discr: None, value: Some(usize_to_f64(index)), price: None });
        }
        // Seven picks: the sixth is the fifth-plus-one, so it replaces the strip; the seventh
        // then sits beside it, most valuable first.
        assert_eq!(widget.selected.len(), 2);
        assert_eq!(widget.selected[0].record.name(), "Item 6");
        assert_eq!(widget.selected[1].record.name(), "Item 5");
        // A duplicate is ignored.
        let duplicate = widget.selected[0].clone();
        widget.add(duplicate);
        assert_eq!(widget.selected.len(), 2);
        widget.clear_selected();
        assert_eq!(widget.selected, Vec::new());
    }

    /// A strip press dispatches the virtual item `createVirtualItem` builds for the record.
    #[test]
    fn a_strip_press_dispatches_the_virtual_item() {
        let mut overlay = Overlay::scene(GameId::Poe2, Kind::ItemSearch);
        {
            let state = overlay.item_search.as_mut().expect("the item search");
            state.set_tab(Tab::Unique);
            state.set_query("Mageblood");
            state.select(0);
        }
        let state = overlay.item_search.as_ref().unwrap();
        let Picked::Poe2(item) = state.picked(0).expect("the first strip entry") else { panic!("a PoE2 item") };
        let item = *item;
        assert_eq!(item.raw_text, "VIRTUAL_ITEM");
        assert_eq!(item.rarity, Some(wraex_core::Rarity::Unique));
        assert_eq!(item.info().name.as_deref(), Some("Mageblood"));
        assert!(item.name.is_empty(), "`createVirtualItem` leaves `name` undefined");

        open_selected(&mut overlay, 0);
        assert!(matches!(overlay.actions.as_slice(), [Action::PriceCheckItem(_)]));
        assert!(take_picked(&mut overlay).is_some());
        assert!(overlay.actions.is_empty(), "the shell took it");
    }

    /// A gem picks through `createVirtualItem({ category: Gem, gemLevel: 1 })`.
    #[test]
    fn a_gem_pick_is_level_one() {
        let mut poe2 = state(GameId::Poe2);
        poe2.set_tab(Tab::Gem);
        poe2.set_query("empower");
        poe2.select(1);
        let Picked::Poe2(item) = poe2.picked(0).expect("the gem") else { panic!("a PoE2 item") };
        let item = *item;
        assert_eq!(item.category, Some(wraex_poe2::parser::meta::ItemCategory::Gem));
        assert_eq!(item.gem_level, Some(1.0));
        assert_eq!(item.rarity, None);
    }

    #[test]
    fn tab_values_match_the_reference() {
        let values: Vec<&str> =
            [Tab::Gem, Tab::Replica, Tab::Unique, Tab::BaseItem].iter().map(|tab| tab.as_str()).collect();
        assert_eq!(values, ["gem", "replica", "unique", "base_item"]);
        assert_eq!(default_tab(GameId::Poe1), Tab::Gem);
        assert_eq!(default_tab(GameId::Poe2), Tab::BaseItem);
    }
}
