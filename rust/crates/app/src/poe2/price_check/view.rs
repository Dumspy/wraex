//! `PriceCheckWindow.vue` and `CheckedItem.vue` in Rune: the window's card, its header, the
//! poe.ninja estimate and the results (`docs/design/screens/00-price-check-bulk.html`,
//! `01-price-check-errors.html`).
//!
//! Ported: the window itself, the header with the `⇄ rate` popover and the league control, the
//! item's estimate band (`PriceTrend.vue`), the unidentified unique picker
//! (`UnidentifiedResolver.vue`), the filters block, the Search row and the listings
//! (`TradeListing.vue`, `TradeBulk.vue`, `OnlineFilter.vue`, `TradeLinks.vue`).
//!
//! Not ported: the price sparkline and the volume block of `PriceTrend.vue` (poe.ninja's
//! volume needs a graph widget), `StackValue.vue`, the tips and support links and the
//! related-items panel (all outside the price-check window's own layout).

use rune::{Align, Color, Cx, El, Side, col, el, row, spacer, text};
use wraex_core::GameId;
use wraex_core::js::number_to_string;
use wraex_game::ParseError;
use wraex_poe2::filters::ItemFilters;
use wraex_poe2::filters::create_item_filters::category_to_trade_id;
use wraex_poe2::parser::item::Item;
use wraex_poe2::parser::meta::ItemCategory;
use wraex_poe2::prices::{DbQuery, display_rounding};

use crate::poe2::i18n;
use crate::poe2::price_check::trade;
use crate::poe2::price_check::{PriceCheck, WIDTH};
use crate::theme::ds;
use crate::ui::art;
use crate::ui::ds::{Hint, card, card_header_slots, footer, keycap, select_button};
use crate::ui::{self, icon};

/// How a view reaches its own state. Rune runs a handler with the app's state (`&mut S`), so a
/// window that isn't the whole app is rendered with the projection that finds it.
pub type Project<S> = fn(&mut S) -> &mut PriceCheck;

/// `FilterName.vue`'s label when the filters carry neither a name, a base type nor a category.
const NO_LABEL: &str = "??? Report if you see this text";

/// The price-check window: one 560 pt card (`docs/design/screens/00-price-check-bulk.html`).
pub fn view<S: 'static>(check: &PriceCheck, _cx: &mut Cx<S>, project: Project<S>) -> El {
    if !check.open {
        return el().key("price-check");
    }
    let mut root = card("price-check")
        .w(WIDTH)
        .h_full()
        .child(header(check, project))
        .child(body(check, project))
        .child(footer_bar(check, project));
    // `PriceCheckWindow.vue`'s rate button: the divine rate in the core currency.
    if check.exchange_open {
        root = root.child(exchange_popover(check));
    }
    root
}

/// The card's header: the item's art, its name (coloured by rarity), the class · level ·
/// corruption line, and the exchange rate, league and close controls.
fn header<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let Some(item) = check.item() else {
        return error_header(check, project);
    };
    let title = item_title(item, check.filters());
    let color = title_color(item);
    let name = text(title.clone())
        .key("filter-name-text")
        .font(ds::type_::TITLE)
        .color(color)
        .truncate()
        .focusable(true)
        .role("button")
        .label(title)
        .on_press(move |s: &mut S| project(s).toggle_accuracy());
    let subtitle = subtitle(check, item, project);
    card_header_slots(
        "price-check-header",
        Some(item_art(item)),
        name,
        subtitle,
        Some(
            row()
                .key("price-check-header-actions")
                .gap(8.0)
                .items_center()
                .child(exchange_button(check, project))
                .child(select_button("league-select", check.title(), |_s: &mut S| {
                    // The reference's title press asks the shell to open the league list; this
                    // port reads the league from the shell's startup work, so the control is
                    // the header's label for it.
                }))
                .child(close_button(project)),
        ),
    )
}

/// The unknown-item card's header: a red-tinted alert tile, the error's title and the `Esc`
/// keycap that closes it.
fn error_header<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let title = match &check.item {
        Err(ParseError::Rejected { key }) => i18n::t(key),
        _ => NO_LABEL.to_owned(),
    };
    let subtitle = name_plate(&check.text).map(|subtitle| {
        text(subtitle).key("price-check-subtitle").font(ds::type_::CAPTION).color(ds::fg_secondary()).truncate()
    });
    card_header_slots(
        "price-check-header",
        Some(
            row()
                .key("price-check-error-icon")
                .size(30.0, 30.0)
                .radius(7.0)
                .fill(ds::red().alpha(0.12))
                .center()
                .child(icon::alert(16.0, ds::red())),
        ),
        text(title).key("error-name").font(ds::type_::TITLE).color(ds::fg()).truncate(),
        subtitle,
        Some(
            row()
                .key("titlebar-close")
                .radius(ds::RADIUS_KEYCAP)
                .focusable(true)
                .role("button")
                .label("Esc")
                .on_press(move |s: &mut S| project(s).close())
                .child(keycap("Esc")),
        ),
    )
}

