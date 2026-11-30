//! `PriceCheckWindow.vue` and `CheckedItem.vue` in Rune: the window's card, its header, the
//! poe.ninja estimate and the results (`docs/design/screens/00-price-check-bulk.html`,
//! `01-price-check-errors.html`).
//!
//! Ported: the window itself, the header with the `⇄ rate` popover and the league control, the
//! item's estimate band (`PriceTrend.vue`), the filters block (`FiltersBlock.vue`, its own
//! module), the Search row and the listings (`TradeListing.vue`, `TradeBulk.vue`,
//! `OnlineFilter.vue`, `TradeLinks.vue`), and the expected-value boxes (`StackValue.vue`,
//! `DustValue.vue`).

use rune::{Align, Color, Cx, El, Shape, Side, canvas, col, el, row, spacer, text};
use wraex_core::GameId;
use wraex_core::js::number_to_string;
use wraex_core::num::{f64_to_f32, usize_to_f32};
use wraex_game::ParseError;
use wraex_poe1::parser::item::Item;
use wraex_poe1::parser::meta::ItemCategory;
use wraex_poe1::prices::{CurrencyValue, display_rounding};
use wraex_poe1::trends::{Forecast, TrendChange, delta_from_graph, is_valuable_basetype};

use crate::poe1::i18n;
use crate::poe1::price_check::trade;
use crate::poe1::price_check::{PriceCheck, WIDTH};
use crate::theme::{self, ds};
use crate::ui::art::{self, Picture};
use crate::ui::ds::{Hint, card, card_header_slots, footer, keycap, select_button};
use crate::ui::{self, icon};

/// How a view reaches its own state. Rune runs a handler with the app's state (`&mut S`), so a
/// window that isn't the whole app is rendered with the projection that finds it.
pub type Project<S> = fn(&mut S) -> &mut PriceCheck;

/// The title the unknown-item card falls back to when the parser names no reason.
const NO_LABEL: &str = "Unknown Item";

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
    // `PriceCheckWindow.vue`'s `<ui-popover v-if="stableOrbCost">`: the chaos-per-divine table,
    // anchored under the header's rate button.
    if check.exchange_open {
        root = root.child(exchange_popover(check));
    }
    root
}

/// The card's header: the item's art, its name (coloured by rarity), the class/base · iLvl ·
/// corruption line, and the exchange rate, league and close controls.
fn header<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let Some(item) = check.item() else {
        return error_header(check, project);
    };
    let info = item.info();
    let title = display_name(item);
    let color = title_color(item);
    let name = text(title)
        .key("filter-name-text")
        .font(ds::type_::TITLE)
        .color(color)
        .truncate()
        .focusable(true)
        .role("button")
        .label(title.to_owned())
        .on_press(move |s: &mut S| project(s).toggle_accuracy());
    let subtitle = subtitle(check, item, project);
    card_header_slots(
        "price-check-header",
        Some(art::picture(GameId::Poe1, &Picture::cdn(info.icon.clone()), (30.0, 30.0)).key("price-check-icon")),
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
                    // the header's label for it (`PriceCheckWindow.vue`'s `title`).
                }))
                .child(close_button(project)),
        ),
    )
}

