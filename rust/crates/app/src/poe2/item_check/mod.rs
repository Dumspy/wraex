//! `ref/ee2/renderer/src/web/item-check/WidgetItemCheck.vue` and `ItemInfo.vue` in Rune.
//!
//! EE2's item check differs from APT's in what it can act on: "find same price" (a `$` row
//! beside the stash search, which searches the price note, optionally with the item's name),
//! and in what makes an item craftable (`itemIsModifiable`, not just `!corrupted && !mirrored`).
//! The map check half is [`crate::poe2::map_check`]. The redesign is the same action list as
//! APT's (`docs/design/screens/02-item-check.html`).
//!
//! Its buttons do not act here: each press appends the [`Action`] the app shell would run, so a
//! scene or a test can check it without opening a browser or typing into the game.

use rune::{Cx, El, col, el, row, spacer, text};
use serde::Deserialize;
use wraex_core::js::number_to_string;
use wraex_core::{GameId, Rarity};
use wraex_game::ParseError;
use wraex_poe2::item_check::{self, SamePricedType, UserAction};
use wraex_poe2::map_check::MapCheckConfig;
use wraex_poe2::parser::item::Item;
use wraex_poe2::parser::parse_clipboard;

use crate::poe1::item_check::ActionKind;
use crate::poe2::i18n;
use crate::poe2::map_check;
use crate::theme::ds as tokens;
use crate::trade::Mode;
use crate::ui::art;
use crate::ui::ds::{Hint, card, card_header, footer, icon_tile, keycap, list_row, section_label};

/// How a view reaches this widget.
pub type Project<S> = fn(&mut S) -> &mut ItemCheck;

/// What a button asks the app to do, instead of doing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// `window.open(url)`: the item's wiki, poe2db or Craft of Exile page.
    Open(String),
    /// `Host.sendEvent(…)`: a stash search.
    Send(UserAction),
    /// `MAIN->CLIENT::item-text` for `price-check`: the shell opens the price check on the
    /// same item text.
    PriceCheck(String),
}

/// `WidgetItemCheck.vue`'s state.
#[derive(Debug)]
pub struct ItemCheck {
    /// The clipboard text the widget was opened with.
    pub text: String,
    /// `parseClipboard(text)`.
    pub item: Result<Item, ParseError>,
    /// The widget is shown.
    pub open: bool,
    /// `config.maps`: the map-check decisions (`defaultConfig()`).
    pub maps: MapCheckConfig,
    /// `AppConfig().language`: poe2db's path segment.
    pub language: String,
    /// `config.samePricedType`: whether the `$` search adds the item's name to the note.
    pub same_priced_type: SamePricedType,
    /// Where the game data comes from (the trade site in a window, the recording headless).
    pub mode: Mode,
    /// The selected row of the action list: Up/Down move it and Enter runs it.
    pub selected: usize,
    /// Whether the widget is a scene: it draws the design's backdrop around its card.
    pub scene: bool,
    /// The actions the buttons asked for, oldest first.
    pub actions: Vec<Action>,
}

/// `AppConfig()`'s fields the item check reads (`WidgetItemCheck.vue`'s `AppConfig().language`).
#[derive(Debug, Deserialize)]
struct AppConfigView {
    #[serde(default = "default_language")]
    language: String,
}

/// `ItemCheckWidget`'s fields the item check reads.
///
/// Each is kept as a [`serde_json::Value`] so a malformed one falls back on its own, as the
/// reference's optional chains did.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemCheckWidgetView {
    #[serde(default)]
    maps: serde_json::Value,
    #[serde(default)]
    same_priced_type: serde_json::Value,
}

/// `'en'` when the config has no language.
fn default_language() -> String {
    "en".to_owned()
}

/// `defaultConfig()`'s `item-check` maps, when the config has none.
const fn empty_maps() -> MapCheckConfig {
    MapCheckConfig { profile: 1, show_new_stats: false, selected_stats: Vec::new() }
}