/// The `Name · Base` line of a clipboard block the parser rejected, when the block carries a
/// well-formed name plate. [`crate::poe1::price_check::view`] has the same helper.
fn name_plate(text: &str) -> Option<String> {
    let mut lines = text.lines();
    lines.next()?.strip_prefix("Item Class: ")?;
    lines.next()?.strip_prefix("Rarity: ")?;
    let name = lines.next()?.trim();
    let base = lines.next()?.trim();
    let mut parts = vec![name.to_owned()];
    if !base.is_empty() && base != "--------" {
        parts.push(base.to_owned());
    }
    Some(parts.join(" \u{b7} "))
}

/// The item's own name, its base type or the database entry's: the item search's virtual
/// items carry only the last one, and a search filter's label is the fallback.
fn item_title(item: &Item, filters: &ItemFilters) -> String {
    if let Some(name) = identified_name(item) {
        return name.to_owned();
    }
    let base = item.base_type.as_deref().unwrap_or_default();
    let info = item.info().name.as_deref().unwrap_or_default();
    [item.name.as_str(), base, info]
        .into_iter()
        .find(|name| !name.is_empty())
        .map_or_else(|| name_label(filters), str::to_owned)
}

/// The name an unidentified unique goes by once the resolver picked it: `select` replaces only
/// `info`, so the name plate still says the base type and the unique's own name is the one the
/// header and the estimate show (`FilterName.vue`'s `activeSearch.name`).
fn identified_name(item: &Item) -> Option<&str> {
    if item.is_unidentified && item.info().unique.is_some() {
        return item.info().name.as_deref();
    }
    None
}

/// `FilterName.vue`'s `label`: the active search's item name, else its base type, else
/// `Category: <the trade site's name for the category>`.
fn name_label(filters: &ItemFilters) -> String {
    let active = active_search(filters);
    if let Some(name) = &active.name {
        return name.clone();
    }
    if let Some(base_type) = &active.base_type {
        return base_type.clone();
    }
    if let Some(category) = &active.category {
        let id = category_to_trade_id(category).unwrap_or_default().replace('.', "_");
        return i18n::fmt("item_category.prop", &[&i18n::t(&format!("item_category.{id}"))]);
    }
    NO_LABEL.to_owned()
}

/// The search `FilterName.vue` reads: the relaxed one unless it's disabled, else the exact one.
fn active_search(filters: &ItemFilters) -> &wraex_poe2::filters::SearchFilter {
    match &filters.search_relaxed {
        Some(relaxed) if relaxed.disabled != Some(true) => relaxed,
        _ => &filters.search_exact,
    }
}

/// The rarity colour the design gives a name: currency, unique and rare, else the primary text.
fn title_color(item: &Item) -> Color {
    if item.category == Some(ItemCategory::Currency) {
        return ds::currency();
    }
    match item.rarity {
        Some(wraex_core::Rarity::Unique) => ds::unique(),
        Some(wraex_core::Rarity::Rare) => ds::rare(),
        _ => ds::fg(),
    }
}

/// The header's art (`ItemQuickPrice.vue`'s `item-img`, and `UiItemImg.vue`'s `404.png` for
/// the data's missing icon).
fn item_art(item: &Item) -> El {
    let info = item.info();
    let size = (30.0, 30.0);
    if info.icon.is_empty() || info.icon == "%NOT_FOUND%" {
        art::local_sized(GameId::Poe2, "404.png", size).key("price-check-icon")
    } else {
        art::cdn(GameId::Poe2, &info.icon, size).key("price-check-icon")
    }
}

