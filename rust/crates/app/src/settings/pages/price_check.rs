//! `web/price-check/settings-price-check.vue` for both games.
//!
//! APT's page is the leagues, account and seller settings, the stat-range and
//! stock/cursor/prediction boxes, the default online filter and the rate-limit block; EE2's
//! replaces the online filter with its core currency, volume, tooltip and tier settings and
//! adds an advanced-delay box.
//!
//! Not ported: the league list itself (`useLeagues` is not wired into the app yet: the
//! `leagueId` config field is edited as the private-league box), the core currency icons
//! (poe.ninja's item images belong to the images work) and the league radios of the default
//! filter (they are disabled in the settings context anyway).

use rune::{El, text};
use serde_json::Value;
use wraex_core::GameId;

use crate::settings::pages::{
    Limit, NumberField, Segment, TextField, caption, hint, number_setting, page, section, segmented_row, setting,
    switch_row, switch_row_disabled, switch_setting, text_setting, tr,
};
use crate::settings::{Field, Project, Settings};
use crate::theme::ds;
use crate::ui::field::Kind;

const PRICE_CHECK: &str = "price-check";

pub fn view<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let mut page = page("page-price-check");
    page = page.child(league(settings, project));
    page = page.child(account(settings, project));
    page = page.child(show_seller(settings, project));
    page = page.child(fill_rolls(settings, project));

    page = if settings.game == GameId::Poe2 {
        poe2_body(page, settings, project)
    } else {
        poe1_body(page, settings, project)
    };

    page
}

/// The `league` block: APT and EE2 both show the configured league as a private-league box
/// until the trade site's league list is available.
fn league<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let row_ = text_setting(
        settings,
        &tr(settings, "league"),
        TextField::new("price-check-league-custom", Field::Root("leagueId"), Kind::Text)
            .placeholder("My League (PL12345)")
            .width(240.0),
        project,
    )
    .key("price-check-league");
    row_.child(caption("price-check-league-private", &tr(settings, "settings.private_league")))
}

/// `accountName`.
fn account<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    text_setting(
        settings,
        &tr(settings, "settings.account_name"),
        TextField::new("price-check-account", Field::Root("accountName"), Kind::Text).width(220.0),
        project,
    )
    .key("price-check-account")
}

/// `showSeller`: No / Account name / Last character name, and the highlight hint.
fn show_seller<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let show_seller = settings.string(Field::Widget(PRICE_CHECK, "showSeller"));
    let show_seller = if show_seller.is_empty() { "off".to_owned() } else { show_seller };
    let segments = [
        Segment::new("price-check-seller-off", tr(settings, "No")),
        Segment::new("price-check-seller-account", tr(settings, "settings.account_name")),
        Segment::new("price-check-seller-ign", tr(settings, "settings.last_char_name")),
    ];
    let active = match show_seller.as_str() {
        "account" => "price-check-seller-account",
        "ign" => "price-check-seller-ign",
        _ => "price-check-seller-off",
    };
    let row_ = segmented_row(
        "price-check-show-seller",
        "price-check-show-seller-label",
        &tr(settings, "price_check.show_seller"),
        &segments,
        active,
        move |s: &mut S, value: &str| {
            if value.ends_with("-off") {
                project(s).set(Field::Widget(PRICE_CHECK, "showSeller"), Value::Bool(false));
            } else {
                let value = if value.ends_with("-account") { "account" } else { "ign" };
                project(s).set_string(Field::Widget(PRICE_CHECK, "showSeller"), value);
            }
        },
    );
    page("price-check-show-seller-block")
        .key("price-check-show-seller-block")
        .child(row_)
        .child(hint("price-check-highlight-hint", &tr(settings, "price_check.highlight_hint")))
}

/// `fill_rolls`: the range number and the exact-value switch.
fn fill_rolls<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let range = Field::Widget(PRICE_CHECK, "searchStatRange");
    let exact = matches!(range.read(&settings.config), Value::Number(number) if number.as_f64() == Some(0.0));
    page("price-check-fill-rolls")
        .child(
            number_setting(
                settings,
                &format!("{} (%, +-)", tr(settings, "price_check.fill_rolls")),
                NumberField::new("price-check-stat-range-input", range, Limit::Within(0.0, 50.0)),
                1.0,
                project,
            )
            .key("price-check-stat-range"),
        )
        .child(switch_row(
            "price-check-stat-range-exact",
            "price-check-stat-range-exact-label",
            &tr(settings, "price_check.fill_roll_exact"),
            exact,
            move |s: &mut S| project(s).set_f64(Field::Widget(PRICE_CHECK, "searchStatRange"), 0.0),
        ))
}