/// The item-check widget's `maps`, the app's language and `samePricedType`, from a config: a
/// scene reads `defaultConfig()`, a live window the config the shell loaded.
fn widget_config_from(config: &serde_json::Value) -> (MapCheckConfig, String, SamePricedType) {
    let language = AppConfigView::deserialize(config).map_or_else(|_| default_language(), |view| view.language);
    let (maps, same_priced_type) = crate::settings::widget(config, "item-check")
        .and_then(|widget| ItemCheckWidgetView::deserialize(widget).ok())
        .map_or((empty_maps(), SamePricedType::Both), |view| {
            (
                MapCheckConfig::deserialize(&view.maps).unwrap_or_else(|_| empty_maps()),
                SamePricedType::deserialize(&view.same_priced_type).unwrap_or(SamePricedType::Both),
            )
        });
    (maps, language, same_priced_type)
}

impl ItemCheck {
    /// The widget on `text`, with the default config and the game data from `mode`.
    pub fn from_text(text: &str, mode: Mode) -> Self {
        Self::from_config(text, &wraex_poe2::config::default_config(), mode)
    }

    /// The widget on `text` over the config the app loaded (`WidgetItemCheck.vue`'s
    /// `props.config` and `AppConfig().language`).
    pub fn from_config(text: &str, config: &serde_json::Value, mode: Mode) -> Self {
        let data = crate::poe2::price_check::data(mode);
        let item = parse_clipboard(data, text).map_err(|fail| ParseError::Rejected { key: fail.0 });
        let (maps, language, same_priced_type) = widget_config_from(config);
        Self {
            text: text.to_owned(),
            open: item.is_ok(),
            item,
            maps,
            language,
            same_priced_type,
            mode,
            selected: 0,
            scene: false,
            actions: Vec::new(),
        }
    }

    /// The parsed item, when the text was one.
    pub fn item(&self) -> Option<&Item> {
        self.item.as_ref().ok()
    }

    /// The actions the buttons asked for, emptied.
    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    /// `openWiki`
    pub fn open_wiki(&mut self) {
        if let Some(url) = self.item().map(item_check::open_wiki) {
            self.actions.push(Action::Open(url));
        }
    }

    /// `openPoedb`
    pub fn open_poedb(&mut self) {
        let language = self.language.clone();
        if let Some(url) = self.item().map(|item| item_check::open_poedb(item, &language)) {
            self.actions.push(Action::Open(url));
        }
    }

    /// `openCoE`
    pub fn open_coe(&mut self) {
        if let Some(url) = self.item().map(item_check::open_coe) {
            self.actions.push(Action::Open(url));
        }
    }

    /// `findSimilarItems`
    pub fn find_similar_items(&mut self) {
        if let Some(action) = self.item().map(item_check::find_similar_items) {
            self.actions.push(Action::Send(action));
        }
    }

    /// `findSamePricedItems`: nothing without a price note.
    pub fn find_same_priced_items(&mut self) {
        let kind = self.same_priced_type;
        if let Some(action) = self.item().and_then(|item| item_check::find_same_priced_items(item, kind)) {
            self.actions.push(Action::Send(action));
        }
    }

    /// `MAIN->CLIENT::item-text` for `price-check` on the same text.
    pub fn open_price_check(&mut self) {
        self.actions.push(Action::PriceCheck(self.text.clone()));
    }

    /// The action list's rows, in order.
    pub const fn action_kinds() -> [ActionKind; 6] {
        [
            ActionKind::Wiki,
            ActionKind::Poedb,
            ActionKind::CraftOfExile,
            ActionKind::PriceCheck,
            ActionKind::FindInStash,
            ActionKind::SamePriced,
        ]
    }

    /// Whether `kind` does anything for this item.
    pub fn enabled(&self, kind: ActionKind) -> bool {
        match kind {
            ActionKind::CraftOfExile => self.item().is_some_and(show_coe),
            ActionKind::SamePriced => {
                self.item().is_some_and(|item| item.note.as_deref().is_some_and(|n| !n.is_empty()))
            }
            _ => true,
        }
    }

    /// The selected row, clamped when the list changed under it.
    pub fn selected_action(&self) -> ActionKind {
        let count = Self::action_kinds().len().max(1);
        Self::action_kinds().get(self.selected.min(count.saturating_sub(1))).copied().unwrap_or(ActionKind::Wiki)
    }

