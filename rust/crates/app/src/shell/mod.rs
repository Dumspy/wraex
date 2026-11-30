//! The running app: what upstream's Electron main process does around the Rune windows.
//!
//! Upstream is two processes: the renderer draws widgets (`ref/*/renderer`), and the main
//! process owns the tray, the global hotkeys, the clipboard, the update check and the
//! leagues (`ref/*/main`). [`wraex_platform`] ports that main process's logic into state
//! machines; this module is the glue that gives them an OS and a Rune app:
//!
//! 1. **Settings** ([`config`]): Wraex's own `config.json`, or upstream's imported once as a
//!    copy, fed through the game's `host_config`.
//! 2. **Startup work** ([`spawn_startup_work`]): the trade site's leagues, the game data and
//!    poe.ninja's prices on a worker, like the renderer's `useLeagues`/`usePoeninja`.
//! 3. **Tray** ([`tray`], [`wraex_platform::tray`]): the icon and its three entries, created
//!    on the UI thread once Rune's event loop runs.
//! 4. **Hotkeys**: the config's shortcuts in Rune's global-shortcut API, each press run
//!    through [`wraex_platform::shortcuts::Shortcuts::press`] with the OS [`keys`] and
//!    [`clipboard`]. A `copy-item` press opens a window next to the cursor. Wraex's own
//!    quick-math bar ([`crate::quick_math`]) is one of them (`quickMathKey`); it opens inactive
//!    like a widget, and on Windows the keyboard hook holds back the keys typed into it until
//!    the overlay takes the focus, then types them again.
//! 5. **Update check** ([`updates`]): at launch and every 16 hours, shown on the settings
//!    window's About page.
//! 6. **Actions** ([`dispatch`]): the widgets record what their buttons ask for; the shell
//!    opens the browser, types a stash search or quits. A widget's own config — the `anchor` a
//!    drag wrote, the `wmZorder` a press set — is written back in the next poll
//!    ([`Live::save_widget_config`]), as upstream's `saveConfig()` does on the overlay's blur,
//!    so positions and the paint order survive a restart.
//!
//! # The game's window (PLAN.md phase 2)
//!
//! On Windows the shell starts [`wraex_platform::window::Watcher`], the Win32 hook that finds
//! the game's window by the config's `windowTitle` and reports its focus, moves and
//! destruction (`electron-overlay-window`'s native half). Everything upstream hangs off that
//! follows from it:
//!
//! - **The window is the overlay.** It is transparent, borderless, on top and click-through
//!   (`window_options()`), covers the game's client area, and every widget the overlay draws is
//!   placed inside it at its own anchor ([`App::cards_for`]). Hotkeys show it *inactive*
//!   (`showInactive()`: the game keeps focus and the keyboard); the tracker activates it —
//!   click-through off, overlay focused — when the mouse reaches the price check's card, and the
//!   overlay handle gives the game its focus back.
//! - **The widget follows the mouse.** A [`wraex_platform::window::MouseEvent`] stream from
//!   the Win32 low-level mouse hook feeds the ported `WidgetAreaTracker`: moving away from
//!   the press position closes the price check, clicking it activates the overlay, and
//!   Ctrl+wheel outside the stash walks the stash tabs.
//! - **The Alt peek and the key log.** A [`wraex_platform::window::KeyEvent`] stream from the
//!   Win32 low-level keyboard hook feeds `OverlayVisibility`: holding Alt alone hides the
//!   widgets, releasing it (or pressing another key) brings them back. The hook reports every
//!   key, which is also what `Shortcuts`' `logKeys` writes.
//! - **Hotkeys exist only while the game is focused**: [`Shortcuts::on_game_active`], as
//!   upstream's `active-change` listener, so a press can never land in another application.
//!   That is what lets `keys::OSSender` synthesize keys by default here (see its
//!   documentation for the platforms without tracking).
//! - **The window follows the game**: moves and resizes re-place it, and it hides while the
//!   game is unfocused, as the overlay library does. A `focus-change` with the overlay out of
//!   front closes every `hide-on-blur` widget, as upstream's renderer does.
//!
//! macOS, X11 and Wayland have no window hook yet, so there the app keeps its earlier shape:
//! an ordinary window placed next to the cursor, hotkeys registered all the time, and key
//! synthesis opt-in (`WRAEX_KEY_SYNTHESIS=1`). `wraex_platform::window` documents the
//! follow-ups. Where a hotkey cannot be synthesized, a price check prices the item already on
//! the clipboard instead of pressing the game's copy key.
//!
//! None of this runs in a scene, a `--snap` render or a test: [`run`] is only reached from
//! `main` when Rune is not headless and no `--scene` was given, and every entry point checks
//! `App::live`.

pub mod accelerator;
pub mod clipboard;
pub mod config;
pub mod dispatch;
pub mod keys;
pub mod tray;
pub mod updates;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use rune::{AppHandle, AppSpec, El, Tx};
use serde::Deserialize;
use serde_json::Value;
use wraex_core::GameId;
use wraex_core::game_files::{self, Os, UserDirs};
use wraex_core::leagues::{LeagueSource, Leagues};
use wraex_core::num::{f64_to_f32, f64_to_i32, f64_to_u64, u64_to_f64};
use wraex_core::trade::api::Clock;
use wraex_core::updates::UpdateInfo;
use wraex_core::updates::download::Downloaded;
use wraex_core::updates::install::Plan;
use wraex_platform::clipboard::{Clipboard, is_poe_item};
use wraex_platform::overlay::{Modifiers, OverlayController, OverlayEvent, OverlayHandle, TrackArea};
use wraex_platform::shortcuts::{
    Action, HostConfig, ItemText, OverlayContext, PressContext, Registration, ShortcutAction, ShortcutEvent,
    ShortcutOptions, Shortcuts, WheelEvent,
};
use wraex_platform::tray::{Tray, TrayAction};
use wraex_platform::window::{self, Bounds, CapturedKey, GameWindow, KeyEvent, MouseEvent, Point};

#[cfg(target_os = "windows")]
use wraex_platform::window::WindowTarget;

use crate::settings::{self, Settings};
use crate::trade::{LiveClock, Mode};
use crate::widgets::{self, HIDE_ON_BLUR, HIDE_ON_FOCUS};
use crate::{App, HEIGHT, view};

pub use dispatch::ItemAction;

/// The product version the tray tooltip and the update check use.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The trade site both games ask for leagues and trade data (`getTradeEndpoint()`).
const TRADE_HOST: &str = "www.pathofexile.com";

/// How far below and right of the cursor a widget opens, in physical pixels.
const CURSOR_OFFSET: i32 = 12;

/// `WidgetAreaTracker.ts`'s `closeThreshold`: `2.5 * AppConfig().fontSize`, in points. Moving
/// the mouse further than this from the press position closes the price check (unless the
/// configured hold key is down); [`TrackArea`] scales it for Windows.
const CLOSE_THRESHOLD: f32 = 2.5 * crate::theme::REM;

/// How many frames a focus the overlay asked for counts as "in front", at 60 fps about a
/// second and a half: `electron-overlay-window` waits for the `focus` event, and this is the
/// bound on waiting for one that never comes.
const FOCUS_PATIENCE: u8 = 90;

/// Which window the app is showing, for the native window's size and placement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    /// Nothing: the app is idle in the tray.
    None,
    Settings,
    ItemCheck,
    PriceCheck,
    Poe2,
    /// Wraex's own quick-math bar (issue #6), drawn over whatever else the overlay shows.
    QuickMath,
    Widget(String),
}

/// Where a shown window goes: next to the cursor that asked for it (a hotkey), or in the
/// middle of whatever it is over (the tray's settings and widgets).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Placement {
    Cursor(Point),
    Centred,
}

/// The game's client area in physical pixels and the overlay window's DPI scale: together they
/// turn the OS hook's physical pixels into the points Rune lays a widget out in.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Screen {
    /// The game's client area, in physical pixels.
    bounds: Bounds,
    /// The overlay window's `devicePixelRatio`.
    scale: f64,
}

/// Which overlay state [`App::shown_state`] reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverlayMode {
    /// `OverlayWindow.vue`'s `active`: the overlay takes the mouse and the keyboard.
    Active,
    /// The overlay window is on screen without taking input.
    Inactive,
    /// The port's headless app: its one widget stands in for what an active overlay draws.
    Scene,
}

impl OverlayMode {
    /// Whether `visibilityState` draws what an active overlay draws.
    const fn active(self) -> bool {
        matches!(self, Self::Active | Self::Scene)
    }
}

/// What a price check opens on: the copied item, the league it prices in, and the prices the app
/// already fetched.
pub struct PriceCheckRequest<'a> {
    /// The game whose trade site is asked.
    pub game: GameId,
    /// The league the trade site lists.
    pub league: &'a str,
    /// Where the window's requests go (the recordings in a test).
    pub mode: Mode,
    /// The user's settings, which the window's filters read.
    pub config: &'a serde_json::Value,
    /// The item's raw text, as the copy hotkey read it.
    pub text: &'a str,
    /// The prices the app fetched at startup (`usePoeninja` is shared by every window upstream);
    /// used in place of a fresh request.
    pub warm: Option<crate::poe1::price_check::prices::PriceList>,
    /// EE2's poe.ninja overviews, likewise.
    pub overviews: Option<Vec<(&'static str, String)>>,
}

impl std::fmt::Debug for PriceCheckRequest<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // `PriceList` has no `Debug`; the rest of the request is what a failure log needs.
        f.debug_struct("PriceCheckRequest")
            .field("game", &self.game)
            .field("league", &self.league)
            .field("mode", &self.mode)
            .field("text", &self.text)
            .finish_non_exhaustive()
    }
}

/// What an item check opens on: the copied item, the config its `maps` live in, and the hotkey
/// action that asked for it.
#[derive(Debug)]
pub struct ItemCheckRequest<'a> {
    /// The game whose item data is asked.
    pub game: GameId,
    /// The game's config (`AppConfig()`), for the widget's `maps`.
    pub config: &'a Value,
    /// Where the window's requests go (the recordings in a test).
    pub mode: Mode,
    /// The item's raw text.
    pub text: &'a str,
    /// The item check's own hotkey (`wikiKey`, ...), when one asked for the window.
    pub action: Option<ItemAction>,
}

/// One card the overlay draws inside its single window.
///
/// It is what the card is, where its top-left goes (points from the overlay's own) and the size
/// it is laid out at. `OverlayWindow.vue` draws every visible widget at once, each at its own
/// `anchor`; the shell works out the cards ([`App::cards_for`]) and [`crate::view`] paints them
/// over the background click layer.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    /// What to draw.
    pub shown: Shown,
    /// The `wmId` when `shown` is `Widget`: several widgets share a type (two stash searches),
    /// so the config's id, not its type, names the card.
    pub wm_id: Option<u32>,
    /// The card's top-left inside the overlay, in points.
    pub offset: (f32, f32),
    /// The width to lay the card out at; `None` lets it size to its content (`Widget.vue`'s
    /// cards are content-sized).
    pub width: Option<f32>,
    /// The height to lay the card out at; `None` lets it size to its content.
    pub height: Option<f32>,
}

impl Card {
    /// The card's element key: one per drawn widget, so the element tree names every card.
    pub fn key(&self) -> String {
        self.wm_id.map_or_else(|| format!("card-{}", card_slug(&self.shown)), |wm_id| format!("card-{wm_id}"))
    }

    /// The card's size, when it has one of its own (the tracker reports the price check's).
    pub fn size(&self) -> Option<(f32, f32)> {
        Some((self.width?, self.height?))
    }
}

/// The price check's card, the only one `WidgetAreaTracker` follows
/// (`PriceCheckWindow.vue`'s `track-area`).
const fn is_price_check(shown: &Shown) -> bool {
    matches!(shown, Shown::PriceCheck | Shown::Poe2)
}

/// `OverlayWindow.vue`'s `visibilityState` for one widget, short of the exclusive winner: the
/// config wants it shown, the port can draw its type, and an `invisible-on-blur` widget only
/// while the overlay is active. The settings window and the two checks are drawn by the app's
/// own state instead ([`widgets::app_drawn`]).
fn drawn_widget(widget: &widgets::Widget, overlay_active: bool) -> bool {
    !widgets::app_drawn(&widget.wm_type)
        && widgets::Kind::from_wm_type(&widget.wm_type).is_some()
        && widget.wm_wants == widgets::Wants::Show
        && (overlay_active || !widget.has_flag(widgets::INVISIBLE_ON_BLUR))
}

/// A [`Shown`]'s short name, for element keys and log lines.
const fn card_slug(shown: &Shown) -> &'static str {
    match shown {
        Shown::None => "none",
        Shown::Settings => "settings",
        Shown::ItemCheck => "item-check",
        Shown::PriceCheck => "price-check",
        Shown::Poe2 => "poe2-price-check",
        Shown::QuickMath => crate::quick_math::WM_TYPE,
        Shown::Widget(_) => "widget",
    }
}