/// The unknown-item card's header (`01-price-check-errors.html`): a red-tinted alert tile, the
/// error's title and the `Esc` keycap that closes it.
fn error_header<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let (title, subtitle) = match &check.item {
        Err(ParseError::Rejected { key }) => (i18n::t(key), name_plate(&check.text)),
        _ => (NO_LABEL.to_owned(), name_plate(&check.text)),
    };
    let subtitle = subtitle.map(|subtitle| {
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
        // The mock's trailing `Esc` keycap: it is the close control, as the button is on the
        // item card, and Escape does the same.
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

/// The `Doom Loop · Imaginary Ring` line of a clipboard block the parser rejected: its name
/// and base type, when the block carries a well-formed name plate. `None` for text that is not
/// an item at all.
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

/// The header's second line: the item class (or its base type), its level and, when the filters
/// carry one, the corruption toggle.
fn subtitle<S: 'static>(check: &PriceCheck, item: &Item, project: Project<S>) -> Option<El> {
    let mut parts: Vec<El> = Vec::new();
    let class =
        item.category.as_ref().map_or_else(|| item.base_type.clone(), |category| Some(category.as_str().to_owned()));
    if let Some(class) = class.filter(|class| !class.is_empty()) {
        parts.push(text(class).key("price-check-class").font(ds::type_::CAPTION).color(ds::fg_secondary()));
    }
    if let Some(level) = item.item_level {
        if !parts.is_empty() {
            parts.push(text("·").font(ds::type_::CAPTION).color(ds::fg_muted()));
        }
        parts.push(
            text(format!("iLvl {}", number_to_string(level)))
                .key("price-check-ilvl")
                .font(ds::type_::CAPTION)
                .color(ds::fg_secondary()),
        );
    }
    if let Some(corrupted) = check.item_filters().and_then(|filters| filters.corrupted.as_ref()) {
        if !parts.is_empty() {
            parts.push(text("·").font(ds::type_::CAPTION).color(ds::fg_muted()));
        }
        let (label, color) = if !corrupted.value {
            (i18n::t("item.not_corrupted"), ds::fg_secondary())
        } else if corrupted.twice {
            (i18n::t("item.twice_corrupted"), ds::red())
        } else {
            (i18n::t("item.corrupted"), ds::red())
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

/// The `⇄ 891` rate button that opens the divine-orb table, or nothing before the prices land.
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

/// The header's close button (`title="Close"`): the same action as Escape.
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

/// The exchange-rate popover: `ItemQuickPrice` for one divine, then `0.1 … 0.9 div ⇒ N c`.
fn exchange_popover(check: &PriceCheck) -> El {
    let Some(rate) = check.stable_orb_cost() else { return el() };
    let mut content = col().key("exchange-popover-content");
    content = content.child(
        ui::QuickPrice::new("exchange", Some(CurrencyValue { min: rate, max: rate, currency: "chaos" }))
            .color(theme::gray(900))
            // `PriceCheckWindow.vue`'s `<item-quick-price item-img="/images/divine.png">`.
            .item_img(Picture::local("divine.png"))
            .build(),
    );
    for tenth in 1..=9 {
        let divine = f64::from(tenth) / 10.0;
        // `Math.round(stableOrbCost * i / 10)`
        #[expect(
            clippy::suboptimal_flops,
            reason = "`rate * divine + 0.5` is the reference's arithmetic; `mul_add` would round differently"
        )]
        let chaos = (rate * divine + 0.5).floor();
        content = content.child(
            row().key(format!("exchange-row-{tenth}")).pl(theme::rem(0.25)).child(
                text(format!("{} div \u{21d2} {} c", number_to_string(divine), number_to_string(chaos)))
                    .key(format!("exchange-{tenth}"))
                    .font(theme::text::BASE)
                    .color(theme::gray(900)),
            ),
        );
    }
    // tippy's light theme: a white frame with four points of padding.
    row()
        .key("exchange-popover")
        .padding(4.0)
        .radius(ds::RADIUS_CONTROL)
        .fill(Color::WHITE)
        .border(1.0, ds::border())
        .border_layout()
        .shadow(8.0, 24.0, theme::ds::card_shadow())
        .child(content)
        .anchored("titlebar-exchange", Side::Bottom, Align::Start, 4.0)
}

/// The card under the header: the estimate band, then the filters, the results and the values.
fn body<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    if check.item.is_err() {
        return error_body(check);
    }
    let mut body = col().key("price-check-body").w_full().grow(1.0).min_h(0.0);
    // `CheckedItem.vue`'s root has `v-if="show"`, so while the unidentified resolver is up the
    // estimate band, the filters, the search row and the values are all gone.
    if check.needs_identification() {
        return body.child(identification(check, project));
    }
    if let Some(estimate) = estimate::<S>(check) {
        body = body.child(estimate);
    }
    let Some(item) = check.item() else { return body };
    // `p-4 layout-column min-h-0`
    let mut checked = col()
        .key("checked-item")
        .w_full()
        .grow(1.0)
        .padding(16.0)
        .min_h(0.0)
        .child(crate::poe1::price_check::filters::view(check, project));
    checked = checked.child(if check.do_search { listings(check, project) } else { search_row(check, project) });
    if let Some(stack) = stack_value(check) {
        checked = checked.child(stack);
    }
    if let Some(dust) = dust_value(item) {
        checked = checked.child(dust);
    }
    body.child(checked)
}

/// The item's name as the window shows it. An unidentified unique the resolver identified
/// (`makeIdentifiedUnique`) still has the base type's name plate, so the picked unique's database
/// name is the one to show (`FilterName.vue`'s `activeSearch.name`). Otherwise the clipboard's
/// name, then its base type, then the database entry's name: a virtual item (the item search's
/// pick) carries only the last one.
fn display_name(item: &Item) -> &str {
    let info = item.info();
    if item.is_unidentified && item.unique_base.is_some() {
        return info.name.as_str();
    }
    [item.name.as_str(), item.base_type_or_name(), info.name.as_str()]
        .into_iter()
        .find(|name| !name.is_empty())
        .unwrap_or(NO_LABEL)
}

/// `UnidentifiedResolver.vue`: the `item.identification` note over the uniques the base type
/// can be. A press is `PriceCheckWindow.vue`'s `handleIdentification`: the item becomes that
/// unique and the normal check runs on it.
fn identification<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    let Some(item) = check.item() else { return el().key("unique-picker") };
    let base = item.info().name.as_str();
    let note = i18n::fmt("item.identification", &[base]);
    let candidates: Vec<ui::UniqueCandidate> = check
        .identify_candidates()
        .into_iter()
        .map(|unique| ui::UniqueCandidate::new(unique.name, unique.icon))
        .collect();
    ui::unique_picker(base, &note, &candidates, GameId::Poe1, move |s: &mut S, index| {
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
            .font(ds::type_::BODY.family(theme::FAMILY_SYSTEM_MONO).lh(17.0))
            .by_line()
            .padding(theme::rem(0.625))
            .radius(8.0)
            .fill(ds::control_fill())
            .color(ds::fg_secondary()),
    )
}

/// `PriceTrend.vue`: the item's poe.ninja estimate, its 7-day trend and sparkline. `None` when
/// poe.ninja has no price for the item (the header already names it).
fn estimate<S: 'static>(check: &PriceCheck) -> Option<El> {
    let item = check.item()?;
    let info = item.info();
    let price = check.price_info()?;
    // `fraction`: `filters.stackSize != null`
    let fraction = check.item_filters().is_some_and(|filters| filters.stack_size.is_some());
    // `item.info.refName === 'Divine Orb'` keeps its chaos price; anything else switches to
    // divines once it is worth one (`autoCurrency`).
    let currency = if info.ref_name == "Divine Orb" {
        CurrencyValue { min: price.info.chaos, max: price.info.chaos, currency: "chaos" }
    } else {
        check.prices.prices().auto_currency(price.info.chaos)
    };
    let amount = display_rounding(currency.min, fraction);
    let icon = if currency.currency == "div" { "divine.png" } else { "chaos.png" };
    let mut per = row().key("trend-per").gap(4.0).items_center();
    per = per.child(text("per").key("trend-per-label").font(ds::type_::BODY).color(ds::fg_secondary()));
    per = if is_valuable_basetype(item) {
        // `<template #item><span class="text-gray-400">{{ t(':base_item') }}</span></template>`
        per.child(
            text(i18n::t("trade_result.base_item"))
                .key("trend-base-item")
                .font(ds::type_::BODY)
                .color(ds::fg_secondary()),
        )
    } else {
        per.child(text(display_name(item)).key("trend-per-name").font(ds::type_::BODY).color(ds::fg_secondary()))
    };

    let mut band = row()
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
                .child(text("poe.ninja estimate").key("trend-caption").font(ds::type_::CAPTION).color(ds::fg_muted()))
                .child(
                    row()
                        .key("trend-price-row")
                        .gap(6.0)
                        .items_center()
                        .child(text(amount).key("trend-price").font(ds::type_::HEADLINE).color(ds::fg()))
                        .child(art::local(GameId::Poe1, icon, 26.0).key("trend-currency-icon"))
                        .child(per),
                ),
        )
        .child(spacer());
    if let Some(change) = delta_from_graph(&price.info.graph) {
        band = band.child(trend_change::<S>(&change, &price.url)).child(sparkline(&change));
    }
    Some(band)
}

