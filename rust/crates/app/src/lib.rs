//! The Wraex desktop app.
//!
//! A Rune shell over the core crates. It has one window per game: PoE1's price check
//! ([`poe1::price_check`]) and PoE2's ([`poe2::price_check`]); the title bar and the widgets
//! they are built from live in [`ui`] and [`theme`], and both windows trade through [`trade`]
//! and the recorded answers of [`replay`]. Each game's item check ([`poe1::item_check`],
//! [`poe2::item_check`]) draws its map check ([`poe1::map_check`], [`poe2::map_check`]) for a
//! map-like item. The settings window ([`settings`]) opens over either game's check, one scene
//! per page. The overlay's own widgets ([`widgets`]) — the menu, the stopwatch, the image strip,
//! the delve grid, the item search, the stash search and EE2's experience tracker — are one
//! scene each.
//!
//! `cargo run -p wraex-app` runs the app: a tray, the config's global hotkeys and a window
//! opened on demand ([`shell`]). `-- --game poe2` picks the other game. Anything else —
//! `-- --snap out.png --scene <slug>`, `--tree`, a script — is the port's screenshot mode,
//! which renders one corpus case headlessly and touches no OS state (`--list-scenes` lists
//! the cases).

pub mod client_log;
mod instance;
mod market_cache;
pub mod poe1;
pub mod poe2;
pub mod quick_math;
pub mod replay;
pub mod settings;
pub mod shell;
pub mod theme;
pub mod trade;
pub mod ui;
pub mod widgets;

use std::io::Write as _;
use std::sync::Arc;

use rune::{AppSpec, Cx, El, Waker};
use serde::Serialize;
use wraex_core::GameId;
use wraex_core::updates::UpdateInfo;
use wraex_poe1::map_check::MapCheckConfig;
use wraex_poe1::ultimatum_check::{UltimatumCheckConfig, UltimatumModDecision};

use crate::poe1::price_check::{PriceCheck, WIDTH};
use crate::settings::{Page, Settings};
use crate::trade::Mode;

/// The window's height, in points. Upstream's overlay spans the game's panel; the screenshots
/// in `tools/golden/screens` are 900 tall, so the port's window is too.
pub const HEIGHT: f32 = 900.0;

/// The app's state: which game's window is open, and both games' price checks.
///
/// A window built for PoE1 has no PoE2 state until a PoE2 scene asks for one (its data and
/// prices are not free), and vice versa: the other game's field is idle but keeps its state,
/// as Rune keeps a window's state across closes.
pub struct App {
    /// Which game's price check the window shows.
    pub game: GameId,
    /// PoE1's window, as before.
    pub price_check: PriceCheck,
    /// PoE2's window, once a PoE2 scene opened it.
    pub poe2: Option<poe2::price_check::PriceCheck>,
    /// The settings window, while it is open over the game's price check. It edits a working
    /// copy of the config (`settings::Settings`) and writes it only on Save.
    pub settings: Option<Settings>,
    /// The item check window (`WidgetItemCheck.vue`) on PoE1: the map check for a map-like item,
    /// the item's info otherwise. A scene or the item-check hotkey opens it; its top-level
    /// buttons record their [`poe1::item_check::Action`] for the shell instead of running it.
    pub item_check: Option<poe1::item_check::ItemCheck>,
    /// The item check window on PoE2.
    pub item_check_poe2: Option<poe2::item_check::ItemCheck>,
    /// The latest client-log snapshot the live worker published, before or after an overlay
    /// exists ([`client_log`]). Scenes set the overlay's own copy instead.
    pub client_log: Option<client_log::State>,
    /// An overlay widget (`widgets`): the menu, the stopwatch, the image strip, the delve grid,
    /// the item search, the stash search or EE2's experience tracker, one per scene. A live
    /// window draws every widget the
    /// config shows at once, each at its own anchor (`OverlayWindow.vue`'s `visibilityState`);
    /// without a game window to sit over, the window is the one widget that was opened.
    pub widgets: Option<widgets::Overlay>,
    /// The quick-math bar (issue #6): the expression field, its history and the value Enter
    /// copies. Closed until its hotkey opens it (or a scene does).
    pub quick_math: quick_math::QuickMath,
    /// The `design-kit` scene: one card showing the design system's components. Only ever set
    /// by that scene (it is false in the live shell and every other scene).
    pub design_kit: bool,
    /// Where trade requests go: HTTPS in a window, recorded answers headless.
    mode: Mode,
    /// The waker `AppSpec::poll` gave the app, handed to whichever window is built later.
    waker: Option<Waker>,
    /// [`ui::art::loaded_count`] at the last poll: a higher count is a picture to redraw.
    images_seen: u64,
    /// The running app's OS half: the tray, the hotkeys, the clipboard and the startup work
    /// ([`shell`]). `None` in a scene, a `--snap` render and a test, which is what keeps every
    /// side effect out of them.
    pub live: Option<shell::Live>,
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("game", &self.game)
            .field("price_check", &self.price_check)
            .field("poe2", &self.poe2)
            .field("settings", &self.settings)
            .field("item_check", &self.item_check)
            .field("item_check_poe2", &self.item_check_poe2)
            .field("client_log", &self.client_log)
            .field("widgets", &self.widgets)
            .field("quick_math", &self.quick_math)
            .field("design_kit", &self.design_kit)
            .field("mode", &self.mode)
            .field("waker", &self.waker.is_some())
            .field("images_seen", &self.images_seen)
            .field("live", &self.live)
            .finish()
    }
}

// Whether this thread is inside an [`App::with_live`] call: the shell is out of `App::live`
// while `Live::poll`, a hotkey press or the overlay's keys run, so nothing may read it then.
#[cfg(debug_assertions)]
thread_local! {
    static SHELL_TAKEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`App::with_live`]'s flag, cleared when the shell is put back — also when the guard's
/// assertion panics, so one failed test cannot poison the next.
struct ShellTaken(#[cfg(debug_assertions)] bool);

impl ShellTaken {
    fn take() -> Self {
        #[cfg(debug_assertions)]
        {
            Self(SHELL_TAKEN.with(|taken| taken.replace(true)))
        }
        #[cfg(not(debug_assertions))]
        {
            Self()
        }
    }
}

impl Drop for ShellTaken {
    fn drop(&mut self) {
        #[cfg(debug_assertions)]
        SHELL_TAKEN.with(|taken| taken.set(self.0));
    }
}

/// Fails (debug builds, tests included) when an `App` method asks what the live shell says from
/// inside the shell: `App::live` is empty there, so every answer would be a headless scene's.
/// A release build drops the check and the flag with it.
#[cfg_attr(debug_assertions, track_caller)]
fn assert_shell_in_place() {
    #[cfg(debug_assertions)]
    assert!(
        !SHELL_TAKEN.with(std::cell::Cell::get),
        "the shell is out of `App::live` while `Live::poll` runs: use the `Live` the shell was \
         given (or `shown_in`/`hide_widgets_on_blur_in`), not an `App` method that reads it"
    );
}

impl App {
    /// The app with its price check opened on `text` (the game's copy key produced it).
    pub fn from_text(text: &str) -> Self {
        Self::with_mode(text, Mode::for_run())
    }

    /// [`App::from_text`] with the trade transport chosen.
    pub fn with_mode(text: &str, mode: Mode) -> Self {
        Self {
            game: GameId::Poe1,
            price_check: PriceCheck::with_mode(text, mode),
            poe2: None,
            settings: None,
            item_check: None,
            item_check_poe2: None,
            client_log: None,
            widgets: None,
            quick_math: quick_math::QuickMath::default(),
            design_kit: false,
            mode,
            waker: None,
            images_seen: 0,
            live: None,
        }
    }

    /// The app with PoE2's window opened on `text`.
    pub fn with_mode_poe2(text: &str, mode: Mode) -> Self {
        let app = Self {
            game: GameId::Poe2,
            // PoE1's window is not shown in this scene; it still parses the text so that a
            // later switch back has something to show.
            price_check: PriceCheck::with_mode(text, mode),
            poe2: Some(poe2::price_check::PriceCheck::with_mode(text, mode)),
            settings: None,
            item_check: None,
            item_check_poe2: None,
            client_log: None,
            widgets: None,
            quick_math: quick_math::QuickMath::default(),
            design_kit: false,
            mode,
            waker: None,
            images_seen: 0,
            live: None,
        };
        app.attach_waker();
        app
    }

    /// The app with the settings window open on one of its pages, over the first scene's
    /// price check. A scene never reads or writes the user's config file: [`Settings::scene`]
    /// opens the default config on a temp-dir store.
    pub fn settings_scene(game: GameId, page: Page) -> Self {
        let mut app = match game {
            GameId::Poe2 => Self::with_mode_poe2(&corpus_poe2("currency-djinn-barya"), Mode::Replay),
            GameId::Poe1 => Self::with_mode(&corpus(FIRST_SCENE), Mode::Replay),
        };
        app.game = game;
        app.settings = Some(Settings::scene(game, page));
        app
    }

    /// A corpus case answered from the recorded screenshots, for tests.
    pub fn replay(slug: &str) -> Self {
        Self::with_mode(&corpus(slug), Mode::Replay)
    }

    /// Reopen the PoE1 price check on a corpus case: `<slug>.txt`.
    pub fn load(&mut self, slug: &str) {
        self.game = GameId::Poe1;
        self.price_check = PriceCheck::with_mode(&corpus(slug), self.mode);
    }

    /// Reopen the price check and press Search, as the screenshot harness does for the
    /// cases whose reference window does not search by itself (a rare, a map).
    pub fn load_and_search(&mut self, slug: &str) {
        self.load(slug);
        self.price_check.start_search();
    }

    /// [`App::load_and_search`] with the trade client's search limit full: the app's real
    /// error path draws `Retry after 60 seconds` and the error box's Retry/Browser buttons
    /// (`--scene adv-rare-ring-mirrored-catalyst-rate-limited`).
    pub fn load_and_search_rate_limited(&mut self, slug: &str) {
        self.load(slug);
        self.price_check.trade.simulate_search_rate_limit();
        self.price_check.start_search();
    }

    /// `--scene settings-<game>-<page>` and the tests: replace the state with the settings
    /// window on `page`.
    pub fn settings_page(&mut self, game: GameId, page: Page) {
        let waker = self.waker.clone();
        *self = Self::settings_scene(game, page);
        // The scenes' setup runs after this; a window that switches at run time keeps the
        // waker its update check answers on.
        if let Some(waker) = waker {
            self.set_waker(waker);
        }
    }

    /// `settings-poe1-about-ready`: the settings window on `page` with `version` already
    /// downloaded and verified, so the About page draws its "Install now" state.
    pub fn settings_update_ready(&mut self, game: GameId, page: Page, version: &str) {
        self.settings_page(game, page);
        if let Some(settings) = &mut self.settings {
            settings.update = UpdateInfo::UpdateDownloaded { version: version.to_owned() };
        }
    }

    /// Reopen PoE2's price check on a PoE2 corpus case: `tools/golden/corpus/poe2/<slug>.txt`.
    pub fn load_poe2(&mut self, slug: &str) {
        self.game = GameId::Poe2;
        self.poe2 = Some(poe2::price_check::PriceCheck::with_mode(&corpus_poe2(slug), self.mode));
        self.attach_waker();
    }

    /// [`App::load_poe2`] and press Search, for the cases the reference does not search by
    /// itself (a rare bow, a waystone).
    pub fn load_and_search_poe2(&mut self, slug: &str) {
        self.load_poe2(slug);
        if let Some(check) = &mut self.poe2 {
            check.start_search();
        }
    }

    /// [`App::load_and_search_poe2`] with the trade client's search limit full: the app's
    /// real error path draws `Retry after 60 seconds` and the error box's Retry/Browser
    /// buttons (`--scene poe2-ee2-rare-item-rate-limited`).
    pub fn load_and_search_rate_limited_poe2(&mut self, slug: &str) {
        self.load_poe2(slug);
        if let Some(check) = &mut self.poe2 {
            check.trade.simulate_search_rate_limit();
            check.start_search();
        }
    }

    /// `--scene map-check-<case>` / `--scene item-check-<case>`: the item check on a PoE1 corpus
    /// case. The widget picks its own half: the map check for a map-like item, the item info
    /// otherwise, as `WidgetItemCheck.vue` does.
    pub fn load_item_check(&mut self, slug: &str) {
        *self = Self::item_check_scene(GameId::Poe1, slug);
    }

    /// [`App::load_item_check`] on PoE2's corpus (`poe2-map-check-<case>`, `poe2-item-check-<case>`).
    pub fn load_item_check_poe2(&mut self, slug: &str) {
        *self = Self::item_check_scene(GameId::Poe2, slug);
    }

    /// The app with only the item check window open on `slug`: a scene never reads or writes the
    /// user's config or the network (the map check reads the game data only).
    pub fn item_check_scene(game: GameId, slug: &str) -> Self {
        let mut app = match game {
            GameId::Poe2 => Self::with_mode_poe2(&corpus_poe2(slug), Mode::Replay),
            GameId::Poe1 => Self::with_mode(&corpus(slug), Mode::Replay),
        };
        app.game = game;
        match game {
            GameId::Poe2 => {
                let mut check = poe2::item_check::ItemCheck::from_text(&corpus_poe2(slug), Mode::Replay);
                check.scene = true;
                app.item_check_poe2 = Some(check);
            }
            GameId::Poe1 => {
                let mut check = poe1::item_check::ItemCheck::from_text(&corpus(slug));
                check.scene = true;
                app.item_check = Some(check);
            }
        }
        app
    }

    /// The app with only an overlay widget open on `kind`'s scene: the menu, the stopwatch, the
    /// image strip, the delve grid, the item search or the stash search, at the card's own size.
    /// A scene never reads the user's
    /// config or the network: [`widgets::Overlay::scene`] reads `default_config()` only. The
    /// corpus case the window was built on is closed: the scene is the overlay widget, as an
    /// active overlay draws it, with no price check behind it.
    pub fn widgets_scene(game: GameId, kind: widgets::Kind) -> Self {
        let mut app = match game {
            GameId::Poe2 => Self::with_mode_poe2(&corpus_poe2("currency-djinn-barya"), Mode::Replay),
            GameId::Poe1 => Self::with_mode(&corpus(FIRST_SCENE), Mode::Replay),
        };
        app.game = game;
        app.price_check.open = false;
        if let Some(check) = &mut app.poe2 {
            check.open = false;
        }
        app.widgets = Some(widgets::Overlay::scene(game, kind));
        app
    }

    /// `--scene widget-<name>` / `--scene poe2-widget-<name>` and the tests: replace the state
    /// with that widget's scene.
    pub fn show_widget(&mut self, game: GameId, kind: widgets::Kind) {
        let waker = self.waker.clone();
        *self = Self::widgets_scene(game, kind);
        if let Some(waker) = waker {
            self.set_waker(waker);
        }
    }

    /// The waker the window's trade and price answers use to run `poll`.
    pub fn set_waker(&mut self, waker: Waker) {
        self.price_check.set_waker(Arc::clone(&waker));
        // The live shell's startup price fetch lands on the same waker.
        if let Some(prices) = self.shell().and_then(|live| live.prices.as_ref()) {
            prices.set_waker(Arc::clone(&waker));
        }
        // The about page's update check lands on the same waker.
        if let Some(settings) = &self.settings {
            settings.set_waker(Arc::clone(&waker));
        }
        // The image cache wakes the same window when a picture finishes decoding.
        ui::art::install_waker(Arc::clone(&waker));
        self.waker = Some(waker);
        self.attach_waker();
    }

    /// Hand the stored waker to the PoE2 window, when one exists.
    fn attach_waker(&self) {
        if let (Some(waker), Some(check)) = (&self.waker, &self.poe2) {
            check.set_waker(Arc::clone(waker));
        }
    }

    /// The Inscribed Ultimatum the port can price-check (`ULTIMATUM_SCENE`). Upstream has no
    /// Ultimatum support, so there is no reference screenshot; the item text is the parser's
    /// fixture, and the search row stays up because no trade answer was recorded for it.
    pub fn ultimatum_scene() -> Self {
        let mut app = Self::with_mode(ULTIMATUM_TEXT, Mode::Replay);
        app.price_check.reset_search();
        app
    }

    /// The unidentified-unique picker (`UNIDENTIFIED_UNIQUE_SCENE`): an unidentified unique
    /// Ruby Ring whose base type ten uniques use, so the window asks which one it is instead of
    /// showing filters (`UnidentifiedResolver.vue`).
    pub fn unidentified_unique_scene() -> Self {
        Self::with_mode(UNIDENTIFIED_UNIQUE_TEXT, Mode::Replay)
    }

    /// The same window after the picker's first candidate (`IDENTIFIED_UNIQUE_SCENE`),
    /// `handleIdentification`'s result: the normal unique check, whose search has no recorded
    /// answer, so the results area is the trade error.
    pub fn identified_unique_scene() -> Self {
        let mut app = Self::unidentified_unique_scene();
        app.price_check.identify_index(0);
        app
    }

    /// PoE2's unidentified-unique picker (`POE2_UNIDENTIFIED_UNIQUE_SCENE`): an unidentified
    /// unique Stellar Amulet whose base type four uniques use (`UnidentifiedResolver.vue`).
    pub fn poe2_unidentified_unique_scene() -> Self {
        Self::with_mode_poe2(POE2_UNIDENTIFIED_UNIQUE_TEXT, Mode::Replay)
    }

    /// The same window after the picker's first candidate (`POE2_IDENTIFIED_UNIQUE_SCENE`),
    /// `handleIdentification`'s result: the normal unique check, whose search has no recorded
    /// answer, so the results area is the trade error.
    pub fn poe2_identified_unique_scene() -> Self {
        let mut app = Self::poe2_unidentified_unique_scene();
        if let Some(check) = &mut app.poe2 {
            check.identify_index(0);
        }
        app
    }

    /// The port's Inscribed Ultimatum item check (`--scene ultimatum-check-<case>`): upstream has
    /// no reference case, so the text is the parser's fixture and the decisions are the scene's
    /// own. The value line reads the replay's poe.ninja blob, which the scene's price check loads.
    pub fn ultimatum_check_scene(case: &str) -> Self {
        let text = ULTIMATUM_CASES.iter().find(|(slug, _)| *slug == case).map_or(ULTIMATUM_TEXT, |(_, text)| *text);
        let mut app = Self::with_mode(text, Mode::Replay);
        app.price_check.reset_search();
        let mut check = poe1::item_check::ItemCheck::from_config(text, &ultimatum_check_config(case));
        check.prices = app.price_check.prices.prices().clone();
        check.scene = true;
        app.item_check = Some(check);
        app
    }

    /// The live shell, or `None` in a scene, a `--snap` render and a test.
    ///
    /// Panics in debug builds when the shell itself asks: [`App::with_live`] has taken it out of
    /// `App::live` while the shell runs, and an answer read from here would be a scene's — the
    /// bug that shipped three times (the overlay key drawing nothing, the widget list never
    /// built, the settings window closing at once). Code the shell runs reads its own `Live`.
    #[cfg_attr(debug_assertions, track_caller)]
    pub(crate) fn shell(&self) -> Option<&shell::Live> {
        assert_shell_in_place();
        self.live.as_ref()
    }

    /// [`App::shell`] when the caller changes it. Rune's window callbacks (`App::on_focus`, the
    /// close button, the update and startup workers) run outside the poll; the shell's own
    /// parts take the `Live` they were given.
    #[cfg_attr(debug_assertions, track_caller)]
    pub(crate) fn shell_mut(&mut self) -> Option<&mut shell::Live> {
        assert_shell_in_place();
        self.live.as_mut()
    }

    /// Runs `f` with the shell taken out of `App::live`, as Rune calls every shell entry point
    /// (`AppSpec::poll`, a registered hotkey, `AppSpec::on_key`). Inside, an `App` method that
    /// read the live state would answer as a scene does, so [`App::shell`] asserts instead.
    pub(crate) fn with_live<T>(&mut self, f: impl FnOnce(&mut Self, &mut shell::Live) -> T) -> Option<T> {
        let mut live = self.live.take()?;
        let taken = ShellTaken::take();
        let result = f(self, &mut live);
        drop(taken);
        self.live = Some(live);
        Some(result)
    }

    /// `AppSpec::poll`: a landed answer in whichever window is open, the overlay's stopwatches
    /// advanced to `clock`, an image that finished loading, and the item search's picked entry
    /// opened; true when something changed.
    pub fn poll(&mut self, clock: f64) -> bool {
        // An image decoded or fetched on its worker drew a placeholder when its frame was built;
        // the wake only asks for a poll, so the poll has to report the change itself.
        let loaded = ui::art::loaded_count();
        let images = loaded != self.images_seen;
        self.images_seen = loaded;
        let poe1 = self.price_check.poll();
        // Prices landing for the price check window reach an open Inscribed Ultimatum card
        // too: after the first price check, the window owns the list the card's summary reads.
        if poe1 && self.ultimatum_check_open() {
            let prices = self.price_check.prices.prices().clone();
            self.set_ultimatum_prices(&prices);
        }
        let ticked = self.price_check.tick(clock);
        let poe2 = self.poe2.as_mut().is_some_and(poe2::price_check::PriceCheck::poll);
        let ticked_poe2 = self.poe2.as_mut().is_some_and(|check| check.tick(clock));
        let settings = self.settings.as_mut().is_some_and(Settings::poll);
        let widgets = self.widgets.as_mut().is_some_and(|overlay| overlay.poll(clock));
        // The overlay draws every widget whose `wmWants` is `show` at once: a timer it starts
        // and the item search's prices have to exist for each of them, not just the focused one.
        let prepared = self.widgets.as_mut().is_some_and(|overlay| overlay.ensure_states(self.mode));
        let market_updated = if let Some(live) = &self.live
            && let Some(search) = self.widgets.as_mut().and_then(|overlay| overlay.item_search.as_mut())
            && search.game == GameId::Poe1
        {
            search.poll_market(live.market())
        } else {
            false
        };
        // The item search's field shows the query its results came from: Rune's write-back of a
        // blurred field's model can land empty, and the view rebuilds the field from it.
        let repaired = self
            .widgets
            .as_mut()
            .and_then(|overlay| overlay.item_search.as_mut())
            .is_some_and(widgets::item_search::State::sync_field);
        // `MAIN->CLIENT::item-text` from the item search's strip: the widget records the
        // dispatch, and the shell reopens the price check on the item.
        let opened = self.widgets.as_mut().and_then(widgets::item_search::take_picked).is_some_and(|picked| {
            self.open_picked_item(picked);
            true
        });
        poe1 || poe2
            || settings
            || widgets
            || opened
            || repaired
            || prepared
            || market_updated
            || ticked
            || ticked_poe2
            || images
    }

    /// `MAIN->CLIENT::item-text` with an item the parser never saw: the item search's
    /// `selectedItemClick` builds a `createVirtualItem` and self-dispatches it, which reopens the
    /// price check on it. In an overlay both widgets would stay up; this one-window shell shows
    /// the price check instead of the widget that asked for it.
    pub fn open_picked_item(&mut self, picked: widgets::item_search::Picked) {
        // Hide the widget rather than drop it: a queued handler of the frame that pressed the
        // strip entry still projects onto the overlay, and its state is what a later show returns
        // to. The view stops drawing it once it is hidden.
        if let Some(overlay) = self.widgets.as_mut()
            && let Some(widget) = overlay.widget_mut(overlay.shown)
        {
            widget.set_wants(widgets::Wants::Hide);
        }
        let market = self.shell().and_then(shell::Live::market);
        let league = self.live.as_ref().map(|live| live.league.as_str());
        let config = self.live.as_ref().map_or(&serde_json::Value::Null, |live| &live.startup.config);
        match picked {
            widgets::item_search::Picked::Poe1(item) => {
                self.game = GameId::Poe1;
                self.price_check = PriceCheck::with_item(
                    *item,
                    self.mode,
                    league.unwrap_or(&self.price_check.league),
                    Arc::clone(&self.price_check.trade.client),
                    config,
                );
                self.price_check.prices.queue_selected(market.as_ref(), false);
                if let Some(waker) = &self.waker {
                    self.price_check.set_waker(Arc::clone(waker));
                }
            }
            widgets::item_search::Picked::Poe2(item) => {
                self.game = GameId::Poe2;
                self.poe2 = Some(poe2::price_check::PriceCheck::with_item(
                    *item,
                    self.mode,
                    league.unwrap_or_else(|| {
                        self.poe2.as_ref().map_or(poe2::price_check::DEFAULT_LEAGUE, |check| check.league.as_str())
                    }),
                    self.poe2_client(self.mode),
                    config,
                ));
                if let Some(check) = self.poe2.as_mut() {
                    check.market = market;
                }
                self.attach_waker();
            }
        }
    }

    fn poe2_client(&self, mode: Mode) -> trade::Shared {
        self.poe2
            .as_ref()
            .map_or_else(|| poe2::price_check::PriceCheck::new_client(mode), |check| Arc::clone(&check.trade.client))
    }

    /// Run `f` on the item search's state, when the item-search widget built one. The scenes use
    /// it to open on the query their screenshot types.
    pub fn item_search(&mut self, f: impl FnOnce(&mut widgets::item_search::State)) {
        if let Some(state) = self.widgets.as_mut().and_then(|overlay| overlay.item_search.as_mut()) {
            f(state);
        }
    }
}

impl Default for App {
    fn default() -> Self {
        Self::with_mode(&corpus(FIRST_SCENE), Mode::for_run())
    }
}

/// `App` → the PoE1 price check, for the window's handlers.
const fn project(app: &mut App) -> &mut PriceCheck {
    &mut app.price_check
}

/// `App` → the PoE2 price check, for the window's handlers.
#[expect(clippy::expect_used, reason = "the scene that draws this window built its PoE2 state")]
const fn project_poe2(app: &mut App) -> &mut poe2::price_check::PriceCheck {
    app.poe2.as_mut().expect("a PoE2 scene built the window")
}

/// `App` → the settings window, for its handlers.
#[expect(clippy::expect_used, reason = "the scene that draws this window built its settings state")]
const fn project_settings(app: &mut App) -> &mut Settings {
    app.settings.as_mut().expect("a settings scene built the window")
}

/// `App` → the overlay widget's state, for its handlers.
#[expect(clippy::expect_used, reason = "the scene that draws this window built its overlay state")]
const fn project_widgets(app: &mut App) -> &mut widgets::Overlay {
    app.widgets.as_mut().expect("a widget scene built the window")
}

/// `App` → the quick-math bar, for its handlers.
const fn project_quick_math(app: &mut App) -> &mut quick_math::QuickMath {
    &mut app.quick_math
}

/// `App` → the PoE1 item check, for its handlers.
#[expect(clippy::expect_used, reason = "the scene that draws this window built its item-check state")]
const fn project_item_check(app: &mut App) -> &mut poe1::item_check::ItemCheck {
    app.item_check.as_mut().expect("an item-check scene built the window")
}

/// `App` → the PoE2 item check, for its handlers.
#[expect(clippy::expect_used, reason = "the scene that draws this window built its PoE2 item-check state")]
const fn project_item_check_poe2(app: &mut App) -> &mut poe2::item_check::ItemCheck {
    app.item_check_poe2.as_mut().expect("an item-check scene built the window")
}

/// The app's window: the exclusive widget while one is open — the settings window, the item
/// check, or whichever game's price check — else the overlay's cards.
///
/// Over the game that is every widget [`shell::App::cards_for`] shows, each at its own anchor
/// (`OverlayWindow.vue`'s `visibilityState`); in a scene, the scene's one widget.
pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    // The `design-kit` scene is not a window: it draws the shared components on one card.
    if app.design_kit {
        return ui::ds::kit::view();
    }
    // A live window with nothing to draw is hidden by the shell (`shell::Live::sync_window`);
    // this only keeps the frame it was hidden in from drawing a widget. `is_peeked` is
    // `OverlayVisibility`'s Alt peek: the widget is not drawn while Alt is held, and comes back
    // exactly where it was when Alt is released.
    if app.shell().is_some() && (app.shown() == shell::Shown::None || app.is_peeked()) {
        return rune::el();
    }
    // Upstream's cards appear, swap and close at once. Rune's default fades a removed element
    // out over 0.15 s and springs moved ones, which in the overlay left the previous card on
    // screen beside the next one (and, with no frame to finish the fade, after closing). In a
    // live window every change lands at once; hover colours keep their springs.
    let live = app.shell().is_some();
    // The overlay over the game: one window, every visible widget drawn at once, each placed by
    // its config's `anchor` (`OverlayWindow.vue` draws all of them over one background).
    if let Some(cards) = app.overlay_cards() {
        return shell::overlay_root(cards, app.overlay_active(), |card| card_at(app, cx, card));
    }
    let card = card(app, cx);
    if live { card.instant_changes() } else { card }
}

