//! `ref/apt/renderer/src/web/item-check/WidgetItemCheck.vue` and `ItemInfo.vue` in Rune.
//!
//! The item check is the widget a hotkey opens on the item under the cursor: the map check
//! ([`crate::poe1::map_check`]) for a map-like item, and the item info's name, wiki / poedb /
//! Craft of Exile buttons, stash search and the weapon DPS or dust figures otherwise.
//!
//! Its buttons do not act here: `window.open` and `Host.sendEvent` belong to the app shell, as
//! upstream's `hotkeyable-actions.ts` hands them to the main process. Each press appends the
//! [`Action`] the shell would run, so a scene or a test can check it without opening a browser
//! or typing into the game. The URLs are [`wraex_poe1::item_check`]'s, the fixture-checked port
//! of that file.

use rune::{Cx, El, col, el, row, spacer, text};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use wraex_core::GameId;
use wraex_core::Rarity;
use wraex_core::js::number_to_string;
use wraex_game::ParseError;
use wraex_poe1::item_check::{self, UserAction};
use wraex_poe1::map_check::MapCheckConfig;
use wraex_poe1::parser::item::Item;
use wraex_poe1::parser::parse_clipboard;
use wraex_poe1::prices::Prices;
use wraex_poe1::ultimatum_check::UltimatumCheckConfig;

use crate::poe1::i18n;
use crate::poe1::map_check;
use crate::poe1::ultimatum_check;
use crate::theme::ds as tokens;
use crate::ui::art;
use crate::ui::ds::{Hint, card, card_header, footer, icon_tile, keycap, list_row, section_label};

/// How a view reaches this widget. Rune runs a handler with the app's state (`&mut S`), so a
/// window that isn't the whole app is rendered with the projection that finds it.
pub type Project<S> = fn(&mut S) -> &mut ItemCheck;

/// What a button asks the app to do, instead of doing it: the port of `window.open(url)` and
/// `Host.sendEvent({ name: 'CLIENT->MAIN::user-action', … })`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// `window.open(url)`: the item's wiki, poedb or Craft of Exile page.
    Open(String),
    /// `Host.sendEvent(…)`: a stash search.
    Send(UserAction),
    /// `MAIN->CLIENT::item-text` for `price-check`: the shell opens the price check on the
    /// same item text.
    PriceCheck(String),
}

/// One row of the redesigned item check's action list (`docs/design/screens/02-item-check.html`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    /// Open the item's wiki page.
    Wiki,
    /// Open the item's poedb page.
    Poedb,
    /// Open the base item on Craft of Exile (not for every item).
    CraftOfExile,
    /// Open the price check on the same text.
    PriceCheck,
    /// Search the stash for the item.
    FindInStash,
    /// EE2's `$`: search the stash for the same price note.
    SamePriced,
}

impl ActionKind {
    /// The row's label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Wiki => "Open wiki",
            Self::Poedb => "Open poedb",
            Self::CraftOfExile => "Craft of Exile",
            Self::PriceCheck => "Price check",
            Self::FindInStash => "Find in stash",
            Self::SamePriced => "Search same-priced items",
        }
    }

    /// Whether the section is "Look up" (`true`) or "Act".
    pub const fn is_lookup(self) -> bool {
        matches!(self, Self::Wiki | Self::Poedb | Self::CraftOfExile)
    }
}

/// `WidgetItemCheck.vue`'s state: the item the game's copy key produced, the map decisions, and
/// the actions its buttons asked for.
///
/// Built from the item text (`MAIN->CLIENT::item-text` with `target: 'item-check'`), so a scene
/// or a test is just [`ItemCheck::from_text`].
#[derive(Debug)]
pub struct ItemCheck {
    /// The clipboard text the widget was opened with.
    pub text: String,
    /// `parseClipboard(text)`.
    pub item: Result<Item, ParseError>,
    /// The widget is shown. A failed parse hides it, as upstream never calls `wm.show`.
    pub open: bool,
    /// `config.maps`: the item check widget's map-check decisions (`defaultConfig()`).
    pub maps: MapCheckConfig,
    /// `config.ultimatum`: the Inscribed Ultimatum decisions, which share the map check's
    /// profile. Old configs have no such key, so it defaults.
    pub ultimatum: UltimatumCheckConfig,
    /// poe.ninja prices for the Ultimatum's value line, from the app's price list.
    pub prices: Prices,
    /// `AppConfig().language`: poedb's path segment.
    pub language: String,
    /// The selected row of the action list: Up/Down move it and Enter runs it.
    pub selected: usize,
    /// Whether the widget is a scene: it draws the design's backdrop around its card.
    pub scene: bool,
    /// The actions the buttons asked for, oldest first. The app shell drains them
    /// ([`ItemCheck::take_actions`]); a test reads them.
    pub actions: Vec<Action>,
}