    /// Down: the next row, wrapping.
    pub const fn select_next(&mut self) {
        let count = Self::action_kinds().len();
        if count > 0 {
            let next = self.selected.saturating_add(1);
            self.selected = if next >= count { 0 } else { next };
        }
    }

    /// Up: the previous row, wrapping.
    pub const fn select_prev(&mut self) {
        let count = Self::action_kinds().len();
        if count > 0 {
            self.selected = if self.selected == 0 { count.saturating_sub(1) } else { self.selected.saturating_sub(1) };
        }
    }

    /// Enter: run the selected row, if this item has it.
    pub fn activate_selected(&mut self) {
        let kind = self.selected_action();
        self.run(kind);
    }

    /// A Ctrl/Cmd shortcut (`d`, `e`, `p`, `f`, `s`). Answers whether it was one.
    pub fn press_shortcut(&mut self, key: char) -> bool {
        let kind = match key.to_ascii_lowercase() {
            'd' => ActionKind::Poedb,
            'e' => ActionKind::CraftOfExile,
            'p' => ActionKind::PriceCheck,
            'f' => ActionKind::FindInStash,
            's' => ActionKind::SamePriced,
            _ => return false,
        };
        self.run(kind);
        true
    }

    /// A key while this widget is the window's widget (`App::on_key`). Up/Down move the
    /// action list's selection and Enter runs it only for the item-info card; the Ctrl
    /// shortcuts are the action rows' own keys on every card.
    pub fn key(&mut self, event: &rune::KeyEvent) -> bool {
        let plain = self.item().is_some_and(|item| !wraex_poe2::map_check::is_map_like(item));
        match &event.key {
            rune::Key::Up if plain => {
                self.select_prev();
                true
            }
            rune::Key::Down if plain => {
                self.select_next();
                true
            }
            rune::Key::Enter if plain => {
                self.activate_selected();
                true
            }
            rune::Key::Command(key) => self.press_shortcut(*key),
            _ => false,
        }
    }

    /// Run one row, if it is enabled for this item.
    fn run(&mut self, kind: ActionKind) {
        if !self.enabled(kind) {
            return;
        }
        match kind {
            ActionKind::Wiki => self.open_wiki(),
            ActionKind::Poedb => self.open_poedb(),
            ActionKind::CraftOfExile => self.open_coe(),
            ActionKind::PriceCheck => self.open_price_check(),
            ActionKind::FindInStash => self.find_similar_items(),
            ActionKind::SamePriced => self.find_same_priced_items(),
        }
    }
}

/// `showCoE`: `item.info.craftable && itemIsModifiable(item)`
fn show_coe(item: &Item) -> bool {
    item.info().craftable.is_some() && item.is_modifiable()
}

/// `WidgetItemCheck.vue`: the map check for a map-like item, otherwise the item's info.
pub fn view<S: 'static>(check: &ItemCheck, cx: &mut Cx<S>, project: Project<S>) -> El {
    let Some(item) = check.item() else { return el().key("item-check") };
    if !check.open {
        return el().key("item-check");
    }
    cx.foreground(tokens::fg());
    if wraex_poe2::map_check::is_map_like(item) {
        return map_check::view(item, &check.maps, check.mode, check.scene, project);
    }
    item_info(check, item, project)
}

/// The redesigned item info: a card whose header names the item and whose body is the action
/// list (`docs/design/screens/02-item-check.html`).
fn item_info<S: 'static>(check: &ItemCheck, item: &Item, project: Project<S>) -> El {
    let name = item_name(item);
    let subtitle = item_subtitle(item);
    let subtitle = (!subtitle.is_empty()).then_some(subtitle.as_str());
    let card = card("item-check")
        .w_full()
        .max_w(480.0)
        .focusable(true)
        .autofocus()
        .no_focus_ring()
        .on_key(move |s: &mut S, event: &rune::KeyEvent, _tx: &mut rune::Tx| {
            let check = project(s);
            match &event.key {
                rune::Key::Up => {
                    check.select_prev();
                    true
                }
                rune::Key::Down => {
                    check.select_next();
                    true
                }
                rune::Key::Enter => {
                    check.activate_selected();
                    true
                }
                rune::Key::Command(key) => check.press_shortcut(*key),
                _ => false,
            }
        })
        .child(card_header("item-check-header", Some(item_art(item)), &name, rarity_color(item), subtitle, None))
        .child(action_list(check, item, project))
        .child(footer(
            "item-check-footer",
            Some(text("Item info").font(tokens::type_::BODY).color(tokens::fg_secondary())),
            vec![Hint::new("item-check-hint", check.selected_action().label(), "\u{21b5}", true, move |s: &mut S| {
                project(s).activate_selected();
            })],
        ));
    let window = col().key("item-check-window").w_full();
    if check.scene {
        window.h_full().center().fill(tokens::backdrop()).child(card)
    } else {
        window.items_start().child(card)
    }
}