/// `PriceTrend.vue`'s `trend-btn`: the forecast over the `7 days` caption, opening the item's
/// poe.ninja page.
fn trend_change<S: 'static>(change: &TrendChange, url: &str) -> El {
    let color = match change.forecast {
        Forecast::Down => ds::red(),
        Forecast::Up => ds::green(),
        Forecast::Const => ds::fg_secondary(),
    };
    let mut value = row().key("trend-change-line").gap(2.0).items_center();
    if change.forecast == Forecast::Const {
        // `<span class="pr-1 text-gray-600 font-sans leading-none">±</span>`
        value = value.child(text("\u{b1}").key("trend-change-sign").font(ds::type_::BODY).color(ds::fg_secondary()));
    }
    value = value.child(text(change.text.clone()).key("trend-change").font(ds::type_::BODY_MEDIUM).color(color));
    let column = col().key("trend-change-text").items_end().gap(2.0).child(value).child(
        text(i18n::t("trade_result.graph_7d")).key("trend-change-label").font(ds::type_::CAPTION).color(ds::fg_muted()),
    );
    let unavailable = url.to_owned();
    let mut button = row()
        .key("trend-change-button")
        .gap(10.0)
        .items_center()
        .radius(ds::RADIUS_CONTROL)
        .padding(2.0)
        .hover(ds::row_hover())
        .focusable(true)
        .role("button")
        .label(format!("{} {}", change.text, i18n::t("trade_result.graph_7d")))
        .child(column);
    if !unavailable.is_empty() {
        // `openNinja`: the item's poe.ninja page.
        button = button.on_press_tx(move |_s: &mut S, tx: &mut rune::Tx| {
            if let Err(error) = tx.open_url(&unavailable) {
                wraex_platform::log!("could not open {unavailable}: {error}");
            }
        });
    }
    button
}