/// The cards as the debug log lists them: `menu`, `stash-search`, `price-check`, ...
fn card_names(cards: &[Shown]) -> String {
    if cards.is_empty() {
        return "nothing".to_owned();
    }
    cards
        .iter()
        .map(|shown| match shown {
            Shown::Widget(wm_type) => wm_type.clone(),
            other => card_slug(other).to_owned(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The overlay window's root: the background click layer under every card, then the cards.
/// `card` builds one card's element — this module places the cards, the app decides what each
/// one draws ([`crate::view`]).
pub(crate) fn overlay_root(cards: Vec<Card>, background: bool, mut card: impl FnMut(&Card) -> El) -> El {
    let mut window = rune::col().w_full().h_full().instant_changes();
    if background {
        window = window.child(overlay_background());
    }
    for entry in cards {
        let body = card(&entry).instant_changes();
        window = window.child(placed_card(&entry, body));
    }
    window
}

/// `OverlayWindow.vue`'s background `div`, which sits under the widgets: a press on the empty
/// overlay gives the game its focus back (`handleBackgroundClick` with `overlayBackgroundClose`,
/// [`App::on_overlay_background`]). The dim the reference paints there (`overlayBackground`) is
/// not drawn, so the game looks unchanged behind the cards.
fn overlay_background() -> El {
    rune::el().key("overlay-background").w_full().h_full().on_press(|app: &mut App| app.on_overlay_background())
}

/// One card at its place inside the overlay.
///
/// The wrapper takes the press itself, so that a click inside a card — its blank parts included
/// — belongs to the widget and never reaches the background under it. Upstream's widget `div`s
/// are painted above that background and take the click the same way; `on_press` is how Rune
/// marks an element as taking primary input (`El::hit` alone does not stop the click falling
/// through to the elements painted before it).
fn placed_card(card: &Card, body: El) -> El {
    let mut wrapper = rune::col().key(card.key()).absolute(card.offset.0, card.offset.1).on_press(|_app: &mut App| {});
    if let Some(width) = card.width {
        wrapper = wrapper.w(width);
    }
    if let Some(height) = card.height {
        wrapper = wrapper.h(height);
    }
    wrapper.child(body)
}

/// Whether [`hides_window`] treats what is shown as the game overlay: the overlay's widgets go
/// as soon as neither the game nor the overlay window is in front (`electron-overlay-window`'s
/// blur rule), while the settings window does not — the tray can open it with no game to sit
/// over, and it closes on the focus change itself (`App::hide_widgets_on_blur`).
const fn is_overlay(shown: &Shown) -> bool {
    matches!(shown, Shown::PriceCheck | Shown::Poe2 | Shown::ItemCheck | Shown::QuickMath | Shown::Widget(_))
}

/// `OverlayVisibility`: a lone Alt hides the widget the overlay draws, not the window itself
/// (the game keeps the mouse and keyboard it already had) and not the settings window, which
/// upstream draws in an ordinary window of its own.
const fn peek_hides(shown: &Shown, overlay_visible: bool) -> bool {
    is_overlay(shown) && !overlay_visible
}

/// Where a widget goes inside the overlay window: at the cursor that asked for it (12 px below
/// and right, as the ordinary window has always opened) or centred for a window the tray
/// opened, then clamped so the whole card stays inside the game's client area.
///
/// `screen` is the game's client area and the overlay window's DPI scale, which is what turns a
/// physical pixel position into the points Rune lays the widget out in.
fn widget_offset(placement: Option<Placement>, size: (f32, f32), screen: Screen) -> (f32, f32) {
    let (width, height) = (f64::from(size.0), f64::from(size.1));
    let (client_width, client_height) = (screen.bounds.width / screen.scale, screen.bounds.height / screen.scale);
    let (x, y) = match placement {
        Some(Placement::Cursor(point)) => (
            (point.x - screen.bounds.x) / screen.scale + f64::from(CURSOR_OFFSET),
            (point.y - screen.bounds.y) / screen.scale + f64::from(CURSOR_OFFSET),
        ),
        _ => ((client_width - width) / 2.0, (client_height - height) / 2.0),
    };
    // A widget taller than the game (a card at a small window size) starts at the top edge.
    let clamp = |value: f64, limit: f64| f64_to_f32(value.clamp(0.0, limit.max(0.0)));
    (clamp(x, client_width - width), clamp(y, client_height - height))
}

/// The config's own fields the shell reads, as `AppConfig()` has them (`Config.ts`).
///
/// Each field is read leniently: a value of the wrong JSON type is the same as a missing one, so
/// one odd field does not drop the rest — upstream's `?.field` chains give the same fallbacks.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ShellConfig {
    /// `overlayBackgroundClose`: the overlay's background click gives the game its focus back.
    #[serde(deserialize_with = "lenient")]
    overlay_background_close: Option<bool>,
    /// `leagueId`: the league prices and searches use. An empty string is not a league.
    #[serde(deserialize_with = "lenient")]
    league_id: Option<String>,
    /// `readClientLog`: whether EE2's log watcher reads the game's `Client.txt`.
    #[serde(deserialize_with = "lenient")]
    read_client_log: Option<bool>,
    /// `clientLog`: the `Client.txt` path, when the user set one.
    #[serde(deserialize_with = "lenient")]
    client_log: Option<String>,
    /// `gameConfig`: the game's INI path, when the user set one.
    #[serde(deserialize_with = "lenient")]
    game_config: Option<String>,
    /// `realm`: `pc-ggg` or `pc-garena`.
    #[serde(deserialize_with = "lenient")]
    realm: Option<String>,
}

impl ShellConfig {
    /// The shell's view of `config`; a document that is not an object reads as the defaults.
    fn read(config: &Value) -> Self {
        Self::deserialize(config).unwrap_or_default()
    }

    /// `realm`, `pc-ggg` when the config does not say.
    fn realm(&self) -> &str {
        self.realm.as_deref().unwrap_or("pc-ggg")
    }

    /// `leagueId`, when it names a league (`!== ''`).
    fn league(&self) -> Option<&str> {
        self.league_id.as_deref().filter(|league| !league.is_empty())
    }

    /// `overlayBackgroundClose`, `true` on a fresh install.
    fn overlay_background_close(&self) -> bool {
        self.overlay_background_close.unwrap_or(true)
    }

    /// `readClientLog`, `false` when the config does not say.
    fn read_client_log(&self) -> bool {
        self.read_client_log.unwrap_or(false)
    }

    /// `clientLog ?? ""`.
    fn client_log(&self) -> &str {
        self.client_log.as_deref().unwrap_or_default()
    }

    /// `gameConfig ?? ""`.
    fn game_config(&self) -> &str {
        self.game_config.as_deref().unwrap_or_default()
    }
}

/// One config field read as upstream reads it: a value of another JSON type is the same as a
/// missing one, and the other fields of the same view still read.
fn lenient<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(T::deserialize(value).ok())
}

/// Whether the overlay's background click gives the game its focus back
/// (`AppConfig().overlayBackgroundClose`, `true` on a fresh install).
fn overlay_background_close(config: &Value) -> bool {
    ShellConfig::read(config).overlay_background_close()
}

/// Whether the shell hides the native window for what the app draws: nothing at all (the app
/// idles in the tray), or an overlay when neither the game nor the overlay window itself is in
/// front (`electron-overlay-window`'s `blur` handler; `focusNext`: a focus we asked for is not a
/// blur yet). The settings window is not the overlay — upstream gives it an ordinary window of
/// its own — so it stays while the game is in the background.
const fn hides_window(shown: &Shown, visibility: Visibility) -> bool {
    matches!(shown, Shown::None) || (visibility.following_game && is_overlay(shown) && !visibility.in_front)
}

/// What decides whether the overlay window stays on screen: whether the shell follows the game's
/// window, and whether either the game or the overlay holds the focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Visibility {
    /// The shell started the window hook (`wraex_platform::window::Watcher`).
    following_game: bool,
    /// The game or the overlay window has the focus, or the overlay asked for it (`focusNext`).
    in_front: bool,
}

/// Where a widget at its config's `anchor` sits inside the overlay, in points from the card's
/// top-left: `Widget.vue`'s `top: <y>%`, `left: <x>%` with the `translate` its `pos` picks
/// (`tl` none, `tc` half the card's width to the left, `br` all of it, ...). `screen` is the
/// game's client area and the overlay's DPI scale; the result is clamped so the whole card stays
/// inside the game.
fn anchored_offset(pos: &str, anchor: (f32, f32), size: (f32, f32), screen: Screen) -> (f32, f32) {
    let (width, height) = (f64::from(size.0), f64::from(size.1));
    let (client_width, client_height) = (screen.bounds.width / screen.scale, screen.bounds.height / screen.scale);
    let x = client_width * f64::from(anchor.0) / 100.0;
    let y = client_height * f64::from(anchor.1) / 100.0;
    let left = match pos.chars().nth(1) {
        Some('c') => x - width / 2.0,
        Some('r') => x - width,
        _ => x,
    };
    let top = match pos.chars().next() {
        Some('c') => y - height / 2.0,
        Some('b') => y - height,
        _ => y,
    };
    let clamp = |value: f64, limit: f64| f64_to_f32(value.clamp(0.0, limit.max(0.0)));
    (clamp(left, client_width - width), clamp(top, client_height - height))
}

/// The card's size inside the overlay window, in points. The price check fills the overlay's
/// height (`#price-window` is `h-full` with the listings scrolling inside it), the settings
/// window's root covers the whole overlay (`position: absolute; inset: 0`), and every other
/// card keeps its own size, as upstream's `Widget.vue` cards do.
fn overlay_widget_size(game: GameId, shown: &Shown, screen: Screen) -> Option<(f32, f32)> {
    match shown {
        Shown::PriceCheck | Shown::Poe2 => {
            Some((crate::poe1::price_check::WIDTH, f64_to_f32(screen.bounds.height / screen.scale)))
        }
        Shown::Settings => {
            Some((f64_to_f32(screen.bounds.width / screen.scale), f64_to_f32(screen.bounds.height / screen.scale)))
        }
        _ => window_size(game, shown),
    }
}

/// `OVERLAY->MAIN::track-area`, in the coordinates upstream's renderer reports: the card's
/// rectangle and the press position in screen DIPs, and `dpr` for `WidgetAreaTracker`'s Win32
/// conversion. `offset` is where the card sits inside the overlay and `size` its size, both
/// in points; `screen` is the game's client area and the overlay's DPI scale.
fn track_area(
    offset: (f32, f32),
    size: (f32, f32),
    screen: Screen,
    cursor: Point,
    hold_key: Option<String>,
) -> TrackArea {
    TrackArea {
        hold_key,
        close_threshold: f64::from(CLOSE_THRESHOLD),
        // `from` is where the item's hotkey fired (`e.position`).
        from: Point { x: cursor.x / screen.scale, y: cursor.y / screen.scale },
        // `window.screenX + wm.poePanelWidth`, and the overlay's whole `innerHeight`.
        area: Bounds {
            x: screen.bounds.x / screen.scale + f64::from(offset.0),
            y: screen.bounds.y / screen.scale + f64::from(offset.1),
            width: f64::from(size.0),
            height: f64::from(size.1),
        },
        dpr: screen.scale,
    }
}

/// The price check's `hotkeyHold` (`Ctrl` by default), the modifier that keeps the card open
/// while the cursor is away from the press position. `None` is JavaScript's `undefined`: a
/// hotkey with no hold key at all. An empty string is not the same thing.
fn price_check_hold_key(config: &Value) -> Option<String> {
    let widget = settings::widget(config, "price-check")?;
    PriceCheckHold::deserialize(widget).ok()?.hotkey_hold
}

/// The price-check widget's `hotkeyHold` (`PriceCheckWidget`), the one field the shell reads
/// from a widget.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PriceCheckHold {
    /// A string, `null` or missing; a value of another type is no hold key either.
    #[serde(default)]
    hotkey_hold: Option<String>,
}

/// What an [`OverlayEvent`] does to the app's windows, matching upstream's renderer:
/// `PriceCheckWindow.vue` hides itself on `hide-exclusive-widget`, and `OverlayWindow.vue`
/// hides every `hide-on-blur` widget whenever a `focus-change` says the overlay is not in
/// front (Escape, Ctrl+W, the overlay key's off state, the game taking the focus back) and
/// every `hide-on-focus` widget when it is.
#[cfg(test)]
fn apply_overlay_event(event: OverlayEvent, app: &mut App) {
    let settings_armed = app.shell().is_none_or(|live| live.settings_state.armed);
    apply_overlay_event_in(event, app, settings_armed);
}

/// [`apply_overlay_event`] from inside the shell, which runs with itself taken out of `app.live`
/// (`App::poll_with`) and so passes its own `settings_armed`.
fn apply_overlay_event_in(event: OverlayEvent, app: &mut App, settings_armed: bool) {
    match event {
        OverlayEvent::HideExclusiveWidget => app.close_exclusive_widget(),
        OverlayEvent::FocusChange { overlay: false, .. } => app.hide_widgets_on_blur_in(settings_armed),
        OverlayEvent::FocusChange { overlay: true, .. } => app.hide_widgets_on_focus(),
        _ => {}
    }
}

/// Which window a key the bar wants would reach, as the capture decision needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyOwner {
    /// The overlay window itself, which has the focus.
    Overlay,
    /// The overlay has asked for the focus; the hand-over is under way.
    OverlayPending,
    /// The game in front.
    Game,
    /// Another application: its keys are never taken.
    Elsewhere,
}

/// What decides whether the hook keeps holding back the keys that type into the bar.
#[derive(Debug, Clone, Copy)]
struct CaptureState {
    /// The bar is open.
    bar_open: bool,
    /// The OS hook exists to capture with.
    has_watcher: bool,
    /// Where a key pressed now would go.
    owner: KeyOwner,
}

/// Whether the quick-math bar wants the keyboard hook's typing capture: the bar is open, the
/// hook exists, the overlay window does not have the focus yet, and the keys would otherwise go
/// to the game — it is in front, or the overlay has asked for the focus (`isInteractable`) and
/// the hand-over is under way. It is the window's focus (`AppSpec::on_focus`), not the
/// controller's `isInteractable`, that ends the capture: the controller flips the moment it
/// asks, and a key typed before the focus lands would otherwise reach the game. With another
/// application in front the capture is off, so its keys are never taken. Pure, so the
/// Live-only decision is testable without a hook.
const fn capture_wanted(state: CaptureState) -> bool {
    state.bar_open && state.has_watcher && matches!(state.owner, KeyOwner::Game | KeyOwner::OverlayPending)
}

/// One keyboard event from the global hook, as upstream's `uiohook` listeners read it:
/// `OverlayVisibility` (an Alt-only keydown hides the widgets after a delay, any other key or
/// the Alt release brings them back) and `Shortcuts`' `logKeys`. The hook only observes the
/// keys reported here, so nothing here swallows, repeats or synthesizes a key; the one
/// exception, the quick-math bar's typing capture, is sorted out in [`Live::poll_keyboard`]
/// before this function sees the event.
fn apply_key_event(overlay: &mut OverlayController, shortcuts: &Shortcuts, event: KeyEvent, clock: &dyn Clock) {
    match event {
        KeyEvent::Outside => overlay.on_global_key_up(false),
        KeyEvent::Down(event) => {
            overlay.on_global_key_down(&event, clock);
            if let Some(line) = shortcuts.log_key_down(&event) {
                wraex_platform::log!("{line}");
            }
        }
        KeyEvent::Up(event) => {
            overlay.on_global_key_up(event.alt);
            if let Some(line) = shortcuts.log_key_up(event.key) {
                wraex_platform::log!("{line}");
            }
        }
        // Captured keys never reach here: `Live::poll_keyboard` hands them to the bar.
        KeyEvent::Captured(_) => {}
    }
}

/// Whether Escape/Ctrl+W and the overlay key act on what is shown. They are the overlay's
/// `before-input-event` commands; the settings window is an ordinary window upstream with no
/// such handler, and it must keep its keys (and its clicks) while it is open.
fn overlay_commands_apply(shown: &Shown, interactable: bool) -> bool {
    interactable && *shown != Shown::Settings
}

/// The live app's OS-facing half. Held by [`App`] as `App::live`; `None` in a scene or a
/// test, which is what keeps every side effect out of them.
pub struct Live {
    mode: Mode,
    pub game: GameId,
    pub startup: config::Startup,
    pub host: HostConfig,
    pub shortcuts: Shortcuts,
    pub overlay: OverlayController,
    pub window: GameWindow,
    pub clipboard: Box<dyn Clipboard>,
    pub keys: keys::OSSender,
    pending_copy: Option<(ShortcutAction, Point, u64)>,
    pub handle: AppHandle<App>,
    pub tray: Option<Tray>,
    /// The OS layer that finds and follows the game's window (`electron-overlay-window`'s
    /// native half). `Some` once [`Live::boot`] started it; Windows only for now.
    pub watcher: Option<window::Watcher>,
    /// The window title the watcher was started with, to notice a changed config.
    watched_title: Option<String>,
    /// The overlay's window and the game's, shared with every `OverlayPanel`.
    panel: Arc<Panel>,
    /// Where the next window goes, and where the current one went. A hotkey's price check and
    /// item check open at the cursor; the tray's windows in the middle. A widget card ignores
    /// it: `Widget.vue` places it at its config's `anchor`.
    placement: Option<Placement>,
    /// The game rectangle the window was last placed over.
    placed: Option<Bounds>,
    /// A price-check press asked for the card's area to be followed
    /// (`OVERLAY->MAIN::track-area`); honoured once the window is placed over the game.
    pending_track: Option<Point>,
    /// The overlay window's own state: whether it takes the mouse when it is next shown, and
    /// whether it holds the focus.
    window_state: WindowState,
    /// The cursor that opened the quick-math bar, for its card inside the overlay. The bar has
    /// its own placement: it is drawn beside whatever check was already up, and its press must
    /// not take the price check's placement over.
    quick_math_at: Option<Point>,
    /// Captured keys the hook reported this frame, drained by [`Live::poll_keyboard`] for
    /// [`Live::hand_over_quick_math`].
    captured: Vec<CapturedKey>,
    /// Captured keys waiting for the overlay window to take the focus; then typed into the bar
    /// with [`wraex_platform::window::retype`].
    pending_retype: Vec<CapturedKey>,
    /// Whether the hook's typing capture is armed, so a change is told to it only once.
    capture_armed: bool,
    /// The bar was open at the last poll: going closed is what gives the game its keyboard back.
    quick_math_was_open: bool,
    /// Tray clicks, queued by the tray's native menu callback for [`Live::poll`].
    tray_actions: Arc<Mutex<Vec<TrayAction>>>,
    registered: Vec<rune::ShortcutId>,
    /// Hotkeys that could not be registered and settings that could not be read, for the
    /// startup log (and, later, the debug page).
    pub warnings: Vec<String>,
    /// `leagues.selectedId`: the league prices and searches use.
    pub league: String,
    leagues: Leagues,
    pub updates: updates::Updates,
    pub update: UpdateInfo,
    /// EE2's `Client.txt` worker (`crate::client_log`), PoE2 only: the XP tracker's data.
    pub client_log: Option<crate::client_log::Log>,
    /// poe.ninja's prices for the next PoE1 price check, fetched since launch.
    pub prices: Option<crate::poe1::price_check::prices::PriceList>,
    /// EE2's poe.ninja overviews, fetched since launch (`usePoeninja` is app-wide there).
    pub poe2_prices: Option<Vec<(&'static str, String)>>,
    /// The settings window's own state: whether it was open at the last poll, and whether the
    /// overlay has held the focus since it opened.
    settings_state: SettingsState,
    shown: Shown,
    /// The cards drawn at the last poll, for the log: `OverlayWindow.vue` draws every visible
    /// widget, so a change of the set is what a new or closed card looks like.
    drawn: Vec<Shown>,
}

/// The overlay window's own state, which nothing outside the shell provides.
#[derive(Debug, Default)]
struct WindowState {
    /// A widget opened under the cursor takes the mouse as soon as it is on screen
    /// (`Live::sync_window`). Only for a window that is the widget itself (no game to be over)
    /// and for the settings window; a hotkey-opened widget over the game stays inactive.
    activate_on_show: bool,
    /// Whether the overlay window itself has the focus (`AppSpec::on_focus`): the library's
    /// blur rule hides the overlay when neither it nor the game is in front.
    focused: bool,
}

/// The settings window's state across polls.
#[derive(Debug, Default)]
struct SettingsState {
    /// The settings window was open at the last poll: a close means Save or Cancel, and
    /// either way the app re-reads its file.
    was_open: bool,
    /// The overlay window has held the focus since the settings window opened. The settings
    /// widget is `invisible-on-blur` upstream, but the tray click that opens it can bounce the
    /// game's foreground back before the overlay's `focus()` lands; that is the tray menu
    /// closing, not the user going back to the game.
    armed: bool,
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live")
            .field("game", &self.game)
            .field("league", &self.league)
            .field("config", &self.startup.store.path())
            .field("warnings", &self.warnings)
            .finish_non_exhaustive()
    }
}

/// The item check's decisions as its config widget holds them: `maps` always, `ultimatum` for
/// the PoE1 card (PoE2's item check has no Ultimatum key).
struct ItemCheckValues {
    maps: serde_json::Value,
    ultimatum: Option<serde_json::Value>,
}