/// The card's body: "Look up" and "Act" rows, then the weapon DPS figures.
fn action_list<S: 'static>(check: &ItemCheck, item: &Item, project: Project<S>) -> El {
    let mut body = col().key("item-check-actions").pt(6.0).px(8.0).pb(8.0).child(section_label("Look up"));
    for (index, kind) in ItemCheck::action_kinds().into_iter().enumerate() {
        if kind.is_lookup() {
            body = body.child(action_row(index, kind, check, item, project));
        }
    }
    body = body.child(section_label("Act"));
    for (index, kind) in ItemCheck::action_kinds().into_iter().enumerate() {
        if !kind.is_lookup() {
            body = body.child(action_row(index, kind, check, item, project));
        }
    }
    match info_panel(item) {
        Some(panel) => body.child(panel),
        None => body,
    }
}

/// One row of the action list: tile, label, muted detail and keycap.
fn action_row<S: 'static>(index: usize, kind: ActionKind, check: &ItemCheck, item: &Item, project: Project<S>) -> El {
    let key = action_key(kind);
    let enabled = check.enabled(kind);
    let selected = check.selected_action() == kind;
    let mut row = list_row(key, selected)
        .h(36.0)
        .on_hover(move |s: &mut S| project(s).selected = index)
        .child(icon_tile(action_tile(kind)))
        .child(text(kind.label()).key(format!("{key}-label")).font(tokens::type_::BODY))
        .child(spacer())
        .child(text(action_meta(kind, check, item)).font(tokens::type_::BODY).color(tokens::fg_muted()))
        .child(keycap(action_keys(kind, enabled)));
    if enabled {
        row = row.on_press(move |s: &mut S| {
            let check = project(s);
            check.selected = index;
            check.activate_selected();
        });
    }
    row
}

/// A row's stable key, kept from the port's first item check.
const fn action_key(kind: ActionKind) -> &'static str {
    match kind {
        ActionKind::Wiki => "item-check-wiki",
        ActionKind::Poedb => "item-check-poedb",
        ActionKind::CraftOfExile => "item-check-coe",
        ActionKind::PriceCheck => "item-check-price-check",
        ActionKind::FindInStash => "item-check-stash",
        ActionKind::SamePriced => "item-check-price",
    }
}

/// The letter in the row's icon tile.
const fn action_tile(kind: ActionKind) -> &'static str {
    match kind {
        ActionKind::Wiki => "W",
        ActionKind::Poedb => "DB",
        ActionKind::CraftOfExile => "CE",
        ActionKind::PriceCheck => "$",
        ActionKind::FindInStash => "S",
        ActionKind::SamePriced => "\u{2248}",
    }
}

/// The muted detail at the row's right: where it goes, or why it is disabled.
fn action_meta(kind: ActionKind, check: &ItemCheck, item: &Item) -> String {
    match kind {
        ActionKind::Wiki => "poe2wiki.net".to_owned(),
        ActionKind::Poedb => "poe2db.tw".to_owned(),
        ActionKind::CraftOfExile => {
            if check.enabled(kind) {
                "craftofexile.com".to_owned()
            } else if item.rarity == Some(Rarity::Unique) {
                "not for uniques".to_owned()
            } else {
                "not craftable".to_owned()
            }
        }
        ActionKind::PriceCheck => String::new(),
        ActionKind::FindInStash => format!("highlights \"{}\"", item_name(item)),
        ActionKind::SamePriced => match item.note.as_deref() {
            Some(note) if !note.is_empty() => note.to_owned(),
            _ => String::new(),
        },
    }
}