/// The config fields the item check reads (`WidgetItemCheck.vue`'s `props.config.maps` and
/// `AppConfig().language`).
#[derive(Debug, Default, Deserialize)]
struct ConfigView {
    /// `AppConfig().language`: poedb's path segment.
    #[serde(default, deserialize_with = "lenient")]
    language: Option<String>,
    /// `config.widgets`: each entry is deserialised into a [`WidgetView`], so one malformed
    /// entry does not hide the `item-check` widget behind it.
    #[serde(default, deserialize_with = "lenient")]
    widgets: Vec<Value>,
}

/// The parts of a `config.widgets` entry the item check reads.
#[derive(Debug, Default, Deserialize)]
struct WidgetView {
    /// `widget.wmType`.
    #[serde(rename = "wmType", default, deserialize_with = "lenient")]
    wm_type: Option<String>,
    /// Left as a `Value`: a malformed `maps` only discards the map-check decisions, as the old
    /// `serde_json::from_value(..).ok()` did.
    #[serde(default)]
    maps: Option<Value>,
    /// Left as a `Value` for the same reason: a malformed `ultimatum` only discards the
    /// Ultimatum decisions.
    #[serde(default)]
    ultimatum: Option<Value>,
}

/// Reads one field leniently: a value of the wrong shape falls back to `T`'s default, as the
/// old `.and_then(Value::as_*)` chain did, instead of discarding the rest of the view.
fn lenient<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + DeserializeOwned,
{
    let value = Value::deserialize(deserializer)?;
    Ok(T::deserialize(&value).unwrap_or_default())
}

/// The item-check widget's `maps` and `ultimatum`, and the app's `language`, from a config: a
/// scene reads `defaultConfig()`, a live window the config the shell loaded.
fn widget_config_from(config: &Value) -> (MapCheckConfig, UltimatumCheckConfig, String) {
    let view = ConfigView::deserialize(config).unwrap_or_default();
    let language = view.language.unwrap_or_else(|| "en".to_owned());
    let window = view
        .widgets
        .iter()
        .filter_map(|widget| WidgetView::deserialize(widget).ok())
        .find(|widget| widget.wm_type.as_deref() == Some("item-check"));
    let maps = window
        .as_ref()
        .and_then(|widget| widget.maps.as_ref())
        .and_then(|maps| MapCheckConfig::deserialize(maps).ok())
        .unwrap_or(MapCheckConfig { profile: 1, show_new_stats: false, selected_stats: Vec::new() });
    let ultimatum = window
        .as_ref()
        .and_then(|widget| widget.ultimatum.as_ref())
        .and_then(|ultimatum| UltimatumCheckConfig::deserialize(ultimatum).ok())
        .unwrap_or_default();
    (maps, ultimatum, language)
}

impl ItemCheck {
    /// The widget on `text`, with the default map-check config.
    pub fn from_text(text: &str) -> Self {
        Self::from_config(text, &wraex_poe1::config::default_config())
    }