impl ItemCheckValues {
    /// Write the decisions into a widget object; true when one of them changed.
    fn write(&self, widget: &mut serde_json::Value) -> bool {
        let serde_json::Value::Object(object) = widget else { return false };
        let mut changed = set_config_value(object, "maps", &self.maps);
        if let Some(ultimatum) = &self.ultimatum {
            changed |= set_config_value(object, "ultimatum", ultimatum);
        }
        changed
    }
}

/// `config[key] = value`, but only when it is a different value: the item check polls every
/// frame, and a `saveConfig()` for an unchanged mark would rewrite the file each time.
fn set_config_value(
    object: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
    value: &serde_json::Value,
) -> bool {
    if object.get(key) == Some(value) {
        return false;
    }
    object.insert(key.to_owned(), value.clone());
    true
}

impl Live {
    /// The shell's state for a live run: the config, its host half, the idle OS traits and
    /// the prices the first price check will use. `panel` is the overlay's window, created
    /// before the app because Rune hands the window over on creation.
    pub fn new(handle: AppHandle<App>, startup: config::Startup, panel: Arc<Panel>) -> Self {
        Self::with_mode(handle, startup, panel, Mode::Live, Box::new(clipboard::SystemClipboard::new()))
    }

    /// [`Live::new`] with where the app's trade requests go and its clipboard given, which is
    /// what a test varies: the recordings in place of the trade site, and a clipboard holding
    /// the item a hotkey would have copied.
    ///
    /// The handle is a real `AppHandle`: Rune builds it from the spec alone, so a test can drive
    /// the path `AppSpec::poll` is wired to (`App::poll_with` → [`Live::poll`]) without a window.
    #[cfg(test)]
    fn for_tests(startup: config::Startup, clipboard: Box<dyn Clipboard>) -> Self {
        let spec =
            AppSpec::<App>::new("Wraex test", (crate::poe1::price_check::WIDTH, HEIGHT), App::default, crate::view);
        let handle = rune::App::new(spec).handle();
        Self::with_mode(handle, startup, Arc::new(Panel::default()), Mode::Replay, clipboard)
    }

    fn with_mode(
        handle: AppHandle<App>,
        startup: config::Startup,
        panel: Arc<Panel>,
        mode: Mode,
        clipboard: Box<dyn Clipboard>,
    ) -> Self {
        let game = startup.game;
        let os = current_os();
        let host = host_config(game, &startup.config);
        let mut shortcuts = Shortcuts::new(game, os);
        let show_mods = show_mods_key(game, &startup.config);
        let mut warnings: Vec<String> =
            shortcuts.apply_host_config(&host, &show_mods).into_iter().map(|warning| warning.to_string()).collect();

        let mut overlay = OverlayController::new(game, os);
        overlay.update_from(&host);

        let view = ShellConfig::read(&startup.config);
        let league = view.league().map_or_else(|| default_league(game).to_owned(), str::to_owned);

        // `usePoeninja` runs for the whole renderer at launch; the port's prices live in a
        // price check, so the shell keeps one warm and hands it to the first window opened.
        let mut prices = crate::poe1::price_check::prices::PriceList::new(mode);
        prices.queue(&league, false);

        if startup.source == config::Source::ImportedUpstream {
            warnings.push(format!(
                "imported {} into {} (upstream's file was left as it was)",
                startup
                    .upstream
                    .as_deref()
                    .map_or_else(|| "<upstream config>".to_owned(), |path| path.display().to_string()),
                startup.store.path().display()
            ));
        }

        Self {
            mode,
            game,
            startup,
            host,
            shortcuts,
            overlay,
            window: GameWindow::new(),
            clipboard,
            keys: keys::OSSender::new(),
            pending_copy: None,
            handle,
            tray: None,
            watcher: None,
            watched_title: None,
            panel,
            placement: None,
            placed: None,
            pending_track: None,
            window_state: WindowState::default(),
            quick_math_at: None,
            captured: Vec::new(),
            pending_retype: Vec::new(),
            capture_armed: false,
            quick_math_was_open: false,
            tray_actions: Arc::new(Mutex::new(Vec::new())),
            registered: Vec::new(),
            warnings,
            league,
            updates: updates::Updates::default(),
            update: UpdateInfo::Initial,
            client_log: None,
            leagues: Leagues::default(),
            prices: (game == GameId::Poe1).then_some(prices),
            poe2_prices: None,
            settings_state: SettingsState::default(),
            shown: Shown::None,
            drawn: Vec::new(),
        }
    }

    /// The app's log line for a problem: printed once, and kept for the debug page.
    pub fn warn(&mut self, message: impl Into<String>) {
        let message = message.into();
        wraex_platform::log!("wraex: {message}");
        self.warnings.push(message);
    }

    /// The first turn of the event loop: the tray, the game window's hook, and the configured
    /// hotkeys, all of which need Rune's host to exist (the tray's native menu on macOS,
    /// `register_shortcut`).
    pub fn boot(&mut self) {
        self.start_tray();
        // macOS, X11 and Wayland have no window hook yet (`wraex_platform::window` documents the
        // follow-ups): they keep the earlier ordinary window and system-wide hotkeys.
        #[cfg(target_os = "windows")]
        self.start_game_window();
        // EE2 reads the log for both games' renderers, but only its PoE2 build uses it for
        // level tracking; APT's log reader is for chat and trades (`crate::client_log`).
        if self.game == GameId::Poe2 && self.client_log.is_none() {
            let handle = self.handle.clone();
            self.client_log = Some(crate::client_log::Log::spawn(move || handle.wake()));
            self.sync_client_log();
        }
        // With the game's window followed, the hotkeys belong to its focus
        // (`poll_game_window` registers them); before the first report there is nothing to
        // register them for.
        if self.hotkeys_follow_game() {
            self.register_hotkeys();
        }
    }

    /// `GameLogWatcher.restart(config.clientLog ?? "", config.readClientLog)`: the config's log
    /// path and switch, applied when the window opens and after the settings save.
    fn sync_client_log(&self) {
        let Some(log) = &self.client_log else { return };
        let view = ShellConfig::read(&self.startup.config);
        log.update(view.read_client_log(), view.client_log());
    }

    /// Start following the game's window, by the config's `windowTitle` (`OverlayWindow`'s
    /// `updateOpts(overlayKey, windowTitle)`). The watcher finds it now or when it appears.
    #[cfg(target_os = "windows")]
    fn start_game_window(&mut self) {
        if self.watcher.is_some() {
            return;
        }
        let title = self.host.window_title.clone();
        if title.is_empty() {
            return self.warn("the config has no window title: the game's window cannot be followed");
        }
        let handle = self.handle.clone();
        match window::Watcher::start(
            WindowTarget::new(title.clone()),
            Arc::clone(&self.panel.overlay),
            Box::new(move || handle.wake()),
        ) {
            Ok(watcher) => {
                wraex_platform::log!("wraex: following the \"{title}\" window");
                self.watcher = Some(watcher);
                self.watched_title = Some(title);
                // Hotkeys now exist only while the game is focused, so pressing keys is safe
                // without the environment variable (`keys` documentation).
                self.keys.set_game_focus_tracking();
            }
            Err(error) => self.warn(error.to_string()),
        }
    }

    /// The OS layer's reports: the game gained or lost the focus, moved, was minimised or
    /// closed. The window state machine turns them into the changes the rest of the host
    /// acts on, and the hotkeys follow the focus as upstream's `active-change` does.
    fn poll_game_window(&mut self) -> bool {
        let Some(watcher) = &mut self.watcher else { return false };
        let events = watcher.drain();
        if events.is_empty() {
            return false;
        }
        let game = watcher.hwnd();
        if let Ok(mut current) = self.panel.game.lock() {
            *current = game;
        }
        let mut panel = OverlayPanel::new(Arc::clone(&self.panel));
        let mut changed = false;
        for event in events {
            if let Some(change) = self.window.feed(event) {
                self.overlay.on_window_event(&change, &self.window, &mut panel);
                changed = true;
            }
        }
        // The game is in front again: a focus the overlay asked for is settled either way.
        if self.window.is_active() {
            self.panel.focus_settled();
        }
        // One registration decision per batch: the overlay may itself have taken the focus
        // while handling these (`assert_overlay_active` → `set_active(false)`), which
        // unregisters the hotkeys exactly like a real blur does upstream.
        if self.sync_registration() {
            changed = true;
        }
        changed
    }

    /// The overlay's own events (`MAIN->OVERLAY::*`). Upstream's renderer listens for them;
    /// this port has no such channel, so the ones a person has to see are logged — the
    /// administrator-rights error above all (`OverlayWindow.handleOverlayAttached`) — and the
    /// two that close widgets are run against the app: the cursor left the card
    /// (`hide-exclusive-widget`), and the overlay is no longer in front, which hides every
    /// widget flagged `hide-on-blur` (`OverlayWindow.vue`'s `focus-change` handler).
    fn drain_overlay_events(&mut self, app: &mut App) {
        for event in self.overlay.take_events() {
            match event {
                OverlayEvent::NoAccess => self.warn(
                    "the game is running with administrator rights: start Wraex as administrator too, \
                     or the overlay cannot reach its window",
                ),
                OverlayEvent::Attached => wraex_platform::log!("wraex: overlay attached to the game window"),
                OverlayEvent::FocusChange { game, overlay, using_hotkey } => {
                    wraex_platform::log!("wraex: focus game={game} overlay={overlay} hotkey={using_hotkey}");
                    apply_overlay_event_in(event, app, self.settings_state.armed);
                }
                OverlayEvent::HideExclusiveWidget => {
                    wraex_platform::log!("wraex: the cursor moved away from the card: closing it");
                    apply_overlay_event_in(event, app, self.settings_state.armed);
                }
                // The Alt peek: `sync_window` reads `OverlayController::is_visible`, which is
                // the state this event reports; there is no renderer channel to forward it to.
                OverlayEvent::Visibility { .. } => {}
            }
        }
    }

    /// The global mouse hook's events (`uiohook`'s `mousemove`/`mousedown`/`wheel`). Moves feed
    /// the tracked card and the Alt peek; a click on the card takes the overlay; Ctrl+wheel
    /// outside the stash walks the stash tabs (`Shortcuts.ts`). The hook's move stream is
    /// armed only while a card is tracked, so an idle desktop wakes nothing.
    fn poll_mouse(&mut self) -> bool {
        let Some(watcher) = self.watcher.as_mut() else { return false };
        let events = watcher.drain_mouse();
        if events.is_empty() {
            watcher.set_mouse_moves(self.overlay.is_tracking_area());
            return false;
        }
        let mut panel = OverlayPanel::new(Arc::clone(&self.panel));
        for event in events {
            match event {
                MouseEvent::Move { point, ctrl, alt } => {
                    self.overlay.on_global_mouse_move(alt);
                    self.overlay.on_mouse_move(point, Modifiers { ctrl, alt }, &mut self.window, &mut panel);
                }
                MouseEvent::Down { point } => {
                    self.overlay.on_mouse_down(point, &mut self.window, &mut panel);
                }
                MouseEvent::Wheel { point, rotation, ctrl } => {
                    let wheel = WheelEvent { point, rotation, ctrl };
                    self.shortcuts.on_wheel(&wheel, &self.window, &mut self.keys);
                    if let Some(error) = self.keys.take_failure() {
                        wraex_platform::log!("wraex: {error}");
                    }
                }
            }
        }
        watcher.set_mouse_moves(self.overlay.is_tracking_area());
        self.sync_registration();
        true
    }

    /// The global keyboard hook's events (`uiohook`'s `keydown`/`keyup`): the Alt peek and the
    /// key log. The peek's hide is a timer (`OverlayVisibility`'s `setTimeout`), so the deadline
    /// is polled here too, on frames without a key. Only a change of the peek redraws: a key that
    /// starts or cancels a pending hide leaves the widget on screen, and the log is stderr.
    ///
    /// Keys the quick-math bar's typing capture swallowed are kept for [`Live::poll`] instead:
    /// the bar decides whether they close it or wait for the overlay's focus.
    fn poll_keyboard(&mut self) -> bool {
        let events = match self.watcher.as_mut() {
            Some(watcher) => watcher.drain_keys(),
            None => return false,
        };
        let visible = self.overlay.is_visible();
        for event in events {
            match event {
                KeyEvent::Captured(key) => self.captured.push(key),
                event => apply_key_event(&mut self.overlay, &self.shortcuts, event, &LiveClock),
            }
        }
        self.overlay.poll(&LiveClock);
        visible != self.overlay.is_visible()
    }

    /// Take the keyboard for the quick-math bar, one captured key at a time: the first key that
    /// is not Escape makes the overlay take the focus (the game had it while the bar was shown
    /// inactive), and once `AppSpec::on_focus` reports the overlay focused, the keys are typed
    /// again into its field. Escape closes the bar instead, so the game keeps its keyboard.
    ///
    /// The hook armed the capture because the overlay was click-through; the keys therefore
    /// never reached the game. Typing them again with [`retype`] is what puts the first
    /// keystroke in the bar without a click.
    fn hand_over_quick_math(&mut self, app: &mut App) {
        for key in std::mem::take(&mut self.captured) {
            if key.key == Some("Escape") {
                app.quick_math.close();
                self.pending_retype.clear();
                continue;
            }
            if !app.quick_math.open {
                continue;
            }
            self.pending_retype.push(key);
            if !self.overlay.is_interactable() {
                let mut panel = OverlayPanel::new(Arc::clone(&self.panel));
                self.overlay.assert_overlay_active(&mut self.window, &mut panel);
                self.sync_registration();
            }
        }
        self.flush_retype();
    }

    /// Type the held-back keys into the bar once the overlay window has the focus. Called from
    /// the poll and from `AppSpec::on_focus`, whichever sees the focus first.
    fn flush_retype(&mut self) {
        if self.window_state.focused && !self.pending_retype.is_empty() {
            let pending = std::mem::take(&mut self.pending_retype);
            self.arm_capture(false);
            wraex_platform::log!("wraex: quick-math bar takes the focus ({} keys)", pending.len());
            window::retype(&pending);
        }
    }

    /// Tell the hook whether to keep holding back the keys that type into the bar. Only a change
    /// is sent, so an idle poll wakes nothing.
    fn arm_capture(&mut self, armed: bool) {
        if self.capture_armed == armed {
            return;
        }
        if let Some(watcher) = &self.watcher {
            watcher.set_capture_typing(armed);
        }
        self.capture_armed = armed;
    }

    /// The bar's open/close bookkeeping each poll: arm the typing capture exactly while the bar
    /// is open and the overlay is not taking the keyboard, and when the bar goes closed give the
    /// game its focus back (Enter, Escape in the field, the hotkey again). The settings window is
    /// an ordinary window and keeps the focus while it is what is shown, as it does for the
    /// overlay's own Escape.
    fn sync_quick_math(&mut self, app: &App) -> bool {
        let open = app.quick_math.open;
        let interactable = self.overlay.is_interactable();
        let changed = if self.quick_math_was_open && !open {
            self.pending_retype.clear();
            self.arm_capture(false);
            if interactable && app.shown_in(interactable) != Shown::Settings {
                let mut panel = OverlayPanel::new(Arc::clone(&self.panel));
                self.overlay.assert_game_active(&mut self.window, &mut panel);
                self.sync_registration();
            }
            true
        } else {
            false
        };
        // Read after the close branch, as the capture decision always did: the branch can hand
        // the overlay back to the game.
        let owner = if self.window_state.focused {
            KeyOwner::Overlay
        } else if self.window.is_active() {
            KeyOwner::Game
        } else if self.overlay.is_interactable() {
            KeyOwner::OverlayPending
        } else {
            KeyOwner::Elsewhere
        };
        let wanted = capture_wanted(CaptureState { bar_open: open, has_watcher: self.watcher.is_some(), owner });
        self.arm_capture(wanted);
        self.quick_math_was_open = open;
        changed
    }

    /// `Shortcuts::on_game_active`: upstream's `active-change` listener. Registers the
    /// configured hotkeys while the game is focused and unregisters them the moment it is
    /// not — including when the overlay takes the keyboard itself.
    fn sync_registration(&mut self) -> bool {
        // Without a window hook the hotkeys stay system-wide, as the port has always done.
        if self.watcher.is_none() {
            return false;
        }
        match self.shortcuts.on_game_active(self.window.is_active()) {
            Registration::Register => {
                self.register_hotkeys();
                true
            }
            Registration::UnregisterAll => {
                self.unregister_hotkeys();
                true
            }
            Registration::None => false,
        }
    }

    /// `AppTray.ts`: the icon and its menu. Created on the UI thread inside the event loop,
    /// which is what macOS' status item needs.
    fn start_tray(&mut self) {
        let (rgba, width, height) = match tray::icon(self.game) {
            Ok(icon) => icon,
            Err(error) => return self.warn(format!("no tray icon: {error}")),
        };
        let overlay_key = self.host.overlay_key.clone();
        match Tray::new(VERSION, &overlay_key, rgba, width, height) {
            Ok(tray) => {
                self.tray = Some(tray);
                wraex_platform::log!("wraex: tray icon created ({}x{width})", height);
                // `AppTray.ts`'s click handler: the entries report themselves; the app drains
                // them in `poll`, which this callback wakes.
                let pending = Arc::clone(&self.tray_actions);
                let handle = self.handle.clone();
                wraex_platform::tray::set_menu_handler(move |action| {
                    if let Ok(mut queue) = pending.lock() {
                        queue.push(action);
                    }
                    handle.wake();
                });
            }
            Err(error) => self.warn(format!("no tray: {error}")),
        }
    }