/// The header's second line: the item class, its level (or a trial coin's area level) and,
/// when the filters carry one, the corruption toggle.
fn subtitle<S: 'static>(check: &PriceCheck, item: &Item, project: Project<S>) -> Option<El> {
    let mut parts: Vec<El> = Vec::new();
    if let Some(class) = item.category.as_ref().map(ItemCategory::as_str).filter(|class| !class.is_empty()) {
        parts.push(text(class).key("price-check-class").font(ds::type_::CAPTION).color(ds::fg_secondary()));
    }
    for (key, label, value) in
        [("price-check-ilvl", "iLvl", item.item_level), ("price-check-area-level", "Area level", item.area_level)]
    {
        let Some(level) = value else { continue };
        if !parts.is_empty() {
            parts.push(text("·").font(ds::type_::CAPTION).color(ds::fg_muted()));
        }
        parts.push(
            text(format!("{label} {}", number_to_string(level)))
                .key(key)
                .font(ds::type_::CAPTION)
                .color(ds::fg_secondary()),
        );
    }
    if let Some(corrupted) = check.filters().corrupted.as_ref() {
        if !parts.is_empty() {
            parts.push(text("·").font(ds::type_::CAPTION).color(ds::fg_muted()));
        }
        let (label, color) = if corrupted.value {
            (i18n::t("item.corrupted"), ds::red())
        } else {
            (i18n::t("item.not_corrupted"), ds::fg_secondary())
        };
        parts.push(
            row()
                .key("corrupted")
                .focusable(true)
                .role("button")
                .label(label.clone())
                .on_press(move |s: &mut S| project(s).toggle_corrupted())
                .child(text(label).key("corrupted-label").font(ds::type_::CAPTION).color(color)),
        );
    }
    if parts.is_empty() {
        return None;
    }
    let mut line = row().key("price-check-subtitle").gap(6.0).items_center();
    for part in parts {
        line = line.child(part);
    }
    Some(line)
}

/// The `⇄ 132` rate button that opens the divine table, or nothing before the prices land.
fn exchange_button<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let Some(rate) = check.stable_orb_cost() else {
        return el().key("titlebar-slot").w(0.0).h(20.0);
    };
    let label = number_to_string(rate);
    row()
        .key("titlebar-exchange")
        .h(22.0)
        .px(6.0)
        .gap(4.0)
        .items_center()
        .radius(ds::RADIUS_CONTROL)
        .hover(ds::row_hover())
        .focusable(true)
        .role("button")
        .label(format!("\u{21c4} {label}"))
        .on_press(move |s: &mut S| project(s).toggle_exchange())
        .child(icon::exchange(12.0, ds::fg_secondary()))
        .child(text(label).key("titlebar-exchange-rate").font(ds::type_::BODY).color(ds::fg_secondary()))
}

/// The header's close button: the same action as Escape.
fn close_button<S: 'static>(project: Project<S>) -> El {
    row()
        .key("titlebar-close")
        .size(22.0, 22.0)
        .radius(ds::RADIUS_CONTROL)
        .center()
        .hover(ds::red_tint())
        .focusable(true)
        .role("button")
        .label("Close")
        .on_press(move |s: &mut S| project(s).close())
        .child(icon::times(11.0, ds::fg_secondary()))
}

/// The exchange-rate popover: one divine in the core currency, then `0.1 … 0.9 div ⇒ N`.
fn exchange_popover(check: &PriceCheck) -> El {
    let Some(rate) = check.stable_orb_cost() else { return el() };
    let currency = match check.stable_orb_currency() {
        Some("chaos") => "c",
        Some("exalted") => "ex",
        _ => "div",
    };
    let mut content = col().key("exchange-popover-content");
    content = content.child(
        row()
            .key("exchange-rate")
            .gap(6.0)
            .items_center()
            .child(art::local(GameId::Poe2, "divine.png", 26.0).key("exchange-divine-icon"))
            .child(
                text(format!("1 div \u{21d2} {} {currency}", number_to_string(rate)))
                    .key("exchange-1-div")
                    .font(ds::type_::BODY_MEDIUM)
                    .color(ds::fg()),
            ),
    );
    for tenth in 1..=9 {
        let divine = f64::from(tenth) / 10.0;
        // `Math.round(xchgRate * i / 10)`
        #[expect(
            clippy::suboptimal_flops,
            reason = "`rate * divine + 0.5` is the reference's arithmetic; `mul_add` would round differently"
        )]
        let core = (rate * divine + 0.5).floor();
        content = content.child(
            row().key(format!("exchange-row-{tenth}")).px(6.0).child(
                text(format!("{} div \u{21d2} {} {currency}", number_to_string(divine), number_to_string(core)))
                    .key(format!("exchange-{tenth}"))
                    .font(ds::type_::BODY)
                    .color(ds::fg()),
            ),
        );
    }
    // tippy's light theme is a white frame; the redesign draws it on the card's surface.
    row()
        .key("exchange-popover")
        .padding(4.0)
        .radius(ds::RADIUS_CONTROL)
        .fill(ds::surface())
        .border(1.0, ds::border())
        .border_layout()
        .shadow(8.0, 24.0, ds::card_shadow())
        .child(content)
        .anchored("titlebar-exchange", Side::Bottom, Align::Start, 4.0)
}