/// One card the live overlay draws, by what it is: an exclusive widget, or the overlay's own
/// widget `wm_id`.
fn card_at(app: &App, cx: &mut Cx<App>, card: &shell::Card) -> El {
    // `OverlayWindow.vue`'s `visibilityState` order: an exclusive widget wins — the settings
    // window and the item check first, then the price check — else the overlay's own widgets.
    match &card.shown {
        shell::Shown::Settings => app
            .settings
            .as_ref()
            .map_or_else(rune::el, |settings| settings::window::view(settings, cx, project_settings)),
        shell::Shown::ItemCheck => match (&app.item_check, &app.item_check_poe2) {
            (Some(check), _) => poe1::item_check::view(check, cx, project_item_check),
            (None, Some(check)) => poe2::item_check::view(check, cx, project_item_check_poe2),
            (None, None) => rune::el(),
        },
        shell::Shown::PriceCheck => poe1::price_check::view::view(&app.price_check, cx, project),
        shell::Shown::Poe2 => {
            app.poe2.as_ref().map_or_else(rune::el, |check| poe2::price_check::view::view(check, cx, project_poe2))
        }
        // Wraex's own bar: drawn last, over whatever else the overlay shows.
        shell::Shown::QuickMath => quick_math::view(&app.quick_math, project_quick_math),
        // The card `wm_id` names: several widgets share a type (two stash searches).
        shell::Shown::Widget(_) => match (&app.widgets, card.wm_id) {
            (Some(overlay), Some(wm_id)) => widgets::view_card(overlay, wm_id, cx, project_widgets),
            _ => rune::el(),
        },
        shell::Shown::None => rune::el(),
    }
}

/// The widget the window shows, at its own size.
fn card(app: &App, cx: &mut Cx<App>) -> El {
    // The quick-math bar is the most recently summoned thing: it covers whatever was open
    // before it, as a Spotlight panel does.
    if app.quick_math.open {
        return quick_math::view(&app.quick_math, project_quick_math);
    }
    // `OverlayWindow.vue`'s `visibilityState` order: an exclusive widget wins — the settings
    // window and the item check first, then the price check — and the overlay's own widgets
    // follow it.
    if let Some(settings) = &app.settings
        && settings.open
    {
        return settings::window::view(settings, cx, project_settings);
    }
    // `WidgetItemCheck.vue` is an overlay card of its own, on top of the price check.
    if let Some(check) = &app.item_check
        && check.open
    {
        return poe1::item_check::view(check, cx, project_item_check);
    }
    if let Some(check) = &app.item_check_poe2
        && check.open
    {
        return poe2::item_check::view(check, cx, project_item_check_poe2);
    }
    if app.price_check.open || app.poe2.as_ref().is_some_and(|check| check.open) {
        return match (&app.poe2, app.game) {
            (Some(check), GameId::Poe2) => poe2::price_check::view::view(check, cx, project_poe2),
            _ => poe1::price_check::view::view(&app.price_check, cx, project),
        };
    }
    // An overlay widget is a card of its own, at its own size; a hidden one shows the window
    // under it (the item search hands the window to the price check its pick opened). The
    // shell builds the overlay's state before it asks for the menu, so this is never `None` in
    // a live window; a scene without one draws nothing rather than panicking.
    app.widgets.as_ref().map_or_else(rune::el, |overlay| widgets::view(overlay, cx, project_widgets))
}

/// A named state for `--scene` (`AppSpec::scenes`).
pub type Scene = (&'static str, fn(&mut App));

/// The corpus case a window with no `--scene` opens, which is [`SCENES`]'s first entry.
const FIRST_SCENE: &str = "currency-divine-orb";

/// The port's Inscribed Ultimatum price check (`--scene ultimatum-survive-currency`).
///
/// Upstream has no Ultimatum support, so the fixture is the parser's own item text rather than a
/// corpus case or a reference screenshot.
pub const ULTIMATUM_SCENE: &str = "ultimatum-survive-currency";

const ULTIMATUM_TEXT: &str = include_str!("../../poe1/testdata/ultimatum/survive-currency.txt");

/// The unidentified-unique picker's scene (`--scene unique-unidentified-ruby-ring`): an
/// unidentified unique Ruby Ring, which ten uniques use.
///
/// Upstream has no reference case for the resolver, so the item text is the parser's fixture;
/// the candidates' art is the harness's `--image` recordings (`tools/golden/screens/images.mjs`).
pub const UNIDENTIFIED_UNIQUE_SCENE: &str = "unique-unidentified-ruby-ring";

/// The same window after the picker's first candidate was picked (`--scene
/// unique-identified-ruby-ring`): the normal unique check, `handleIdentification`'s result.
pub const IDENTIFIED_UNIQUE_SCENE: &str = "unique-identified-ruby-ring";

const UNIDENTIFIED_UNIQUE_TEXT: &str = include_str!("../../poe1/testdata/unidentified/ruby-ring.txt");

/// PoE2's unidentified-unique picker (`--scene poe2-unique-unidentified-stellar-amulet`): an
/// unidentified unique Stellar Amulet, which four uniques use.
///
/// EE2 has no reference case for the resolver, so the item text is the parser's fixture; the
/// candidates' art is the harness's `--image` recordings (`tools/golden/screens/images.mjs`).
pub const POE2_UNIDENTIFIED_UNIQUE_SCENE: &str = "poe2-unique-unidentified-stellar-amulet";

/// The same window after the picker's first candidate (Astramentis) was picked (`--scene
/// poe2-unique-identified-stellar-amulet`): the normal unique check, `handleIdentification`'s
/// result.
pub const POE2_IDENTIFIED_UNIQUE_SCENE: &str = "poe2-unique-identified-stellar-amulet";

const POE2_UNIDENTIFIED_UNIQUE_TEXT: &str = include_str!("../../poe2/testdata/unidentified/stellar-amulet.txt");

/// The Inscribed Ultimatum texts the item check scenes render.
const ULTIMATUM_CASES: &[(&str, &str)] = &[
    ("survive-currency", include_str!("../../poe1/testdata/ultimatum/survive-currency.txt")),
    ("altar-currency", include_str!("../../poe1/testdata/ultimatum/altar-currency.txt")),
];

/// The item check's config a scene draws, as `defaultConfig()` writes it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ItemCheckSceneConfig {
    language: &'static str,
    widgets: Vec<ItemCheckWidgetScene>,
}

/// The `item-check` widget a scene draws.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ItemCheckWidgetScene {
    wm_type: &'static str,
    maps: MapCheckConfig,
    ultimatum: UltimatumCheckConfig,
}

/// The Ultimatum decisions a scene draws. `survive-currency` marks `Stormcaller Runes` II and up
/// deadly (its roll is tier II) and `Unlucky Criticals` a warning; `altar-currency` marks nothing
/// and turns the unseen eye on.
fn ultimatum_scene_decisions(case: &str) -> UltimatumCheckConfig {
    let selected_mods = if case == "altar-currency" {
        Vec::new()
    } else {
        vec![
            UltimatumModDecision {
                name: "Stormcaller Runes".to_owned(),
                tiers: ["---", "d--", "d--", "d--"].map(str::to_owned),
            },
            UltimatumModDecision {
                name: "Unlucky Criticals".to_owned(),
                tiers: ["w--", "w--", "w--", "w--"].map(str::to_owned),
            },
        ]
    };
    UltimatumCheckConfig { show_new_mods: case == "altar-currency", selected_mods }
}

/// The item check widget's config a scene draws: the map profile both checks share, and the
/// Ultimatum decisions.
fn ultimatum_check_config(case: &str) -> serde_json::Value {
    wraex_core::js::json_value(&ItemCheckSceneConfig {
        language: "en",
        widgets: vec![ItemCheckWidgetScene {
            wm_type: "item-check",
            maps: MapCheckConfig { profile: 1, show_new_stats: false, selected_stats: Vec::new() },
            ultimatum: ultimatum_scene_decisions(case),
        }],
    })
}

/// The version the "update ready" About scene shows as downloaded.
pub const READY_VERSION: &str = "0.3.0";

/// The PoE1 corpus cases the reference screenshots render (`tools/golden/screens/cases.mjs`).
///
/// Plus a text that isn't an item and three cases that exercise the other kinds of filter row:
/// a magic flask (explicit stats), a cluster jewel (enchant and hidden stats, two presets) and
/// an anointed amulet (pseudo stats and the oil row).
pub const SCENES: &[Scene] = &[
    (FIRST_SCENE, |app| app.load(FIRST_SCENE)),
    // The design system's shared pieces on one card (`docs/design/`), for visual review.
    (ui::ds::kit::SCENE, |app| app.design_kit = true),
    // `tools/golden/screens/cases.mjs` marks these two `search: true`.
    ("adv-rare-ring-mirrored-catalyst", |app| app.load_and_search("adv-rare-ring-mirrored-catalyst")),
    // A search the rate limiter refuses: the real error path's `Retry after 60 seconds` with
    // the Retry/Browser buttons, whose Browser link is the search's `?q=` query.
    ("adv-rare-ring-mirrored-catalyst-rate-limited", |app| {
        app.load_and_search_rate_limited("adv-rare-ring-mirrored-catalyst");
    }),
    ("adv-unique-timeless-jewel", |app| app.load("adv-unique-timeless-jewel")),
    ("real-map-rare-t16-max-res", |app| app.load_and_search("real-map-rare-t16-max-res")),
    ("error-not-an-item", |app| app.load("error-not-an-item")),
    ("adv-magic-flask-charge-recovery", |app| app.load("adv-magic-flask-charge-recovery")),
    ("jewel-cluster-large", |app| app.load("jewel-cluster-large")),
    ("adv-rare-amulet-anointed", |app| app.load("adv-rare-amulet-anointed")),
    // The port's own feature: an Inscribed Ultimatum, which upstream cannot price-check.
    (ULTIMATUM_SCENE, |app| *app = App::ultimatum_scene()),
    // The unidentified-unique picker, and the same window after its pick (issue #103).
    (UNIDENTIFIED_UNIQUE_SCENE, |app| *app = App::unidentified_unique_scene()),
    (IDENTIFIED_UNIQUE_SCENE, |app| *app = App::identified_unique_scene()),
    (POE2_UNIDENTIFIED_UNIQUE_SCENE, |app| *app = App::poe2_unidentified_unique_scene()),
    (POE2_IDENTIFIED_UNIQUE_SCENE, |app| *app = App::poe2_identified_unique_scene()),
    // The port's Inscribed Ultimatum check, the item check's other port-only card.
    ("ultimatum-check-survive-currency", |app| *app = App::ultimatum_check_scene("survive-currency")),
    ("ultimatum-check-altar-currency", |app| *app = App::ultimatum_check_scene("altar-currency")),
    // The item check (`WidgetItemCheck.vue`): the map check for every PoE1 map case, and the
    // item info for a rare, a unique, a gem and a weapon.
    ("map-check-real-map-rare-t16-max-res", |app| app.load_item_check("real-map-rare-t16-max-res")),
    ("map-check-real-map-blighted-corrupted", |app| app.load_item_check("real-map-blighted-corrupted")),
    ("map-check-real-map-valdo-foil", |app| app.load_item_check("real-map-valdo-foil")),
    ("map-check-map-normal-t16", |app| app.load_item_check("map-normal-t16")),
    ("map-check-map-rare-t16-corrupted", |app| app.load_item_check("map-rare-t16-corrupted")),
    ("item-check-adv-rare-ring-mirrored-catalyst", |app| app.load_item_check("adv-rare-ring-mirrored-catalyst")),
    ("item-check-adv-unique-timeless-jewel", |app| app.load_item_check("adv-unique-timeless-jewel")),
    ("item-check-gem-support-empower", |app| app.load_item_check("gem-support-empower")),
    ("item-check-adv-rare-sword-cannot-use", |app| app.load_item_check("adv-rare-sword-cannot-use")),
    // PoE2 (`tools/golden/screens/cases.mjs`'s `poe2` cases), plus its not-an-item text.
    ("poe2-currency-djinn-barya", |app| app.load_poe2("currency-djinn-barya")),
    // The harness clicks Search for these two, as it does for PoE1's rare and map.
    ("poe2-ee2-rare-item", |app| app.load_and_search_poe2("ee2-rare-item")),
    // The PoE2 counterpart of the rate-limited scene above (`/trade2/search/poe2/...`).
    ("poe2-ee2-rare-item-rate-limited", |app| app.load_and_search_rate_limited_poe2("ee2-rare-item")),
    ("poe2-ee2-unique-item", |app| app.load_poe2("ee2-unique-item")),
    ("poe2-ee2-rare-map", |app| app.load_and_search_poe2("ee2-rare-map")),
    ("poe2-error-not-an-item", |app| app.load_poe2("error-not-an-item")),
    // EE2's item check: the waystones (map check) and a slightly priced rare, a unique and an
    // uncut gem (item info).
    ("poe2-map-check-ee2-rare-map", |app| app.load_item_check_poe2("ee2-rare-map")),
    ("poe2-map-check-ee2-rare-map-fake-all-props", |app| app.load_item_check_poe2("ee2-rare-map-fake-all-props")),
    ("poe2-item-check-note-rare-bow", |app| app.load_item_check_poe2("note-rare-bow")),
    ("poe2-item-check-ee2-unique-item", |app| app.load_item_check_poe2("ee2-unique-item")),
    ("poe2-item-check-ee2-uncut-skill-gem", |app| app.load_item_check_poe2("ee2-uncut-skill-gem")),
    // The overlay widgets (`tools/golden/screens/widgets.mjs`): the menu, the stopwatch, the
    // image strip and the delve grid, for both games. A scene is the widget's own card, which is
    // what their screenshots crop.
    ("widget-menu", |app| app.show_widget(GameId::Poe1, widgets::Kind::Menu)),
    ("widget-stopwatch", |app| app.show_widget(GameId::Poe1, widgets::Kind::Stopwatch)),
    ("widget-image-strip", |app| app.show_widget(GameId::Poe1, widgets::Kind::ImageStrip)),
    ("widget-delve-grid", |app| app.show_widget(GameId::Poe1, widgets::Kind::DelveGrid)),
    ("poe2-widget-menu", |app| app.show_widget(GameId::Poe2, widgets::Kind::Menu)),
    ("poe2-widget-stopwatch", |app| app.show_widget(GameId::Poe2, widgets::Kind::Stopwatch)),
    ("poe2-widget-image-strip", |app| app.show_widget(GameId::Poe2, widgets::Kind::ImageStrip)),
    ("poe2-widget-delve-grid", |app| app.show_widget(GameId::Poe2, widgets::Kind::DelveGrid)),
    // The two widgets that are config lists rather than chrome: the stash searches ("Map
    // rolling" and "Dump sorting" come from `defaultConfig()`) and the item search, opened on the
    // query its screenshot types (`tools/golden/screens/widgets.mjs`). APT's data has no
    // alt-quality gems at this pin, so its item search shows a replica instead.
    ("widget-item-search", |app| {
        app.show_widget(GameId::Poe1, widgets::Kind::ItemSearch);
        app.item_search(|state| {
            state.set_tab(widgets::item_search::Tab::Replica);
            state.set_query("headhunter");
            // Star the match and search again, as the design's mock shows one starred item
            // beside its results.
            state.select(0);
            state.set_query("headhunter");
        });
    }),
    ("widget-stash-search", |app| app.show_widget(GameId::Poe1, widgets::Kind::StashSearch)),
    ("poe2-widget-item-search", |app| {
        app.show_widget(GameId::Poe2, widgets::Kind::ItemSearch);
        app.item_search(|state| {
            state.set_tab(widgets::item_search::Tab::Unique);
            state.set_query("Mageblood");
            state.select(0);
            state.set_query("mage");
        });
    }),
    ("poe2-widget-stash-search", |app| app.show_widget(GameId::Poe2, widgets::Kind::StashSearch)),
    // EE2's experience tracker: the first client-log-driven widget, fed the scene's fixed
    // level 72 / area 80 state ([`widgets::xp_tracker::scene_state`]).
    ("poe2-widget-xp-tracker", |app| app.show_widget(GameId::Poe2, widgets::Kind::XpTracker)),
    // The quick-math bar (issue #6): a spot for trade maths, with the issue's own example,
    // an empty bar and a division by zero. The mock's history row is seeded by submitting its
    // own expression first. The live shell opens it at the cursor with `quickMathKey` and
    // copies the entered value; these scenes draw it alone.
    ("quick-math", |app| {
        app.quick_math.open();
        app.quick_math.set_input("2737 / 20");
        app.quick_math.submit();
        app.quick_math.take_copied();
        app.quick_math.open();
        app.quick_math.set_input("1.5k / 3 + (20 - 2.5) * 4");
    }),
    ("quick-math-empty", |app| app.quick_math.open()),
    ("quick-math-error", |app| {
        app.quick_math.open();
        app.quick_math.set_input("5 / 0");
    }),
    // The settings window, one scene per menu page, for both games.
    ("settings-poe1-hotkeys", |app| app.settings_page(GameId::Poe1, Page::Hotkeys)),
    ("settings-poe1-chat", |app| app.settings_page(GameId::Poe1, Page::Chat)),
    ("settings-poe1-general", |app| app.settings_page(GameId::Poe1, Page::General)),
    ("settings-poe1-price-check", |app| app.settings_page(GameId::Poe1, Page::PriceCheck)),
    ("settings-poe1-maps", |app| app.settings_page(GameId::Poe1, Page::Maps)),
    ("settings-poe1-ultimatum", |app| {
        app.settings_page(GameId::Poe1, Page::Ultimatum);
        // The page lists the decisions the item check's scenes mark, since no config ships any.
        if let Some(settings) = app.settings.as_mut()
            && let Some(widget) = crate::settings::widget_mut(&mut settings.config, "item-check")
        {
            widget["ultimatum"] = wraex_core::js::json_value(&ultimatum_scene_decisions("survive-currency"));
        }
    }),
    ("settings-poe1-item-check", |app| app.settings_page(GameId::Poe1, Page::ItemCheck)),
    ("settings-poe1-debug", |app| app.settings_page(GameId::Poe1, Page::Debug)),
    ("settings-poe1-about", |app| app.settings_page(GameId::Poe1, Page::About)),
    // The About page once a newer release is downloaded and verified: the "Install now"
    // button asks the shell to restart into it (`settings-poe1-about` plus that state).
    ("settings-poe1-about-ready", |app| {
        app.settings_update_ready(GameId::Poe1, Page::About, READY_VERSION);
    }),
    ("settings-poe2-hotkeys", |app| app.settings_page(GameId::Poe2, Page::Hotkeys)),
    ("settings-poe2-chat", |app| app.settings_page(GameId::Poe2, Page::Chat)),
    ("settings-poe2-general", |app| app.settings_page(GameId::Poe2, Page::General)),
    ("settings-poe2-price-check", |app| app.settings_page(GameId::Poe2, Page::PriceCheck)),
    ("settings-poe2-maps", |app| app.settings_page(GameId::Poe2, Page::Maps)),
    ("settings-poe2-item-check", |app| app.settings_page(GameId::Poe2, Page::ItemCheck)),
    ("settings-poe2-leveling", |app| app.settings_page(GameId::Poe2, Page::Leveling)),
    ("settings-poe2-debug", |app| app.settings_page(GameId::Poe2, Page::Debug)),
    ("settings-poe2-about", |app| app.settings_page(GameId::Poe2, Page::About)),
];