    /// `globalShortcut.register` for every configured hotkey: one Rune registration each, so
    /// one press runs one action.
    fn register_hotkeys(&mut self) {
        self.unregister_hotkeys();
        let entries: Vec<ShortcutAction> = self
            .shortcuts
            .registered_shortcuts()
            .into_iter()
            // `test-only`: there only to see whether the OS takes the chord.
            .filter(|entry| !entry.unregister_immediately)
            .map(|entry| ShortcutAction {
                shortcut: entry.shortcut,
                keep_mod_keys: entry.keep_mod_keys,
                action: entry.action,
            })
            .collect();
        for entry in entries {
            let Some(chord) = accelerator::accelerator(&entry.shortcut) else {
                self.warn(format!("hotkey \"{}\" has a key Rune cannot register", entry.shortcut));
                continue;
            };
            let shortcut: rune::Shortcut = match chord.parse() {
                Ok(shortcut) => shortcut,
                Err(error) => {
                    self.warn(format!("hotkey \"{}\": {error}", entry.shortcut));
                    continue;
                }
            };
            let handler = move |app: &mut App, tx: &mut Tx| app.on_hotkey(&entry, tx.clock());
            match self.handle.register_shortcut(shortcut.clone(), handler) {
                Ok(id) => self.registered.push(id),
                Err(error) => {
                    let mut message = format!("hotkey could not be registered: {error}");
                    if error == rune::ShortcutError::Conflict
                        && let Some(owner) = self.handle.shortcut_owner(&shortcut)
                    {
                        message.push_str(" (");
                        message.push_str(&owner);
                        message.push(')');
                    }
                    self.warn(message);
                }
            }
        }
        if self.registered.is_empty() {
            if self.shortcuts.actions().is_empty() {
                self.warn("no hotkey is configured: open the settings window and record one");
            } else {
                self.warn("no hotkey could be registered: see the messages above");
            }
        } else {
            let hotkeys: Vec<&str> = self.shortcuts.actions().iter().map(|entry| entry.shortcut.as_str()).collect();
            wraex_platform::log!("wraex: {} hotkeys registered: {}", self.registered.len(), hotkeys.join(", "));
        }
    }

    pub(crate) fn market(&self) -> Option<wraex_core::leagues::SelectedLeague> {
        self.leagues.selected(Some(&self.league), ShellConfig::read(&self.startup.config).realm())
    }

    fn unregister_hotkeys(&mut self) {
        for id in self.registered.drain(..) {
            drop(self.handle.unregister_shortcut(id));
        }
    }