/// The card under the header: the estimate band, then the filters and the results.
fn body<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    if check.item.is_err() {
        return error_body(check);
    }
    let mut body = col().key("price-check-body").w_full().grow(1.0).min_h(0.0);
    // `CheckedItem.vue`'s root has `v-if="noUniqueSelection"`, so while the unidentified
    // resolver is up the estimate band, the filters, the search row and the values are all
    // gone.
    if check.needs_identification() {
        return body.child(identification(check, project));
    }
    if let Some(estimate) = estimate(check) {
        body = body.child(estimate);
    }
    // `p-4 layout-column min-h-0`
    let mut checked = col()
        .key("checked-item")
        .w_full()
        .grow(1.0)
        .padding(16.0)
        .min_h(0.0)
        .child(crate::poe2::price_check::filters::view(check, project));
    checked = checked.child(if check.do_search { trade::view(check, project) } else { search_row(check, project) });
    body.child(checked)
}

/// `UnidentifiedResolver.vue`: the `item.identification` note over the uniques the base type
/// can be. A press is `PriceCheckWindow.vue`'s `handleIdentification`: the item becomes that
/// unique and the normal check runs on it.
fn identification<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let Some(item) = check.item() else { return el().key("unique-picker") };
    let base = item.info().name.as_deref().unwrap_or_default();
    let note = i18n::fmt("item.identification", &[base]);
    let candidates: Vec<ui::UniqueCandidate> = check
        .identify_candidates()
        .into_iter()
        .map(|unique| ui::UniqueCandidate::new(unique.name.unwrap_or_default(), unique.icon))
        .collect();
    ui::unique_picker(base, &note, &candidates, GameId::Poe2, move |s: &mut S, index| {
        project(s).identify_index(index);
    })
}

/// The unknown-item card's body: the help line and the raw text in the design's mono block.
fn error_body(check: &PriceCheck) -> El {
    let help = match &check.item {
        Err(ParseError::Rejected { key }) => i18n::t(&format!("{key}_help")),
        _ => String::new(),
    };
    let mut body = col().key("price-check-body").w_full().grow(1.0).min_h(0.0).gap(12.0).px(16.0).py(14.0);
    if !help.is_empty() {
        body = body.child(text(help).key("error-message").font(ds::type_::BODY).color(ds::fg_secondary()));
    }
    // `<pre class="bg-gray-900 rounded m-4 overflow-x-hidden p-2">`: the reference lays the
    // lines out as they are, and a trailing newline adds no line.
    body.child(
        text(check.text.trim_end())
            .key("error-raw-text")
            .font(ds::type_::BODY.family(crate::theme::FAMILY_SYSTEM_MONO).lh(17.0))
            .by_line()
            .padding(10.0)
            .radius(8.0)
            .fill(ds::control_fill())
            .color(ds::fg_secondary()),
    )
}

/// `PriceTrend.vue`: the item's poe.ninja estimate, or — for anything poe.ninja has no entry
/// for and that `item.info.craftable` does not mark as craftable — the item's `?`.
fn estimate(check: &PriceCheck) -> Option<El> {
    let item = check.item()?;
    let info = item.info();
    let query = DbQuery {
        ns: info.namespace.as_str().to_owned(),
        name: info.ref_name.clone()?,
        variant: info.unique.as_ref().map(|unique| unique.base.clone()),
    };
    let fraction = item.stack_size.is_some();
    let mut price_row = row().key("trend-price-row").gap(6.0).items_center();
    match check.prices.find_price(&query) {
        Some(price) => {
            let value =
                check.prices.auto_currency(price.info.primary_value, info.ref_name.as_deref() == Some("Divine Orb"));
            let min = display_rounding(value.min, fraction, false);
            let max = display_rounding(value.max, fraction, false);
            price_row = price_row
                .child(text(min.clone()).key("trend-price").font(ds::type_::HEADLINE).color(ds::fg()))
                .child(currency_icon(value.currency, 26.0).key("trend-currency-icon"));
            if min != max {
                price_row = price_row
                    .child(text("~").font(ds::type_::BODY).color(ds::fg_muted()))
                    .child(text(max).key("trend-price-max").font(ds::type_::BODY_MEDIUM).color(ds::fg_secondary()));
            }
        }
        // `<div v-else-if="!item.info.craftable">`: `ItemQuickPrice` with no price.
        None if info.craftable.is_none() => {
            price_row = price_row.child(text("?").key("trend-price").font(ds::type_::HEADLINE).color(ds::fg()));
        }
        None => return None,
    }
    // `ItemQuickPrice.vue`'s `item` slot: what the price is for.
    let name = identified_name(item)
        .map(str::to_owned)
        .or_else(|| info.name.clone())
        .or_else(|| item.base_type.clone())
        .unwrap_or_default();
    if !name.is_empty() {
        price_row = price_row
            .child(text("per").key("trend-per-label").font(ds::type_::BODY).color(ds::fg_secondary()))
            .child(text(name).key("trend-per-name").font(ds::type_::BODY).color(ds::fg_secondary()));
    }
    Some(
        row()
            .key("trend")
            .w_full()
            .gap(14.0)
            .items_center()
            .px(16.0)
            .py(14.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], ds::divider())
            .child(
                col()
                    .key("trend-estimate")
                    .gap(4.0)
                    .child(
                        text("poe.ninja estimate").key("trend-caption").font(ds::type_::CAPTION).color(ds::fg_muted()),
                    )
                    .child(price_row),
            )
            .child(spacer()),
    )
}