/// The fixture corpus a scene loads (`tools/golden/corpus/poe1/<slug>.txt`).
#[expect(
    clippy::expect_used,
    reason = "a corpus case is a checked-in fixture; a scene without one is a development error"
)]
pub fn corpus(slug: &str) -> String {
    let path = format!("{CORPUS}/{slug}.txt");
    std::fs::read_to_string(&path).expect("read the scene's corpus case")
}

const CORPUS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../tools/golden/corpus/poe1");

/// The PoE2 fixture corpus (`tools/golden/corpus/poe2/<slug>.txt`).
#[expect(
    clippy::expect_used,
    reason = "a corpus case is a checked-in fixture; a scene without one is a development error"
)]
pub fn corpus_poe2(slug: &str) -> String {
    let path = format!("{CORPUS_POE2}/{slug}.txt");
    std::fs::read_to_string(&path).expect("read the scene's corpus case")
}

const CORPUS_POE2: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../tools/golden/corpus/poe2");

/// A `settings-poe1-maps` style scene slug: the game and the page. `-ready` marks the About
/// page's downloaded-update state (`settings-poe1-about-ready`), which is the same window.
pub fn settings_scene(slug: &str) -> Option<(GameId, Page)> {
    let rest = slug.strip_prefix("settings-")?;
    let rest = rest.strip_suffix("-ready").unwrap_or(rest);
    let (game, page) = rest.split_once('-')?;
    let game = match game {
        "poe1" => GameId::Poe1,
        "poe2" => GameId::Poe2,
        _ => return None,
    };
    Some((game, Page::from_slug(page)?))
}

/// The window size a `--scene` renders at.
///
/// A settings scene is the settings window: upstream's `.window` is at most 50 rem wide and
/// 38 rem tall (`settings::WIDTH`/`HEIGHT`), so it renders at that size and needs no `--size`.
/// A quick-math scene is the bar's own card. A price check keeps the price-check window's size,
/// and an explicit `--size` still wins.
pub fn scene_size(scene: Option<&str>) -> (f32, f32) {
    if scene == Some(ui::ds::kit::SCENE) {
        return ui::ds::kit::SIZE;
    }
    // The redesigned item check cards render at their mocks' frame
    // (`docs/design/screens/02-item-check.html`, `03-map-check.html`, `04-ultimatum.html`).
    if let Some(scene) = scene {
        if scene.starts_with("item-check-") || scene.starts_with("poe2-item-check-") {
            return (600.0, 460.0);
        }
        if scene.starts_with("map-check-") || scene.starts_with("poe2-map-check-") {
            return (600.0, 600.0);
        }
        if scene.starts_with("ultimatum-check-") {
            return (600.0, 780.0);
        }
    }
    if scene.is_some_and(is_quick_math_scene) {
        return (quick_math::WIDTH, quick_math::HEIGHT);
    }
    if let Some((game, kind)) = scene.and_then(widgets::scene) {
        return widgets::scene_size(game, kind);
    }
    match scene.and_then(settings_scene) {
        Some(_) => (settings::WIDTH, settings::HEIGHT),
        None => scene.and_then(price_check_scene_size).unwrap_or((WIDTH, HEIGHT)),
    }
}

/// The size a price-check scene renders at: the design's 560 pt card on the mock's 640 pt
/// backdrop, for both games.
fn price_check_scene_size(slug: &str) -> Option<(f32, f32)> {
    // The item check, the map check and the Ultimatum inspector have their own sizes; a
    // settings page, a widget and the design kit are ruled out by the caller.
    let other = ["map-check-", "item-check-", "ultimatum-check-", "poe2-map-check-", "poe2-item-check-"];
    if other.iter().any(|prefix| slug.starts_with(prefix)) {
        return None;
    }
    Some(if slug.starts_with("poe2-") { poe2::price_check::SCENE_SIZE } else { poe1::price_check::SCENE_SIZE })
}

/// Whether `slug` names the quick-math bar or one of its states.
fn is_quick_math_scene(slug: &str) -> bool {
    slug == quick_math::WM_TYPE || slug.starts_with("quick-math-")
}

/// `--self-test`: the smoke test of a freshly installed executable, which checks that its
/// assets came with it. Touches no config, log, window or network.
fn self_test() -> std::process::ExitCode {
    let assets = wraex_core::assets::Assets::get();
    match assets.path("poe1/icon.png") {
        Some(icon) if icon.is_file() => {
            _ = writeln!(std::io::stdout(), "wraex {}: ok", env!("CARGO_PKG_VERSION"));
            std::process::ExitCode::SUCCESS
        }
        Some(icon) => {
            _ = writeln!(std::io::stderr(), "wraex {}: missing {}", env!("CARGO_PKG_VERSION"), icon.display());
            std::process::ExitCode::FAILURE
        }
        None => {
            _ = writeln!(std::io::stderr(), "wraex {}: no assets directory", env!("CARGO_PKG_VERSION"));
            std::process::ExitCode::FAILURE
        }
    }
}