/// APT's boxes after the shared top: stock, prediction, cursor, the default filter, the
/// builtin browser and the rate-limit block.
fn poe1_body<S: 'static>(mut page: El, settings: &Settings, project: Project<S>) -> El {
    page = page.child(section("price-check-results", "Results"));
    page = page.child(switch_setting(
        settings,
        "price-check-stock",
        &tr(settings, "price_check.select_stock"),
        Field::Widget(PRICE_CHECK, "activateStockFilter"),
        project,
    ));
    page = page.child(prediction(settings, project));
    page = page.child(switch_setting(
        settings,
        "price-check-cursor",
        &tr(settings, "price_check.cursor_pos"),
        Field::Widget(PRICE_CHECK, "showCursor"),
        project,
    ));

    page = page.child(section("price-check-default-settings-header", &tr(settings, "price_check.default_settings")));
    page = page.child(switch_row_disabled(
        "price-check-default-offline",
        "price-check-default-offline-label",
        &tr(settings, "online_filter.offline_toggle"),
        false,
    ));
    page = page.child(switch_row_disabled(
        "price-check-default-listed-any",
        "price-check-default-listed-any-label",
        &tr(settings, "online_filter.listed_any_time"),
        false,
    ));
    page = page.child(switch_setting(
        settings,
        "price-check-default-merchant",
        &tr(settings, "online_filter.merchant_toggle"),
        Field::Widget(PRICE_CHECK, "merchantOnly"),
        project,
    ));
    let currency = settings.string(Field::Widget(PRICE_CHECK, "defaultCurrency"));
    let segments = [
        Segment::new("price-check-default-currency-any", tr(settings, "online_filter.currency_any")),
        Segment::new("price-check-default-currency-chaos", tr(settings, "online_filter.currency_only_chaos")),
        Segment::new("price-check-default-currency-divine", tr(settings, "online_filter.currency_only_div")),
        Segment::new("price-check-default-currency-chaos-divine", tr(settings, "online_filter.currency_chaos_div")),
    ];
    let active = match currency.as_str() {
        "chaos" => "price-check-default-currency-chaos",
        "divine" => "price-check-default-currency-divine",
        "chaos_divine" => "price-check-default-currency-chaos-divine",
        _ => "price-check-default-currency-any",
    };
    page = page.child(segmented_row(
        "price-check-default-currency",
        "price-check-default-currency-label",
        &tr(settings, "online_filter.currency"),
        &segments,
        active,
        move |s: &mut S, value: &str| {
            let value = value.strip_prefix("price-check-default-currency-").unwrap_or_default();
            if value == "any" {
                project(s).set(Field::Widget(PRICE_CHECK, "defaultCurrency"), Value::Null);
            } else {
                project(s).set_string(Field::Widget(PRICE_CHECK, "defaultCurrency"), value);
            }
        },
    ));

    page = page.child(browser(settings, project));
    page.child(rate_limit(settings, project))
}

/// EE2's boxes: core currency, remembered currency/listing type, volume, tooltip, tier
/// settings, the browser, and its two rate-limit boxes.
fn poe2_body<S: 'static>(mut page: El, settings: &Settings, project: Project<S>) -> El {
    page = page.child(section("price-check-trade", "Trade"));
    page = page.child(core_currency(settings, project));
    page = page.child(switch_setting(
        settings,
        "price-check-remember-currency",
        &tr(settings, "price_check.remember_currency"),
        Field::Widget(PRICE_CHECK, "rememberCurrency"),
        project,
    ));
    page = page.child(switch_setting(
        settings,
        "price-check-remember-listing",
        &tr(settings, "price_check.remember_listing"),
        Field::Widget(PRICE_CHECK, "rememberListingType"),
        project,
    ));
    page = page.child(hint("price-check-remember-listing-note", &tr(settings, "price_check.remember_listing_note")));

    page = page.child(section("price-check-results", "Results"));
    page = page.child(switch_setting(
        settings,
        "price-check-stock",
        &tr(settings, "price_check.select_stock"),
        Field::Widget(PRICE_CHECK, "activateStockFilter"),
        project,
    ));
    page = page.child(volume(settings, project));
    page = page.child(prediction(settings, project));
    page = page.child(switch_setting(
        settings,
        "price-check-cursor",
        &tr(settings, "price_check.cursor_pos"),
        Field::Widget(PRICE_CHECK, "showCursor"),
        project,
    ));
    page = page.child(tooltip(settings, project));
    page = page.child(switch_setting(
        settings,
        "price-check-all-selected",
        &tr(settings, "price_check.default_all_selected"),
        Field::Widget(PRICE_CHECK, "defaultAllSelected"),
        project,
    ));
    page = page.child(switch_setting(
        settings,
        "price-check-always-tier",
        &tr(settings, "price_check.always_show_tier"),
        Field::Widget(PRICE_CHECK, "alwaysShowTier"),
        project,
    ));

    page = page.child(browser(settings, project));

    // The rate-limit compromise box, and EE2's advanced-delay box.
    page = page.child(rate_limit(settings, project));
    page.child(advanced_delay(settings, project))
}