/// The 64×32 seven-day graph: a 1.5 pt line in the trend's colour, no area fill.
fn sparkline(change: &TrendChange) -> El {
    const W: f32 = 64.0;
    const H: f32 = 24.0;
    const TOP: f32 = 4.0;
    let color = match change.forecast {
        Forecast::Down => ds::red(),
        Forecast::Up => ds::green(),
        Forecast::Const => ds::fg_secondary(),
    };
    let span = (change.draw_max - change.draw_min).max(f64::MIN_POSITIVE);
    let last = usize_to_f32(change.points.len().saturating_sub(1).max(1));
    let points: Vec<[f32; 2]> = change
        .points
        .iter()
        .enumerate()
        .map(|(index, value)| {
            [usize_to_f32(index) * W / last, f64_to_f32((change.draw_max - value) / span * f64::from(H)) + TOP]
        })
        .collect();
    let shape = Shape::new().stroke(points, 1.5, color);
    col()
        .key("trend-sparkline")
        .w(W)
        .h(32.0)
        .justify_end()
        .child(canvas(shape).key("trend-sparkline-chart").size(W, 32.0))
}

/// `CheckedItem.vue`'s trade area: the table, and `OnlineFilter.vue`'s panel while open.
fn listings<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
    if check.item().is_none() {
        return el().key("trade-area");
    }
    let api = check.trade.api(check);
    // The listing is the card's scrolling part: when the filters and the boxes below leave
    // it less height than its table needs, it shrinks (`.shrink()` + `.min_h(0)`) and the
    // table scrolls inside it.
    let mut area = col().key("trade-area").w_full().shrink().min_h(0.0).child(trade::view(check, project));
    if check.online_open {
        area = area.child(trade::online::panel(check, api, project));
    }
    area
}

/// `CheckedItem.vue`'s `!doSearch` row: the Search button and the trade-site link.
fn search_row<S: 'static>(check: &PriceCheck, project: Project<S>) -> El {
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
        // `TradeLinks.vue`: the query URL until a search has an id.
        .child(trade::links::trade_links(check, project))
}