    /// Re-read the config after the settings window closed (Save or Cancel) and apply what
    /// changed to the running app, as upstream's `updateConfig` does.
    fn reload_config(&mut self, app: &mut App) {
        let Some(loaded) = settings::load_store(self.game, &self.startup.store) else { return };
        if loaded.save_temporary {
            return self.warn("the config could not be read back after the settings window");
        }
        // Apply the settings window's edits to the live widget objects too. The overlay
        // can have its own pending move and runtime flags when that window closes.
        if let Some(overlay) = &mut app.widgets {
            let previous = widget_list(&self.startup.config);
            for saved in widget_list(&loaded.config) {
                let Value::Object(fields) = saved else { continue };
                let Some(Value::Number(number)) = fields.get("wmId") else { continue };
                let Some(id) = number.as_u64().and_then(|id| u32::try_from(id).ok()) else { continue };
                let Some(old) = previous.iter().find_map(|old| match old {
                    Value::Object(old)
                        if old.get("wmId") == Some(&Value::from(id)) && old.get("wmType") == fields.get("wmType") =>
                    {
                        Some(old)
                    }
                    _ => None,
                }) else {
                    continue;
                };
                let Some(widget) = overlay.widget_mut(id) else { continue };
                let Value::Object(current) = &mut widget.config else { continue };
                current.retain(|key, _| !old.contains_key(key) || fields.contains_key(key));
                for (key, value) in fields {
                    if old.get(key) != Some(value) {
                        current.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        let previous_market = self.market();
        self.startup.config = loaded.config;
        // `updateConfig` also carries the league: the next price check prices in it, and the
        // prices the shell kept warm are asked for again when the market changes.
        if let Some(league) = ShellConfig::read(&self.startup.config).league().map(str::to_owned) {
            self.league = league;
        }
        let market = self.market();
        if previous_market != market {
            self.poe2_prices = None;
            if let Some(prices) = &mut self.prices {
                prices.reset();
                prices.queue_selected(market.as_ref(), true);
            }
        }
        self.host = host_config(self.game, &self.startup.config);
        let show_mods = show_mods_key(self.game, &self.startup.config);
        let warnings = self.shortcuts.apply_host_config(&self.host, &show_mods);
        for warning in warnings {
            self.warn(warning.to_string());
        }
        self.overlay.update_from(&self.host);
        // `electron-overlay-window` takes the title once, at init; a config that renamed the
        // window gets a fresh hook instead (upstream restarts the app for it).
        if self.watched_title.as_deref().is_some_and(|title| title != self.host.window_title) {
            self.watcher = None;
            self.watched_title = None;
            if let Some(change) = self.window.feed(window::GameWindowEvents::Detach) {
                let mut panel = OverlayPanel::new(Arc::clone(&self.panel));
                self.overlay.on_window_event(&change, &self.window, &mut panel);
            }
            // The hook is Windows-only, so a renamed window is a no-op elsewhere.
            #[cfg(target_os = "windows")]
            self.start_game_window();
        }
        if let Some(tray) = &mut self.tray
            && let Err(error) = tray.set_overlay_key(self.host.overlay_key.clone())
        {
            self.warn(format!("rebuilding the tray menu failed: {error}"));
        }
        if self.hotkeys_follow_game() {
            self.register_hotkeys();
        }
        self.sync_client_log();
    }

    /// Write the item check's map and Ultimatum decisions back into its widget's config, as
    /// `WidgetItemCheck.vue` mutates the reactive `props.config` its buttons are bound to and
    /// `saveConfig()` persists it. The decisions are the app's own state (`app.item_check`), so
    /// they have to reach both the overlay's `item-check` entry — whose whole widget list
    /// [`Live::save_widget_config`] writes — and the shell's loaded config, which
    /// [`crate::poe1::item_check::ItemCheck::from_config`] reads on the next press.
    ///
    /// Only a value that differs from the config marks the overlay dirty, so an item check left
    /// on screen does not rewrite the file every frame. A closed check is left alone: opening
    /// the settings window closes it, and the settings save has the newer decisions from the
    /// file.
    fn sync_item_check_config(&mut self, app: &mut App) {
        let (maps, ultimatum) = match self.game {
            GameId::Poe2 => {
                let Some(check) = app.item_check_poe2.as_ref().filter(|check| check.open) else { return };
                (serde_json::to_value(&check.maps), None)
            }
            GameId::Poe1 => {
                let Some(check) = app.item_check.as_ref().filter(|check| check.open) else { return };
                (serde_json::to_value(&check.maps), Some(serde_json::to_value(&check.ultimatum)))
            }
        };
        let Ok(maps) = maps else { return };
        let values = ItemCheckValues { maps, ultimatum: ultimatum.and_then(Result::ok) };

        let mut changed = false;
        if let Some(overlay) = &mut app.widgets {
            if let Some(widget) = overlay.widgets.iter_mut().find(|widget| widget.wm_type == widgets::ITEM_CHECK) {
                changed = values.write(&mut widget.config);
            }
            if changed {
                overlay.mark_config_dirty();
            }
        }
        // The next press builds its widget from this copy (`Live::press` →
        // `App::open_item_check_for`), so keep it in step even before the file is written.
        if let Some(widget) = crate::settings::widget_mut(&mut self.startup.config, widgets::ITEM_CHECK) {
            values.write(widget);
        }
    }

    /// `saveConfig()` for what the overlay itself changed: a dragged widget's `anchor`, a press's
    /// `wmZorder`. Upstream's renderer saves on the overlay window's blur and when an exclusive
    /// widget closes; the port writes the file in the poll after the change, so a position or
    /// paint order survives a restart even if the app is quit from the tray.
    ///
    /// Only the widget list is taken from the overlay: the rest of the config is the shell's,
    /// and the settings window's saves go through [`Live::reload_config`].
    fn save_widget_config(&mut self, app: &mut App) {
        let Some(overlay) = &mut app.widgets else { return };
        if !overlay.config_dirty() {
            return;
        }
        let widgets: Vec<serde_json::Value> = overlay.widgets.iter().map(|widget| widget.config.clone()).collect();
        let Value::Object(object) = &mut self.startup.config else {
            // Still dirty, so the next poll asks again rather than losing the move.
            return overlay.mark_config_dirty();
        };
        object.insert("widgets".to_owned(), Value::Array(widgets));
        let contents = match serde_json::to_string(&self.startup.config) {
            Ok(contents) => contents,
            Err(error) => {
                self.warn(format!("saving the widget positions failed: {error}"));
                return overlay.mark_config_dirty();
            }
        };
        if let Err(error) = self.startup.store.save(&contents, self.startup.save_temporary) {
            self.warn(format!("saving the widget positions failed: {error}"));
            return overlay.mark_config_dirty();
        }
        overlay.take_config_dirty();
    }

    /// Whether the hotkeys may be registered now: without a window hook they are system-wide
    /// (the earlier behaviour), with one they exist only while the game has the focus.
    const fn hotkeys_follow_game(&self) -> bool {
        self.watcher.is_none() || self.window.is_active()
    }

    /// A press of one configured hotkey: upstream's `Shortcuts.press`, then whatever the
    /// press produced.
    fn press(&mut self, app: &mut App, entry: &ShortcutAction, elapsed_ms: u64) {
        if self.pending_copy.is_some() && matches!(entry.action, Action::CopyItem { .. }) {
            return;
        }
        let cursor = cursor_point();

        // Without key synthesis the game's copy key cannot be pressed, so a copy action reads
        // the clipboard as it stands: the item the user copied from the game themselves.
        if !self.keys.can_synthesize()
            && let Action::CopyItem { target, focus_overlay } = &entry.action
        {
            let text = self.clipboard.read_text();
            if is_poe_item(&text, self.game) {
                let events = vec![ShortcutEvent::ItemText(ItemText {
                    target: target.clone(),
                    clipboard: text,
                    position: cursor,
                    focus_overlay: *focus_overlay,
                })];
                self.deliver(app, dispatch::shortcut_requests(events, elapsed_ms));
                self.after_press(app, entry, cursor);
                self.sync_registration();
                return;
            }
            return self.warn(format!(
                "the {target} hotkey needs synthetic keys on this build: copy the item in the game first"
            ));
        }

        let show_mods = show_mods_key(self.game, &self.startup.config);
        let mut overlay_handle = OverlayPanel::new(Arc::clone(&self.panel));
        let events = {
            let Self { shortcuts, clipboard, keys, window, overlay, .. } = self;
            shortcuts.press(
                entry,
                PressContext {
                    keys,
                    system_clipboard: &mut **clipboard,
                    clock: &LiveClock,
                    window,
                    overlay,
                    overlay_handle: &mut overlay_handle,
                    cursor,
                    show_mods_key: &show_mods,
                },
            )
        };
        if let Some(error) = self.keys.take_failure() {
            return self.warn(error);
        }
        if matches!(entry.action, Action::CopyItem { .. }) {
            self.pending_copy = Some((entry.clone(), cursor, elapsed_ms));
            self.handle.wake();
            return;
        }
        self.deliver(app, dispatch::shortcut_requests(events, elapsed_ms));
        self.after_press(app, entry, cursor);
        // `focus-overlay` may have taken the focus from the game.
        self.sync_registration();
    }

    /// What a press leaves behind for the window: where an opened widget goes and how it is
    /// shown. Upstream shows the overlay with `showInactive()`: the game keeps focus and the
    /// keyboard, and `WidgetAreaTracker` activates the overlay only when the mouse reaches the
    /// price check's card. Without a game to be over (macOS, X11, a closed game) the window
    /// *is* the widget and takes the mouse and keyboard like the port always did.
    fn after_press(&mut self, app: &App, entry: &ShortcutAction, cursor: Point) {
        // The overlay key only flips the overlay on or off; what it reveals sits at its own
        // anchor (`Widget.vue` draws the menu at 5 %/5 %), so it does not claim a placement. A
        // widget a hotkey opens goes at the cursor. The quick-math bar keeps the placement too:
        // it is drawn beside a price check that is already on screen, at its own cursor
        // (`Live::quick_math_at`), and must not move that check.
        self.placement = match &entry.action {
            Action::ToggleOverlay => None,
            Action::TriggerEvent { target } if target == crate::quick_math::WM_TYPE => self.placement,
            _ => Some(Placement::Cursor(cursor)),
        };
        self.window_state.activate_on_show = self.game_bounds().is_none();
        // `PriceCheckWindow.vue`: the renderer reports the card's area for the normal hotkey
        // (`focusOverlay: false`); the locked one focuses the overlay instead.
        if let Action::CopyItem { target, focus_overlay } = &entry.action
            && target == "price-check"
            && !focus_overlay
            && app.shown_in(self.overlay.is_interactable()) != Shown::None
        {
            self.pending_track = Some(cursor);
        }
    }

    /// Run the shell's side of a press's or a widget's requests, oldest first.
    fn deliver(&mut self, app: &mut App, requests: Vec<dispatch::Request>) {
        for request in requests {
            self.apply(app, request);
        }
    }

    /// One place for a new [`UpdateInfo`]: the shell's copy for the settings window, and the
    /// tray's "Update ready" entry once a download is verified. Both the worker's
    /// `App::apply_update` and [`Live::poll`] go through it, so the two cannot drift.
    fn apply_update(&mut self, info: UpdateInfo) {
        let ready = match &info {
            UpdateInfo::UpdateDownloaded { version } => Some(version.clone()),
            _ => None,
        };
        let failure = match (&mut self.tray, ready) {
            (Some(tray), Some(version)) => tray.set_update_ready(Some(version)).err(),
            _ => None,
        };
        if let Some(error) = failure {
            self.warn(format!("rebuilding the tray menu failed: {error}"));
        }
        self.update = info;
    }

    /// One [`dispatch::Request`]: the OS effect, or the window to open.
    fn apply(&mut self, app: &mut App, request: dispatch::Request) {
        match request {
            dispatch::Request::OpenUrl(url) => {
                if !url.starts_with("https://") && !url.starts_with("http://") {
                    return self.warn(format!("refusing to open {url}: not an http(s) URL"));
                }
                if let Err(error) = open_external(&url) {
                    self.warn(format!("opening {url} failed: {error}"));
                }
            }
            dispatch::Request::ConfigFolder => {
                let Some(folder) = self.startup.folder().map(PathBuf::from) else {
                    return self.warn("the config folder has no parent");
                };
                let opened =
                    std::fs::create_dir_all(&folder).and_then(|()| open_external(&folder.display().to_string()));
                if let Err(error) = opened {
                    self.warn(format!("opening {} failed: {error}", folder.display()));
                }
            }
            dispatch::Request::Quit => self.quit(),
            dispatch::Request::InstallUpdate => self.install_update(),
            dispatch::Request::Settings => app.open_settings(self),
            dispatch::Request::StashSearch(text) => self.stash_search(&text),
            dispatch::Request::PriceCheck(text) => app.open_price_check(self, &text),
            dispatch::Request::ItemCheck { text, action } => app.open_item_check(self, &text, action),
            dispatch::Request::QuickMath => app.toggle_quick_math(self),
            dispatch::Request::WidgetAction { target, elapsed_ms } => app.widget_action(self, &target, elapsed_ms),
            dispatch::Request::ShowWidget(wm_id) => app.open_widget(self, wm_id),
            dispatch::Request::Unsupported(what) => self.warn(format!("not wired yet: {what}")),
        }
    }

    /// `autoUpdater.quitAndInstall(false)`: the verified setup replaces the app and the app
    /// comes back. Without a download or an install directory there is nothing to install; a
    /// helper that will not start leaves the app running rather than quitting into a broken
    /// update.
    fn install_update(&mut self) {
        let Some(downloaded) = self.updates.ready() else {
            return self.warn("no update has been downloaded yet");
        };
        let Some(install_dir) = install_dir() else {
            return self.warn("this copy does not run from an install directory: download the update instead");
        };
        let plan = install_plan(&downloaded, install_dir, true);
        match wraex_platform::updater::start_helper(&plan) {
            Ok(()) => {
                self.updates.take_ready();
                self.handle.quit();
            }
            Err(error) => self.warn(format!("starting the updater failed: {error}")),
        }
    }

    /// `app.quit()`, with electron-updater's `autoInstallOnAppQuit`: a verified download is
    /// installed on the way out, without a relaunch. A failure only warns; the quit happens.
    fn quit(&mut self) {
        if let (Some(downloaded), Some(install_dir)) = (self.updates.ready(), install_dir()) {
            let plan = install_plan(&downloaded, install_dir, false);
            match wraex_platform::updater::start_helper(&plan) {
                Ok(()) => {
                    self.updates.take_ready();
                }
                Err(error) => self.warn(format!("quitting without the update: {error}")),
            }
        }
        self.handle.quit();
    }

    /// `CLIENT->MAIN::user-action` with `action: 'stash-search'`: the shortcut module's
    /// clipboard-and-keys sequence, one action per press.
    fn stash_search(&mut self, text: &str) {
        let show_mods = show_mods_key(self.game, &self.startup.config);
        let cursor = cursor_point();
        let mut overlay_handle = OverlayPanel::new(Arc::clone(&self.panel));
        let Self { shortcuts, clipboard, keys, window, overlay, .. } = self;
        shortcuts.user_stash_search(
            text,
            PressContext {
                keys,
                system_clipboard: &mut **clipboard,
                clock: &LiveClock,
                window,
                overlay,
                overlay_handle: &mut overlay_handle,
                cursor,
                show_mods_key: &show_mods,
            },
        );
        if let Some(error) = self.keys.take_failure() {
            self.warn(error);
        }
        self.sync_registration();
    }

    /// A key pressed while the overlay window has the keyboard (`OverlayWindow`'s
    /// `handleExtraCommands`): Escape and Ctrl+W give the game back its focus, the overlay key
    /// toggles, and a key nothing handles stays the widget's. `true` means it was handled.
    ///
    /// The settings window is an ordinary window upstream with no `before-input-event`
    /// handler, so the overlay commands do not apply to it; it keeps its own keys.
    fn overlay_key(&mut self, event: &rune::KeyEvent) -> bool {
        if !overlay_commands_apply(&self.shown, self.overlay.is_interactable()) {
            return false;
        }
        let Some(input) = keys::overlay_input(event) else { return false };
        let mut panel = OverlayPanel::new(Arc::clone(&self.panel));
        let handled = self.overlay.on_overlay_input(&input, &mut self.window, &mut panel);
        if handled {
            self.sync_registration();
        }
        handled
    }

    /// The native window's visibility, size and placement follow what the app draws.
    ///
    /// With the game's window followed (Windows), the window *is* the overlay: it covers the
    /// game's client area in physical pixels, and every card the app draws is placed inside it
    /// at its own anchor ([`App::cards_for`]); the overlay library hides it while the game is
    /// unfocused. Without a hook it is the ordinary window the port has had: sized to the
    /// widget, next to the cursor when a hotkey asked for it.
    fn sync_window(&mut self, app: &mut App, tx: &mut Tx) {
        // `OverlayWindow.vue` draws every widget whose `wmWants` is `show`, each at its own
        // anchor, plus the one exclusive widget; the app's widget state has to exist before the
        // cards are read.
        //
        // The shell runs with itself taken out of `app.live` (`App::poll_with`), so `app.shown()`
        // would see no live shell and answer as a scene; the overlay's state comes from here.
        let active = self.overlay.is_interactable();
        let shown = app.shown_in(active);
        let opened = shown != self.shown;
        let over_game = self.game_bounds();
        let screen = over_game.map(|bounds| self.screen(bounds));
        let cards = screen.map(|screen| self.cards(app, screen));
        // `Widget.vue` positions and drags a card in percentages of the overlay: over the game
        // that is its client area in points (the window is placed over it), without one the
        // widget's own window.
        let overlay_size = screen
            .map(|screen| {
                (f64_to_f32(screen.bounds.width / screen.scale), f64_to_f32(screen.bounds.height / screen.scale))
            })
            .or_else(|| window_size(self.game, &shown));
        if let Some(size) = overlay_size
            && let Some(overlay) = &mut app.widgets
        {
            overlay.size = size;
        }
        let drawn: Vec<Shown> = match &cards {
            Some(cards) => cards.iter().map(|card| card.shown.clone()).collect(),
            // Without a game the window is the widget itself, and `shown` names it.
            None if shown == Shown::None => Vec::new(),
            None => vec![shown.clone()],
        };
        if drawn != self.drawn {
            wraex_platform::log!("wraex: overlay draws {} (was {})", card_names(&drawn), card_names(&self.drawn));
            self.drawn = drawn;
        }
        if opened {
            self.shown = shown.clone();
            // The overlay's size comes from the game, not from the widget.
            if over_game.is_none()
                && let Some((width, height)) = window_size(self.game, &shown)
            {
                tx.resize_window_instant((width, height));
            }
        }

        // `electron-overlay-window`'s `blur` handler: hide the overlay when neither the game
        // nor the overlay window itself is in front. (`focusNext`: a focus we asked for is not
        // a blur yet.)
        let visibility = Visibility {
            following_game: self.watcher.is_some(),
            in_front: self.window.is_active() || self.window_state.focused || self.panel.expects_focus(),
        };
        if hides_window(&shown, visibility) {
            if shown == Shown::None {
                // Nothing to draw: the next hotkey places its widget afresh.
                self.placement = None;
                self.window_state.activate_on_show = false;
            } else if self.handle.is_visible() {
                wraex_platform::log!("wraex: hiding the overlay: neither the game nor the overlay is in front");
            }
            self.stop_tracking();
            return self.hide_panel();
        }
        // Only the price check's card is followed (`PriceCheckWindow.vue`'s `track-area`); a
        // widget switched to or a card closed drops the listeners, as its `removeListeners` do.
        let price_check = cards.as_ref().and_then(|cards| cards.iter().find(|card| is_price_check(&card.shown)));
        if price_check.is_none() {
            self.stop_tracking();
        }

        let Some(bounds) = over_game else {
            // No game window to be over: the widget's own window, at the cursor.
            self.window_state.activate_on_show = false;
            self.placed = None;
            self.stop_tracking();
            if !self.handle.is_visible() {
                if let Some(Placement::Cursor(point)) = self.placement {
                    self.handle.set_position((
                        f64_to_i32(point.x.round()).saturating_add(CURSOR_OFFSET),
                        f64_to_i32(point.y.round()).saturating_add(CURSOR_OFFSET),
                    ));
                }
                self.placement = None;
                self.handle.open();
                self.panel.visible.store(true, Ordering::Relaxed);
            }
            // Without a game to be over, the settings window is still the only way in: it has
            // to take the mouse and the keyboard (the overlay window is click-through by
            // default, `window_options`).
            if shown == Shown::Settings && opened {
                let mut panel = OverlayPanel::new(Arc::clone(&self.panel));
                self.overlay.assert_overlay_active(&mut self.window, &mut panel);
            }
            return;
        };

        self.place_over_game(&shown, opened, bounds, price_check);
    }

    /// The window over the game: show it inactive, place it over the game's client area, take the
    /// mouse when the press asked for it, and follow the price check's card.
    fn place_over_game(&mut self, shown: &Shown, opened: bool, bounds: Bounds, price_check: Option<&Card>) {
        if self.placed != Some(bounds) || !self.handle.is_visible() {
            if !self.handle.is_visible() {
                // `showInactive()`: create/show the overlay without taking the focus or the
                // keyboard from the game. `open()` would activate it — a hotkey's whole point
                // is that the game keeps playing.
                wraex_platform::log!("wraex: overlay window show (inactive)");
                self.handle.show();
                self.panel.visible.store(true, Ordering::Relaxed);
            }
            // The window may not exist yet (Rune creates it on `show`); the next poll places
            // it, because `placed` only records a window that was really moved.
            self.placed =
                self.panel.overlay_hwnd().and_then(|hwnd| window::place_overlay(hwnd, bounds).then_some(bounds));
        }

        // The settings window always takes the mouse and the keyboard; a widget does when the
        // cursor is already on it, which is the tray and the no-game paths. A hotkey-opened
        // widget over the game stays click-through until `WidgetAreaTracker` sees the mouse.
        if (*shown == Shown::Settings && opened) || std::mem::take(&mut self.window_state.activate_on_show) {
            let mut panel = OverlayPanel::new(Arc::clone(&self.panel));
            self.overlay.assert_overlay_active(&mut self.window, &mut panel);
            self.sync_registration();
        }

        // `OVERLAY->MAIN::track-area`: the press asked for the card to be followed. The locked
        // price check (`focusOverlay`) took the overlay straight away instead, as upstream's
        // renderer only reports the area when it did not.
        if let Some(cursor) = self.pending_track.take()
            && let Some(card) = price_check
            && !self.overlay.is_interactable()
            && let Some(size) = card.size()
        {
            let area =
                track_area(card.offset, size, self.screen(bounds), cursor, price_check_hold_key(&self.startup.config));
            self.overlay.on_track_area(area);
            if let Some(watcher) = &self.watcher {
                watcher.set_mouse_moves(true);
            }
        }

        // The overlay library's `focus` handler makes the window click-through again; the
        // controller can clear `isInteractable` without telling the window (the game came back
        // through the OS hook), so the two are reconciled here.
        let wanted = !self.overlay.is_interactable();
        if self.panel.click_through() != Some(wanted) {
            OverlayPanel::new(Arc::clone(&self.panel)).set_click_through(wanted);
        }
    }

    /// `WidgetAreaTracker.ts`'s `removeListeners`: stop following the price check's card and
    /// disarm the hook's move stream.
    fn stop_tracking(&mut self) {
        if self.overlay.is_tracking_area() {
            self.overlay.stop_tracking_area();
        }
        self.pending_track = None;
        if let Some(watcher) = &self.watcher {
            watcher.set_mouse_moves(false);
        }
    }

    /// The cards the overlay draws over the game, in paint order: [`crate::view`] paints them,
    /// and [`Live::sync_window`] reads the price check's card for the tracker.
    fn cards(&self, app: &App, screen: Screen) -> Vec<Card> {
        app.cards_for(self.overlay.is_interactable(), screen, self.placement, self.quick_math_at)
    }

    /// The screen geometry of the game's client area: its bounds and the overlay's DPI scale.
    fn screen(&self, bounds: Bounds) -> Screen {
        Screen { bounds, scale: self.panel.scale() }
    }

    /// The game's client area while the OS layer follows the window, in physical pixels.
    fn game_bounds(&self) -> Option<Bounds> {
        self.watcher.as_ref()?;
        self.window.bounds().filter(|bounds| bounds.width > 0.0 && bounds.height > 0.0)
    }

    fn hide_panel(&mut self) {
        self.placed = None;
        if self.handle.is_visible() {
            wraex_platform::log!("wraex: overlay window hide");
            self.handle.hide();
        }
        // A hidden overlay is click-through again, so the frame after the next show cannot
        // swallow a click before `sync_window` reconciles it.
        if self.panel.click_through() != Some(true) {
            OverlayPanel::new(Arc::clone(&self.panel)).set_click_through(true);
        }
        self.panel.visible.store(false, Ordering::Relaxed);
    }

    /// The About page's buttons: "Check now" wakes the worker (its answer lands through
    /// [`Live::poll`]'s update branch), and "Install now" is the tray's request, run the same
    /// way. The sidebar's "Quit" goes the tray's way, so a downloaded update installs on exit.
    fn poll_settings_requests(&mut self, app: &mut App) -> bool {
        let (install_requested, quit_requested) = match &mut app.settings {
            Some(settings) => {
                let requests = std::mem::take(&mut settings.requests);
                if requests.check {
                    self.updates.check_now();
                }
                (requests.install, requests.quit)
            }
            None => (false, false),
        };
        if install_requested {
            self.apply(app, dispatch::Request::InstallUpdate);
        } else if quit_requested {
            self.apply(app, dispatch::Request::Quit);
        }
        install_requested || quit_requested
    }

    /// The PoE1 prices wherever they currently live: the shell keeps the startup fetch warm
    /// until the first price check takes it, and the price check window owns the list from then
    /// on. A list for another league is not the live game's, so it is not used.
    fn poe1_prices(&self, app: &App) -> Option<wraex_poe1::prices::Prices> {
        self.prices.as_ref().map(|prices| prices.prices().clone()).or_else(|| {
            (self.game == GameId::Poe1 && app.price_check.league == self.league)
                .then(|| app.price_check.prices.prices().clone())
        })
    }

    /// `AppSpec::poll`'s live half: tray clicks, update answers, landed prices, the windows'
    /// recorded actions, and the window itself.
    fn poll(&mut self, app: &mut App, tx: &mut Tx) -> bool {
        // The overlay draws every widget whose `wmWants` is `show`, so its state has to exist
        // before the cards are read (`App::cards_for`) and drawn (`crate::view`).
        app.ensure_overlay_state(self.game, &self.startup.config);
        self.shortcuts.clipboard_mut().apply_pending_restore(&mut *self.clipboard, &LiveClock);
        let mut changed = self.poll_game_window();
        changed |= self.poll_mouse();
        changed |= self.poll_keyboard();
        if let Some(result) = self.shortcuts.clipboard_mut().poll_capture(&mut *self.clipboard, LiveClock.now())
            && let Some((entry, cursor, elapsed_ms)) = self.pending_copy.take()
            && let Ok(text) = result
        {
            if let Some(event) = Shortcuts::finish_copy(
                &entry,
                cursor,
                text,
                OverlayContext {
                    overlay: &mut self.overlay,
                    window: &mut self.window,
                    handle: &mut OverlayPanel::new(Arc::clone(&self.panel)),
                },
            ) {
                self.deliver(app, dispatch::shortcut_requests(vec![event], elapsed_ms));
            }
            self.after_press(app, &entry, cursor);
            self.sync_registration();
            changed = true;
        }
        if let Some(deadline) = self.shortcuts.clipboard_mut().capture_deadline() {
            tx.wake_after(std::time::Duration::from_millis(deadline.saturating_sub(LiveClock.now())));
        }

        // The quick-math bar's typing capture: Escape closes it, any other key hands the
        // keyboard to the overlay, and the keys are typed into the field once it has the focus.
        self.hand_over_quick_math(app);
        // Enter hands the plain value over; it goes to the clipboard as it is (no
        // `restoreClipboard`: the user asked to paste it next).
        if let Some(text) = app.quick_math.take_copied() {
            self.clipboard.write_text(&text);
            wraex_platform::log!("wraex: quick-math copied {text}");
            changed = true;
        }
        if let Some(state) = self.client_log.as_ref().and_then(crate::client_log::Log::take) {
            app.apply_client_log(state);
            changed = true;
        }

        let actions: Vec<TrayAction> =
            self.tray_actions.lock().map(|mut queue| std::mem::take(&mut *queue)).unwrap_or_default();
        for action in actions {
            changed = true;
            self.apply(app, dispatch::tray_request(action));
        }

        if let Some(info) = self.updates.take() {
            // The shell's own copy and the tray's, and the About page's: `App::apply_update`
            // would read `App::live`, which the shell has taken out while it runs.
            self.apply_update(info.clone());
            app.show_update(info);
            changed = true;
        }

        changed |= self.poll_settings_requests(app);

        if let Some(prices) = &mut self.prices
            && prices.poll()
        {
            changed = true;
            // The card's deal summary reads poe.ninja: prices landing while it is open reach
            // it, from the same list `poe1_prices` hands the next item check.
            if app.ultimatum_check_open()
                && let Some(prices) = self.poe1_prices(app)
            {
                app.set_ultimatum_prices(&prices);
            }
        }

        // The widgets' buttons, and the item check's, record what they want; the shell runs it.
        let mut requests: Vec<dispatch::Request> = Vec::new();
        if let Some(check) = &mut app.item_check {
            requests.extend(check.take_actions().iter().map(dispatch::poe1_item_request));
        }
        if let Some(check) = &mut app.item_check_poe2 {
            requests.extend(check.take_actions().iter().map(dispatch::poe2_item_request));
        }
        if let Some(overlay) = &mut app.widgets {
            requests.extend(overlay.take_actions().iter().map(dispatch::widget_request));
        }
        if !requests.is_empty() {
            changed = true;
            self.deliver(app, requests);
        }
        self.sync_item_check_config(app);

        // Save or Cancel closes the settings window; either way the app re-reads its config so
        // the next hotkey press uses what the file now says, and the settings widget goes back
        // to `hide` so the menu lists it again (`WidgetSettings.vue`'s close).
        let settings_open = app.settings.as_ref().is_some_and(|settings| settings.open);
        if self.settings_state.was_open && !settings_open {
            app.hide_settings_widget();
            self.reload_config(app);
            changed = true;
        }
        self.settings_state.was_open = settings_open;
        self.save_widget_config(app);

        self.drain_overlay_events(app);
        // The bar's open/closed transition moves the focus between the game and the overlay,
        // and arms or disarms the hook's typing capture.
        if self.sync_quick_math(app) {
            changed = true;
        }
        self.sync_window(app, tx);
        if let Some(deadline) = self.shortcuts.clipboard_mut().pending_restore_deadline() {
            tx.wake_after(std::time::Duration::from_millis(deadline.saturating_sub(LiveClock.now())));
        }
        changed
    }
}

impl App {
    /// The live app: idle in the tray, with the shell's state attached.
    pub fn live(live: Live) -> Self {
        let game = live.game;
        let league = live.league.clone();
        // The window that is not shown yet still needs a price check's state. Nothing is
        // parsed (`PriceCheck::empty`), so this does not read the game data.
        let mut price_check = crate::poe1::price_check::PriceCheck::empty(live.mode, &league);
        price_check.open = false;
        Self {
            game,
            price_check,
            poe2: None,
            settings: None,
            item_check: None,
            item_check_poe2: None,
            client_log: None,
            widgets: None,
            quick_math: crate::quick_math::QuickMath::default(),
            design_kit: false,
            mode: live.mode,
            waker: None,
            images_seen: 0,
            live: Some(live),
        }
    }

    /// `AppSpec::poll` in a window: the live half first (it may open or close windows), then
    /// the windows' own polls.
    ///
    /// The shell runs with itself taken out of `App::live` ([`App::with_live`]), so nothing it
    /// runs may read the live state through an `App` method: `App::shown`, `App::overlay_active`
    /// and `App::hide_widgets_on_blur` would all answer as a headless scene does, and the three
    /// overlay bugs that reached real Windows runs were exactly that. `Live::poll` and the
    /// helpers it calls take the state from `self` (`shown_in`, `hide_widgets_on_blur_in`,
    /// `apply_overlay_event_in`), and [`App::shell`] panics in debug builds if anything asks the
    /// app instead.
    pub fn poll_with(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let live_changed = self.with_live(|app, live| live.poll(app, tx)).unwrap_or(false);
        let changed = self.poll(clock) || live_changed;
        // A running stopwatch changes between inputs, and nothing else wakes the window for it.
        // `App::poll` has just advanced the clocks to `clock`, so this is the time to the next
        // displayed second: one wake per second, and that frame's poll reports the new second.
        if let Some(tick) = self.widgets.as_ref().and_then(|overlay| overlay.next_tick_in(clock)) {
            tx.wake_after(tick);
        }
        changed
    }

    /// The cards the live overlay draws over the game (Windows with the window followed), in
    /// paint order: one per visible widget, each at its own anchor. `None` when the window is
    /// not the overlay — a scene, or a run without a game window to sit over.
    pub fn overlay_cards(&self) -> Option<Vec<Card>> {
        let live = self.shell()?;
        let bounds = live.game_bounds()?;
        Some(live.cards(self, live.screen(bounds)))
    }

    /// `OverlayVisibility`: a lone Alt has the widgets peeked away. What the app draws is then
    /// empty ([`crate::view`]), while the window and the widget's state stay: the game keeps the
    /// mouse and keyboard it had, and nothing closes on a focus change.
    pub fn is_peeked(&self) -> bool {
        self.shell().is_some_and(|live| peek_hides(&self.shown(), live.overlay.is_visible()))
    }

    /// `OverlayWindow.vue`'s `active`: the overlay is taking the mouse and keyboard.
    pub(crate) fn overlay_active(&self) -> bool {
        self.shell().is_some_and(|live| live.overlay.is_interactable())
    }

    /// What the window draws, in [`crate::view`]'s order.
    pub fn shown(&self) -> Shown {
        self.shown_state(self.overlay_mode())
    }

    /// The overlay state [`App::shown`] reads: a headless scene counts as an active overlay, and
    /// a live app takes its answer from the overlay's own state.
    fn overlay_mode(&self) -> OverlayMode {
        if self.shell().is_none() {
            OverlayMode::Scene
        } else if self.overlay_active() {
            OverlayMode::Active
        } else {
            OverlayMode::Inactive
        }
    }

    /// [`App::shown`] for a live app, with the overlay's own state given: a test has no Rune
    /// window to flip `OverlayWindow.vue`'s `active`. [`App::shown`] also passes the scene case,
    /// where the app's one widget stands in for an active overlay.
    pub(crate) fn shown_in(&self, overlay_active: bool) -> Shown {
        self.shown_state(if overlay_active { OverlayMode::Active } else { OverlayMode::Inactive })
    }

    /// The window this app draws: the exclusive widget that wins, else the widget the window was
    /// built around, else (a live overlay) the first widget `visibilityState` shows. A live
    /// overlay over the game draws *every* card ([`App::overlay_cards`]); this is the one the
    /// native window is sized for, and the change the debug log reports.
    ///
    /// `mode` is `OverlayWindow.vue`'s `active` (the overlay takes the mouse and keyboard), or
    /// the port's headless scene, whose one widget stands in for what an active overlay draws.
    fn shown_state(&self, mode: OverlayMode) -> Shown {
        let active = mode.active();
        if let Some(shown) = self.exclusive_check() {
            return shown;
        }
        if let Some(overlay) = &self.widgets {
            if let Some(widget) = self.exclusive_widget(active) {
                return Shown::Widget(widget.wm_type.clone());
            }
            if let Some(widget) = overlay.shown_widget()
                && drawn_widget(widget, active)
            {
                return Shown::Widget(widget.wm_type.clone());
            }
            // `WidgetMenu.vue`'s instance is `wmWants: 'show'` and always exists, and
            // `visibilityState` draws every `show` widget while the overlay is active: activating
            // the overlay with the overlay key therefore shows at least the menu.
            if let Some(widget) = self.visible_widgets(active).first() {
                return Shown::Widget(widget.wm_type.clone());
            }
        }
        // The quick-math bar is drawn over whatever else the overlay shows, so when nothing else
        // is, it is what keeps the window on screen.
        if self.quick_math.open {
            return Shown::QuickMath;
        }
        Shown::None
    }

    /// The app's exclusive windows, in `visibilityState`'s order: the settings window, then the
    /// item check, then whichever price check is open. Upstream they are `wmZorder: 'exclusive'`
    /// widgets (`widget-registry.ts`), and only the first one shown is drawn, hiding the rest.
    fn exclusive_check(&self) -> Option<Shown> {
        if self.settings.as_ref().is_some_and(|settings| settings.open) {
            return Some(Shown::Settings);
        }
        if self.item_check.as_ref().is_some_and(|check| check.open)
            || self.item_check_poe2.as_ref().is_some_and(|check| check.open)
        {
            return Some(Shown::ItemCheck);
        }
        if self.game == GameId::Poe2 {
            if self.poe2.as_ref().is_some_and(|check| check.open) {
                return Some(Shown::Poe2);
            }
            if self.price_check.open {
                return Some(Shown::PriceCheck);
            }
        } else {
            if self.price_check.open {
                return Some(Shown::PriceCheck);
            }
            if self.poe2.as_ref().is_some_and(|check| check.open) {
                return Some(Shown::Poe2);
            }
        }
        None
    }

    /// The exclusive widget the config lists (not the app's own settings/price check/item check,
    /// which [`App::exclusive_check`] answers), while `visibilityState` would draw it.
    fn exclusive_widget(&self, overlay_active: bool) -> Option<&widgets::Widget> {
        let overlay = self.widgets.as_ref()?;
        overlay.widgets.iter().find(|widget| widget.is_exclusive() && drawn_widget(widget, overlay_active))
    }

    /// Every widget `OverlayWindow.vue`'s `visibilityState` draws, in the config's order: the
    /// overlay's own widgets, `wmWants: 'show'`, and `invisible-on-blur` ones only while the
    /// overlay is active. The exclusive winner is not applied here; [`App::exclusive_widget`]
    /// answers that.
    fn visible_widgets(&self, overlay_active: bool) -> Vec<&widgets::Widget> {
        let Some(overlay) = &self.widgets else { return Vec::new() };
        overlay.widgets.iter().filter(|widget| drawn_widget(widget, overlay_active)).collect()
    }

    /// `OverlayWindow.vue`'s `visibilityState` positions and `Widget.vue`'s `anchor`, for the
    /// live overlay over the game: every card drawn this frame, in paint order.
    ///
    /// An exclusive widget is drawn alone; otherwise every visible widget is drawn at its own
    /// anchor, in `wmZorder`'s order (`auto`, i.e. no number, first in the config's order, then
    /// the numbered ones as CSS paints their `z-index`). The price check, the item check and the
    /// settings fill or sit where their press put them, not at an anchor.
    fn cards_for(
        &self,
        overlay_active: bool,
        screen: Screen,
        placement: Option<Placement>,
        quick_math_at: Option<Point>,
    ) -> Vec<Card> {
        let mut cards = self.overlay_cards_without_quick_math(overlay_active, screen, placement);
        // The bar is drawn in addition to whatever else is up — a trader does maths beside an
        // open price check — as the last card, so it sits on top.
        if self.quick_math.open {
            let size = (crate::quick_math::WIDTH, crate::quick_math::HEIGHT);
            cards.push(Card {
                shown: Shown::QuickMath,
                wm_id: None,
                offset: widget_offset(quick_math_at.map(Placement::Cursor), size, screen),
                width: Some(size.0),
                height: Some(size.1),
            });
        }
        cards
    }

    /// [`App::cards_for`] without the quick-math bar: the exclusive window or widget, or every
    /// visible widget at its own anchor.
    fn overlay_cards_without_quick_math(
        &self,
        overlay_active: bool,
        screen: Screen,
        placement: Option<Placement>,
    ) -> Vec<Card> {
        // The settings window's root is `position: absolute; inset: 0` (its `.window` is the
        // 50 × 38 rem box inside it), so as a widget it covers the whole overlay.
        if let Some(shown @ Shown::Settings) = self.exclusive_check() {
            return vec![Card {
                shown,
                wm_id: None,
                offset: (0.0, 0.0),
                width: Some(f64_to_f32(screen.bounds.width / screen.scale)),
                height: Some(f64_to_f32(screen.bounds.height / screen.scale)),
            }];
        }
        // The checks are hotkey widgets: at the cursor that pressed the hotkey (or centred for
        // one the tray opened), sized like the widget's own window.
        if let Some(shown) = self.exclusive_check() {
            let Some(size) = overlay_widget_size(self.game, &shown, screen) else { return Vec::new() };
            return vec![Card {
                shown,
                wm_id: None,
                offset: widget_offset(placement, size, screen),
                width: Some(size.0),
                height: Some(size.1),
            }];
        }
        if let Some(widget) = self.exclusive_widget(overlay_active) {
            return self.widget_card(widget, screen).into_iter().collect();
        }
        let mut visible = self.visible_widgets(overlay_active);
        visible.sort_by(|a, b| a.zorder().unwrap_or(0.0).total_cmp(&b.zorder().unwrap_or(0.0)));
        visible.into_iter().filter_map(|widget| self.widget_card(widget, screen)).collect()
    }

    /// One `Widget.vue` card: `anchor`'s percentage of the game, shifted by the `translate` its
    /// `pos` picks. The card is content-sized, so its size is only an estimate for the anchor
    /// (the reference's own, from [`widgets::scene_size`]).
    fn widget_card(&self, widget: &widgets::Widget, screen: Screen) -> Option<Card> {
        let kind = widgets::Kind::from_wm_type(&widget.wm_type)?;
        let size = widgets::scene_size(self.game, kind);
        Some(Card {
            shown: Shown::Widget(widget.wm_type.clone()),
            wm_id: Some(widget.wm_id),
            offset: anchored_offset(&widget.anchor_pos(), widget.anchor(), size, screen),
            width: None,
            height: None,
        })
    }

    /// Build the overlay's widget state from the config, once: every live overlay reads its
    /// cards from it. A scene or a test built its own.
    ///
    /// Only the shell calls it, from its poll, where it has taken itself out of `app.live`
    /// (`App::poll_with`): a check of `self.live` here would never pass.
    pub(crate) fn ensure_overlay_state(&mut self, game: GameId, config: &serde_json::Value) {
        if self.widgets.is_none() {
            let mut overlay = widgets::Overlay::live(game, config);
            if let Some(state) = &self.client_log {
                overlay.set_xp(state.clone());
            }
            self.widgets = Some(overlay);
        }
    }

    /// The window's close button: every widget is closed, and the shell hides the window.
    pub fn close_windows(&mut self) {
        // Closing the window gives the game its focus back first, as Escape and the overlay
        // key's off state do. Without it the overlay would still be active and the shell would
        // draw the widget menu again in the next frame instead of hiding.
        if let Some(live) = self.shell_mut() {
            let mut panel = OverlayPanel::new(Arc::clone(&live.panel));
            live.overlay.assert_game_active(&mut live.window, &mut panel);
            live.sync_registration();
        }
        self.price_check.open = false;
        if let Some(check) = &mut self.poe2 {
            check.open = false;
        }
        if let Some(settings) = &mut self.settings {
            settings.cancel();
        }
        if let Some(check) = &mut self.item_check {
            check.open = false;
        }
        if let Some(check) = &mut self.item_check_poe2 {
            check.open = false;
        }
        self.quick_math.close();
        // The menu is not hideable upstream (`WidgetMenu.vue`'s `hideable="false"`), and it is
        // what the overlay draws while it is active: closing the window leaves it show.
        if let Some(overlay) = &mut self.widgets {
            let ids: Vec<u32> = overlay
                .widgets
                .iter()
                .filter(|widget| widget.wm_type != widgets::menu::WM_TYPE)
                .map(|widget| widget.wm_id)
                .collect();
            for id in ids {
                if let Some(widget) = overlay.widget_mut(id) {
                    widget.set_wants(widgets::Wants::Hide);
                }
            }
        }
    }

    /// `WidgetSettings.vue`'s close (`wm.hide`): the settings widget goes back to `hide`, so
    /// the widget menu lists its cog again.
    fn hide_settings_widget(&mut self) {
        if let Some(overlay) = &mut self.widgets
            && let Some(id) =
                overlay.widgets.iter().find(|widget| widget.wm_type == widgets::SETTINGS).map(|widget| widget.wm_id)
            && let Some(widget) = overlay.widget_mut(id)
        {
            widget.set_wants(widgets::Wants::Hide);
        }
    }

    /// `MAIN->OVERLAY::hide-exclusive-widget`: the cursor moved away from the price check's
    /// card, so the window hides itself (`PriceCheckWindow.vue` is the only listener).
    pub const fn close_exclusive_widget(&mut self) {
        self.price_check.open = false;
        if let Some(check) = &mut self.poe2 {
            check.open = false;
        }
    }

    /// `OverlayWindow.vue`'s `focus-change` handler with the overlay no longer in front: every
    /// widget flagged `hide-on-blur` goes, and so does the settings widget, which is
    /// `invisible-on-blur` upstream (drawn in the overlay there). Both price checks of the port
    /// carry `hide-on-blur`, as the item check and most overlay widgets do upstream; a widget
    /// without either flag stays on screen.
    ///
    /// A widget flagged `invisible-on-blur` keeps `wmWants: 'show'` — upstream only stops
    /// drawing it — which [`App::shown_in`] re-checks, so the menu goes with the overlay and
    /// comes back the next time it is activated.
    pub fn hide_widgets_on_blur(&mut self) {
        let settings_armed = self.shell().is_none_or(|live| live.settings_state.armed);
        self.hide_widgets_on_blur_in(settings_armed);
    }

    /// [`App::hide_widgets_on_blur`] with the shell's `settings_armed` given: the shell runs with
    /// itself taken out of `app.live`, where the app cannot read it.
    pub fn hide_widgets_on_blur_in(&mut self, settings_armed: bool) {
        wraex_platform::log!("wraex: the overlay lost the focus: closing hide-on-blur widgets");
        self.close_exclusive_widget();
        // The bar behaves as a `hide-on-blur` widget: clicked away, alt-tabbed or Escape'd
        // through the overlay, it goes with the rest.
        self.quick_math.close();
        if let Some(check) = &mut self.item_check {
            check.open = false;
        }
        if let Some(check) = &mut self.item_check_poe2 {
            check.open = false;
        }
        if let Some(settings) = &mut self.settings
            && settings.open
            && settings_armed
        {
            settings.cancel();
        }
        if let Some(overlay) = &mut self.widgets {
            let ids: Vec<u32> = overlay
                .widgets
                .iter()
                .filter(|widget| widget.has_flag(HIDE_ON_BLUR))
                .map(|widget| widget.wm_id)
                .collect();
            for id in ids {
                if let Some(widget) = overlay.widget_mut(id) {
                    widget.set_wants(widgets::Wants::Hide);
                }
            }
        }
    }

    /// `OverlayWindow.vue`'s other `focus-change` branch: while the overlay is in front, every
    /// widget flagged `hide-on-focus` (the delve grid) is hidden, so it never covers the
    /// interactive overlay. It is an event, not a rule: the widget's own hotkey can show it
    /// again while the overlay stays active, as upstream's `wm.show` does.
    pub fn hide_widgets_on_focus(&mut self) {
        if let Some(overlay) = &mut self.widgets {
            let ids: Vec<u32> = overlay
                .widgets
                .iter()
                .filter(|widget| widget.has_flag(HIDE_ON_FOCUS))
                .map(|widget| widget.wm_id)
                .collect();
            for id in ids {
                if let Some(widget) = overlay.widget_mut(id) {
                    widget.set_wants(widgets::Wants::Hide);
                }
            }
        }
    }

    /// A global hotkey fired: one press, one action, as upstream's `Shortcuts.press`.
    fn on_hotkey(&mut self, entry: &ShortcutAction, clock: f64) {
        self.with_live(|app, live| live.press(app, entry, f64_to_u64((clock * 1000.0).round())));
    }

    /// `AppSpec::on_focus`: whether the overlay window itself has the focus. The library's
    /// `blur` rule needs it — a widget whose window is in front stays while the game is not —
    /// and it settles a focus the overlay asked for (`focusNext`).
    pub fn on_focus(&mut self, focused: bool, _tx: &mut Tx) {
        if let Some(live) = self.shell_mut() {
            live.window_state.focused = focused;
            live.panel.focus_settled();
            // The settings window's blur rule waits for this: see `SettingsState::armed`.
            live.settings_state.armed |= focused;
            // The quick-math bar's held-back keys go in as soon as the focus lands.
            live.flush_retype();
        }
    }

    /// `AppSpec::on_key`: keys the window's widget did not take. While the overlay holds the
    /// keyboard they are upstream's `handleExtraCommands` (Escape and Ctrl+W give the game its
    /// focus, the overlay key toggles); otherwise the widget keeps them.
    pub fn on_key(&mut self, event: &rune::KeyEvent, tx: &mut Tx) -> bool {
        // The price-check card's own keys come first: Escape closes it rather than handing the
        // game its focus, and Enter, Ctrl C/R/K and Up/Down act on the card.
        if self.game == GameId::Poe1 && self.price_check.open && self.price_check.on_key(event, tx) {
            return true;
        }
        if self.game == GameId::Poe2
            && let Some(check) = self.poe2.as_mut()
            && check.open
            && check.on_key(event, tx)
        {
            return true;
        }
        // Only the widget on top takes the keyboard: the settings window and the quick-math
        // bar cover the item check when they are open.
        let item_check_on_top = !self.quick_math.open && self.settings.as_ref().is_none_or(|settings| !settings.open);
        if item_check_on_top {
            if let Some(check) = &mut self.item_check
                && check.open
                && check.key(event)
            {
                return true;
            }
            if let Some(check) = &mut self.item_check_poe2
                && check.open
                && check.key(event)
            {
                return true;
            }
        }
        self.with_live(|_, live| live.overlay_key(event)).unwrap_or(false)
    }

    /// The tray's "Settings/League", a widget's edit button, or `wm.show` on the settings
    /// widget: upstream's settings window, over the game's widget.
    ///
    /// Settings is `wmZorder: 'exclusive'` with `invisible-on-blur` upstream, so opening it
    /// hides whatever exclusive widget was showing (the price check, the item check), and the
    /// window takes the overlay's focus (`WindowState::activate_on_show`). A focus change to the
    /// game is therefore what closes it: the tray click itself only asked for it.
    fn open_settings(&mut self, live: &mut Live) {
        let mut settings = self.open_settings_window(live.game);
        settings.update = live.update.clone();
        if let Some(waker) = &self.waker {
            settings.set_waker(Arc::clone(waker));
        }
        self.settings = Some(settings);
        live.settings_state.was_open = true;
        // The overlay window being on screen and focused means the settings opens in an active
        // overlay (the menu's cog); otherwise the focus it asks for arms this when it lands.
        live.settings_state.armed = live.panel.visible() && live.window_state.focused;
        live.placement = Some(Placement::Centred);
        live.window_state.activate_on_show = true;
    }

    /// [`App::open_settings`]'s app half: the exclusive checks close, and the window opens on a
    /// fresh copy of the config file. The shell adds the focus and the update state.
    fn open_settings_window(&mut self, game: GameId) -> Settings {
        self.close_exclusive_widget();
        if let Some(check) = &mut self.item_check {
            check.open = false;
        }
        if let Some(check) = &mut self.item_check_poe2 {
            check.open = false;
        }
        Settings::open_live(game, Mode::Live)
    }

    /// `OverlayWindow.vue`'s `handleBackgroundClick` with `overlayBackgroundClose`: a click
    /// outside the widgets gives the game its focus back. The `focus-change` that follows
    /// closes the `invisible-on-blur` menu and every `hide-on-blur` widget.
    pub(crate) fn on_overlay_background(&mut self) {
        let Some(live) = self.shell_mut() else { return };
        if !live.overlay.is_interactable() || !overlay_background_close(&live.startup.config) {
            return;
        }
        let mut panel = OverlayPanel::new(Arc::clone(&live.panel));
        live.overlay.assert_game_active(&mut live.window, &mut panel);
        live.sync_registration();
    }

    /// `MAIN->CLIENT::item-text` for `price-check`: the window for the copied item, in the
    /// league the trade site lists.
    fn open_price_check(&mut self, live: &mut Live, text: &str) {
        // The item check's own "Price check" row: the price check replaces it, as an exclusive
        // widget gives the window to the next one.
        if let Some(check) = &mut self.item_check {
            check.open = false;
        }
        if let Some(check) = &mut self.item_check_poe2 {
            check.open = false;
        }
        // `self.mode`, not `Mode::Live`: a test's shell opens the window on the recordings.
        self.open_price_check_for(PriceCheckRequest {
            game: live.game,
            league: &live.league,
            mode: self.mode,
            config: &live.startup.config,
            text,
            warm: live.prices.take(),
            overviews: live.poe2_prices.take(),
        });
        match live.game {
            GameId::Poe2 => {
                // `open_price_check_for` just built the PoE2 window.
                if let Some(check) = self.poe2.as_mut() {
                    check.market = live.market();
                }
            }
            GameId::Poe1 => self.price_check.prices.queue_selected(live.market().as_ref(), false),
        }
        self.settings = None;
        // The press recorded where the cursor was; that is where the widget goes.
    }

    /// [`App::open_price_check`] without the shell: the window itself, which a test drives
    /// with the recorded answers (`MAIN->CLIENT::item-text`'s whole effect).
    pub fn open_price_check_for(&mut self, request: PriceCheckRequest<'_>) {
        let waker = self.waker.as_ref().map(Arc::clone);
        let PriceCheckRequest { game, league, mode, config, text, warm, overviews } = request;
        match game {
            GameId::Poe2 => {
                let check = crate::poe2::price_check::PriceCheck::with_client(
                    text,
                    crate::poe2::price_check::BuildRequest {
                        mode,
                        league,
                        client: self.poe2_client(mode),
                        config,
                        overviews: overviews.as_deref().unwrap_or_default(),
                    },
                );

                if let Some(waker) = &waker {
                    check.set_waker(Arc::clone(waker));
                }
                self.game = GameId::Poe2;
                self.poe2 = Some(check);
            }
            GameId::Poe1 => {
                let mut check = crate::poe1::price_check::PriceCheck::with_client(
                    text,
                    mode,
                    league,
                    Arc::clone(&self.price_check.trade.client),
                    config,
                );
                if let Some(mut warm) = warm {
                    // The startup fetch is the app's prices; the window's own request goes
                    // with the empty list it replaces.
                    std::mem::swap(&mut check.prices, &mut warm);
                    if let Some(waker) = &waker {
                        check.prices.set_waker(Arc::clone(waker));
                    }
                }
                if let Some(waker) = &waker {
                    check.set_waker(Arc::clone(waker));
                }
                self.game = GameId::Poe1;
                self.price_check = check;
            }
        }
    }

    /// Copy poe.ninja's prices into an open Inscribed Ultimatum item check: the card's deal
    /// summary reads them. True when the card's prices changed.
    pub(crate) fn set_ultimatum_prices(&mut self, prices: &wraex_poe1::prices::Prices) -> bool {
        let Some(check) = self.item_check.as_mut().filter(|check| is_open_ultimatum(check)) else {
            return false;
        };
        if check.prices == *prices {
            return false;
        }
        check.prices.clone_from(prices);
        true
    }

    /// Whether an Inscribed Ultimatum item check is open: only then is a price list worth
    /// copying (the list is poe.ninja's whole overview).
    pub(crate) fn ultimatum_check_open(&self) -> bool {
        self.item_check.as_ref().is_some_and(is_open_ultimatum)
    }

    /// `MAIN->CLIENT::item-text` for `item-check`, and its own hotkeys, which press the
    /// button whose page they open.
    fn open_item_check(&mut self, live: &mut Live, text: &str, action: Option<ItemAction>) {
        self.open_item_check_for(&ItemCheckRequest {
            game: live.game,
            config: &live.startup.config,
            mode: self.mode,
            text,
            action,
        });
        if self.item_check.as_ref().is_some_and(|check| check.open)
            || self.item_check_poe2.as_ref().is_some_and(|check| check.open)
        {
            self.settings = None;
            // The press recorded where the cursor was (see `Live::press`).
        } else {
            live.warn(format!("the copied text is not a {:?} item", live.game));
            return;
        }
        // The Ultimatum card's deal summary reads poe.ninja, which the app keeps warm or the
        // price check window owns once it is open: copy the blob into the widget's prices,
        // only for an Inscribed Ultimatum.
        if let Some(prices) = live.poe1_prices(self) {
            self.set_ultimatum_prices(&prices);
        }
        let requests: Vec<dispatch::Request> = match live.game {
            GameId::Poe2 => self
                .item_check_poe2
                .as_mut()
                .map(|check| check.take_actions().iter().map(dispatch::poe2_item_request).collect())
                .unwrap_or_default(),
            GameId::Poe1 => self
                .item_check
                .as_mut()
                .map(|check| check.take_actions().iter().map(dispatch::poe1_item_request).collect())
                .unwrap_or_default(),
        };
        live.deliver(self, requests);
    }

    /// [`App::open_item_check`] without the shell, for a test: the widget on `text`, with the
    /// requested hotkey action recorded in its `actions` (`WidgetItemCheck.vue`'s
    /// `hotkeyable-actions`).
    pub fn open_item_check_for(&mut self, request: &ItemCheckRequest<'_>) {
        let ItemCheckRequest { game, config, mode, text, action } = *request;
        match game {
            GameId::Poe2 => {
                let mut check = crate::poe2::item_check::ItemCheck::from_config(text, config, mode);
                match action {
                    Some(ItemAction::Wiki) => check.open_wiki(),
                    Some(ItemAction::Poedb) => check.open_poedb(),
                    Some(ItemAction::CraftOfExile) => check.open_coe(),
                    Some(ItemAction::Similar) => check.find_similar_items(),
                    None => {}
                }
                if check.open {
                    self.game = GameId::Poe2;
                    self.item_check_poe2 = Some(check);
                }
            }
            GameId::Poe1 => {
                let mut check = crate::poe1::item_check::ItemCheck::from_config(text, config);
                match action {
                    Some(ItemAction::Wiki) => check.open_wiki(),
                    Some(ItemAction::Poedb) => check.open_poedb(),
                    Some(ItemAction::CraftOfExile) => check.open_coe(),
                    Some(ItemAction::Similar) => check.find_similar_items(),
                    None => {}
                }
                if check.open {
                    self.game = GameId::Poe1;
                    self.item_check = Some(check);
                }
            }
        }
    }

    /// `MAIN->CLIENT::widget-action`: a widget's hotkey (the delve grid's toggle, a timer's
    /// play/pause).
    fn widget_action(&mut self, live: &mut Live, target: &str, elapsed_ms: u64) {
        let config = live.startup.config.clone();
        let overlay = self.widgets.get_or_insert_with(|| widgets::Overlay::live(live.game, &config));
        // A timer's own state has to exist before its toggle (the target names its `wmId`).
        if let Some(wm_id) = target.rsplit(':').next().and_then(|id| id.parse::<u32>().ok())
            && overlay.widget(wm_id).is_some()
        {
            overlay.focus(wm_id, Mode::Live);
        }
        overlay.widget_action(target, u64_to_f64(elapsed_ms));
        // The widget whose type the target names is drawn at its own anchor; the overlay draws
        // it among the others, so it only needs to be on top.
        let wm_type = target.split(':').next().unwrap_or(target);
        let shown = overlay
            .widgets
            .iter()
            .find(|widget| widget.wm_type == wm_type && widget.wm_wants == widgets::Wants::Show)
            .map(|widget| widget.wm_id);
        if let Some(wm_id) = shown {
            overlay.focus(wm_id, Mode::Live);
            overlay.bring_to_top(wm_id);
        }
        // Without a game window the widget *is* the window: it takes the mouse and keyboard.
        let standalone = live.game_bounds().is_none();
        live.window_state.activate_on_show = standalone;
    }

    /// The quick-math hotkey (`TriggerEvent` for [`crate::quick_math::WM_TYPE`]): open the bar
    /// at the cursor, or close it again. Over the game the overlay stays inactive — the game
    /// keeps the keyboard until the first key is typed (the typing capture hands it over) —
    /// while without a game window the window *is* the bar and takes the keyboard, as
    /// [`App::open_widget`] does.
    fn toggle_quick_math(&mut self, live: &mut Live) {
        self.quick_math.toggle();
        if !self.quick_math.open {
            return;
        }
        let cursor = cursor_point();
        live.quick_math_at = Some(cursor);
        let standalone = live.game_bounds().is_none();
        if standalone {
            // The window is the bar: it opens at the cursor, like any other widget's own window.
            live.placement = Some(Placement::Cursor(cursor));
        }
        live.window_state.activate_on_show = standalone;
    }

    /// `wm.show(wmId)` from the widget menu: the config already says `show`, so the shell
    /// draws (and raises) that widget. The settings widget is `wmZorder: 'exclusive'` upstream
    /// and drawn in a window of its own here, so it opens the settings window instead.
    fn open_widget(&mut self, live: &mut Live, wm_id: u32) {
        let config = live.startup.config.clone();
        let wm_type = {
            let overlay = self.widgets.get_or_insert_with(|| widgets::Overlay::live(live.game, &config));
            match overlay.widget(wm_id).map(|widget| widget.wm_type.clone()) {
                Some(wm_type) => wm_type,
                None => return,
            }
        };
        if wm_type == widgets::SETTINGS {
            return self.open_settings(live);
        }
        let Some(overlay) = &mut self.widgets else { return };
        overlay.focus(wm_id, Mode::Live);
        overlay.bring_to_top(wm_id);
        // Without a game window the widget *is* the window, and has to take the mouse and
        // keyboard; over the game it is a card in the overlay the menu click already activated.
        let standalone = live.game_bounds().is_none();
        live.window_state.activate_on_show = standalone;
    }

    /// The update worker's answer: the shell's copy (and the tray's entry) for the next
    /// settings window, and the About page's. Called from the worker's `AppHandle::update`,
    /// outside `Live::poll`.
    fn apply_update(&mut self, info: UpdateInfo) {
        if let Some(live) = self.shell_mut() {
            live.apply_update(info.clone());
        }
        self.show_update(info);
    }

    /// [`App::apply_update`]'s window half. The shell calls it from `Live::poll`, where
    /// `App::live` is taken out and `Live::update` is the caller's own field.
    fn show_update(&mut self, info: UpdateInfo) {
        if let Some(settings) = &mut self.settings {
            settings.update = info;
        }
    }

    /// The client-log worker's newest snapshot: the experience tracker draws it, and the
    /// overlay keeps it when it is built later.
    pub fn apply_client_log(&mut self, state: crate::client_log::State) {
        if let Some(overlay) = &mut self.widgets {
            overlay.set_xp(state.clone());
        }
        self.client_log = Some(state);
    }

    /// The startup worker's answers: the trade site's leagues, the selected league and EE2's
    /// poe.ninja overviews.
    fn apply_startup(&mut self, requested_league: &str, requested_realm: &str, answer: StartupAnswer) {
        let StartupAnswer { leagues, league, overviews } = answer;
        let Some(live) = self.shell_mut() else { return };
        if let Some(error) = &leagues.error {
            live.warn(format!("loading the leagues failed: {error}"));
        }
        live.leagues = leagues;
        let current =
            requested_league == live.league && requested_realm == ShellConfig::read(&live.startup.config).realm();
        if current && let Some(league) = league.filter(|league| *league != live.league) {
            live.warn(format!("price checks now use the league \"{league}\""));
            live.league = league;
        }
        let market = live.market();
        let league = live.league.clone();
        let overviews = overviews.filter(|_| current);
        live.poe2_prices.clone_from(&overviews);
        if let Some(prices) = &mut live.prices {
            prices.queue_selected(market.as_ref(), false);
        } else if self.game == GameId::Poe1 && self.price_check.league == league && self.price_check.item().is_some() {
            self.price_check.prices.queue_selected(market.as_ref(), false);
        }
        if let Some(check) = &mut self.poe2
            && check.league == league
        {
            check.market = market;
            if let Some(overviews) = overviews {
                check.apply_price_overviews(&overviews);
            }
        }
    }
}

/// The `widgets` array of a config, or an empty list when it holds another shape.
fn widget_list(config: &Value) -> &[Value] {
    let Value::Object(config) = config else { return &[] };
    match config.get("widgets") {
        Some(Value::Array(list)) => list,
        _ => &[],
    }
}

/// `HostConfig` from the game's config, or a fresh install's defaults when the config cannot
/// be translated (upstream quits in that case; a widget app should still start).
///
/// Wraex's own hotkeys are appended after the game's, in both paths, so upstream's filtering
/// (reserved keys, duplicates) applies to them like any other: the quick-math bar's
/// `quickMathKey` becomes a `trigger-event` for [`crate::quick_math::WM_TYPE`], and a missing,
/// `null` or empty key adds nothing.
fn host_config(game: GameId, config: &Value) -> HostConfig {
    let translated = match game {
        GameId::Poe2 => wraex_poe2::config::host_config(config),
        GameId::Poe1 => wraex_poe1::config::host_config(config),
    };
    let mut host =
        translated.ok().and_then(|value| serde_json::from_value(value).ok()).unwrap_or_else(fallback_host_config);
    if let Some(shortcut) = crate::quick_math::configured_key(config) {
        host.shortcuts.push(ShortcutAction {
            shortcut,
            keep_mod_keys: true,
            action: Action::TriggerEvent { target: crate::quick_math::WM_TYPE.to_owned() },
        });
    }
    host
}

/// A fresh install's `HostConfig` (`defaultConfig()`'s host half).
fn fallback_host_config() -> HostConfig {
    HostConfig {
        shortcuts: Vec::new(),
        options: ShortcutOptions { restore_clipboard: true, stash_scroll: true, log_keys: false },
        overlay_key: "Shift + Space".to_owned(),
        window_title: String::new(),
        language: "en".to_owned(),
        initial_delay: None,
        hide_overlay_on_blur: false,
    }
}

/// `GameConfig.showModsKey`: the game's "show advanced item descriptions" key from its own
/// INI, or `Alt` when the file is not where the port looks (upstream's default).
pub fn show_mods_key(game: GameId, config: &Value) -> String {
    let view = ShellConfig::read(config);
    let configured = view.game_config();
    let path = if configured.is_empty() {
        user_dirs().and_then(|dirs| {
            let paths = game_files::config_paths(game, current_os(), &dirs);
            game_files::guess_file_location(&paths)
        })
    } else {
        Some(PathBuf::from(configured))
    };
    path.as_deref().and_then(game_files::show_mods_key).unwrap_or_else(|| "Alt".to_owned())
}

/// The league a fresh install prices in, per game.
pub const fn default_league(game: GameId) -> &'static str {
    match game {
        GameId::Poe2 => crate::poe2::price_check::DEFAULT_LEAGUE,
        GameId::Poe1 => crate::poe1::price_check::DEFAULT_LEAGUE,
    }
}

/// The native window's size for what it draws. The price check is a fixed 28.75 rem column;
/// the settings window is upstream's 50 × 38 rem; a widget's card is its own size, which
/// differs per game (EE2's menu has an `XP` bar, its stash searches other entries).
pub(crate) fn window_size(game: GameId, shown: &Shown) -> Option<(f32, f32)> {
    match shown {
        Shown::None => None,
        Shown::Settings => Some((crate::settings::WIDTH, crate::settings::HEIGHT)),
        Shown::ItemCheck | Shown::PriceCheck | Shown::Poe2 => Some((crate::poe1::price_check::WIDTH, HEIGHT)),
        Shown::QuickMath => Some((crate::quick_math::WIDTH, crate::quick_math::HEIGHT)),
        Shown::Widget(name) => widgets::Kind::from_wm_type(name).map(|kind| widgets::scene_size(game, kind)),
    }
}

/// The plan the helper runs: the verified download, where the app is installed, and whether
/// the app should come back afterwards. Pure, so the hand-off can be tested without spawning.
pub(crate) fn install_plan(downloaded: &Downloaded, install_dir: PathBuf, relaunch: bool) -> Plan {
    Plan {
        setup: downloaded.path.clone(),
        install_dir,
        version: downloaded.version.clone(),
        sha256: downloaded.sha256.clone(),
        relaunch,
    }
}

/// The directory the running app was installed into, if it is an NSIS install: the portable
/// zip has no `Uninstall.exe`, so it only reports updates.
fn install_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    wraex_platform::updater::installed_dir(&exe)
}

/// Opens `target` with the OS: Electron's `shell.openExternal`/`openPath`.
pub fn open_external(target: &str) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        command.arg(target);
        command
    };
    // `rundll32` rather than `cmd /C start`: no `cmd.exe` parsing, so a URL's `&` stays in
    // the URL.
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = std::process::Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler").arg(target);
        command
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(target);
        command
    };
    command.spawn().map(|_| ())
}