/// Primary base currency: `coreCurrency`, shown without poe.ninja's item icons.
fn core_currency<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let core = settings.string(Field::Widget(PRICE_CHECK, "coreCurrency"));
    let segments =
        [Segment::new("price-check-core-exalted", "Exalted Orb"), Segment::new("price-check-core-chaos", "Chaos Orb")];
    let active = if core == "chaos" { "price-check-core-chaos" } else { "price-check-core-exalted" };
    segmented_row(
        "price-check-core-currency",
        "price-check-core-currency-label",
        &tr(settings, "price_check.core_currency"),
        &segments,
        active,
        move |s: &mut S, value: &str| {
            project(s).set_string(
                Field::Widget(PRICE_CHECK, "coreCurrency"),
                if value.ends_with("chaos") { "chaos" } else { "exalted" },
            );
        },
    )
}

/// Currency exchange volume.
fn volume<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let volume = settings.string(Field::Widget(PRICE_CHECK, "currencyVolume"));
    let segments = [
        Segment::new("price-check-volume-none", "None"),
        Segment::new("price-check-volume-value", "Currency / Hour"),
        Segment::new("price-check-volume-item", "Items / Hour"),
        Segment::new("price-check-volume-both", "Both"),
    ];
    let active = match volume.as_str() {
        "value" => "price-check-volume-value",
        "item" => "price-check-volume-item",
        "both" => "price-check-volume-both",
        _ => "price-check-volume-none",
    };
    segmented_row(
        "price-check-volume",
        "price-check-volume-label",
        &tr(settings, "price_check.show_volume"),
        &segments,
        active,
        move |s: &mut S, value: &str| {
            let value = value.strip_prefix("price-check-volume-").unwrap_or("none");
            project(s).set_string(Field::Widget(PRICE_CHECK, "currencyVolume"), value);
        },
    )
}

/// `itemHoverTooltip`: off, the keybind or always.
fn tooltip<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let tooltip = settings.string(Field::Widget(PRICE_CHECK, "itemHoverTooltip"));
    let segments = [
        Segment::new("price-check-tooltip-off", tr(settings, "price_check.use_tooltip_off")),
        Segment::new("price-check-tooltip-keybind", tr(settings, "price_check.use_tooltip_keybind")),
        Segment::new("price-check-tooltip-always", tr(settings, "price_check.use_tooltip_always")),
    ];
    let active = match tooltip.as_str() {
        "keybind" => "price-check-tooltip-keybind",
        "always" => "price-check-tooltip-always",
        _ => "price-check-tooltip-off",
    };
    segmented_row(
        "price-check-tooltip",
        "price-check-tooltip-label",
        &tr(settings, "price_check.use_tooltip_hover"),
        &segments,
        active,
        move |s: &mut S, value: &str| {
            let value = value.strip_prefix("price-check-tooltip-").unwrap_or("off");
            project(s).set_string(Field::Widget(PRICE_CHECK, "itemHoverTooltip"), value);
        },
    )
}

/// EE2's advanced-delay box.
fn advanced_delay<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    page("price-check-warn-advanced")
        .child(section("price-check-warn-advanced-header", &tr(settings, "price_check.warn_advanced")))
        .child(
            number_setting(
                settings,
                &tr(settings, "price_check.initial_delay"),
                NumberField::new(
                    "price-check-initial-delay-input",
                    Field::Widget(PRICE_CHECK, "initialDelay"),
                    Limit::Clamp(5.0, 400.0),
                ),
                5.0,
                project,
            )
            .child(caption("price-check-initial-delay-unit", "milliseconds")),
        )
}