/// `--install-update`: the helper copy that replaces the running app once it has quit.
/// Also before Rune parses anything, and touches no config, log, window or network.
fn install_update(arguments: &[String]) -> std::process::ExitCode {
    let Some(plan) = wraex_core::updates::install::parse_helper_args(arguments) else {
        // A helper invoked without a complete plan is a bug, not an install.
        return std::process::ExitCode::from(2);
    };
    match wraex_platform::updater::run_helper(&plan) {
        wraex_core::updates::install::Outcome::Installed => std::process::ExitCode::SUCCESS,
        wraex_core::updates::install::Outcome::RolledBack { reason } => {
            _ = writeln!(std::io::stderr(), "wraex: update rolled back: {reason}");
            std::process::ExitCode::FAILURE
        }
        wraex_core::updates::install::Outcome::NotStarted { reason } => {
            _ = writeln!(std::io::stderr(), "wraex: update not started: {reason}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Runs the app: a window, or a headless render with Rune's `--snap`/`--scene`/`--tree`.
pub fn main() -> std::process::ExitCode {
    // The self-updater's two modes run before Rune parses anything: `--self-test` is the
    // smoke test of a freshly installed executable; `--install-update` is the helper copy.
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.iter().any(|arg| arg == "--self-test") {
        return self_test();
    }
    if arguments.iter().any(|arg| arg == "--install-update") {
        return install_update(&arguments);
    }
    // Read `--game` and `--scene` before the window exists: the game picks the config and the
    // data, and a settings scene is a window of its own size. Rune parses the same flags again
    // when it builds the window.
    let args = rune::tooling::Args::parse();
    let game = shell::game_from_args(&arguments);
    let live = !rune::is_headless() && args.scene.is_none();
    // Rune's Win32 windows present only the rectangles a frame changed (`Present1` dirty
    // rectangles). On the transparent overlay that left earlier frames on screen: the previous
    // card beside the next, the widget menu where it had been. `RUNE_WHOLE_FRAMES=1` (Rune's
    // own switch, read once when its first window draws) presents every frame whole; the
    // overlay's few cards make that cheap. A value the user set is kept.
    if live && cfg!(target_os = "windows") && std::env::var_os("RUNE_WHOLE_FRAMES").is_none() {
        // SAFETY: `main` runs this before Rune, the log or any worker starts a thread, so no
        // other thread can read the environment while it changes.
        #[expect(unsafe_code, reason = "`std::env::set_var` is unsafe before any thread starts; see SAFETY")]
        unsafe {
            std::env::set_var("RUNE_WHOLE_FRAMES", "1");
        };
    }
    // Acquire before log rotation, settings import or any global shortcut registration.
    let _owner = if live {
        let config = settings::config_path(game).unwrap_or_else(|| settings::temp_store(game).path().to_owned());
        match instance::acquire(&config) {
            Ok(Some(owner)) => Some(owner),
            Ok(None) => {
                #[expect(clippy::use_debug, reason = "the startup message names the game variant, as its `Debug` does")]
                let result = writeln!(std::io::stderr(), "wraex: {game:?} already has a live instance");
                drop(result);
                return std::process::ExitCode::SUCCESS;
            }
            Err(error) => {
                #[expect(clippy::use_debug, reason = "the startup message names the game variant, as its `Debug` does")]
                let result = writeln!(std::io::stderr(), "wraex: cannot lock the {game:?} instance: {error}");
                drop(result);
                return std::process::ExitCode::SUCCESS;
            }
        }
    } else {
        None
    };
    // A live run also logs to `wraex.log` beside its settings (`wraex_platform::log`), so a
    // run started without a console still leaves its log, panics included.
    if live && let Some(app_data) = settings::app_data_dir() {
        let path = settings::config_path_in(game, &app_data).with_file_name("wraex.log");
        if let Some(path) = wraex_platform::log::init(&path) {
            wraex_platform::log!("wraex {}: logging to {}", env!("CARGO_PKG_VERSION"), path.display());
        }
    }
    // Where the data, images and tray icon come from: the packaged `assets/` directory, or
    // the reference checkouts in development (`wraex_core::assets`). Resolved here, once.
    wraex_platform::log!("wraex: assets {}", wraex_core::assets::Assets::get().summary());
    // A live run is the app proper: tray, hotkeys, a window on demand. Everything else — a
    // scene, a snapshot, a scripted run — is the port's screenshot mode, unchanged.
    if live {
        shell::run(game);
        return std::process::ExitCode::SUCCESS;
    }
    let _ = game;
    let size = scene_size(args.scene.as_deref());
    rune::run(AppSpec::<App> {
        scenes: SCENES,
        fonts: theme::FONTS,
        families: theme::FAMILIES,
        // A live search's answer lands from a worker thread; the waker runs `poll`, which
        // applies it and redraws. Replay answers land in the handler, so `poll` is idle.
        setup: Some(App::set_waker),
        poll: Some(App::poll_with),
        // The window is exactly the widget: the price check is a fixed 28.75 rem wide, so the
        // window must not shrink past it. (As an overlay it won't be resizable at all.)
        min_size: Some(size),
        ..AppSpec::new("Wraex", size, App::default, view)
    });
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
#[path = "widgets/tests.rs"]
mod widget_tests;

#[cfg(test)]
mod tests {
    use rune::runtime::ElementInfo;
    use rune::text::TextSystem;
    use rune::{Env, Runtime};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// The presses a test card's handler took (the `on_press` handlers are `'static` fns, so the
    /// counter cannot live in the closure). One per test, because the tests run in parallel.
    static TWO_CARD_PRESSES: AtomicUsize = AtomicUsize::new(0);
    static ONE_CARD_PRESSES: AtomicUsize = AtomicUsize::new(0);

    /// Two big cards, one at each own offset: what a live overlay's root looks like.
    fn two_card_overlay(_app: &App, _cx: &mut Cx<App>) -> El {
        let cards = vec![
            shell::Card {
                shown: shell::Shown::Widget("menu".to_owned()),
                wm_id: Some(1),
                offset: (100.0, 50.0),
                width: Some(200.0),
                height: Some(100.0),
            },
            shell::Card {
                shown: shell::Shown::Widget("stash-search".to_owned()),
                wm_id: Some(4),
                offset: (10.0, 220.0),
                width: Some(100.0),
                height: Some(60.0),
            },
        ];
        shell::overlay_root(cards, true, |card| {
            rune::el().key(format!("{}-body", card.key())).w_full().h_full().fill(theme::gray(800)).on_press(
                |_app: &mut App| {
                    TWO_CARD_PRESSES.fetch_add(1, Ordering::Relaxed);
                },
            )
        })
    }

    /// One card that is only as large as its content: `Widget.vue`'s cards are content-sized.
    fn one_content_sized_card(_app: &App, _cx: &mut Cx<App>) -> El {
        let card = shell::Card {
            shown: shell::Shown::Widget("menu".to_owned()),
            wm_id: Some(1),
            offset: (20.0, 30.0),
            width: None,
            height: None,
        };
        shell::overlay_root(vec![card], true, |_card| {
            rune::col().key("content-sized").w(80.0).h(40.0).fill(theme::gray(900)).on_press(|_app: &mut App| {
                ONE_CARD_PRESSES.fetch_add(1, Ordering::Relaxed);
            })
        })
    }

    fn runtime(slug: &str) -> Runtime<App> {
        // A `settings-<game>-<page>` scene opens the settings window; a `poe2-` scene opens
        // PoE2's window on its own corpus (`poe2-ee2-rare-item` →
        // `corpus/poe2/ee2-rare-item.txt`); everything else is PoE1's, as before.
        let size = scene_size(Some(slug));
        if slug == ui::ds::kit::SCENE {
            let mut app = App::replay(SCENES[0].0);
            app.design_kit = true;
            return runtime_app(app, size);
        }
        if is_quick_math_scene(slug) {
            let mut app = App::replay(SCENES[0].0);
            let (_, setup) = SCENES.iter().find(|(name, _)| *name == slug).expect("a quick-math scene");
            setup(&mut app);
            return runtime_app(app, size);
        }
        // The rate-limited scenes: the same windows with the search limit full, so the
        // error box is up instead of the listings.
        if slug == "adv-rare-ring-mirrored-catalyst-rate-limited" {
            let mut app = App::replay("adv-rare-ring-mirrored-catalyst");
            app.load_and_search_rate_limited("adv-rare-ring-mirrored-catalyst");
            return runtime_app(app, size);
        }
        if slug == "poe2-ee2-rare-item-rate-limited" {
            let mut app = App::with_mode_poe2(&corpus_poe2("ee2-rare-item"), Mode::Replay);
            app.load_and_search_rate_limited_poe2("ee2-rare-item");
            return runtime_app(app, size);
        }
        if let Some((game, kind)) = widgets::scene(slug) {
            return runtime_app(App::widgets_scene(game, kind), size);
        }
        if let Some((game, page)) = settings_scene(slug) {
            let mut app = App::settings_scene(game, page);
            if slug.ends_with("-ready") {
                // The `-ready` variant: the same page with a verified download behind it.
                if let Some(settings) = &mut app.settings {
                    settings.update = UpdateInfo::UpdateDownloaded { version: READY_VERSION.to_owned() };
                }
            }
            return runtime_app(app, size);
        }
        if let Some(case) = slug.strip_prefix("poe2-map-check-").or_else(|| slug.strip_prefix("poe2-item-check-")) {
            return runtime_app(App::item_check_scene(GameId::Poe2, case), size);
        }
        if let Some(case) = slug.strip_prefix("ultimatum-check-") {
            return runtime_app(App::ultimatum_check_scene(case), size);
        }
        if let Some(case) = slug.strip_prefix("map-check-").or_else(|| slug.strip_prefix("item-check-")) {
            return runtime_app(App::item_check_scene(GameId::Poe1, case), size);
        }
        if slug == ULTIMATUM_SCENE {
            return runtime_app(App::ultimatum_scene(), size);
        }
        if slug == UNIDENTIFIED_UNIQUE_SCENE {
            return runtime_app(App::unidentified_unique_scene(), size);
        }
        if slug == IDENTIFIED_UNIQUE_SCENE {
            return runtime_app(App::identified_unique_scene(), size);
        }
        if slug == POE2_UNIDENTIFIED_UNIQUE_SCENE {
            return runtime_app(App::poe2_unidentified_unique_scene(), size);
        }
        if slug == POE2_IDENTIFIED_UNIQUE_SCENE {
            return runtime_app(App::poe2_identified_unique_scene(), size);
        }
        slug.strip_prefix("poe2-").map_or_else(
            || runtime_app(App::replay(slug), size),
            |case| runtime_app(App::with_mode_poe2(&corpus_poe2(case), Mode::Replay), size),
        )
    }

    /// A `map-check-<case>` / `item-check-<case>` / `ultimatum-check-<case>` scene (with either
    /// game's prefix).
    fn is_item_check_scene(slug: &str) -> bool {
        ["map-check-", "item-check-", "ultimatum-check-"].iter().any(|prefix| slug.starts_with(prefix))
            || ["poe2-map-check-", "poe2-item-check-"].iter().any(|prefix| slug.starts_with(prefix))
    }

    fn runtime_app(app: App, size: (f32, f32)) -> Runtime<App> {
        let text = TextSystem::new(theme::FONTS, theme::FAMILIES);
        let mut runtime = Runtime::with_text(app, view, size, Env::new(true, 1.0), text);
        // `AppSpec::poll` in a window; the tests drive frames themselves.
        runtime.poll = Some(|app: &mut App, clock: f64, _tx: &mut rune::Tx| app.poll(clock));
        // The live window hands keys its controls did not take to `App::on_key`: the overlay
        // key, the price-check card's Escape/Enter/Ctrl keys and the open item check's keys.
        runtime.on_key = Some(App::on_key);
        runtime.frame(0.0);
        runtime
    }

    fn element<'a>(elements: &'a [ElementInfo], key: &str) -> Option<&'a ElementInfo> {
        elements.iter().find(|element| element.key.as_deref() == Some(key))
    }

    fn text_of(runtime: &Runtime<App>, key: &str) -> Option<String> {
        let elements = runtime.elements();
        element(&elements, key)?.text.clone()
    }

    /// `fixtures/<game>/<case>/item-check.json`: what the reference's item check opens and sends.
    #[derive(serde::Deserialize)]
    struct ItemCheckFixture {
        similar: SimilarAction,
        wiki: String,
        poedb: String,
        #[serde(rename = "craftOfExile")]
        craft_of_exile: String,
    }

    /// `similar`: the stash search the item check sends.
    #[derive(serde::Deserialize)]
    struct SimilarAction {
        name: String,
        payload: StashPayload,
    }

    /// The `user-action` [`SimilarAction`] payload.
    #[derive(serde::Deserialize)]
    struct StashPayload {
        text: String,
    }

    fn item_check_fixture(game: &str, case: &str) -> ItemCheckFixture {
        let path = format!("{}/../../../fixtures/{game}/{case}/item-check.json", env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {path}: {e}"))
    }

    /// Let animated values (a decision row's colour) land: the first frame only starts them.
    fn settle(runtime: &mut Runtime<App>) {
        for _ in 0..40 {
            runtime.frame(1.0 / 60.0);
        }
    }

    /// One key press through the window's `App::on_key`, then the frame it lands in.
    fn press_key(runtime: &mut Runtime<App>, key: rune::Key) {
        runtime.key(rune::KeyEvent { key, mods: rune::Mods::default() });
        runtime.frame(1.0 / 60.0);
    }

    /// The text the window copied, from Rune's clipboard request.
    fn copied(runtime: &mut Runtime<App>) -> String {
        let copy = runtime.copy_request.take().expect("a clipboard write");
        copy.content().text().to_owned()
    }

    fn click(runtime: &mut Runtime<App>, key: &str) {
        let (x, y) = runtime.find(key).unwrap_or_else(|| panic!("no element keyed `{key}`"));
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
    }

    /// Focus a text field, select its contents and paste `text` over them.
    fn replace_input(runtime: &mut Runtime<App>, key: &str, text: &str) {
        click(runtime, key);
        runtime.key(rune::KeyEvent { key: rune::Key::Command('a'), mods: rune::Mods::default() });
        runtime.frame(1.0 / 60.0);
        runtime.paste(text);
        runtime.frame(1.0 / 60.0);
    }

    /// The window frame, in every scene: none of them draws a title bar now, since every screen
    /// is one of the redesign's cards with its own header.
    #[test]
    fn every_scene_draws_its_own_frame() {
        // With no `--scene`, the window opens on the first scene.
        assert!(App::replay(SCENES[0].0).price_check.item.is_ok());
        for (slug, _) in SCENES {
            let runtime = runtime(slug);
            assert!(runtime.find("titlebar").is_none(), "{slug}: no title bar");
            if slug.starts_with("settings-") {
                // The design's settings window is one card with its own sidebar.
                assert!(runtime.find("settings-window").is_some(), "{slug}: the card");
                assert_eq!(text_of(&runtime, "settings-menu-title-text").as_deref(), Some("Settings"), "{slug}");
            } else if !is_item_check_scene(slug)
                && !is_quick_math_scene(slug)
                && widgets::scene(slug).is_none()
                && *slug != ui::ds::kit::SCENE
            {
                // The price check, in both games: its header replaces the title bar, and the
                // close button lives in that header. The item check, quick math, the overlay
                // widgets and the design kit are cards with nothing more to check here.
                assert!(runtime.find("price-check-header").is_some(), "{slug}: the card header");
                assert!(runtime.find("titlebar-close").is_some(), "{slug}: close button");
            }
            assert!(!runtime.elements().is_empty());
        }
    }

    /// A settings scene renders in the settings window's own size, so `--snap --scene
    /// settings-…` needs no `--size`; a price-check scene keeps the price-check window's.
    #[test]
    fn a_settings_scene_is_as_large_as_the_settings_window() {
        assert_eq!(settings::WIDTH.to_bits(), 920.0_f32.to_bits(), "the design's window width");
        assert_eq!(settings::HEIGHT.to_bits(), 620.0_f32.to_bits(), "the design's window height");
        assert_eq!(scene_size(Some("settings-poe1-hotkeys")), (settings::WIDTH, settings::HEIGHT));
        assert_eq!(scene_size(Some("settings-poe2-about")), (settings::WIDTH, settings::HEIGHT));
        assert_eq!(scene_size(Some("settings-poe1-about-ready")), (settings::WIDTH, settings::HEIGHT));
        assert_eq!(scene_size(Some("currency-divine-orb")), poe1::price_check::SCENE_SIZE);
        assert_eq!(scene_size(None), (WIDTH, HEIGHT));

        // The window fills the scene, which is what `--size 900x700` used to centre in a
        // larger canvas.
        let runtime = runtime("settings-poe1-hotkeys");
        let elements = runtime.elements();
        let window = element(&elements, "settings-window").expect("the settings window");
        assert_eq!(
            [window.rect[2].to_bits(), window.rect[3].to_bits()],
            [900.0_f32.to_bits(), 600.0_f32.to_bits()],
            "the design's card inside the 920×620 window"
        );
        assert_eq!([window.rect[0], window.rect[1]], [10.0, 10.0], "centred in the backdrop");
    }

    /// `settings-poe1-about-ready`: the About page draws the downloaded state, and its
    /// "Install now" only records the request — a scene has no shell to install it.
    #[test]
    fn the_about_page_offers_a_ready_update() {
        let mut runtime = runtime("settings-poe1-about-ready");
        assert_eq!(text_of(&runtime, "about-update-name").as_deref(), Some("Update ready: 0.3.0"));
        assert_eq!(
            text_of(&runtime, "about-update-state").as_deref(),
            Some("It installs automatically when you quit.")
        );
        assert_eq!(text_of(&runtime, "about-install-label").as_deref(), Some("Install now"));

        click(&mut runtime, "about-update-action");
        let settings = runtime.state.settings.as_ref().expect("the settings window");
        assert!(settings.requests.install, "the button asks the shell to install");
        assert!(settings.open, "a scene cannot quit");
    }

    /// A stackable currency: it searches straight away (`filters.preset_bulk`), so the
    /// exchange table stands in for the Search row.
    #[test]
    fn the_divine_orb_shows_its_exchange_table() {
        let runtime = runtime("currency-divine-orb");
        assert_eq!(text_of(&runtime, "filter-name-text").as_deref(), Some("Divine Orb"));
        // The header's subtitle is the item class, its level and its corruption state.
        assert_eq!(text_of(&runtime, "price-check-class").as_deref(), Some("Currency"));
        // `PriceTrend.vue`: poe.ninja's 890.9 chaos, rounded for the row, with its graph.
        assert_eq!(text_of(&runtime, "trend-caption").as_deref(), Some("poe.ninja estimate"));
        assert_eq!(text_of(&runtime, "trend-price").as_deref(), Some("891"));
        assert_eq!(text_of(&runtime, "trend-per-name").as_deref(), Some("Divine Orb"));
        assert_eq!(text_of(&runtime, "trend-change").as_deref(), Some("6\u{2009}%"));
        assert_eq!(text_of(&runtime, "trend-change-label").as_deref(), Some("Last 7 days"));
        assert!(runtime.find("trend-sparkline-chart").is_some(), "the 7-day sparkline");
        assert!(runtime.find("search-label").is_none(), "no Search button once `doSearch`");
        // The toolbar counts the offers of the currency the search asked for, chaos first.
        assert_eq!(text_of(&runtime, "trade-matched-label").as_deref(), Some("offers"));
        assert_eq!(text_of(&runtime, "trade-matched-total").as_deref(), Some("9"));
        // The recorded exchange answer's first and last offers, cheapest first.
        assert_eq!(text_of(&runtime, "bulk-0-price").as_deref(), Some("800"));
        assert_eq!(text_of(&runtime, "bulk-0-per").as_deref(), Some("per 1"));
        assert_eq!(text_of(&runtime, "bulk-0-date").as_deref(), Some("2 hr. ago"));
        // `useMarketRatioFinder`'s row sits at its price: 890.9 chaos per divine, between
        // the 880 and 900 chaos offers.
        assert_eq!(text_of(&runtime, "bulk-3-market-ratio").as_deref(), Some("Market Ratio"));
        assert_eq!(text_of(&runtime, "bulk-3-price").as_deref(), Some("890.9"));
        assert_eq!(text_of(&runtime, "bulk-4-price").as_deref(), Some("900"));
        assert_eq!(text_of(&runtime, "bulk-9-price").as_deref(), Some("1800"));
        assert!(runtime.find("bulk-10-price").is_none(), "the rest of the table is empty");
        // `StackValue.vue`: the stack on screen, and one full stack of twenty.
        assert_eq!(text_of(&runtime, "stack-value-have-price").as_deref(), Some("2673 chaos"));
        assert_eq!(text_of(&runtime, "stack-value-stack-price").as_deref(), Some("17818 chaos"));
        // Each reading takes half the box (`w-1/2`), so the wide gap is the left half's
        // leftover; and the arrow keeps a space's width on both sides (`px-1` + the template's
        // spaces), so the price is not glued to the amount.
        let elements = runtime.elements();
        let box_ = element(&elements, "stack-value").expect("the box");
        let have = element(&elements, "stack-value-have").expect("the left half");
        let stack = element(&elements, "stack-value-stack").expect("the right half");
        assert_eq!(have.rect[2], stack.rect[2], "two equal halves");
        assert!(stack.rect[0] >= box_.rect[0] + box_.rect[2] / 2.0, "{:?} vs {:?}", stack.rect, box_.rect);
        let amount = element(&elements, "stack-value-have-amount").expect("the amount");
        let price = element(&elements, "stack-value-have-price").expect("the price");
        let gap = price.rect[0] - (amount.rect[0] + amount.rect[2]);
        assert!(gap >= 20.0, "the arrow needs its 8 pt on each side, not {gap} pt");
        // The footer names the stack the item text carries.
        assert_eq!(text_of(&runtime, "price-check-stack-size").as_deref(), Some("Stack size 3"));
    }

    /// The item listings: Down and Up move the selected row, a press selects one, and Enter
    /// copies that listing's whisper. The footer reports the copy until the clock runs on.
    #[test]
    fn the_listings_select_with_the_arrows_and_enter_copies_the_whisper() {
        let mut runtime = runtime("adv-rare-ring-mirrored-catalyst");
        click(&mut runtime, "search");
        assert_eq!(runtime.state.price_check.selected, 0, "the first row starts selected");
        press_key(&mut runtime, rune::Key::Down);
        assert_eq!(runtime.state.price_check.selected, 1);
        press_key(&mut runtime, rune::Key::Up);
        assert_eq!(runtime.state.price_check.selected, 0);
        press_key(&mut runtime, rune::Key::Up);
        assert_eq!(runtime.state.price_check.selected, 0, "the first row is the top");

        click(&mut runtime, "listing-row-3");
        assert_eq!(runtime.state.price_check.selected, 3, "a press selects the row");
        press_key(&mut runtime, rune::Key::Enter);
        let whisper = copied(&mut runtime);
        assert!(whisper.starts_with('@'), "{whisper}");
        assert!(whisper.contains("Hi, I would like to buy your"), "{whisper}");
        assert!(whisper.contains("in Standard"), "{whisper}");
        assert_eq!(text_of(&runtime, "price-check-status").as_deref(), Some("Copied"));
        runtime.frame(2.0);
        assert!(runtime.find("price-check-status").is_none(), "the status is brief");
    }

    /// The bulk table: the selected offer's whisper is the bulk exchange's (`for my N chaos`).
    #[test]
    fn the_bulk_rows_select_and_enter_copies_an_offer() {
        let mut runtime = runtime("currency-divine-orb");
        assert_eq!(runtime.state.price_check.selected, 0);
        press_key(&mut runtime, rune::Key::Down);
        assert_eq!(runtime.state.price_check.selected, 1);
        click(&mut runtime, "listing-row-0");
        press_key(&mut runtime, rune::Key::Enter);
        let whisper = copied(&mut runtime);
        assert!(whisper.contains("for my 800 Chaos Orb"), "{whisper}");
        assert!(whisper.contains("in Standard"), "{whisper}");
        // The market ratio is poe.ninja's price, not a seller's: Enter there copies nothing.
        runtime.state.price_check.select_row(3);
        press_key(&mut runtime, rune::Key::Enter);
        assert!(runtime.copy_request.is_none(), "no seller to whisper");
    }

    /// The footer hints are bound to their keys: `Copy whisper` copies, `Actions` asks for the
    /// action list, and Escape closes the card as the close button does.
    #[test]
    fn the_price_check_footer_and_escape_drive_the_card() {
        let mut runtime = runtime("currency-divine-orb");
        click(&mut runtime, "price-check-copy");
        assert!(copied(&mut runtime).contains("Hi, I would like to buy your"));
        click(&mut runtime, "price-check-actions");
        assert!(runtime.state.price_check.actions_open);
        press_key(&mut runtime, rune::Key::Command('k'));
        assert!(runtime.state.price_check.actions_open);

        press_key(&mut runtime, rune::Key::Escape);
        assert!(!runtime.state.price_check.open, "Escape closes it");
        assert!(runtime.find("price-check-header").is_none());
    }

    /// The unidentified-unique picker (`UnidentifiedResolver.vue`): the window asks which
    /// unique the base type is, and a press on a candidate is `handleIdentification` — the
    /// item becomes that unique and the normal check replaces the picker.
    #[test]
    fn the_unidentified_unique_picker_identifies_the_item() {
        let mut runtime = runtime(UNIDENTIFIED_UNIQUE_SCENE);
        assert_eq!(
            text_of(&runtime, "unique-picker-note").as_deref(),
            Some("You are trying to price check unidentified Unique item with base type \"Ruby Ring\". Which one?")
        );
        assert!(runtime.find("checked-item").is_none(), "no filters while the picker is up");
        assert!(runtime.find("unique-picker-0").is_some());

        click(&mut runtime, "unique-picker-0");
        assert!(runtime.find("unique-picker").is_none());
        assert!(runtime.find("checked-item").is_some(), "the normal check replaces the picker");
        assert_eq!(text_of(&runtime, "filter-name-text").as_deref(), Some("Ahkeli's Meadow"));
        let item = runtime.state.price_check.item().expect("the identified item");
        assert_eq!(item.info().ref_name, "Ahkeli's Meadow");
        assert_eq!(item.unique_base.as_ref().map(|base| base.ref_name.as_str()), Some("Ruby Ring"));
    }

    /// PoE2's unidentified-unique picker (`UnidentifiedResolver.vue`): the same ask, and a press
    /// on a candidate is `handleIdentification` — `select` replaces only `info`, so the item
    /// keeps its text and `Unidentified` and the normal check replaces the picker.
    #[test]
    fn the_poe2_unidentified_unique_picker_identifies_the_item() {
        let mut runtime = runtime(POE2_UNIDENTIFIED_UNIQUE_SCENE);
        assert_eq!(
            text_of(&runtime, "unique-picker-note").as_deref(),
            Some(
                "You are trying to price check unidentified Unique item with base type \"Stellar Amulet\". Which one?"
            )
        );
        assert!(runtime.find("checked-item").is_none(), "no filters while the picker is up");
        assert!(runtime.find("unique-picker-0").is_some());

        click(&mut runtime, "unique-picker-0");
        assert!(runtime.find("unique-picker").is_none());
        assert!(runtime.find("checked-item").is_some(), "the normal check replaces the picker");
        assert_eq!(text_of(&runtime, "filter-name-text").as_deref(), Some("Astramentis"));
        let item = runtime.state.poe2.as_ref().and_then(|check| check.item()).expect("the identified item");
        assert_eq!(item.info().ref_name.as_deref(), Some("Astramentis"));
        assert_eq!(item.info().unique.as_ref().map(|unique| unique.base.as_str()), Some("Stellar Amulet"));
        assert_eq!(item.name, "Stellar Amulet", "the clipboard's name plate is unchanged");
        assert!(item.is_unidentified);
    }

    /// Ctrl C on the unknown-item card copies its item text; the footer reports it.
    #[test]
    fn the_unknown_item_card_copies_its_text() {
        let mut runtime = runtime("error-not-an-item");
        press_key(&mut runtime, rune::Key::Command('c'));
        let text = copied(&mut runtime);
        assert!(text.contains("This is not an item"), "{text}");
        assert_eq!(text_of(&runtime, "price-check-status").as_deref(), Some("Copied"));
        // The card's Enter hint asks poe.ninja for the league's prices again; a scene has no
        // worker, so the request only has to be harmless and the card stays up.
        press_key(&mut runtime, rune::Key::Enter);
        assert!(runtime.state.price_check.open);
        assert!(runtime.find("error-raw-text").is_some());
        runtime.frame(2.0);
        assert!(runtime.state.price_check.status().is_none(), "the status is brief");
    }

    /// The rate-limited search's footer counts the wait down from the error and lets Ctrl R
    /// retry once it has run out.
    #[test]
    fn the_rate_limit_counts_down_and_ctrl_r_retries() {
        let mut runtime = runtime("adv-rare-ring-mirrored-catalyst-rate-limited");
        assert_eq!(text_of(&runtime, "error-retry-label").as_deref(), Some("Retry in 0:60"));
        assert!(!runtime.state.price_check.retry_allowed());
        press_key(&mut runtime, rune::Key::Command('r'));
        assert!(!runtime.state.price_check.retry_allowed(), "still counting down");

        runtime.frame(60.0);
        assert_eq!(text_of(&runtime, "error-retry-label").as_deref(), Some("Retry in 0:00"));
        assert!(runtime.state.price_check.retry_allowed());
        press_key(&mut runtime, rune::Key::Command('r'));
        runtime.frame(0.0);
        // The replay's search limit is still full, so the retried search is refused again with
        // the same wait: the countdown restarts rather than the card staying settled.
        assert_eq!(text_of(&runtime, "error-retry-label").as_deref(), Some("Retry in 0:60"));
    }

    /// `PriceCheckWindow.vue`'s exchange-rate button, and the popover it opens.
    #[test]
    fn the_title_bar_shows_the_exchange_rate() {
        let mut runtime = runtime("currency-divine-orb");
        assert_eq!(text_of(&runtime, "titlebar-exchange-rate").as_deref(), Some("891"));
        assert!(runtime.find("exchange-popover").is_none(), "closed until pressed");
        click(&mut runtime, "titlebar-exchange");
        assert!(runtime.state.price_check.exchange_open);
        assert_eq!(text_of(&runtime, "exchange-price").as_deref(), Some("891"));
        assert_eq!(text_of(&runtime, "exchange-1").as_deref(), Some("0.1 div \u{21d2} 89 c"));
        assert_eq!(text_of(&runtime, "exchange-9").as_deref(), Some("0.9 div \u{21d2} 802 c"));
        click(&mut runtime, "titlebar-exchange");
        assert!(runtime.find("exchange-popover").is_none());
    }

    /// A rare searches by category and waits for the button; pressing it lands the
    /// recorded answer's twenty rows.
    #[test]
    fn a_rare_ring_labels_its_category_and_offers_search() {
        let mut runtime = runtime("adv-rare-ring-mirrored-catalyst");
        assert_eq!(text_of(&runtime, "filter-name-text").as_deref(), Some("Doom Band"));
        assert_eq!(text_of(&runtime, "price-check-class").as_deref(), Some("Ring"));
        assert_eq!(text_of(&runtime, "corrupted-label").as_deref(), Some("Not Corrupted"));
        assert_eq!(text_of(&runtime, "search-label").as_deref(), Some("Search"));
        assert!(runtime.find("trade-table").is_none());

        click(&mut runtime, "search");
        assert!(runtime.state.price_check.do_search);
        assert!(runtime.state.price_check.trade.error.is_none(), "{:?}", runtime.state.price_check.trade.error);
        assert!(runtime.find("trade-table").is_some());
        assert_eq!(text_of(&runtime, "trade-matched-total").as_deref(), Some("10000"));
        assert_eq!(text_of(&runtime, "listing-0-price").as_deref(), Some("1 chaos"));
        assert_eq!(text_of(&runtime, "listing-0-ilvl").as_deref(), Some("84"));
        assert_eq!(text_of(&runtime, "listing-0-date").as_deref(), Some("2 days ago"));
        assert_eq!(text_of(&runtime, "listing-19-price").as_deref(), Some("3 chaos"));
        assert!(runtime.find("listing-20-price").is_none(), "twenty rows, no more");
    }

    /// The rate-limited scenes: the client refuses the search (`Retry after 60 seconds`), so
    /// `TradeListing.vue`/`TradeBulk.vue` draw their error box, and Browser opens the search's
    /// query on the trade site — the link Rune used to refuse for its raw `{"query":…}`.
    #[test]
    fn the_rate_limited_scenes_offer_the_query_on_the_trade_site() {
        for (slug, path) in [
            ("adv-rare-ring-mirrored-catalyst-rate-limited", "/trade/search/Standard?q=%7B"),
            ("poe2-ee2-rare-item-rate-limited", "/trade2/search/poe2/Standard?q=%7B"),
        ] {
            let mut runtime = runtime(slug);
            let error = match runtime.state.game {
                GameId::Poe1 => runtime.state.price_check.trade.error.clone(),
                GameId::Poe2 => runtime.state.poe2.as_ref().and_then(|check| check.trade.error.clone()),
            };
            assert_eq!(error.as_deref(), Some("Retry after 60 seconds"), "{slug}");
            assert!(runtime.find("trade-error").is_some(), "{slug}: the error box");
            // The redesign moves Retry and Open in browser into the card's footer.
            click(&mut runtime, "error-browser");
            let urls = runtime.take_url_requests();
            assert_eq!(urls.len(), 1, "{slug}: {urls:?}");
            assert!(urls[0].contains(path), "{slug}: {path} not in {}", urls[0]);
        }
    }

    /// `OverlayWindow.vue`'s background sits *under* the widgets: a press inside a card is that
    /// widget's — its blank parts included — and only the empty overlay gives the game its focus
    /// back (`handleBackgroundClick` with `overlayBackgroundClose`). This is the third bug of the
    /// Windows run: the settings window closed as soon as it was clicked, because the background
    /// strips were worked out around a single card's size and offset and the click on the card's
    /// own blank background fell through to them.
    #[test]
    fn the_overlay_background_sits_under_every_card() {
        let mut runtime = Runtime::with_text(
            App::default(),
            two_card_overlay,
            (400.0, 300.0),
            Env::new(true, 1.0),
            TextSystem::new(theme::FONTS, theme::FAMILIES),
        );
        runtime.frame(0.0);

        let elements = runtime.elements();
        let rect = |key: &str| element(&elements, key).unwrap_or_else(|| panic!("no {key}")).rect;
        assert_eq!(rect("overlay-background"), [0.0, 0.0, 400.0, 300.0], "the background is the whole overlay");
        assert_eq!(rect("card-1"), [100.0, 50.0, 200.0, 100.0], "the first card, at its offset and size");
        assert_eq!(rect("card-4"), [10.0, 220.0, 100.0, 60.0], "the second card has its own");
        // The background is painted before the cards, so it is under every one of them.
        let background = runtime.element_at(10.0, 10.0).and_then(|picked| picked.key().map(str::to_owned));
        assert_eq!(background.as_deref(), Some("overlay-background"), "the empty overlay");
        let inner = runtime.element_at(150.0, 100.0).and_then(|picked| picked.key().map(str::to_owned));
        assert_ne!(inner.as_deref(), Some("overlay-background"), "a press inside the card never reaches it");

        // And the press itself: the card's handler answers, the overlay's does not.
        TWO_CARD_PRESSES.store(0, Ordering::Relaxed);
        runtime.pointer_down(150.0, 100.0);
        runtime.pointer_up(150.0, 100.0);
        runtime.frame(1.0 / 60.0);
        assert_eq!(TWO_CARD_PRESSES.load(Ordering::Relaxed), 1, "the press belongs to the widget");
    }

    /// A card's wrapper takes the press on its whole rectangle, sized or content-sized: a card
    /// that only took the clicks its controls sit on would let the rest fall to the background.
    #[test]
    fn a_card_takes_the_press_on_its_whole_box() {
        let mut runtime = Runtime::with_text(
            App::default(),
            one_content_sized_card,
            (200.0, 200.0),
            Env::new(true, 1.0),
            TextSystem::new(theme::FONTS, theme::FAMILIES),
        );
        runtime.frame(0.0);
        assert_eq!(element(&runtime.elements(), "card-1").expect("the wrapper").rect, [20.0, 30.0, 80.0, 40.0]);

        ONE_CARD_PRESSES.store(0, Ordering::Relaxed);
        runtime.pointer_down(90.0, 60.0);
        runtime.pointer_up(90.0, 60.0);
        runtime.frame(1.0 / 60.0);
        assert_eq!(ONE_CARD_PRESSES.load(Ordering::Relaxed), 1, "a press on the card's blank edge is still the card's");
    }

    /// A unique is searched by name, and has the price row and the disenchant value.
    #[test]
    fn the_timeless_jewel_shows_its_unique_name() {
        let runtime = runtime("adv-unique-timeless-jewel");
        assert_eq!(text_of(&runtime, "filter-name-text").as_deref(), Some("Lethal Pride"));
        assert_eq!(text_of(&runtime, "corrupted-label").as_deref(), Some("Not Corrupted"));
        assert_eq!(text_of(&runtime, "trend-price").as_deref(), Some("99"));
        assert_eq!(text_of(&runtime, "trend-change").as_deref(), Some("24\u{2009}%"));
        assert_eq!(text_of(&runtime, "dust-value-amount").as_deref(), Some("36,225"));
        // `DustValue.vue`'s `<img src="/images/dust.png" class="w-5 -my-5 inline-block">`.
        let elements = runtime.elements();
        let dust = element(&elements, "dust-value-icon").expect("the dust icon");
        assert_eq!(dust.role, "img");
        assert_eq!(dust.label.as_deref(), Some("/images/dust.png"));
        assert_eq!([dust.rect[2], dust.rect[3]], [20.0, 20.0], "`w-5`");
        assert!(runtime.find("search-label").is_none());
    }

    /// `CheckedItem.vue`'s deep watch on `[item, doSearch, itemStats, itemFilters]`: after the
    /// search a unique makes by itself, changing a stat filter hides the results, so the Search
    /// button comes back ("force user to press Search button on change"). The first Windows
    /// test's first bug: the stale listings stayed while the filters no longer matched them.
    #[test]
    fn changing_a_stat_after_a_search_shows_the_search_button_again() {
        let mut runtime = runtime("adv-unique-timeless-jewel");
        assert!(runtime.state.price_check.do_search, "a unique searches by itself");
        assert!(runtime.find("search-label").is_none(), "the results replace the button");

        click(&mut runtime, "stat-1-0-toggle");
        assert!(!runtime.state.price_check.do_search, "the stat changed: the results are stale");
        assert_eq!(text_of(&runtime, "search-label").as_deref(), Some("Search"));
        assert!(runtime.find("trade-table").is_none());

        // The button searches again with the new filter; the replay has no answer for that
        // request, but the search is what was asked for.
        click(&mut runtime, "search");
        assert!(runtime.state.price_check.do_search);
    }

    /// `CheckedItem.vue`'s other watch, `[item, JSON.stringify(itemFilters.trade)]`: a trade
    /// option change restarts the search instead of waiting for the button.
    #[test]
    fn changing_a_trade_option_searches_again() {
        let mut check = PriceCheck::with_mode(&corpus("adv-rare-ring-mirrored-catalyst"), Mode::Replay);
        check.start_search();
        assert!(check.do_search);
        assert!(!check.trade.rows.is_empty(), "the recorded listing rows");

        check.set_listed(Some("1day"));
        assert!(check.do_search, "the trade option change re-searched");
        // The replay has no answer for the new request: the listings were cleared for the new
        // search, which is the proof it went out.
        assert_eq!(check.trade.rows, Vec::new());
        assert!(
            check.trade.error.as_deref().is_some_and(|error| error.contains("no recorded answer")),
            "{:?}",
            check.trade.error
        );
    }

    /// `PriceTrend.vue`'s "Base item" slot: a rare ring prices by its base type.
    #[test]
    fn the_rare_ring_shows_its_base_types_trend() {
        let runtime = runtime("adv-rare-ring-mirrored-catalyst");
        assert_eq!(text_of(&runtime, "trend-base-item").as_deref(), Some("Base item"));
        assert_eq!(text_of(&runtime, "trend-price").as_deref(), Some("3"));
        // A flat graph: `±` and no chevrons.
        assert_eq!(text_of(&runtime, "trend-change-sign").as_deref(), Some("\u{b1}"));
        assert_eq!(text_of(&runtime, "trend-change").as_deref(), Some("0\u{2009}%"));
    }

    /// A map poe.ninja has no entry for, and which is craftable: it gets no trend row at
    /// all (`showFallback` is false).
    #[test]
    fn a_map_has_no_trend_row() {
        let runtime = runtime("real-map-rare-t16-max-res");
        assert!(runtime.find("trend-price").is_none());
        assert!(runtime.find("trend").is_none());
    }

    /// An Inscribed Ultimatum, which upstream cannot price-check: one chip per filter, the
    /// sacrifice-count note, the poe.ninja estimate, and no stat rows for its modifier lines.
    #[test]
    fn an_inscribed_ultimatum_shows_its_deal() {
        let mut runtime = runtime(ULTIMATUM_SCENE);
        assert_eq!(text_of(&runtime, "filter-name-text").as_deref(), Some("Inscribed Ultimatum"));
        assert_eq!(text_of(&runtime, "btn-ultimatum-challenge-label").as_deref(), Some("Challenge: Survive"));
        assert_eq!(text_of(&runtime, "btn-ultimatum-reward-label").as_deref(), Some("Reward: Currency"));
        assert_eq!(text_of(&runtime, "btn-ultimatum-input-label").as_deref(), Some("Sacrifice: Vaal Orb"));
        assert!(runtime.find("btn-ultimatum-output").is_none(), "a doubling reward pays no unique");
        assert_eq!(text_of(&runtime, "ultimatum-note").as_deref(), Some("Listings mix sacrifice counts"));
        // Vaal Orb is 4.35 chaos, so the twenty it demands are 87, and doubling pays 174.
        assert_eq!(
            text_of(&runtime, "ultimatum-value").as_deref(),
            Some("Sacrifice worth 87c \u{b7} Reward worth 174c")
        );
        assert_eq!(text_of(&runtime, "ultimatum-profit").as_deref(), Some("Profit if you win: +87c"));
        // The modifier lines are the encounter's: not stats, and not unknown modifiers either.
        assert!(runtime.find("btn-stats").is_none());
        assert!(runtime.find("filters-stats").is_none());
        assert!(runtime.find("unknown-0").is_none());
        assert!(runtime.find("search-label").is_some(), "the scene leaves the search row up");

        // The challenge is off by default and searches once it is ticked.
        let challenge = |runtime: &Runtime<App>| {
            runtime
                .state
                .price_check
                .item_filters()
                .and_then(|filters| filters.ultimatum.as_ref())
                .and_then(|ultimatum| ultimatum.challenge.as_ref())
                .map(|filter| filter.disabled)
        };
        assert_eq!(challenge(&runtime), Some(true));
        click(&mut runtime, "btn-ultimatum-challenge");
        assert_eq!(challenge(&runtime), Some(false));
    }

    /// A map has no name to search by: `FilterName` shows its category.
    #[test]
    fn a_map_searches_by_category() {
        let runtime = runtime("real-map-rare-t16-max-res");
        // The header names the map; its class line is the category the search uses.
        assert_eq!(text_of(&runtime, "filter-name-text").as_deref(), Some("Horror Progression"));
        assert_eq!(text_of(&runtime, "price-check-class").as_deref(), Some("Map"));
        assert_eq!(text_of(&runtime, "search-label").as_deref(), Some("Search"));
    }

    /// Text that isn't an item: the error box, then the raw block.
    #[test]
    fn a_text_that_is_not_an_item_shows_the_error() {
        let runtime = runtime("error-not-an-item");
        assert_eq!(text_of(&runtime, "error-name").as_deref(), Some("An error occurred while parsing the item"));
        assert_eq!(
            text_of(&runtime, "error-message").as_deref(),
            Some("This is probably a bug and you can report it on GitHub.")
        );
        let raw = text_of(&runtime, "error-raw-text").expect("the raw text block");
        assert!(raw.contains("This is not an item"), "{raw}");
        assert!(runtime.find("filter-name-text").is_none());
    }

    /// `FilterName.vue`'s two toggles run on the state.
    #[test]
    fn the_item_name_toggles_the_corruption_filter() {
        let mut runtime = runtime("adv-rare-ring-mirrored-catalyst");
        assert!(!runtime.state.price_check.item_filters().unwrap().corrupted.as_ref().unwrap().value);
        click(&mut runtime, "corrupted");
        assert!(runtime.state.price_check.item_filters().unwrap().corrupted.as_ref().unwrap().value);
        assert_eq!(text_of(&runtime, "corrupted-label").as_deref(), Some("Corrupted"));
    }

    /// The close button hides the widget, as `wm.hide` does upstream.
    #[test]
    fn closing_hides_the_window() {
        let mut runtime = runtime("currency-divine-orb");
        click(&mut runtime, "titlebar-close");
        assert!(!runtime.state.price_check.open);
        assert!(runtime.find("price-check-header").is_none());
    }

    /// `FiltersBlock.vue` for the rare ring: its three visible rows, with upstream's labels
    /// and the rolls `ItemModifierText.vue` substitutes.
    #[test]
    fn the_rare_ring_lists_its_stat_rows() {
        let runtime = runtime("adv-rare-ring-mirrored-catalyst");
        // Stats 0, 2 and 3 are the visible rows; 1 (Fire Resistance) and 4 (Quality) are hidden.
        let expected = [
            (0, "94% total Elemental Resistance"),
            (2, "98 total maximum Life"),
            (3, "25% Global Critical Strike Chance"),
        ];
        for (index, label) in expected {
            assert_eq!(text_of(&runtime, &format!("stat-{index}-text")).as_deref(), Some(label), "row {index}");
        }
        assert!(runtime.find("stat-1").is_none());
        let stats = runtime.state.price_check.item_stats();
        let rolls: Vec<Option<f64>> = stats
            .iter()
            .filter_map(|stat| match stat {
                wraex_poe1::filters::FilterOrGroup::Stat(filter) => Some(filter.roll.as_ref().map(|roll| roll.value)),
                wraex_poe1::filters::FilterOrGroup::Group(_) => None,
            })
            .collect();
        assert_eq!(rolls, [Some(94.0), Some(66.0), Some(98.0), Some(25.0), Some(20.0)]);
        // The hidden Fire Resistance and Quality rows stay out of the list until `Hidden`.
        assert!(runtime.find("stat-1").is_none());
        assert!(runtime.find("stat-4").is_none());
        assert_eq!(text_of(&runtime, "btn-stats-label").as_deref(), Some("2 of 5, stats"));
    }

    /// `FilterModifier.vue`'s checkbox writes `filter.disabled`.
    #[test]
    fn a_stat_row_toggles_its_filter() {
        let mut runtime = runtime("adv-rare-ring-mirrored-catalyst");
        let disabled = |runtime: &Runtime<App>, index: usize| match &runtime.state.price_check.item_stats()[index] {
            wraex_poe1::filters::FilterOrGroup::Stat(filter) => filter.disabled,
            wraex_poe1::filters::FilterOrGroup::Group(group) => group.meta.disabled,
        };
        assert!(disabled(&runtime, 3));
        click(&mut runtime, "stat-3-toggle");
        assert!(!disabled(&runtime, 3));
        assert_eq!(text_of(&runtime, "btn-stats-label").as_deref(), Some("3 of 5, stats"));
        click(&mut runtime, "stat-3-toggle");
        assert!(disabled(&runtime, 3));
    }

    /// Typing in a row's min field parses the number back into `filter.roll.min`.
    #[test]
    fn a_stat_row_parses_its_min_field() {
        let mut runtime = runtime("adv-rare-ring-mirrored-catalyst");
        assert_eq!(
            runtime.state.price_check.item_stats().first().and_then(|stat| match stat {
                wraex_poe1::filters::FilterOrGroup::Stat(filter) => filter.roll.as_ref().and_then(|roll| roll.min),
                wraex_poe1::filters::FilterOrGroup::Group(_) => None,
            }),
            Some(84.0)
        );
        replace_input(&mut runtime, "stat-0-min", "100");
        let roll = match &runtime.state.price_check.item_stats()[0] {
            wraex_poe1::filters::FilterOrGroup::Stat(filter) => filter.roll.clone().expect("a roll"),
            wraex_poe1::filters::FilterOrGroup::Group(_) => panic!("a stat row"),
        };
        assert_eq!(roll.min, Some(100.0));
        assert!(!runtime.state.price_check.item_stats().first().is_some_and(|stat| match stat {
            wraex_poe1::filters::FilterOrGroup::Stat(filter) => filter.disabled,
            wraex_poe1::filters::FilterOrGroup::Group(_) => true,
        }));
        // Enter submits the form (`@submit` → `doSearch`).
        click(&mut runtime, "stat-0-max");
        runtime.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.price_check.do_search);
    }

    /// `FiltersBlock.vue`'s preset tabs replace the rows.
    #[test]
    fn switching_preset_replaces_the_rows() {
        let mut runtime = runtime("real-map-rare-t16-max-res");
        assert_eq!(text_of(&runtime, "stat-0-text").as_deref(), Some("Atlas Drops: 67%"));
        assert!(runtime.find("stat-0").is_some());
        click(&mut runtime, "preset-1");
        assert_eq!(
            runtime.state.price_check.active_preset().map(|preset| preset.id.as_str()),
            Some("filters.preset_bulk")
        );
        assert!(runtime.find("stat-0").is_none());
        assert_eq!(text_of(&runtime, "btn-stats-label").as_deref(), Some("Stats ignored"));
        click(&mut runtime, "preset-0");
        assert_eq!(text_of(&runtime, "stat-0-text").as_deref(), Some("Atlas Drops: 67%"));
    }

    /// Collapse hides the rows (the chip and the button both toggle it) and Hidden shows the
    /// rows upstream hides for a reason.
    #[test]
    fn collapse_and_hidden_switch_what_the_block_lists() {
        let mut runtime = runtime("adv-rare-ring-mirrored-catalyst");
        click(&mut runtime, "filters-collapse");
        assert!(runtime.state.price_check.stats_collapsed);
        assert!(runtime.find("stat-0").is_none());
        click(&mut runtime, "btn-stats");
        assert!(!runtime.state.price_check.stats_collapsed);
        assert!(runtime.find("stat-0").is_some());

        assert!(runtime.find("stat-1").is_none());
        click(&mut runtime, "show-hidden");
        assert!(runtime.state.price_check.show_hidden);
        assert_eq!(text_of(&runtime, "stat-1-text").as_deref(), Some("66% total to Fire Resistance"));
        assert_eq!(text_of(&runtime, "stat-4-text").as_deref(), Some("Quality (Life and Mana Modifiers): 20%"));
    }

    /// The Mods toggle shows `SourceInfo.vue` as an overlay while a row whose sources
    /// deserve it is hovered (`FilterModifier.vue`'s `.mods`).
    #[test]
    fn the_mods_toggle_shows_a_rows_sources_on_hover() {
        let mut runtime = runtime("adv-rare-ring-mirrored-catalyst");
        assert!(runtime.find("source-info-mod").is_none());
        click(&mut runtime, "show-sources");
        assert!(runtime.state.price_check.show_sources);
        assert!(runtime.find("source-info-mod").is_none(), "nothing while the pointer is away");

        let (x, y) = runtime.find("stat-0").expect("the first row");
        runtime.pointer_move(x, y);
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.state.price_check.source_hover, Some(crate::poe1::price_check::StatPath::Top(0)));
        assert!(runtime.find("stat-0-sources").is_some(), "the overlay under the hovered row");
        assert!(runtime.find("source-info-mod").is_some());

        runtime.pointer_move(2.0, 2.0);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.price_check.source_hover.is_none());
        assert!(runtime.find("source-info-mod").is_none());
    }

    /// `FilterGroup.vue`: the chevron collapses the group and its label's `smartToggle`
    /// closes an open, enabled group.
    #[test]
    fn a_group_expands_and_collapses() {
        let mut runtime = runtime("adv-unique-timeless-jewel");
        // The group sits at index 1 (a hidden `explicit` row comes first).
        assert!(runtime.find("stat-1-0").is_some());
        click(&mut runtime, "stat-1m-expand");
        assert!(!group_expanded(&runtime, 1));
        assert!(runtime.find("stat-1-0").is_none());
        click(&mut runtime, "stat-1m-expand");
        assert!(group_expanded(&runtime, 1));

        // Its label is enabled and open, so the first press only closes it.
        click(&mut runtime, "stat-1m-label");
        assert!(!group_expanded(&runtime, 1));
        assert!(!group_disabled(&runtime, 1));
        // Pressing it again turns the group off; a third press turns it back on and opens it.
        click(&mut runtime, "stat-1m-label");
        assert!(group_disabled(&runtime, 1));
        assert!(!group_expanded(&runtime, 1));
        click(&mut runtime, "stat-1m-label");
        assert!(!group_disabled(&runtime, 1));
        assert!(group_expanded(&runtime, 1));
    }

    fn group_expanded(runtime: &Runtime<App>, index: usize) -> bool {
        match &runtime.state.price_check.item_stats()[index] {
            wraex_poe1::filters::FilterOrGroup::Group(group) => group.expanded,
            wraex_poe1::filters::FilterOrGroup::Stat(_) => panic!("a group"),
        }
    }

    fn group_disabled(runtime: &Runtime<App>, index: usize) -> bool {
        match &runtime.state.price_check.item_stats()[index] {
            wraex_poe1::filters::FilterOrGroup::Group(group) => group.meta.disabled,
            wraex_poe1::filters::FilterOrGroup::Stat(_) => panic!("a group"),
        }
    }

    /// `FiltersBlock.vue` passes `statsVisibility.disabled` as the stats chip's `collapse`,
    /// and `FilterBtnLogical.vue` only draws an icon when it is truthy.
    #[test]
    fn the_stats_chip_draws_its_chevron_only_when_collapsed() {
        let mut runtime = runtime("real-map-rare-t16-max-res");
        assert!(runtime.find("btn-stats-chevron").is_none());
        click(&mut runtime, "btn-stats");
        assert!(runtime.state.price_check.stats_collapsed);
        assert!(runtime.find("btn-stats-chevron").is_some());
        // The Collapse button is inside the block the chip just hid; the chip brings it back.
        click(&mut runtime, "btn-stats");
        assert!(!runtime.state.price_check.stats_collapsed);
        assert!(runtime.find("btn-stats-chevron").is_none());
    }

    /// The redesigned Collapse button: its label and a 10 pt chevron on one secondary-text row.
    #[test]
    fn the_collapse_button_is_a_text_button() {
        let runtime = runtime("real-map-rare-t16-max-res");
        assert_eq!(text_of(&runtime, "filters-collapse-label").as_deref(), Some("Collapse"));
    }

    /// `FilterBtnNumeric.vue`'s `.input` is transparent: the pill draws the background, so a
    /// value like `Map Tier: 16` is plain text, not a box of its own.
    #[test]
    fn a_numeric_chip_draws_its_value_without_a_box() {
        let runtime = runtime("real-map-rare-t16-max-res");
        let elements = runtime.elements();
        let field = element(&elements, "btn-map_tier-min").expect("the map tier field");
        assert_eq!(field.text.as_deref(), Some("16"));
        assert_eq!(field.fill, rune::Color::TRANSPARENT, "the pill's background shows through");
        assert!((field.rect[3] - 16.0).abs() < 0.5, "inside the pill's 18 pt box: {:?}", field.rect);
        // A stat row's roll is the design's 28 pt control-filled input.
        let roll = element(&elements, "stat-0-max").expect("the first row's max field");
        assert_eq!(roll.fill, crate::theme::ds::control_fill());
        assert!((roll.rect[3] - 28.0).abs() < 0.5, "the design's input: {:?}", roll.rect);
    }

    /// `FilterBtnNumeric.vue`'s `inputMinBlur`: an emptied min field shows 0 and turns its
    /// filter off when the caret goes elsewhere.
    #[test]
    fn an_empty_min_field_shows_zero_and_turns_off_on_blur() {
        use crate::poe1::price_check::NumericFilter;
        let mut runtime = runtime("real-map-rare-t16-max-res");
        click(&mut runtime, "btn-map_tier-min");
        // `poll` records the focused field one frame after the click.
        runtime.frame(1.0 / 60.0);
        runtime.key(rune::KeyEvent { key: rune::Key::Command('a'), mods: rune::Mods::default() });
        runtime.frame(1.0 / 60.0);
        runtime.key(rune::KeyEvent { key: rune::Key::Backspace, mods: rune::Mods::default() });
        runtime.frame(1.0 / 60.0);
        assert_eq!(text_of(&runtime, "btn-map_tier-min").as_deref(), Some(""));

        click(&mut runtime, "stat-0-max");
        runtime.frame(1.0 / 60.0);
        assert_eq!(text_of(&runtime, "btn-map_tier-min").as_deref(), Some("0"));
        assert!(runtime.state.price_check.numeric(NumericFilter::MapTier).expect("the chip").disabled);
    }

    /// `OnlineFilter.vue`'s label opens `OnlineFilterCore.vue` under it.
    #[test]
    fn the_online_filter_opens_its_panel() {
        // The live window's height, so the panel has the room below the toolbar it anchors to
        // (a 640 pt scene is too short for it and the anchor flips above the label).
        let mut runtime =
            runtime_app(App::replay("adv-rare-ring-mirrored-catalyst"), (crate::poe1::price_check::WIDTH, HEIGHT));
        click(&mut runtime, "search");
        assert!(runtime.find("online-filter-panel").is_none());
        assert_eq!(text_of(&runtime, "online-filter-label").as_deref(), Some("Merchant Only"));

        click(&mut runtime, "online-filter");
        assert!(runtime.state.price_check.online_open);
        let label = runtime.find("online-filter").expect("the label");
        let panel = runtime.find("online-filter-panel").expect("the panel");
        assert!(panel.1 > label.1, "under the label: {panel:?} vs {label:?}");
        assert_eq!(text_of(&runtime, "online-filter-merchant-label").as_deref(), Some("Merchant Only"));
        assert_eq!(text_of(&runtime, "online-filter-listed-1day-label").as_deref(), Some("1 Day Ago"));

        click(&mut runtime, "online-filter");
        assert!(runtime.find("online-filter-panel").is_none());
    }

    /// The extra scenes render their filter kinds: a magic flask's explicit rows, a cluster
    /// jewel's enchant rows and two presets, and an amulet's pseudo rows.
    #[test]
    fn the_extra_scenes_render_their_filter_rows() {
        let flask = runtime("adv-magic-flask-charge-recovery");
        assert_eq!(text_of(&flask, "stat-0-text").as_deref(), Some("51% increased Charge Recovery"));
        assert_eq!(text_of(&flask, "stat-1-text").as_deref(), Some("#% reduced effect"));

        let jewel = runtime("jewel-cluster-large");
        assert_eq!(text_of(&jewel, "stat-0-text").as_deref(), Some("Adds 8 Passive Skills"));
        assert!(jewel.find("preset-1").is_some());

        let amulet = runtime("adv-rare-amulet-anointed");
        assert_eq!(text_of(&amulet, "stat-0-text").as_deref(), Some("77% total Elemental Resistance"));
        assert!(amulet.find("show-hidden").is_some());
    }

    /// The images the redesigned header and estimate band draw: the item's art from the CDN
    /// (replayed from the screenshot harness's recordings) and the chaos/divine icons from the
    /// reference's `public/images`, at the design's sizes.
    #[test]
    fn a_scene_shows_the_item_art_and_the_currency_icons() {
        let orb = runtime("currency-divine-orb");
        let elements = orb.elements();
        let art = element(&elements, "price-check-icon").expect("the divine orb's art");
        assert_eq!(art.role, "img", "a decoded image, not the placeholder");
        assert!(
            art.label.as_deref().is_some_and(|label| label.starts_with("https://web.poecdn.com/")),
            "{:?}",
            art.label
        );
        assert_eq!([art.rect[2], art.rect[3]], [30.0, 30.0], "the header's 30 pt art");

        // The estimate's currency icon: a chaos price gets `chaos.png`, at 26 pt.
        let currency = element(&elements, "trend-currency-icon").expect("the price's currency");
        assert_eq!(currency.role, "img");
        assert_eq!(currency.label.as_deref(), Some("/images/chaos.png"));
        assert_eq!([currency.rect[2], currency.rect[3]], [26.0, 26.0]);

        // The bulk rows' paid currency: the first chaos offers get `chaos.png` at 18 pt.
        let rate = element(&elements, "bulk-0-currency-icon").expect("the offer's currency");
        assert_eq!(rate.role, "img");
        assert_eq!(rate.label.as_deref(), Some("/images/chaos.png"));
        assert_eq!([rate.rect[2], rate.rect[3]], [18.0, 18.0]);
        assert!(element(&elements, "bulk-currency-chaos-icon").is_none(), "the old totals are gone");

        // The header's exchange-rate popover shows a divine beside the chaos rate.
        let mut popped = runtime("currency-divine-orb");
        click(&mut popped, "titlebar-exchange");
        let elements = popped.elements();
        assert_eq!(
            element(&elements, "exchange-item-icon").and_then(|icon| icon.label.as_deref()),
            Some("/images/divine.png")
        );
    }

    /// `FilterModifier.vue`'s `rollTags` and the reference's influence badges: local art, so
    /// the mirror's `ReflectingMist.png` and life's `increased.png` are drawn beside the rows.
    #[test]
    fn the_filter_rows_draw_their_roll_markers() {
        let runtime = runtime("adv-rare-ring-mirrored-catalyst");
        let elements = runtime.elements();
        let labels: Vec<&str> =
            elements.iter().filter(|e| e.role == "img").filter_map(|e| e.label.as_deref()).collect();
        assert!(labels.contains(&"/images/ReflectingMist.png"), "{labels:?}");
        assert!(labels.contains(&"/images/increased.png"), "{labels:?}");
    }

    /// `FilterModifierAnointment.vue`: the amulet's anointment is a hidden row, and once the
    /// Hidden toggle shows it, its three oils carry their own art (`w-8 h-8`).
    #[test]
    fn the_anointment_row_draws_its_oils() {
        let mut runtime = runtime("adv-rare-amulet-anointed");
        assert!(runtime.find("anointment-oils").is_none(), "the row is hidden by default");
        click(&mut runtime, "show-hidden");
        let elements = runtime.elements();
        for index in 0..3 {
            let oil = element(&elements, &format!("anointment-oil-{index}")).expect("an oil's art");
            assert_eq!(oil.role, "img", "oil {index}");
            assert!(oil.label.as_deref().is_some_and(|label| label.starts_with("https://web.poecdn.com/")), "{index}");
            assert_eq!([oil.rect[2], oil.rect[3]], [32.0, 32.0], "`w-8 h-8`");
        }
        assert!(element(&elements, "anointment-oil-3").is_none(), "three oils");
    }

    /// A CDN URL that was never recorded is the dark placeholder square: a replay never goes
    /// to the network, and the window keeps its layout while the picture is missing.
    #[test]
    fn an_unrecorded_cdn_image_is_a_placeholder() {
        use rune::{Cx, El};

        // The runtime calls a view with a reference to its state, `()` here.
        #[expect(clippy::trivially_copy_pass_by_ref, reason = "a view is called as `fn(&S, &mut Cx<S>)`")]
        fn view(_state: &(), _cx: &mut Cx<()>) -> El {
            let url = "https://web.poecdn.com/gen/image/WzI1LDE0/nothing/NoSuchPicture.png";
            rune::el().size(32.0, 32.0).child(ui::art::cdn(GameId::Poe1, url, (32.0, 32.0)).key("missing-image"))
        }

        // A test process never fetches: the scene's recordings are what it reads.
        ui::art::set_mode(Mode::Replay);

        let text = TextSystem::new(theme::FONTS, theme::FAMILIES);
        let mut runtime = Runtime::with_text((), view, (32.0, 32.0), Env::new(true, 1.0), text);
        runtime.frame(0.0);
        let elements = runtime.elements();
        let missing = element(&elements, "missing-image").expect("the element keeps its place");
        assert_ne!(missing.role, "img", "no picture, so the placeholder");
        assert_eq!(missing.label, None);
        assert_eq!([missing.rect[2], missing.rect[3]], [32.0, 32.0]);
    }

    // ---- Item check / map check ----------------------------------------------------------

    /// `MapCheck.vue` on a rare T16: the map's name, the profile picker, every explicit stat
    /// with the default profile's marks, and the outdated-wording notice.
    #[test]
    fn the_map_check_lists_a_maps_stats_and_decisions() {
        let runtime = runtime("map-check-real-map-rare-t16-max-res");
        assert_eq!(text_of(&runtime, "map-check-header-title").as_deref(), Some("Horror Progression"));
        assert_eq!(text_of(&runtime, "map-check-header-subtitle").as_deref(), Some("Map (Tier 16)"));
        assert_eq!(
            element(&runtime.elements(), "map-check-profile-1").and_then(|element| element.label.clone()),
            Some("I".to_owned())
        );
        for numeral in ["I", "II", "III"] {
            assert!(runtime.find(&format!("map-check-profile-{numeral}")).is_none(), "keyed by number");
        }
        assert!(runtime.find("map-check-profile-3").is_some());
        let expected = [
            "Unique Boss deals 25% increased Damage",
            "Unique Boss has 30% increased Attack and Cast Speed",
            "28% increased Monster Movement Speed",
            "35% increased Monster Attack Speed",
            "37% increased Monster Cast Speed",
            "Players have -12% to all maximum Resistances",
            "Players are Cursed with Vulnerability",
        ];
        for (index, label) in expected.iter().enumerate() {
            assert_eq!(text_of(&runtime, &format!("stat-{index}-text")).as_deref(), Some(*label), "row {index}");
        }
        assert!(runtime.find("stat-7").is_none(), "seven rows");
        // `w` is a warning: the orange tint and an orange `!` tile.
        let elements = runtime.elements();
        assert_eq!(element(&elements, "stat-5").expect("the warned row").fill, theme::ds::orange_tint());
        assert_eq!(element(&elements, "stat-0").expect("a plain row").fill, rune::Color::TRANSPARENT);
        assert_eq!(element(&elements, "stat-5-mark").expect("the warning tile").rect[2], 18.0);
        assert!(runtime.find("stat-0-seen-icon").is_none(), "`showNewStats` is off by default");
        assert!(runtime.find("map-check-no-mods").is_none());
        assert_eq!(text_of(&runtime, "map-check-summary-hint").as_deref(), Some("Click a mod to change its mark"));
        let outdated = text_of(&runtime, "map-check-outdated-text").expect("the wording notice");
        assert!(outdated.starts_with("Wording of some stats has been changed."), "{outdated}");
    }

    /// `MapStatButton.vue`: the row cycles its profile's mark and the profile buttons switch
    /// which character counts.
    #[test]
    fn a_map_stat_cycles_its_decision_per_profile() {
        let mut runtime = runtime("map-check-real-map-rare-t16-max-res");
        click(&mut runtime, "stat-5");
        let maps = &runtime.state.item_check.as_ref().unwrap().maps;
        assert_eq!(
            maps.selected_stats.iter().find(|s| s.matcher.ends_with("maximum Resistances")).unwrap().decision,
            "g--"
        );
        settle(&mut runtime);
        assert_eq!(element(&runtime.elements(), "stat-5").unwrap().fill, rune::Color::TRANSPARENT);
        assert_eq!(element(&runtime.elements(), "stat-5-mark").unwrap().fill, theme::ds::green().alpha(0.18));
        click(&mut runtime, "stat-5");
        assert_eq!(runtime.state.item_check.as_ref().unwrap().maps.selected_stats[0].decision, "s--");
        settle(&mut runtime);
        assert_eq!(element(&runtime.elements(), "stat-5").unwrap().fill, rune::Color::TRANSPARENT);

        // Profile II has no decision for that stat, so the row loses its colour.
        click(&mut runtime, "map-check-profile-2");
        assert_eq!(runtime.state.item_check.as_ref().unwrap().maps.profile, 2);
        settle(&mut runtime);
        assert_eq!(element(&runtime.elements(), "stat-5-mark").unwrap().fill, rune::Color::WHITE.alpha(0.05));
        click(&mut runtime, "stat-5");
        assert_eq!(runtime.state.item_check.as_ref().unwrap().maps.selected_stats[0].decision, "sd-");
        settle(&mut runtime);
        assert_eq!(element(&runtime.elements(), "stat-5").unwrap().fill, theme::ds::red_tint());
    }

    /// `toggleSeenStatus` only acts while the new-mods icon is on; the eye marks an unseen stat.
    #[test]
    fn the_eye_marks_a_stat_seen_when_new_stats_are_shown() {
        let mut runtime = runtime("map-check-real-map-rare-t16-max-res");
        assert!(runtime.find("stat-0-seen-icon").is_none(), "`showNewStats` is off by default");

        // The footer's "New-mod icons" switch turns the setting on, as the settings page does.
        click(&mut runtime, "map-check-show-new-switch");
        assert!(runtime.state.item_check.as_ref().unwrap().maps.show_new_stats);
        settle(&mut runtime);
        assert!(runtime.find("stat-0-seen-icon").is_some(), "the eye for an undecided stat");
        assert!(runtime.find("stat-5-seen-icon").is_none(), "not for a warned one");
        click(&mut runtime, "map-check-show-new-switch");
        assert!(!runtime.state.item_check.as_ref().unwrap().maps.show_new_stats);
    }

    /// The map check and the Ultimatum check open the price check on Ctrl P while their card
    /// is up, the same action their footer hint shows.
    #[test]
    fn the_map_and_ultimatum_checks_take_the_price_check_key() {
        for slug in ["map-check-real-map-rare-t16-max-res", "ultimatum-check-survive-currency"] {
            let mut runtime = runtime(slug);
            runtime.key(rune::KeyEvent {
                key: rune::Key::Command('p'),
                mods: rune::Mods { cmd: true, ..rune::Mods::default() },
            });
            runtime.frame(1.0 / 60.0);
            let actions = &runtime.state.item_check.as_ref().expect("the item check").actions;
            assert!(
                actions.iter().any(|action| matches!(action, poe1::item_check::Action::PriceCheck(_))),
                "{slug}: {actions:?}"
            );
        }
    }

    /// A map's header names the item and its base; a blighted map keeps the item's own name.
    /// A map with no mods says so.
    #[test]
    fn the_map_check_shows_a_maps_name_and_its_empty_state() {
        let valdo = runtime("map-check-real-map-valdo-foil");
        assert_eq!(text_of(&valdo, "map-check-header-title").as_deref(), Some("Arid Territory"));
        assert_eq!(text_of(&valdo, "map-check-header-subtitle").as_deref(), Some("Valdo Map \u{b7} Corrupted"));
        assert_eq!(text_of(&valdo, "map-check-no-mods-text").as_deref(), Some("Item has no modifiers."));

        // A blighted area is named after the rare item and carries its corruption.
        let blighted = runtime("map-check-real-map-blighted-corrupted");
        assert_eq!(text_of(&blighted, "map-check-header-title").as_deref(), Some("Bleak Instigation"));
        assert_eq!(text_of(&blighted, "stat-0-text").as_deref(), Some("Area is inhabited by ranged monsters"));
        assert_eq!(text_of(&blighted, "stat-2-text").as_deref(), Some("20% increased Magic Monsters"));
    }

    /// The port's Inscribed Ultimatum card (`ultimatum-check-survive-currency`): the verdict
    /// badge, both sides of the deal, the value columns and one row per rolled modifier.
    #[test]
    fn the_ultimatum_check_shows_the_deal_and_the_verdict() {
        let runtime = runtime("ultimatum-check-survive-currency");
        assert_eq!(text_of(&runtime, "ultimatum-check-header-title").as_deref(), Some("Inscribed Ultimatum"));
        assert_eq!(
            text_of(&runtime, "ultimatum-check-header-subtitle").as_deref(),
            Some("Survive \u{b7} Area Level 83")
        );
        assert_eq!(text_of(&runtime, "ultimatum-check-sacrifice-text").as_deref(), Some("Vaal Orb \u{d7}20"));
        assert_eq!(text_of(&runtime, "ultimatum-check-reward-text").as_deref(), Some("Doubles sacrificed Currency"));
        // Vaal Orb is 4.35 chaos: the twenty it demands are 87, and doubling pays 174.
        assert_eq!(text_of(&runtime, "ultimatum-check-sacrifice-value-text").as_deref(), Some("87"));
        assert_eq!(text_of(&runtime, "ultimatum-check-reward-value-text").as_deref(), Some("174"));
        assert_eq!(text_of(&runtime, "ultimatum-check-profit").as_deref(), Some("+87"));
        assert_eq!(text_of(&runtime, "ultimatum-check-verdict-text").as_deref(), Some("Don't run"));
        assert_eq!(element(&runtime.elements(), "ultimatum-check-verdict").unwrap().fill, theme::ds::red().alpha(0.14));

        // Eight modifiers; the tier-II one carries its numeral, tier I does not.
        for index in 0..8 {
            assert!(runtime.find(&format!("ultimatum-mod-{index}")).is_some(), "row {index}");
        }
        assert!(runtime.find("ultimatum-mod-8").is_none(), "eight rows");
        assert_eq!(text_of(&runtime, "ultimatum-mod-0-name-text").as_deref(), Some("Stormcaller Runes"));
        assert_eq!(text_of(&runtime, "ultimatum-mod-0-tier").as_deref(), Some("II"));
        assert!(runtime.find("ultimatum-mod-1-tier").is_none(), "tier I draws no numeral");
        assert_eq!(
            text_of(&runtime, "ultimatum-mod-0-description-0").as_deref(),
            Some("Large runes will appear that will call deadly Lightning storms if you remain in them")
        );
        let elements = runtime.elements();
        assert_eq!(element(&elements, "ultimatum-mod-0").unwrap().fill, theme::ds::red_tint());
        assert_eq!(element(&elements, "ultimatum-mod-3").unwrap().fill, theme::ds::orange_tint());
        assert_eq!(element(&elements, "ultimatum-mod-1").unwrap().fill, rune::Color::TRANSPARENT);
        assert_eq!(
            text_of(&runtime, "ultimatum-check-monsters-text").as_deref(),
            Some("Monsters: 10% increased damage, 30% more life")
        );
    }

    /// Without poe.ninja prices the deal summary still reads: the design's muted dash, not a
    /// blank column (the live card used to open with no values when the price check had already
    /// taken the prices).
    #[test]
    fn the_ultimatum_check_shows_a_dash_without_prices() {
        let mut runtime = runtime("ultimatum-check-survive-currency");
        runtime.state.item_check.as_mut().expect("the item check").prices = wraex_poe1::prices::Prices::default();
        runtime.invalidate();
        settle(&mut runtime);

        assert_eq!(text_of(&runtime, "ultimatum-check-sacrifice-value-text").as_deref(), Some("\u{2014}"));
        assert_eq!(text_of(&runtime, "ultimatum-check-reward-value-text").as_deref(), Some("\u{2014}"));
        assert_eq!(text_of(&runtime, "ultimatum-check-profit").as_deref(), Some("\u{2014}"));
        let elements = runtime.elements();
        for key in
            ["ultimatum-check-sacrifice-value-text", "ultimatum-check-reward-value-text", "ultimatum-check-profit"]
        {
            assert_eq!(
                element(&elements, key).unwrap().text_color,
                Some(theme::ds::fg_muted()),
                "`{key}` is the card's muted placeholder"
            );
        }
    }

    /// Clicking a modifier marks its tier and every higher one for the profile, and the badge
    /// follows the marks.
    #[test]
    fn an_ultimatum_modifier_marks_its_tier_and_the_higher_ones() {
        use wraex_poe1::ultimatum_check::decision;

        let mut runtime = runtime("ultimatum-check-altar-currency");
        assert_eq!(text_of(&runtime, "ultimatum-check-verdict-text").as_deref(), Some("Run"));

        // `Deadly Monsters` is tier I (row 5): every tier is marked.
        click(&mut runtime, "ultimatum-mod-5");
        let config = &runtime.state.item_check.as_ref().unwrap().ultimatum;
        for tier in 1..=4 {
            assert_eq!(decision(config, 1, "Deadly Monsters", tier), Some('d'), "tier {tier}");
        }

        // `Razor Dance` is tier III (row 1): III and IV, not I and II.
        click(&mut runtime, "ultimatum-mod-1");
        let config = &runtime.state.item_check.as_ref().unwrap().ultimatum;
        assert_eq!(decision(config, 1, "Razor Dance", 1), Some('-'));
        assert_eq!(decision(config, 1, "Razor Dance", 2), Some('-'));
        assert_eq!(decision(config, 1, "Razor Dance", 3), Some('d'));
        assert_eq!(decision(config, 1, "Razor Dance", 4), Some('d'));

        // A deadly mark on the rolled tier shows the badge.
        assert_eq!(text_of(&runtime, "ultimatum-check-verdict-text").as_deref(), Some("Don't run"));
    }

    /// The profile buttons are the map check's: switching one switches both cards.
    #[test]
    fn the_ultimatum_check_shares_the_map_profile() {
        let mut runtime = runtime("ultimatum-check-survive-currency");
        click(&mut runtime, "ultimatum-check-profile-2");
        let check = runtime.state.item_check.as_ref().unwrap();
        assert_eq!(check.maps.profile, 2);
        assert_eq!(text_of(&runtime, "ultimatum-check-verdict-text").as_deref(), Some("Run"));
        assert!(runtime.find("ultimatum-check-profile-2").is_some());
    }

    /// The unseen eye, with `showNewMods` on, marks a modifier as unseen until its row is
    /// marked; the row itself cycles marks.
    #[test]
    fn the_ultimatum_eye_marks_an_unseen_modifier() {
        let mut runtime = runtime("ultimatum-check-altar-currency");
        assert!(runtime.find("ultimatum-mod-0-seen-icon").is_some(), "the eye for an unseen modifier");
        click(&mut runtime, "ultimatum-mod-0");
        runtime.frame(1.0 / 60.0);
        assert!(runtime.find("ultimatum-mod-0-seen-icon").is_none(), "marked, so the eye goes");
    }

    /// `ItemInfo.vue`: the item's name, its action list and the disabled Craft of Exile row.
    #[test]
    fn the_item_check_shows_a_rare_rings_actions() {
        let mut runtime = runtime("item-check-adv-rare-ring-mirrored-catalyst");
        assert_eq!(text_of(&runtime, "item-check-header-title").as_deref(), Some("Doom Band"));
        assert_eq!(text_of(&runtime, "item-check-wiki-label").as_deref(), Some("Open wiki"));
        assert_eq!(text_of(&runtime, "item-check-poedb-label").as_deref(), Some("Open poedb"));
        assert_eq!(text_of(&runtime, "item-check-stash-label").as_deref(), Some("Find in stash"));
        assert_eq!(text_of(&runtime, "item-check-coe-label").as_deref(), Some("Craft of Exile"));
        assert!(runtime.find("item-check-info").is_none(), "no DPS or dust panel for a ring");
        assert!(runtime.state.item_check.as_ref().unwrap().actions.is_empty(), "nothing runs by itself");

        click(&mut runtime, "item-check-wiki");
        click(&mut runtime, "item-check-poedb");
        click(&mut runtime, "item-check-coe");
        click(&mut runtime, "item-check-stash");
        // `fixtures/poe1/adv-rare-ring-mirrored-catalyst/item-check.json`, the reference's own
        // answer for this item. The mirrored ring has no Craft of Exile page, so that row is
        // disabled and its press does nothing.
        let fixture = item_check_fixture("poe1", "adv-rare-ring-mirrored-catalyst");
        assert_eq!(fixture.similar.name, "CLIENT->MAIN::user-action");
        let expected = vec![
            poe1::item_check::Action::Open(fixture.wiki),
            poe1::item_check::Action::Open(fixture.poedb),
            poe1::item_check::Action::Send(wraex_poe1::item_check::UserAction {
                name: "CLIENT->MAIN::user-action",
                payload: wraex_poe1::item_check::StashSearch {
                    action: "stash-search",
                    text: fixture.similar.payload.text,
                },
            }),
        ];
        assert_eq!(&runtime.state.item_check.as_ref().unwrap().actions, &expected);
    }

    /// A weapon gets its DPS rows and, being craftable, the CoE row, whose URL carries the
    /// whole item text (`hotkeyable-actions.ts` `openCoE`).
    #[test]
    fn the_item_check_shows_a_weapons_dps_and_opens_craft_of_exile() {
        let mut runtime = runtime("item-check-adv-rare-sword-cannot-use");
        assert_eq!(text_of(&runtime, "item-check-header-title").as_deref(), Some("Havoc Bite"));
        assert_eq!(text_of(&runtime, "item-check-dps-0-label").as_deref(), Some("Physical DPS: "));
        assert_eq!(text_of(&runtime, "item-check-dps-0-value").as_deref(), Some("137"));
        assert_eq!(text_of(&runtime, "item-check-dps-1-value").as_deref(), Some("62"));
        assert_eq!(text_of(&runtime, "item-check-dps-2-value").as_deref(), Some("199"));

        click(&mut runtime, "item-check-coe");
        let fixture = item_check_fixture("poe1", "adv-rare-sword-cannot-use");
        assert_eq!(
            runtime.state.item_check.as_ref().unwrap().actions,
            vec![poe1::item_check::Action::Open(fixture.craft_of_exile)]
        );
    }

    /// A unique's dust value with its icon, and a gem, which has neither dust nor a craft page.
    #[test]
    fn the_item_check_shows_dust_and_a_gems_actions() {
        let unique = runtime("item-check-adv-unique-timeless-jewel");
        assert_eq!(text_of(&unique, "item-check-header-title").as_deref(), Some("Lethal Pride"));
        assert_eq!(text_of(&unique, "item-check-dust-label").as_deref(), Some("Disenchanting"));
        assert_eq!(text_of(&unique, "item-check-dust-amount").as_deref(), Some("36,225"));
        let elements = unique.elements();
        let icon = element(&elements, "item-check-dust-icon").expect("the dust icon");
        assert_eq!(icon.label.as_deref(), Some("/images/dust.png"));

        let gem = runtime("item-check-gem-support-empower");
        assert_eq!(text_of(&gem, "item-check-header-title").as_deref(), Some("Empower Support"));
        assert!(gem.find("item-check-dps").is_none());
        assert!(gem.find("item-check-dust").is_none());
    }

    /// The action list's keyboard: Up/Down move the selection, Enter runs it, and the Ctrl
    /// shortcuts press their rows while the card is open.
    #[test]
    fn the_item_check_actions_take_the_keyboard() {
        let mut runtime = runtime("item-check-adv-rare-sword-cannot-use");
        assert_eq!(text_of(&runtime, "item-check-hint-label").as_deref(), Some("Open wiki"));

        runtime.key(rune::KeyEvent { key: rune::Key::Down, mods: rune::Mods::default() });
        runtime.frame(1.0 / 60.0);
        assert_eq!(text_of(&runtime, "item-check-hint-label").as_deref(), Some("Open poedb"));
        runtime.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
        runtime.frame(1.0 / 60.0);
        let fixture = item_check_fixture("poe1", "adv-rare-sword-cannot-use");
        assert_eq!(
            runtime.state.item_check.as_ref().unwrap().actions,
            vec![poe1::item_check::Action::Open(fixture.poedb)]
        );

        // The Ctrl shortcuts run a row without moving the selection.
        runtime.key(rune::KeyEvent {
            key: rune::Key::Command('e'),
            mods: rune::Mods { cmd: true, ..rune::Mods::default() },
        });
        runtime.frame(1.0 / 60.0);
        assert!(
            runtime
                .state
                .item_check
                .as_ref()
                .unwrap()
                .actions
                .iter()
                .any(|action| matches!(action, poe1::item_check::Action::Open(url) if url == &fixture.craft_of_exile))
        );
        runtime.key(rune::KeyEvent {
            key: rune::Key::Command('p'),
            mods: rune::Mods { cmd: true, ..rune::Mods::default() },
        });
        runtime.frame(1.0 / 60.0);
        assert!(
            runtime
                .state
                .item_check
                .as_ref()
                .unwrap()
                .actions
                .iter()
                .any(|action| matches!(action, poe1::item_check::Action::PriceCheck(_)))
        );
    }

    // ---- PoE2 (`ref/ee2`'s price check) ------------------------------------------------

    /// `Exiled Exchange 2`'s window on the Djinn Barya check: the two chips a trial coin
    /// gets, no stats chip, and the trade table the reference searched by itself.
    #[test]
    fn the_poe2_trial_coin_shows_its_area_level_and_listings() {
        let runtime = runtime("poe2-currency-djinn-barya");
        assert_eq!(text_of(&runtime, "filter-name-text").as_deref(), Some("Djinn Barya"));
        assert_eq!(text_of(&runtime, "price-check-class").as_deref(), Some("Currency"));
        assert_eq!(text_of(&runtime, "price-check-area-level").as_deref(), Some("Area level 65"));
        assert!(runtime.find("corrupted").is_none(), "a currency has no corruption state");
        // `awardedAscendancyPoints` and `areaLevel`, in `FiltersBlock.vue`'s chip order.
        assert_eq!(text_of(&runtime, "btn-ascendancy_points-label").as_deref(), Some("Points:"));
        assert_eq!(text_of(&runtime, "btn-ascendancy_points-min").as_deref(), Some("3"));
        assert_eq!(text_of(&runtime, "btn-area_level-label").as_deref(), Some("Area Level:"));
        assert_eq!(text_of(&runtime, "btn-area_level-min").as_deref(), Some("65"));
        assert!(runtime.find("btn-stats").is_none(), "it has no stat filters");
        // The header's poe.ninja rate, `Math.round(xchgRate)`.
        assert_eq!(text_of(&runtime, "titlebar-exchange-rate").as_deref(), Some("132"));
        // `listingType: 'securable'` is the reference's `Instant`.
        assert_eq!(text_of(&runtime, "online-filter-label").as_deref(), Some("Instant"));
        assert!(runtime.find("search-label").is_none(), "it searches as soon as it opens");
        assert_eq!(text_of(&runtime, "trade-matched-total").as_deref(), Some("26"));
        // `TradeItem.vue`: the price, with the normalised price in divines where it differs.
        assert_eq!(text_of(&runtime, "listing-0-price").as_deref(), Some("3 divine"));
        assert_eq!(text_of(&runtime, "listing-1-price").as_deref(), Some("11111 exalted (84 div)"));
        assert_eq!(text_of(&runtime, "listing-15-price").as_deref(), Some("1 mirror (9970 div)"));
        assert_eq!(text_of(&runtime, "listing-19-price").as_deref(), Some("30000 divine"));
        assert!(runtime.find("listing-20-price").is_none(), "twenty rows, no more");
    }

    /// EE2's rare item: its two presets, the flat stat rows with their tags and tiers, the
    /// elemental-dps buttons, and the twenty listings the Search button fetches.
    #[test]
    fn the_poe2_rare_bow_lists_its_stat_rows() {
        let mut runtime = runtime("poe2-ee2-rare-item");
        // The header names the item and puts the trade category on its subtitle.
        assert_eq!(text_of(&runtime, "filter-name-text").as_deref(), Some("Oblivion Strike"));
        assert_eq!(text_of(&runtime, "price-check-class").as_deref(), Some("Bow"));
        assert_eq!(text_of(&runtime, "corrupted-label").as_deref(), Some("Not Corrupted"));
        assert_eq!(text_of(&runtime, "btn-item_level-label").as_deref(), Some("Item Level:"));
        assert_eq!(text_of(&runtime, "btn-item_level-min").as_deref(), Some("80"));
        assert_eq!(text_of(&runtime, "btn-stats-label").as_deref(), Some("2 of 8, stats"));
        // `createPresets` returns the pseudo and the base-item preset for it.
        assert_eq!(text_of(&runtime, "preset-0-label").as_deref(), Some("Pseudo"));
        assert_eq!(text_of(&runtime, "preset-1-label").as_deref(), Some("Base item"));

        // `FilterModifier.vue`: the label carries the roll, in `ItemModifierText`'s face.
        let rows = [
            (0, "Total DPS: 173"),
            (1, "Elemental DPS: 103"),
            (3, "Attacks per Second: 1.2"),
            (4, "Critical Hit Chance: 5%"),
            (5, "57 to Accuracy Rating"),
            (6, "15% increased Light Radius"),
        ];
        for (index, label) in rows {
            assert_eq!(text_of(&runtime, &format!("stat-{index}-text")).as_deref(), Some(label), "row {index}");
        }
        assert!(runtime.find("stat-2").is_none(), "Physical DPS is hidden by default");
        assert!(runtime.find("stat-7").is_none(), "so is the empty-modifier count");
        // The q20 notice and the roll fields (`wc` 155, `max` empty).
        assert_eq!(text_of(&runtime, "stat-0-quality-text").as_deref(), Some("Q 20%"));
        assert_eq!(text_of(&runtime, "stat-0-min").as_deref(), Some("155"));
        // The max field is empty and shows `FilterModifier.vue`'s placeholder.
        assert_eq!(text_of(&runtime, "stat-0-max").as_deref(), Some(""));
        assert_eq!(runtime.find("stat-0-max").map(|_| "max"), Some("max"));
        // `FilterModifierTiers.vue` and the tag beside it.
        assert_eq!(text_of(&runtime, "tier-tier-1-0-text").as_deref(), Some("Tier 1"));
        assert_eq!(text_of(&runtime, "tag-explicit-text").as_deref(), Some("explicit"));
        // `FilterModifierItemIsElemental.vue`: the "Any" option is the one the presets chose.
        assert!(runtime.find("stat-1-element-lightning").is_some());

        // A rare waits for the Search button; pressing it lands the recorded answer.
        assert_eq!(text_of(&runtime, "search-label").as_deref(), Some("Search"));
        assert!(runtime.find("trade-table").is_none());
        click(&mut runtime, "search");
        assert!(
            runtime.state.poe2.as_ref().unwrap().trade.error.is_none(),
            "{:?}",
            runtime.state.poe2.as_ref().unwrap().trade.error
        );
        assert_eq!(text_of(&runtime, "trade-matched-total").as_deref(), Some("10000"));
        assert_eq!(text_of(&runtime, "listing-0-price").as_deref(), Some("1 exalted"));
        assert_eq!(text_of(&runtime, "listing-0-ilvl").as_deref(), Some("66"));
        assert_eq!(text_of(&runtime, "listing-0-date").as_deref(), Some("5 mo. ago"));
        assert_eq!(text_of(&runtime, "listing-19-price").as_deref(), Some("1 exalted"));
        assert!(runtime.find("listing-20-price").is_none(), "twenty rows, no more");

        // Choosing an element swaps in that element's roll; the search body changes with
        // it, which is why the click comes after the recorded answer's assertions.
        click(&mut runtime, "stat-1-element-lightning");
        assert_eq!(
            runtime
                .state
                .poe2
                .as_ref()
                .and_then(|check| check.stat(1))
                .and_then(|stat| stat.option)
                .and_then(|o| o.value),
            Some(3.0)
        );
    }

    /// `FiltersBlock.vue`'s preset tabs: the base-item preset replaces the pseudo rows.
    #[test]
    fn the_poe2_preset_tabs_replace_the_rows() {
        let mut runtime = runtime("poe2-ee2-rare-item");
        click(&mut runtime, "preset-1");
        let check = runtime.state.poe2.as_ref().unwrap();
        assert_eq!(check.active_preset().map(|preset| preset.id.as_str()), Some("filters.preset_base_item"));
        assert_eq!(text_of(&runtime, "stat-0-text").as_deref(), Some("Adds 43 to 43 Lightning Damage"));
        // The results belonged to the old preset, so the Search button is back.
        assert!(runtime.find("search-label").is_some());
    }

    /// EE2's unique: no tag line (a unique's explicit mods carry no tag), the roll sliders
    /// under the min/max fields, and the `?` a poe.ninja-less unique keeps.
    #[test]
    fn the_poe2_unique_shows_its_roll_sliders() {
        let runtime = runtime("poe2-ee2-unique-item");
        assert_eq!(text_of(&runtime, "filter-name-text").as_deref(), Some("The Eternal Spark"));
        assert_eq!(text_of(&runtime, "corrupted-label").as_deref(), Some("Not Corrupted"));
        assert_eq!(text_of(&runtime, "trend-price").as_deref(), Some("?"));
        assert_eq!(text_of(&runtime, "btn-stats-label").as_deref(), Some("2 of 5, stats"));
        assert_eq!(text_of(&runtime, "stat-0-text").as_deref(), Some("56% increased Energy Shield"));
        // The third stat is the second visible row: the constant rolls between are hidden.
        assert_eq!(text_of(&runtime, "stat-2-text").as_deref(), Some("26% to Lightning Resistance"));
        // `StatRollSlider.vue`: the bounds at its ends, the roll's fields above it.
        assert_eq!(text_of(&runtime, "stat-0-min").as_deref(), Some("54"));
        assert_eq!(text_of(&runtime, "stat-0-slider-min").as_deref(), Some("50"));
        assert_eq!(text_of(&runtime, "stat-0-slider-max").as_deref(), Some("70"));
        assert!(runtime.find("stat-0-slider-tick").is_some());
        assert!(runtime.find("tag-explicit").is_none(), "a unique's explicit mods show no tag");
        // A unique searches when it opens.
        assert_eq!(text_of(&runtime, "trade-matched-total").as_deref(), Some("866"));
    }

    /// EE2's images: the item's art in the card header (`ItemQuickPrice.vue`'s `itemImg`),
    /// and the item-editor button's `augments/empty-socket.png` (`FiltersBlock.vue`).
    #[test]
    fn the_poe2_window_shows_its_item_art_and_socket() {
        let unique = runtime("poe2-ee2-unique-item");
        let elements = unique.elements();
        let art = element(&elements, "price-check-icon").expect("the unique's art");
        assert_eq!(art.role, "img");
        assert!(
            art.label.as_deref().is_some_and(|label| label.starts_with("https://web.poecdn.com/")),
            "{:?}",
            art.label
        );

        // A bow is a weapon the item editor can add runes to: the empty-socket art.
        let bow = runtime("poe2-ee2-rare-item");
        let elements = bow.elements();
        let socket = element(&elements, "item-editor-icon").expect("the editor's socket");
        assert_eq!(socket.role, "img");
        assert_eq!(socket.label.as_deref(), Some("/images/augments/empty-socket.png"));
        // The header always has the item's art, even when poe.ninja has no price row.
        assert!(element(&elements, "price-check-icon").is_some());
        assert!(element(&elements, "trend-item-icon").is_none(), "the old trend row's art is gone");
    }

    /// EE2's waystone: the map tier chip, "Stats ignored", the Explicit toggle and the
    /// unknown modifier with its reload button.
    #[test]
    fn the_poe2_waystone_shows_its_unknown_modifier() {
        let mut runtime = runtime("poe2-ee2-rare-map");
        assert_eq!(text_of(&runtime, "filter-name-text").as_deref(), Some("Desolate Route"));
        assert_eq!(text_of(&runtime, "price-check-class").as_deref(), Some("Map"));
        assert_eq!(text_of(&runtime, "btn-map_tier-label").as_deref(), Some("Map Tier:"));
        assert_eq!(text_of(&runtime, "btn-map_tier-min").as_deref(), Some("14"));
        assert_eq!(text_of(&runtime, "btn-stats-label").as_deref(), Some("Stats ignored"));
        assert_eq!(text_of(&runtime, "show-hidden-label").as_deref(), Some("Explicit"));
        // The revives row is hidden (`filters.hide_revives`), so the visible rows start at 1.
        let rows = [(1, "Monster Pack Size: 34%"), (2, "Monster Rarity: 28%"), (3, "Waystone Drop Chance: 75%")];
        for (index, label) in rows {
            assert_eq!(text_of(&runtime, &format!("stat-{index}-text")).as_deref(), Some(label), "row {index}");
        }
        // The trade site's data has no stat for the last line: it stays unknown.
        let text = text_of(&runtime, "unknown-0-text").unwrap_or_default();
        assert!(text.contains("Monster Critical Damage Bonus"), "{text}");
        assert_eq!(text_of(&runtime, "unknown-0-type").as_deref(), Some("explicit —"));
        assert_eq!(text_of(&runtime, "unknown-0-unrecognized").as_deref(), Some("Not recognized modifier"));
        assert!(runtime.find("unknown-0-reload-button").is_some());
        // A waystone waits for Search too.
        click(&mut runtime, "search");
        assert_eq!(text_of(&runtime, "trade-matched-total").as_deref(), Some("9002"));
        assert!(runtime.find("listing-head-ilvl").is_none(), "no iLvl filter, no iLvl column");
    }

    /// Text that isn't a PoE2 item: the error box and the raw block, with EE2's reload
    /// button among the error's actions.
    #[test]
    fn a_poe2_text_that_is_not_an_item_shows_the_error() {
        let runtime = runtime("poe2-error-not-an-item");
        assert_eq!(text_of(&runtime, "error-name").as_deref(), Some("An error occurred while parsing the item"));
        assert_eq!(
            text_of(&runtime, "error-message").as_deref(),
            Some("This is probably a bug and you can report it on GitHub.")
        );
        assert!(runtime.find("error-reload").is_some());
        let raw = text_of(&runtime, "error-raw-text").expect("the raw text block");
        assert!(raw.contains("This is not an item"), "{raw}");
        assert!(runtime.find("filter-name-text").is_none());
    }

    /// EE2's bulk table (`TradeBulk.vue`): the three currency buttons and the selected
    /// table's eight rows. A screenshot case never reaches it (no exchange answer was
    /// recorded for PoE2), so the state is built here from an `execBulkSearch` result.
    #[test]
    fn the_poe2_bulk_table_shows_a_currencys_offers() {
        use crate::poe2::price_check::trade::bulk::{BulkPricingResult, BulkSearch};
        use crate::poe2::price_check::trade::{BulkCurrency, BulkResults};
        use wraex_poe2::results::AccountStatus;

        let mut app = App::with_mode_poe2(&corpus_poe2("ee2-uncut-skill-gem"), Mode::Replay);
        let check = app.poe2.as_mut().expect("the PoE2 window");
        assert_eq!(check.trade.api(check), wraex_poe2::trade::Api::Bulk, "an uncut gem trades in bulk");
        let row = |id: &str, exchange: f64, item: f64, stock: f64| BulkPricingResult {
            id: id.to_owned(),
            relative_date: "1 day ago".to_owned(),
            exchange_amount: exchange,
            item_amount: item,
            stock,
            account_status: AccountStatus::Online,
            is_mine: false,
            account_name: "someone".to_owned(),
            ign: "Someone".to_owned(),
        };
        check.trade.error = None;
        check.do_search = true;
        check.trade.selected = BulkCurrency::Divine;
        check.trade.bulk = Some(BulkResults {
            divine: Some(BulkSearch {
                query_id: "query".to_owned(),
                have_tag: "divine".to_owned(),
                total: 9.0,
                listed: vec![row("a", 2.0, 1.0, 12.0), row("b", 4.0, 2.0, 3.0)],
            }),
            ..Default::default()
        });
        let runtime = runtime_app(app, scene_size(None));
        assert_eq!(text_of(&runtime, "bulk-currency-divine-total").as_deref(), Some("9"));
        assert_eq!(text_of(&runtime, "bulk-currency-exalted-total").as_deref(), Some("?"));
        assert_eq!(text_of(&runtime, "bulk-head-exchange-left").as_deref(), Some("div"));
        // `Number((exchangeAmount / itemAmount).toFixed(4))` and the amounts as sent.
        assert_eq!(text_of(&runtime, "bulk-0-price").as_deref(), Some("2"));
        assert_eq!(text_of(&runtime, "bulk-0-exchange-left").as_deref(), Some("2"));
        assert_eq!(text_of(&runtime, "bulk-1-price").as_deref(), Some("2"));
        assert_eq!(text_of(&runtime, "bulk-1-exchange-right").as_deref(), Some("2"));
        assert_eq!(text_of(&runtime, "bulk-0-stock").as_deref(), Some("12"));
        assert_eq!(text_of(&runtime, "bulk-1-fulfill").as_deref(), Some("1"));
        assert!(runtime.find("bulk-2-price").is_none(), "two offers, the rest of the table is empty");

        // `$style.currencyIcon`: the reference's three art files (`exa.png` for the exalted orb),
        // drawn — so decoded, and greyscale — rather than left as placeholders.
        let elements = runtime.elements();
        for (key, label) in [
            ("bulk-currency-exalted-icon", "/images/exa.png"),
            ("bulk-currency-chaos-icon", "/images/chaos.png"),
            ("bulk-currency-divine-icon", "/images/divine.png"),
        ] {
            let icon = element(&elements, key).unwrap_or_else(|| panic!("no `{key}`"));
            assert_eq!(icon.role, "img", "{key}");
            assert_eq!(icon.label.as_deref(), Some(label), "{key}");
        }
    }

    /// The item listings: Down and Up move the selected row, a press selects one, and Enter
    /// copies that listing's whisper. The footer reports the copy until the clock runs on.
    #[test]
    fn the_poe2_listings_select_with_the_arrows_and_enter_copies_the_whisper() {
        // The live window's height, so the table's third row is inside the card's clip.
        let mut runtime = runtime_app(
            App::with_mode_poe2(&crate::corpus_poe2("ee2-rare-item"), Mode::Replay),
            (crate::poe2::price_check::WIDTH, HEIGHT),
        );
        click(&mut runtime, "search");
        assert_eq!(runtime.state.poe2.as_ref().unwrap().selected, 0, "the first row starts selected");
        press_key(&mut runtime, rune::Key::Down);
        assert_eq!(runtime.state.poe2.as_ref().unwrap().selected, 1);
        press_key(&mut runtime, rune::Key::Up);
        assert_eq!(runtime.state.poe2.as_ref().unwrap().selected, 0);
        press_key(&mut runtime, rune::Key::Up);
        assert_eq!(runtime.state.poe2.as_ref().unwrap().selected, 0, "the first row is the top");

        click(&mut runtime, "listing-row-3");
        assert_eq!(runtime.state.poe2.as_ref().unwrap().selected, 3, "a press selects the row");
        press_key(&mut runtime, rune::Key::Enter);
        let whisper = copied(&mut runtime);
        assert!(whisper.starts_with('@'), "{whisper}");
        assert!(whisper.contains("Hi, I would like to buy your Rider Bow"), "{whisper}");
        assert!(whisper.contains("listed for 1 exalted in Standard"), "{whisper}");
        assert_eq!(text_of(&runtime, "price-check-status").as_deref(), Some("Copied"));
        runtime.frame(2.0);
        assert!(runtime.find("price-check-status").is_none(), "the status is brief");
    }

    /// The bulk table: the selected offer's whisper is the bulk exchange's (`for my N div`).
    #[test]
    fn the_poe2_bulk_rows_select_and_enter_copies_an_offer() {
        use crate::poe2::price_check::trade::bulk::{BulkPricingResult, BulkSearch};
        use crate::poe2::price_check::trade::{BulkCurrency, BulkResults};
        use wraex_poe2::results::AccountStatus;

        let mut app = App::with_mode_poe2(&corpus_poe2("ee2-uncut-skill-gem"), Mode::Replay);
        let check = app.poe2.as_mut().expect("the PoE2 window");
        let row = |id: &str, exchange: f64, item: f64| BulkPricingResult {
            id: id.to_owned(),
            relative_date: "1 day ago".to_owned(),
            exchange_amount: exchange,
            item_amount: item,
            stock: 12.0,
            account_status: AccountStatus::Online,
            is_mine: false,
            account_name: "someone".to_owned(),
            ign: "Someone".to_owned(),
        };
        check.trade.error = None;
        check.do_search = true;
        check.trade.selected = BulkCurrency::Divine;
        check.trade.bulk = Some(BulkResults {
            divine: Some(BulkSearch {
                query_id: "query".to_owned(),
                have_tag: "divine".to_owned(),
                total: 9.0,
                listed: vec![row("a", 2.0, 1.0), row("b", 4.0, 2.0)],
            }),
            ..Default::default()
        });
        let mut runtime = runtime_app(app, scene_size(None));
        press_key(&mut runtime, rune::Key::Down);
        assert_eq!(runtime.state.poe2.as_ref().unwrap().selected, 1);
        click(&mut runtime, "listing-row-0");
        press_key(&mut runtime, rune::Key::Enter);
        let whisper = copied(&mut runtime);
        assert!(whisper.contains("for my 2 Divine Orb"), "{whisper}");
        assert!(whisper.contains("in Standard"), "{whisper}");
    }

    /// The footer hints are bound to their keys: `Copy whisper` copies, `Actions` asks for the
    /// action list, and Escape closes the card as the close button does.
    #[test]
    fn the_poe2_footer_and_escape_drive_the_card() {
        let mut runtime = runtime("poe2-currency-djinn-barya");
        click(&mut runtime, "price-check-copy");
        assert!(copied(&mut runtime).contains("Hi, I would like to buy your"));
        click(&mut runtime, "price-check-actions");
        assert!(runtime.state.poe2.as_ref().unwrap().actions_open);
        press_key(&mut runtime, rune::Key::Command('k'));
        assert!(runtime.state.poe2.as_ref().unwrap().actions_open);

        press_key(&mut runtime, rune::Key::Escape);
        assert!(!runtime.state.poe2.as_ref().unwrap().open, "Escape closes it");
        assert!(runtime.find("price-check-header").is_none());
    }

    /// Ctrl C on the unknown-item card copies its item text; the footer reports it.
    #[test]
    fn the_poe2_unknown_item_card_copies_its_text() {
        let mut runtime = runtime("poe2-error-not-an-item");
        press_key(&mut runtime, rune::Key::Command('c'));
        let text = copied(&mut runtime);
        assert!(text.contains("This is not an item"), "{text}");
        assert_eq!(text_of(&runtime, "price-check-status").as_deref(), Some("Copied"));
        // The card's Enter hint asks for the league's prices again; a scene has no worker.
        press_key(&mut runtime, rune::Key::Enter);
        assert!(runtime.state.poe2.as_ref().unwrap().open);
        assert!(runtime.find("error-raw-text").is_some());
        runtime.frame(2.0);
        assert!(runtime.state.poe2.as_ref().unwrap().status().is_none(), "the status is brief");
    }

    /// The rate-limited search's footer counts the wait down from the error and lets Ctrl R
    /// retry once it has run out.
    #[test]
    fn the_poe2_rate_limit_counts_down_and_ctrl_r_retries() {
        let mut runtime = runtime("poe2-ee2-rare-item-rate-limited");
        assert_eq!(text_of(&runtime, "error-retry-label").as_deref(), Some("Retry in 0:60"));
        assert!(!runtime.state.poe2.as_ref().unwrap().retry_allowed());
        press_key(&mut runtime, rune::Key::Command('r'));
        assert!(!runtime.state.poe2.as_ref().unwrap().retry_allowed(), "still counting down");

        runtime.frame(60.0);
        assert_eq!(text_of(&runtime, "error-retry-label").as_deref(), Some("Retry in 0:00"));
        assert!(runtime.state.poe2.as_ref().unwrap().retry_allowed());
        press_key(&mut runtime, rune::Key::Command('r'));
        runtime.frame(0.0);
        assert_eq!(text_of(&runtime, "error-retry-label").as_deref(), Some("Retry in 0:60"));
    }

    /// The header's `⇄ 132` button opens the divine table in the core currency.
    #[test]
    fn the_poe2_exchange_rate_button_opens_its_popover() {
        let mut runtime = runtime("poe2-currency-djinn-barya");
        assert!(runtime.find("exchange-popover").is_none());
        click(&mut runtime, "titlebar-exchange");
        assert!(runtime.find("exchange-popover").is_some());
        assert_eq!(text_of(&runtime, "exchange-3").as_deref(), Some("0.3 div \u{21d2} 40 ex"));
        assert!(runtime.find("exchange-divine-icon").is_some());
    }

    /// Closing one game's window leaves the other's state alone.
    #[test]
    fn the_poe2_window_closes_on_its_own() {
        let mut runtime = runtime("poe2-ee2-unique-item");
        click(&mut runtime, "titlebar-close");
        assert!(!runtime.state.poe2.as_ref().unwrap().open);
        assert!(runtime.state.price_check.open);
        assert!(runtime.find("titlebar").is_none());
    }

    // ---- PoE2's item check / map check ---------------------------------------------------

    /// EE2's waystone check: every stat (with its type) and the unknown modifier the live trade
    /// data leaves untranslated, plus the wording notice.
    #[test]
    fn the_poe2_map_check_lists_a_waystones_stats() {
        let runtime = runtime("poe2-map-check-ee2-rare-map");
        assert_eq!(text_of(&runtime, "map-check-header-title").as_deref(), Some("Desolate Route"));
        assert_eq!(text_of(&runtime, "map-check-header-subtitle").as_deref(), Some("Waystone (Tier 14)"));
        let expected = [
            "Area has patches of Shocked Ground",
            "28% increased Monster Damage",
            "Monsters fire 2 additional Projectiles",
            "Monsters have 293% increased Critical Hit Chance",
        ];
        for (index, label) in expected.iter().enumerate() {
            assert_eq!(text_of(&runtime, &format!("stat-{index}-text")).as_deref(), Some(*label), "row {index}");
        }
        assert!(runtime.find("stat-4").is_none(), "four prepared stats");
        // The live trade data renames `#% to Monster Critical Damage Bonus`, so EE2's own page
        // (which reads the same recorded answer) shows it as an unknown modifier too.
        let unknown = text_of(&runtime, "map-check-unknown-0-text").expect("the unknown modifier line");
        assert!(unknown.starts_with("Not recognized modifier \u{2014} "), "{unknown}");
        assert!(unknown.ends_with("to Monster Critical Damage Bonus"), "{unknown}");
        assert!(runtime.find("map-check-outdated-text").is_some());
    }

    /// EE2's item info on a rare with a price note: the DPS rows, CoE and the same-priced row,
    /// whose stash search sends the note and, with `samePricedType: "both"`, the item's name.
    #[test]
    fn the_poe2_item_check_searches_a_priced_rare() {
        let mut runtime = runtime("poe2-item-check-note-rare-bow");
        assert_eq!(text_of(&runtime, "item-check-header-title").as_deref(), Some("Oblivion Strike"));
        assert_eq!(text_of(&runtime, "item-check-dps-0-value").as_deref(), Some("58"));
        assert_eq!(text_of(&runtime, "item-check-dps-1-value").as_deref(), Some("103"));
        assert_eq!(text_of(&runtime, "item-check-dps-2-value").as_deref(), Some("161"));
        assert!(runtime.find("item-check-coe").is_some());
        assert!(runtime.find("item-check-price").is_some(), "the price note shows its row");
        assert_eq!(text_of(&runtime, "item-check-price-label").as_deref(), Some("Search same-priced items"));

        click(&mut runtime, "item-check-wiki");
        click(&mut runtime, "item-check-poedb");
        click(&mut runtime, "item-check-price");
        click(&mut runtime, "item-check-stash");
        let actions = &runtime.state.item_check_poe2.as_ref().unwrap().actions;
        assert_eq!(actions[0], poe2::item_check::Action::Open("https://www.poe2wiki.net/wiki/Rider Bow".to_owned()));
        assert_eq!(actions[1], poe2::item_check::Action::Open("https://poe2db.tw/us/Bows#ModifiersCalc".to_owned()));
        match &actions[2] {
            poe2::item_check::Action::Send(action) => {
                assert_eq!(action.payload.action, "stash-search");
                let text = action.payload.text.as_deref().expect("the note and the name");
                assert_eq!(text, "\"~price 5 exalted\"\"Rider Bow\"");
            }
            other => panic!("{other:?}"),
        }
        match &actions[3] {
            poe2::item_check::Action::Send(action) => assert_eq!(action.payload.text.as_deref(), Some("\"Rider Bow\"")),
            other => panic!("{other:?}"),
        }
    }

    /// A unique has a disabled craft row and no DPS, and no price note; an uncut gem has CoE but
    /// still no DPS.
    #[test]
    fn the_poe2_item_check_hides_what_the_item_lacks() {
        let unique = runtime("poe2-item-check-ee2-unique-item");
        assert_eq!(text_of(&unique, "item-check-header-title").as_deref(), Some("The Eternal Spark"));
        assert_eq!(text_of(&unique, "item-check-coe-label").as_deref(), Some("Craft of Exile"));
        assert_eq!(text_of(&unique, "item-check-price-label").as_deref(), Some("Search same-priced items"));
        assert!(unique.find("item-check-dps").is_none());

        let gem = runtime("poe2-item-check-ee2-uncut-skill-gem");
        assert_eq!(text_of(&gem, "item-check-header-title").as_deref(), Some("Uncut Skill Gem (Level 19)"));
        assert!(gem.find("item-check-coe").is_some());
        assert!(gem.find("item-check-dps").is_none());
    }

    // ---- The quick-math bar (issue #6) ---------------------------------------------------

    /// The scene lays the bar out as the window: the issue's expression evaluates to 570, the
    /// card fills the render and nothing is clipped.
    #[test]
    #[expect(clippy::float_cmp_const, reason = "the card's rect is the scene's exact layout")]
    fn the_quick_math_scene_shows_its_grouped_result() {
        assert_eq!(scene_size(Some("quick-math")), (quick_math::WIDTH, quick_math::HEIGHT));
        let runtime = runtime("quick-math");
        assert_eq!(text_of(&runtime, "quick-math-result").as_deref(), Some("570"));
        assert_eq!(text_of(&runtime, "quick-math-result-caption").as_deref(), Some("result"));
        assert_eq!(text_of(&runtime, "quick-math-history-0-expression").as_deref(), Some("2737 / 20"));
        assert_eq!(text_of(&runtime, "quick-math-history-0-value").as_deref(), Some("136.85"));
        assert_eq!(text_of(&runtime, "quick-math-hint-copy-label").as_deref(), Some("Copy 570"));
        let elements = runtime.elements();
        let card = element(&elements, quick_math::WM_TYPE).expect("the bar");
        assert_eq!(card.rect, [0.0, 0.0, quick_math::WIDTH, quick_math::HEIGHT], "the scene's window is the card");
        let input = element(&elements, "quick-math-input").expect("the expression field");
        assert_eq!(input.text.as_deref(), Some("1.5k / 3 + (20 - 2.5) * 4"));
    }

    /// A bad expression shows the evaluator's own message, in the error colour.
    #[test]
    fn the_quick_math_scene_shows_a_division_by_zero() {
        let runtime = runtime("quick-math-error");
        assert_eq!(text_of(&runtime, "quick-math-result").as_deref(), Some("division by zero"));
    }

    /// Typing re-evaluates: the view reads the field, so the result follows it live.
    #[test]
    fn the_quick_math_bar_updates_its_result_live() {
        let mut runtime = runtime("quick-math");
        replace_input(&mut runtime, "quick-math-input", "2k*3");
        assert_eq!(runtime.state.quick_math.text(), "2k*3");
        assert_eq!(text_of(&runtime, "quick-math-result").as_deref(), Some("6,000"));
    }

    /// An empty bar shows a muted dash and says what Enter and Escape do rather than an error.
    #[test]
    fn the_empty_quick_math_bar_shows_its_hint() {
        let runtime = runtime("quick-math-empty");
        assert_eq!(text_of(&runtime, "quick-math-result").as_deref(), Some("\u{2014}"));
        assert_eq!(text_of(&runtime, "quick-math-result-caption").as_deref(), Some("Enter copies \u{b7} Esc closes"));
        assert_eq!(text_of(&runtime, "quick-math-input").as_deref(), Some(""));
    }

    /// A freshly opened bar takes typed keys without a click: [`quick_math::QuickMath::open`]
    /// focuses the field through its model. The hotkey path relies on it: the first key the
    /// Windows hook holds back is typed into this field once the overlay has the focus.
    #[test]
    fn a_freshly_opened_quick_math_bar_takes_typed_keys_without_a_click() {
        // The bar is summoned over an already-drawn window, as the hotkey does: it was not on
        // screen before this frame.
        let mut runtime = runtime(SCENES[0].0);
        runtime.state.quick_math.open();
        runtime.invalidate();
        runtime.frame(1.0 / 60.0);
        assert_eq!(text_of(&runtime, "quick-math-input").as_deref(), Some(""));
        for character in ["2", "*", "3"] {
            runtime.key(rune::KeyEvent { key: rune::Key::Text(character.into()), mods: rune::Mods::default() });
            runtime.frame(1.0 / 60.0);
        }
        assert_eq!(runtime.state.quick_math.text(), "2*3", "the field took the keys without a click");
        assert_eq!(text_of(&runtime, "quick-math-result").as_deref(), Some("6"));
    }

    /// Enter submits the typed expression: the bar closes and the shell is handed the plain
    /// value. `ArrowUp` and `ArrowDown` walk the history around the draft.
    #[test]
    fn enter_copies_the_quick_math_value_and_arrow_up_restores_it() {
        let mut runtime = runtime("quick-math");
        replace_input(&mut runtime, "quick-math-input", "2k*3");
        runtime.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
        runtime.frame(1.0 / 60.0);
        assert!(!runtime.state.quick_math.open, "Enter closes the bar");
        assert_eq!(runtime.state.quick_math.take_copied().as_deref(), Some("6000"));

        // Reopen: the history kept the expression. ArrowUp brings it back, ArrowDown returns to
        // the empty draft.
        runtime.state.quick_math.open();
        runtime.invalidate();
        runtime.frame(1.0 / 60.0);
        click(&mut runtime, "quick-math-input");
        runtime.key(rune::KeyEvent { key: rune::Key::Up, mods: rune::Mods::default() });
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.state.quick_math.text(), "2k*3");
        assert_eq!(text_of(&runtime, "quick-math-result").as_deref(), Some("6,000"));
        runtime.key(rune::KeyEvent { key: rune::Key::Down, mods: rune::Mods::default() });
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.state.quick_math.text(), "");
    }

    /// Escape dismisses the bar without touching the history.
    #[test]
    fn escape_closes_the_quick_math_bar() {
        let mut runtime = runtime("quick-math");
        click(&mut runtime, "quick-math-input");
        runtime.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
        runtime.frame(1.0 / 60.0);
        assert!(!runtime.state.quick_math.open);
        assert!(runtime.find("quick-math-result").is_none());
    }

    /// The footer's hints are buttons bound to the keys they show: `Copy 570 ↵` submits and
    /// `Close Esc` closes.
    #[test]
    fn the_quick_math_footer_hints_copy_and_close() {
        let mut copying = runtime("quick-math");
        assert_eq!(text_of(&copying, "quick-math-hint-copy-label").as_deref(), Some("Copy 570"));
        click(&mut copying, "quick-math-hint-copy");
        assert!(!copying.state.quick_math.open, "copying submits and closes");
        assert_eq!(copying.state.quick_math.take_copied().as_deref(), Some("570"));

        let mut closing = runtime("quick-math");
        click(&mut closing, "quick-math-hint-close");
        assert!(!closing.state.quick_math.open, "Close closes");
    }
}