/// The user folders the game's files live under, from the environment.
pub fn user_dirs() -> Option<UserDirs> {
    let home = std::env::home_dir()?;
    #[cfg(windows)]
    let documents = dirs::document_dir()?;
    #[cfg(not(windows))]
    let documents = home.join("Documents");
    Some(UserDirs { home, documents, app_data: settings::app_data_dir()? })
}

/// The app's OS: the platform modules' selector.
pub fn current_os() -> Os {
    Os::current().unwrap_or(Os::Linux)
}

/// The cursor's position in physical desktop pixels, or upstream's `(0, 0)` when the platform
/// cannot say.
fn cursor_point() -> Point {
    keys::cursor_position().map_or(Point { x: 0.0, y: 0.0 }, |(x, y)| Point { x, y })
}

/// The overlay's own native window and the game window it sits over.
///
/// It is created in [`run`] before the app, because Rune hands the window over when it creates
/// it (`on_window`), and shared with every [`OverlayPanel`], which lives as long as one press.
#[derive(Default)]
pub struct Panel {
    /// The Rune window, once it exists.
    window: Mutex<Option<rune::WindowHandle>>,
    /// Its native handle (unused off Windows).
    overlay: Arc<Mutex<Option<isize>>>,
    /// The tracked game window's handle, for [`OverlayHandle::focus_game`].
    game: Mutex<Option<isize>>,
    /// What [`OverlayHandle::is_visible`] answers: the shell's own bookkeeping, since Rune
    /// has no query for it.
    visible: AtomicBool,
    /// The click-through the overlay last asked for, `None` until it asks once. Kept because
    /// the request can arrive before Rune has created the window (`Live::press` activates it
    /// straight away), and re-applied if the window is re-created.
    click_through: Mutex<Option<bool>>,
    /// The overlay is the one taking the keys, so a window created now takes the focus
    /// (`activateOverlay`'s `electronWindow.focus()`).
    take_focus: AtomicBool,
    /// Frames left in which a focus the overlay asked for counts as "in front": the window is
    /// not hidden in between (`electron-overlay-window`'s `focusNext`). A countdown, because a
    /// focus Windows refuses is never answered, and the window must not stay in front forever.
    expect_focus: AtomicU8,
}