/// `CoreCurrencyImg.vue`/`ItemQuickPrice.vue`'s image for a price's currency: `divine`,
/// `chaos` and `annul` by name, `exa` for anything else (`exalted`).
fn currency_icon(currency: &str, size: f32) -> El {
    let name = match currency {
        "div" => "divine.png",
        "chaos" => "chaos.png",
        "annul" => "annul.png",
        _ => "exa.png",
    };
    art::local(GameId::Poe2, name, size)
}

/// `CheckedItem.vue`'s `!doSearch` row: the Search button, and the trade-site link for a
/// trade search (`trade-links v-if="tradeAPI === 'trade'"`).
fn search_row<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let trade = check.trade.api(check) == wraex_poe2::trade::Api::Trade;
    row()
        .key("search-row")
        .w_full()
        .h(34.0)
        .items_center()
        .justify_between()
        .child(
            row().key("search-group").child(
                row()
                    .key("search")
                    .h(28.0)
                    .px(12.0)
                    .radius(ds::RADIUS_CONTROL)
                    .fill(ds::control_fill())
                    .hover(ds::row_hover())
                    .items_center()
                    .focusable(true)
                    .role("button")
                    .label("Search")
                    .on_press(move |s: &mut S| project(s).start_search())
                    .child(text("Search").key("search-label").font(ds::type_::BODY_MEDIUM).color(ds::fg())),
            ),
        )
        .child(row().key("search-links").children(trade.then(|| trade::links::trade_links(check, project))))
}

/// The footer's key hints and its status on the left (`docs/design/screens/00-price-check-bulk.html`).
fn footer_bar<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    if check.item.is_err() {
        let left = check
            .status()
            .map(|status| text(status).key("price-check-status").font(ds::type_::BODY).color(ds::fg_secondary()));
        return footer(
            "price-check-footer",
            left,
            vec![
                Hint::tx("error-copy", "Copy item text", "Ctrl C", false, move |s: &mut S, tx: &mut rune::Tx| {
                    project(s).copy_item_text(tx);
                }),
                Hint::new("error-reload", "Reload trade data", "\u{21b5}", true, move |s: &mut S| {
                    project(s).reload_prices();
                }),
            ],
        );
    }
    if check.do_search && check.trade.error.is_some() {
        let left = check
            .retry_label()
            .map(|label| text(label).key("error-retry-label").font(ds::type_::BODY).color(ds::fg_secondary()));
        return footer(
            "price-check-footer",
            left,
            vec![
                Hint::tx("error-browser", "Open in browser", "\u{21b5}", true, move |s: &mut S, tx: &mut rune::Tx| {
                    project(s).open_in_browser(tx);
                }),
                Hint::new("error-retry", "Retry", "Ctrl R", false, move |s: &mut S| {
                    project(s).retry();
                }),
            ],
        );
    }
    let left = check
        .status()
        .map(|status| text(status).key("price-check-status").font(ds::type_::BODY).color(ds::fg_secondary()));
    footer(
        "price-check-footer",
        left,
        vec![
            Hint::tx("price-check-copy", "Copy whisper", "\u{21b5}", true, move |s: &mut S, tx: &mut rune::Tx| {
                project(s).copy_whisper(tx);
            }),
            Hint::new("price-check-actions", "Actions", "Ctrl K", false, move |s: &mut S| {
                project(s).open_actions();
            }),
        ],
    )
}