/// `StackValue.vue`: what the stack on screen is worth, and what one full stack is.
///
/// `v-if="show"`: a stack-size filter, a poe.ninja entry and a price for it.
fn stack_value(check: &PriceCheck) -> Option<El> {
    let filters = check.item_filters()?;
    let stack = filters.stack_size.as_ref()?;
    let item = check.item()?;
    let one = check.price_info()?;

    let price_for = |count: f64| {
        let chaos = count * one.info.chaos;
        // A divine's own stack stays in chaos; everything else switches once it is worth one.
        let price = if item.info().ref_name == "Divine Orb" {
            CurrencyValue { min: chaos, max: chaos, currency: "chaos" }
        } else {
            check.prices.prices().auto_currency(chaos)
        };
        format!("{} {}", display_rounding(price.min, false), price.currency)
    };

    // Two half-width readings, each a `w-1/2` block in the reference.
    let half = |key: &str| row().key(key.to_owned()).w_frac(0.5).min_w(0.0).items_center();
    // A space's width on each side of the arrow, as the template's `px-1` and spaces give.
    let arrow = || icon::arrow_right(12.0, 12.0, ds::fg_muted()).mx(8.0);
    let left = half("stack-value-have")
        .child(muted(i18n::t("trade_result.you_have")))
        .child(muted_times())
        .child(muted(format!(" {}", number_to_string(stack.value))).key("stack-value-have-amount"))
        .child(arrow())
        .child(muted(price_for(stack.value)).key("stack-value-have-price"));
    let mut value = row().key("stack-value-row").w_full().child(left);
    if let Some(max) = item.stack_size.as_ref().and_then(|stack| stack.max) {
        value = value.child(
            half("stack-value-stack")
                .pl(8.0)
                .child(muted(i18n::t("trade_result.stack")))
                .child(muted_times())
                .child(muted(format!(" {}", number_to_string(max))).key("stack-value-stack-amount"))
                .child(arrow())
                .child(muted(price_for(max)).key("stack-value-stack-price")),
        );
    }

    Some(stat_box("stack-value").child(value))
}

/// A muted strip under the results: the design's control fill and 8 pt radius.
fn stat_box(key: &str) -> El {
    row().key(key.to_owned()).w_full().mt(8.0).padding(8.0).radius(8.0).fill(ds::control_fill())
}

/// A secondary run inside a stat box.
fn muted(label: impl Into<String>) -> El {
    text(label).font(ds::type_::BODY).color(ds::fg_secondary())
}

/// `<span class="font-sans">×</span>`, with the space the template puts before it.
fn muted_times() -> El {
    text(" \u{d7}").font(ds::type_::BODY).color(ds::fg_secondary())
}

/// `DustValue.vue`: `Disenchanting → 36,225 × dust` for an item with a dust value.
fn dust_value(item: &Item) -> Option<El> {
    let dust = item.dust_equivalent?;
    Some(
        stat_box("dust-value")
            .items_center()
            .child(muted(i18n::t("item.disenchanting")))
            .child(icon::arrow_right(12.0, 12.0, ds::fg_muted()).px(4.0))
            .child(muted(grouped(dust)).key("dust-value-amount"))
            .child(muted_times())
            // `<img class="w-5 -my-5 inline-block" src="/images/dust.png">`: the dust icon,
            // pulled out of the line.
            .child(art::local(GameId::Poe1, "dust.png", 20.0).my(-20.0).key("dust-value-icon")),
    )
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
    let left = check.status().map_or_else(
        || {
            stack_size(check).map(|size| {
                text(format!("Stack size {}", number_to_string(size)))
                    .key("price-check-stack-size")
                    .font(ds::type_::BODY)
                    .color(ds::fg_secondary())
            })
        },
        |status| Some(text(status).key("price-check-status").font(ds::type_::BODY).color(ds::fg_secondary())),
    );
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

/// The stack the item text carries (`Stack Size: 3/20`), for the bulk footer.
fn stack_size(check: &PriceCheck) -> Option<f64> {
    check.item().and_then(|item| item.stack_size.as_ref()).map(|stack| stack.value)
}

/// `Number#toLocaleString()`'s grouping for a whole number ("36,225").
pub(crate) fn grouped(value: f64) -> String {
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