/// `requestPricePrediction`, with the `www.poeprices.info` badge beside it.
fn prediction<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let label = tr(settings, "price_check.show_prediction");
    setting("price-check-prediction-row", "price-check-prediction-toggle-label", &label)
        .child(caption("price-check-prediction-site", "www.poeprices.info"))
        .child(crate::ui::ds::switch(
            "price-check-prediction-toggle",
            &label,
            settings.bool(Field::Widget(PRICE_CHECK, "requestPricePrediction")),
            move |s: &mut S| {
                let checked = project(s).bool(Field::Widget(PRICE_CHECK, "requestPricePrediction"));
                project(s).set_bool(Field::Widget(PRICE_CHECK, "requestPricePrediction"), !checked);
            },
        ))
}

/// The builtin browser box, which shows the orange warning while enabled.
fn browser<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let enabled = settings.bool(Field::Widget(PRICE_CHECK, "builtinBrowser"));
    let mut block = page("price-check-builtin-browser");
    block = block.child(switch_row(
        "price-check-builtin-browser-toggle",
        "price-check-builtin-browser-toggle-label",
        &tr(settings, "price_check.enable_browser"),
        enabled,
        move |s: &mut S| {
            let on = project(s).bool(Field::Widget(PRICE_CHECK, "builtinBrowser"));
            project(s).set_bool(Field::Widget(PRICE_CHECK, "builtinBrowser"), !on);
        },
    ));
    if enabled {
        block = block.child(row_with(fill(
            tr(settings, "price_check.builtin_browser_warning"),
            "price-check-builtin-browser-warning",
        )));
    }
    block
}

/// The `warn_expensive` box: the collapsed-listings switch, the auto-search switches and the
/// extra delay.
fn rate_limit<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let collapse = settings.string(Field::Widget(PRICE_CHECK, "collapseListings"));
    let mut block = page("price-check-rate-limit")
        .child(section("price-check-rate-limit-header", &tr(settings, "price_check.warn_expensive")));
    block = block.child(switch_row(
        "price-check-collapse",
        "price-check-collapse-label",
        &tr(settings, "price_check.accurate_collapsed"),
        collapse == "app",
        move |s: &mut S| {
            let current = project(s).string(Field::Widget(PRICE_CHECK, "collapseListings"));
            let next = if current == "app" { "api" } else { "app" };
            project(s).set_string(Field::Widget(PRICE_CHECK, "collapseListings"), next);
        },
    ));

    let quick = quick_hotkey(settings);
    let locked = settings.string(Field::Widget(PRICE_CHECK, "hotkeyLocked"));
    let auto = tr(settings, "price_check.auto_search");
    if let Some(quick) = quick {
        let on = settings.bool(Field::Widget(PRICE_CHECK, "smartInitialSearch"));
        block = block.child(switch_row(
            "price-check-smart-search",
            "price-check-smart-search-label",
            &format!("{auto} {quick}"),
            on,
            move |s: &mut S| {
                let on = project(s).bool(Field::Widget(PRICE_CHECK, "smartInitialSearch"));
                project(s).set_bool(Field::Widget(PRICE_CHECK, "smartInitialSearch"), !on);
            },
        ));
    }
    if !locked.is_empty() {
        let on = settings.bool(Field::Widget(PRICE_CHECK, "lockedInitialSearch"));
        block = block.child(switch_row(
            "price-check-locked-search",
            "price-check-locked-search-label",
            &format!("{auto} {locked}"),
            on,
            move |s: &mut S| {
                let on = project(s).bool(Field::Widget(PRICE_CHECK, "lockedInitialSearch"));
                project(s).set_bool(Field::Widget(PRICE_CHECK, "lockedInitialSearch"), !on);
            },
        ));
    }

    block.child(
        number_setting(
            settings,
            &tr(settings, "price_check.extra_delay"),
            NumberField::new(
                "price-check-api-latency-input",
                Field::Widget(PRICE_CHECK, "apiLatencySeconds"),
                Limit::Clamp(0.5, 10.0),
            ),
            0.5,
            project,
        )
        .child(caption("price-check-extra-delay-unit", &tr(settings, "seconds"))),
    )
}

/// `{hotkeyHold} + {hotkey}` (`hotkeyQuick`), when there is one.
fn quick_hotkey(settings: &Settings) -> Option<String> {
    let key = settings.string(Field::Widget(PRICE_CHECK, "hotkey"));
    if key.is_empty() {
        return None;
    }
    let hold = settings.string(Field::Widget(PRICE_CHECK, "hotkeyHold"));
    Some(format!("{hold} + {key}"))
}

/// A full-width row holding one text element, for a warning line.
fn fill(label: String, key: &str) -> El {
    text(label).key(key.to_owned()).font(ds::type_::CAPTION).color(ds::orange()).wrap()
}

/// The row around [`fill`].
fn row_with(child: El) -> El {
    rune::row().w_full().pb(6.0).child(child)
}