/// The keycap the row shows; a disabled row shows an em dash.
const fn action_keys(kind: ActionKind, enabled: bool) -> &'static str {
    match kind {
        ActionKind::Wiki => "\u{21b5}",
        ActionKind::Poedb => "Ctrl D",
        ActionKind::CraftOfExile if enabled => "Ctrl E",
        ActionKind::CraftOfExile => "\u{2014}",
        ActionKind::PriceCheck => "Ctrl P",
        ActionKind::FindInStash => "Ctrl F",
        ActionKind::SamePriced => "Ctrl S",
    }
}

/// The item's own name, else its base's.
fn item_name(item: &Item) -> String {
    if item.name.is_empty() {
        item.info().name.clone().unwrap_or_else(|| "undefined".to_owned())
    } else {
        item.name.clone()
    }
}

/// The item's own art, or a lettered tile when the data has none.
fn item_art(item: &Item) -> El {
    let icon = item.info().icon.as_str();
    if icon.is_empty() {
        return header_tile(&item_name(item).chars().next().unwrap_or('?').to_string());
    }
    art::cdn(GameId::Poe2, icon, (30.0, 30.0)).key("item-check-icon")
}

/// A 30 pt header badge with a short label.
fn header_tile(label: &str) -> El {
    row()
        .key("item-check-icon")
        .size(30.0, 30.0)
        .radius(7.0)
        .fill(tokens::control_fill())
        .center()
        .child(text(label.to_owned()).font(tokens::type_::TILE).color(tokens::fg_secondary()))
}

/// The item's name colour: a unique's orange, a rare's yellow, else the card's text colour.
fn rarity_color(item: &Item) -> rune::Color {
    match item.rarity {
        Some(Rarity::Unique) => tokens::unique(),
        Some(Rarity::Rare) => tokens::rare(),
        _ => tokens::fg(),
    }
}

/// `Base · iLvl 66 · Corrupted`.
fn item_subtitle(item: &Item) -> String {
    let base = item.info().name.clone().unwrap_or_else(|| item.name.clone());
    let mut parts = Vec::new();
    if base != item.name {
        parts.push(base);
    }
    if let Some(level) = item.item_level {
        parts.push(format!("iLvl {}", number_to_string(level)));
    }
    if item.is_corrupted {
        parts.push("Corrupted".to_owned());
    }
    parts.join(" \u{b7} ")
}

/// The weapon's physical and elemental DPS (`Math.round(as * damage)`).
struct WeaponDps {
    physical: f64,
    elemental: f64,
    total: f64,
}

fn weapon_dps(item: &Item) -> Option<WeaponDps> {
    let as_ = item.weapon_as?;
    let physical = (as_ * item.weapon_physical.unwrap_or(0.0)).round();
    let elemental = (as_ * item.weapon_elemental.unwrap_or(0.0)).round();
    Some(WeaponDps { physical, elemental, total: physical + elemental })
}

/// The weapon DPS figures under the action list, in the design's muted rows.
fn info_panel(item: &Item) -> Option<El> {
    let dps = weapon_dps(item)?;
    let mut rows = col().key("item-check-dps").gap(2.0).pt(8.0).px(8.0);
    for (index, (label, value)) in [
        (i18n::fmt("item.physical_dps", &[""]), dps.physical),
        (i18n::fmt("item.elemental_dps", &[""]), dps.elemental),
        (i18n::fmt("item.total_dps", &[""]), dps.total),
    ]
    .into_iter()
    .enumerate()
    {
        rows = rows.child(
            row()
                .key(format!("item-check-dps-{index}"))
                .gap(8.0)
                .items_center()
                .child(
                    text(label)
                        .key(format!("item-check-dps-{index}-label"))
                        .font(tokens::type_::BODY)
                        .color(tokens::fg_muted()),
                )
                .child(spacer())
                .child(
                    text(number_to_string(value))
                        .key(format!("item-check-dps-{index}-value"))
                        .font(tokens::type_::BODY),
                ),
        );
    }
    Some(rows)
}