    /// The widget on `text` over the config the app loaded (`WidgetItemCheck.vue`'s
    /// `props.config.maps` and `AppConfig().language`).
    pub fn from_config(text: &str, config: &Value) -> Self {
        let data = crate::poe1::price_check::data();
        let item = parse_clipboard(data, text).map_err(|fail| ParseError::Rejected { key: fail.0.into() });
        let (maps, ultimatum, language) = widget_config_from(config);
        Self {
            text: text.to_owned(),
            open: item.is_ok(),
            item,
            maps,
            ultimatum,
            prices: Prices::default(),
            language,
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

    /// `MAIN->CLIENT::item-text` for `price-check` on the same text: the item check's own
    /// "Price check" action.
    pub fn open_price_check(&mut self) {
        self.actions.push(Action::PriceCheck(self.text.clone()));
    }

    /// The action list's rows, in order.
    pub const fn action_kinds() -> [ActionKind; 5] {
        [ActionKind::Wiki, ActionKind::Poedb, ActionKind::CraftOfExile, ActionKind::PriceCheck, ActionKind::FindInStash]
    }

    /// Whether `kind` does anything for this item: `showCoE` guards Craft of Exile.
    pub fn enabled(&self, kind: ActionKind) -> bool {
        kind != ActionKind::CraftOfExile || self.item().is_some_and(show_coe)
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

    /// A Ctrl/Cmd shortcut (`d`, `e`, `p`, `f`). Answers whether it was one, so the card can
    /// consume it.
    pub fn press_shortcut(&mut self, key: char) -> bool {
        let kind = match key.to_ascii_lowercase() {
            'd' => ActionKind::Poedb,
            'e' => ActionKind::CraftOfExile,
            'p' => ActionKind::PriceCheck,
            'f' => ActionKind::FindInStash,
            _ => return false,
        };
        self.run(kind);
        true
    }

    /// A key while this widget is the window's widget (`App::on_key`). Up/Down move the
    /// action list's selection and Enter runs it only for the item-info card; the Ctrl
    /// shortcuts are the action rows' own keys on every card.
    pub fn key(&mut self, event: &rune::KeyEvent) -> bool {
        let plain = self.item().is_some_and(|item| {
            !wraex_poe1::map_check::is_map_like(item)
                && wraex_poe1::ultimatum::parse(item, crate::poe1::price_check::data()).is_none()
        });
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
            ActionKind::SamePriced => {}
        }
    }
}

/// `showCoE`: `item.info.craftable && !item.isCorrupted && !item.isMirrored`
fn show_coe(item: &Item) -> bool {
    item.info().craftable.is_some() && item.is_corrupted.is_none() && item.is_mirrored != Some(true)
}

/// `WidgetItemCheck.vue`: the map check for a map-like item, otherwise the item's info.
pub fn view<S: 'static>(check: &ItemCheck, cx: &mut Cx<S>, project: Project<S>) -> El {
    let Some(item) = check.item() else { return el().key("item-check") };
    if !check.open {
        return el().key("item-check");
    }
    cx.foreground(tokens::fg());
    // The port's own Inscribed Ultimatum card, before the map check: `isMapLike` has no
    // Ultimatum, so upstream shows only the item info for one.
    if let Some(ultimatum) = wraex_poe1::ultimatum::parse(item, crate::poe1::price_check::data()) {
        return ultimatum_check::view(
            &ultimatum,
            &check.ultimatum,
            check.maps.profile,
            &check.prices,
            check.scene,
            project,
        );
    }
    if wraex_poe1::map_check::is_map_like(item) {
        return map_check::view(item, &check.maps, check.scene, project);
    }
    item_info(check, item, project)
}

/// The redesigned item info: a card whose header names the item and whose body is the action
/// list (`docs/design/screens/02-item-check.html`).
fn item_info<S: 'static>(check: &ItemCheck, item: &Item, project: Project<S>) -> El {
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
        .child(card_header("item-check-header", Some(item_art(item)), &item.name, rarity_color(item), subtitle, None))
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

/// The card's body: "Look up" and "Act" rows, then the weapon DPS or dust figures.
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
        ActionKind::Wiki => "poewiki.net".to_owned(),
        ActionKind::Poedb => "poedb.tw".to_owned(),
        ActionKind::CraftOfExile => {
            if check.enabled(kind) {
                "craftofexile.com".to_owned()
            } else if item.rarity == Some(Rarity::Unique) {
                "not for uniques".to_owned()
            } else {
                "not craftable".to_owned()
            }
        }
        ActionKind::PriceCheck | ActionKind::SamePriced => String::new(),
        ActionKind::FindInStash => format!("highlights \"{}\"", item.name),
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

/// The item's own art, or a lettered tile when the data has none.
fn item_art(item: &Item) -> El {
    let icon = item.info().icon.as_str();
    if icon.is_empty() {
        return header_tile(&item.name.chars().next().unwrap_or('?').to_string());
    }
    art::cdn(GameId::Poe1, icon, (30.0, 30.0)).key("item-check-icon")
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

/// The item's name colour: a unique's orange, a rare's yellow, a currency's cream, else the
/// card's text colour.
fn rarity_color(item: &Item) -> rune::Color {
    match item.rarity {
        Some(Rarity::Unique) => tokens::unique(),
        Some(Rarity::Rare) => tokens::rare(),
        _ => tokens::fg(),
    }
}

/// `Base · iLvl 84 · Corrupted`.
fn item_subtitle(item: &Item) -> String {
    let base = item.base_type.clone().unwrap_or_else(|| item.info().name.clone());
    let mut parts = Vec::new();
    if item.map_tier.is_some() || base != item.name {
        parts.push(match item.map_tier {
            Some(tier) => format!("{base} (Tier {})", number_to_string(tier)),
            None => base,
        });
    }
    if let Some(level) = item.item_level {
        parts.push(format!("iLvl {}", number_to_string(level)));
    }
    if item.is_corrupted.is_some() {
        parts.push("Corrupted".to_owned());
    }
    parts.join(" \u{b7} ")
}

/// The weapon DPS and dust figures under the action list, in the design's muted rows.
fn info_panel(item: &Item) -> Option<El> {
    let mut rows = col().key("item-check-info").gap(2.0).pt(8.0).px(8.0);
    let mut any = false;
    if let Some(as_) = item.weapon_as {
        let physical = (as_ * item.weapon_physical.unwrap_or(0.0)).round();
        let elemental = (as_ * item.weapon_elemental.unwrap_or(0.0)).round();
        for (index, (label, value)) in [
            (i18n::fmt("item.physical_dps", &[""]), physical),
            (i18n::fmt("item.elemental_dps", &[""]), elemental),
            (i18n::fmt("item.total_dps", &[""]), physical + elemental),
        ]
        .into_iter()
        .enumerate()
        {
            rows = rows.child(info_row(index, &label, &number_to_string(value)));
            any = true;
        }
    }
    if let Some(dust) = item.dust_equivalent {
        rows = rows.child(
            row()
                .key("item-check-dust")
                .gap(8.0)
                .items_center()
                .child(info_label("item-check-dust-label", &i18n::t("item.disenchanting")))
                .child(spacer())
                .child(text(grouped(dust)).key("item-check-dust-amount").font(tokens::type_::BODY))
                .child(art::local(GameId::Poe1, "dust.png", 20.0).key("item-check-dust-icon")),
        );
        any = true;
    }
    any.then_some(rows)
}

fn info_row(index: usize, label: &str, value: &str) -> El {
    row()
        .key(format!("item-check-dps-{index}"))
        .gap(8.0)
        .items_center()
        .child(info_label(&format!("item-check-dps-{index}-label"), label))
        .child(spacer())
        .child(text(value.to_owned()).key(format!("item-check-dps-{index}-value")).font(tokens::type_::BODY))
}

/// A muted label in the info rows.
fn info_label(key: &str, label: &str) -> El {
    text(label.to_owned()).key(key).font(tokens::type_::BODY).color(tokens::fg_muted())
}

/// `Number#toLocaleString()`'s grouping for a whole number ("36,225").
fn grouped(value: f64) -> String {
    let negative = value < 0.0;
    let text = number_to_string(value.abs().trunc());
    let (whole, fraction) = text.split_once('.').unwrap_or((text.as_str(), ""));
    let mut out = String::with_capacity(whole.len().saturating_add(whole.len() / 3));
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && whole.len().saturating_sub(index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    if negative {
        out.insert(0, '-');
    }
    if !fraction.is_empty() {
        out.push('.');
        out.push_str(fraction);
    }
    out
}

#[cfg(test)]
#[expect(clippy::disallowed_macros, reason = "expected JSON written as literals")]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_grouped_like_the_browser() {
        assert_eq!(grouped(36225.0), "36,225");
        assert_eq!(grouped(0.0), "0");
        assert_eq!(grouped(1000.0), "1,000");
        assert_eq!(grouped(-1234.0), "-1,234");
    }

    /// An old config has no `ultimatum` key: the widget still opens, with the defaults.
    #[test]
    fn a_config_without_ultimatum_gets_the_defaults() {
        let config = serde_json::json!({
            "language": "en",
            "widgets": [{
                "wmType": "item-check",
                "maps": { "profile": 2, "showNewStats": true, "selectedStats": [] }
            }]
        });
        let text = include_str!("../../../../poe1/testdata/ultimatum/survive-currency.txt");
        let check = ItemCheck::from_config(text, &config);
        assert!(check.open);
        assert_eq!(check.maps.profile, 2, "the map check still reads its own key");
        assert_eq!(check.ultimatum, wraex_poe1::ultimatum_check::UltimatumCheckConfig::default());
        assert!(check.prices.is_empty(), "no prices until the app hands them over");
    }
}