impl std::fmt::Debug for Panel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Panel")
            .field("overlay", &self.overlay_hwnd())
            .field("game", &self.game.lock().ok().and_then(|game| *game))
            .field("visible", &self.visible.load(Ordering::Relaxed))
            .field("click_through", &self.click_through.lock().ok().and_then(|click_through| *click_through))
            .finish_non_exhaustive()
    }
}

impl Panel {
    /// Rune created (or re-created) the window: keep it, and on Windows make it the tool
    /// window an overlay should be (no taskbar button, no Alt+Tab entry).
    pub fn attach(&self, window: &rune::WindowHandle) {
        let hwnd = window
            .with_raw_handle(|handle| match handle.as_raw() {
                rune::raw_window_handle::RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
                _ => None,
            })
            .ok()
            .flatten();
        if let Some(hwnd) = hwnd {
            window::configure_overlay(hwnd);
        }
        if let Ok(mut current) = self.window.lock() {
            *current = Some(window.clone());
        }
        if let Ok(mut current) = self.overlay.lock() {
            *current = hwnd;
        }
        // A click-through request may have arrived before the window existed.
        if let Some(click_through) = self.click_through.lock().ok().and_then(|click_through| *click_through)
            && let Err(error) = window.set_click_through(click_through)
        {
            wraex_platform::log!("wraex: the overlay's click-through could not be set: {error}");
        }
        if self.take_focus.load(Ordering::Relaxed) {
            window.focus();
        }
    }

    /// Whether the window was last shown (the shell's own bookkeeping, since Rune has no query
    /// for it).
    fn visible(&self) -> bool {
        self.visible.load(Ordering::Relaxed)
    }

    fn window(&self) -> Option<rune::WindowHandle> {
        self.window.lock().ok().and_then(|window| window.clone())
    }

    fn overlay_hwnd(&self) -> Option<isize> {
        self.overlay.lock().ok().and_then(|hwnd| *hwnd)
    }

    fn click_through(&self) -> Option<bool> {
        self.click_through.lock().ok().and_then(|click_through| *click_through)
    }

    /// Whether the focus was asked for and has not arrived (yet): `focusNext`. Counted down,
    /// so a focus Windows refuses cannot hold the overlay in front.
    fn expects_focus(&self) -> bool {
        let left = self.expect_focus.try_update(Ordering::Relaxed, Ordering::Relaxed, |left| left.checked_sub(1));
        left.unwrap_or(0) > 0
    }

    /// The focus question was answered — the window or the game took it — so `focusNext` no
    /// longer holds the overlay on screen.
    fn focus_settled(&self) {
        self.expect_focus.store(0, Ordering::Relaxed);
    }

    /// The window's DPI scale, for turning the hook's physical pixels into points.
    fn scale(&self) -> f64 {
        self.overlay_hwnd().map_or(1.0, window::dpi_scale)
    }
}

/// [`OverlayHandle`] over the live window: what [`OverlayController`] asks the OS for — show,
/// hide, click-through, the game's focus back.
#[derive(Debug)]
struct OverlayPanel {
    panel: Arc<Panel>,
}

impl OverlayPanel {
    const fn new(panel: Arc<Panel>) -> Self {
        Self { panel }
    }
}

impl OverlayHandle for OverlayPanel {
    fn show(&mut self) {
        if let Some(window) = self.panel.window() {
            window.show();
        }
        self.panel.visible.store(true, Ordering::Relaxed);
    }

    fn hide(&mut self) {
        if let Some(window) = self.panel.window() {
            window.hide();
        }
        self.panel.visible.store(false, Ordering::Relaxed);
    }

    /// `activateOverlay`/`focusTarget`: taking the mouse also takes the keyboard, and giving
    /// the mouse back gives the game the focus.
    fn set_click_through(&mut self, click_through: bool) {
        if let Ok(mut current) = self.panel.click_through.lock() {
            *current = Some(click_through);
        }
        // The overlay takes the keyboard while it takes the mouse.
        self.panel.take_focus.store(!click_through, Ordering::Relaxed);
        self.panel.expect_focus.store(if click_through { 0 } else { FOCUS_PATIENCE }, Ordering::Relaxed);
        // No window yet: `Panel::attach` applies both when Rune creates one.
        let Some(window) = self.panel.window() else { return };
        if let Err(error) = window.set_click_through(click_through) {
            wraex_platform::log!("wraex: the overlay's click-through could not be changed: {error}");
            return;
        }
        if !click_through {
            window.focus();
        }
    }

    fn focus_game(&mut self) -> bool {
        let Some(game) = self.panel.game.lock().ok().and_then(|game| *game) else { return false };
        let focused = window::focus_window(game);
        if !focused && cfg!(target_os = "windows") {
            wraex_platform::log!("wraex: could not give the game's window its focus back");
        }
        focused
    }

    fn is_visible(&self) -> bool {
        self.panel.visible.load(Ordering::Relaxed)
    }
}

/// `--game poe1|poe2`, from the process's arguments. Anything else (or no flag) is PoE1,
/// the app upstream ships first.
pub fn game_from_args(args: &[String]) -> GameId {
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let value = match arg.strip_prefix("--game=") {
            Some(value) => Some(value),
            None if arg == "--game" => args.next().map(String::as_str),
            None => None,
        };
        if let Some(value) = value {
            return match value {
                "poe2" => GameId::Poe2,
                _ => GameId::Poe1,
            };
        }
    }
    GameId::Poe1
}

/// Run the app for real: a tray, global hotkeys, and windows opened on demand. Upstream ships
/// one app per game; this binary picks with `--game`.
pub fn run(game: GameId) {
    let startup = config::startup(game);
    wraex_platform::log!("wraex: {:?}, config {} ({:?})", game, startup.store.path().display(), startup.source);
    let shell_config = ShellConfig::read(&startup.config);
    let realm = shell_config.realm().to_owned();
    let configured_league = shell_config.league().map(str::to_owned);

    let size = (crate::poe1::price_check::WIDTH, HEIGHT);
    let spec = AppSpec::<App> {
        title: "Wraex",
        size,
        // Over the game the window is the overlay and draws every visible widget; without one it
        // is the widget itself and is resized when another one opens.
        min_size: Some((crate::poe1::price_check::WIDTH, 200.0)),
        init: App::default,
        view,
        scenes: &[],
        fonts: crate::theme::FONTS,
        families: crate::theme::FAMILIES,
        setup: Some(App::set_waker),
        poll: Some(App::poll_with),
        on_key: Some(App::on_key),
    };
    // The overlay's window, and the game's, are handed to `Live` as one shared value: Rune
    // passes the window over when it creates it, before `Live` exists.
    let panel = Arc::new(Panel::default());
    let window_panel = Arc::clone(&panel);
    let mut app = rune::App::new(spec)
        // Nothing shows until a hotkey or the tray opens a widget; the app lives in the tray.
        .windowless()
        .keep_running()
        // Transparent, borderless, on top and click-through: the widget window is the
        // overlay's (`electron-overlay-window`'s `OVERLAY_WINDOW_OPTS`).
        .window_options(window_options())
        .on_window(move |window| window_panel.attach(window))
        // The overlay's own focus, for the library's hide-on-blur rule (`App::on_focus`).
        .on_focus(App::on_focus)
        // Upstream binds `Shift + Space` by default, which Rune's parser refuses without ⌘/⌃/⌥.
        .allow_unmodified_shortcuts()
        .standard_menus()
        .on_close(|app, _tx| app.close_windows());
    let handle = app.handle();

    let live = Live::new(handle.clone(), startup, panel);
    for warning in &live.warnings {
        wraex_platform::log!("wraex: {warning}");
    }
    app = app.init(move || App::live(live));

    // The tray and the hotkeys need the running host: this update runs on the UI thread as
    // soon as the loop starts.
    handle.update(|app, _tx| {
        if let Some(live) = app.shell_mut() {
            live.boot();
        }
    });

    spawn_startup_work(handle.clone(), game, configured_league, realm);
    spawn_update_check(&handle);
    app.run();
}

/// The app window's native options. On Windows the window is the overlay over the game:
/// transparent, borderless, always on top, click-through, never focused on open and with no
/// minimum size (the widget inside it is placed by the shell). Off Windows it is the ordinary
/// window the port has always had.
fn window_options() -> rune::WindowOptions {
    let mut options = rune::WindowOptions::default();
    if cfg!(target_os = "windows") {
        options.transparent = true;
        options.borderless = true;
        options.click_through = true;
        options.always_on_top = true;
        options.resizable = false;
        options.min_size = Some((0.0, 0.0));
    }
    options
}

/// The startup worker's answer: the trade site's leagues, the selected league and EE2's poe.ninja
/// overviews. [`App::apply_startup`] takes them together, as one landing.
#[derive(Debug)]
struct StartupAnswer {
    leagues: Leagues,
    league: Option<String>,
    overviews: Option<Vec<(&'static str, String)>>,
}

/// [`Live::poll`]'s startup work on a worker: the trade site's leagues, the game data EE2's
/// parser needs, and poe.ninja's prices.
fn spawn_startup_work(handle: AppHandle<App>, game: GameId, configured: Option<String>, realm: String) {
    let started = std::thread::Builder::new().name("wraex-startup".to_owned()).spawn(move || {
        let transport = crate::trade::live_transport();
        let source = match game {
            GameId::Poe2 => LeagueSource::Poe2,
            GameId::Poe1 => LeagueSource::Poe1,
        };
        let mut leagues = Leagues::default();
        let initial = configured.clone().unwrap_or_else(|| default_league(game).to_owned());
        let fallback = leagues.load(&transport, source, TRADE_HOST, configured.as_deref());
        let league = fallback.or(configured).or_else(|| leagues.list.first().map(|league| league.id.clone()));

        let mut overviews: Option<Vec<(&'static str, String)>> = None;
        if game == GameId::Poe2 {
            // `TradeData.ts`: the trade site's items and stats, which the parser and
            // `createPresets` read. A failure leaves the empty sets, as upstream's does.
            let _ = crate::poe2::price_check::data(Mode::Live);
            if let Some(selected) = leagues.selected(league.as_deref(), &realm) {
                overviews = crate::poe2::price_check::prices::fetch(&selected).ok();
            }
        }

        handle.update(move |app, _tx| {
            app.apply_startup(&initial, &realm, StartupAnswer { leagues, league, overviews });
        });
    });
    if let Err(error) = started {
        // No leagues or prices until the next start: a failed thread is not worth failing over.
        wraex_platform::log!("wraex: the startup worker could not start: {error}");
    }
}

/// The update worker: one check at launch, then one per [`updates::CHECK_INTERVAL_MS`] or when
/// the About page asks. An installed Windows build downloads the setup as it checks; a
/// portable copy (or a macOS one) only reports it.
fn spawn_update_check(handle: &AppHandle<App>) {
    let installed = cfg!(windows)
        && std::env::current_exe().ok().and_then(|exe| wraex_platform::updater::installed_dir(&exe)).is_some();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let no_download = wraex_core::updates::no_download_reason(&arguments, installed);
    let notify = handle.clone();
    let worker = updates::Updates::spawn(
        move |info| {
            let notify = notify.clone();
            notify.update(move |app, _tx| app.apply_update(info));
        },
        no_download,
        wraex_platform::updater::updates_dir(),
    );
    handle.update(move |app, _tx| {
        if let Some(live) = app.shell_mut() {
            live.updates = worker;
        }
    });
}

/// An open item check on an Inscribed Ultimatum, whose card reads poe.ninja's prices.
fn is_open_ultimatum(check: &crate::poe1::item_check::ItemCheck) -> bool {
    check.open && check.item().is_some_and(wraex_poe1::ultimatum::is_ultimatum)
}

#[cfg(test)]
mod tests;
