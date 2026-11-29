//! `web/settings/general.vue`, for both games: EE2 adds the preferred trade site, its two
//! overlay-close boxes, Client.txt reading and the experimental-features box.

use rune::{El, col, row};
use serde_json::Value;
use wraex_core::GameId;

use crate::settings::pages::{
    Limit, NumberField, Segment, TextField, file_setting, hint, number_setting, page, section, segmented_row,
    select_row, switch_setting, text_setting, tr,
};
use crate::settings::{Field, Project, Settings};
use crate::ui;
use crate::ui::field::Kind;

/// The languages each reference offers, in its `<select>`'s order.
const LANGUAGES_POE1: [(&str, &str); 4] =
    [("en", "English"), ("ru", "Русский"), ("cmn-Hant", "正體中文"), ("ko", "한국어")];
const LANGUAGES_POE2: [(&str, &str); 9] = [
    ("en", "English"),
    ("ru", "Русский"),
    ("cmn-Hant", "正體中文"),
    ("ko", "한국어"),
    ("ja", "日本語"),
    ("de", "Deutsch"),
    ("es", "Español"),
    ("pt", "Português (Brasil)"),
    ("fr", "Français"),
];

pub fn view<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let game = settings.game;
    let language = settings.string(Field::Root("language"));
    let realm = settings.string(Field::Root("realm"));

    let mut page = page("page-general").child(section("general-appearance", "Appearance"));
    page = page.child(language_block(settings, &language, project));
    page = page.child(font_size_block(settings, project));
    page = page.child(restore_clipboard(settings, project));

    if game == GameId::Poe2 && language != "en" {
        page = page.child(preferred_trade_site(settings, &language, &realm, project));
    }
    if language == "cmn-Hant" {
        page = page.child(realm_block(settings, &realm, project));
    }
    if game == GameId::Poe1 && language != "en" && realm == "pc-ggg" {
        page = page.child(intl_site(settings, &language, project));
    }

    page = page.child(section("general-overlay-behaviour", "Overlay behaviour"));
    for block in overlay_options(settings, project) {
        page = page.child(block);
    }

    page = page.child(section("general-game", "Game"));
    page = page.child(window_title_block(settings, project));
    for block in file_blocks(settings, project) {
        page = page.child(block);
    }

    if settings.game == GameId::Poe2 {
        for block in poe2_options(settings, project) {
            page = page.child(block);
        }
    }
    page
}

/// The language `<select>`, now the design's select button.
fn language_block<S: 'static>(settings: &Settings, language: &str, project: Project<S>) -> El {
    let languages: &[(&str, &str)] = if settings.game == GameId::Poe2 { &LANGUAGES_POE2 } else { &LANGUAGES_POE1 };
    let choices: Vec<ui::select::Choice> =
        languages.iter().map(|(value, name)| ui::select::Choice::new(*value, *name)).collect();
    select_row(
        "general-language",
        "general-language-label",
        &tr(settings, "settings.language"),
        super::SelectField {
            key: "general-language-select",
            choices: &choices,
            value: language,
            open: settings.select_open == Some("general-language-select"),
        },
        move |s: &mut S| toggle_select(project, s, "general-language-select"),
        move |s: &mut S, value: String| pick_language(project(s), &value),
    )
}

/// EE2: `preferredTradeSite`, for any language but English.
fn preferred_trade_site<S: 'static>(settings: &Settings, language: &str, realm: &str, project: Project<S>) -> El {
    let trade_url = trade_url(language, realm);
    let choices =
        vec![ui::select::Choice::new("default", trade_url), ui::select::Choice::new("www", "www.pathofexile.com")];
    select_row(
        "general-preferred-trade-site",
        "general-preferred-trade-site-label",
        &tr(settings, "settings.preferred_trade_site"),
        super::SelectField {
            key: "general-preferred-trade-site-select",
            choices: &choices,
            value: &settings.string(Field::Root("preferredTradeSite")),
            open: settings.select_open == Some("general-preferred-trade-site-select"),
        },
        move |s: &mut S| toggle_select(project, s, "general-preferred-trade-site-select"),
        move |s: &mut S, value: String| {
            project(s).set_string(Field::Root("preferredTradeSite"), &value);
            project(s).select_open = None;
        },
    )
}

/// The Hant client's realm choice.
fn realm_block<S: 'static>(settings: &Settings, realm: &str, project: Project<S>) -> El {
    let segments = [
        Segment::new("general-realm-pc-ggg", tr(settings, "realm_intl")),
        Segment::new("general-realm-pc-garena", tr(settings, "Hotcool")),
    ];
    let active = if realm == "pc-garena" { "general-realm-pc-garena" } else { "general-realm-pc-ggg" };
    segmented_row(
        "general-realm",
        "general-realm-label",
        &tr(settings, "realm"),
        &segments,
        active,
        move |s: &mut S, value: &str| {
            pick_realm(project(s), if value.ends_with("garena") { "pc-garena" } else { "pc-ggg" });
        },
    )
}

/// APT's international-site box, forced on for a Hant client on the global realm.
fn intl_site<S: 'static>(settings: &Settings, language: &str, project: Project<S>) -> El {
    let forced = language == "cmn-Hant";
    let checked = settings.bool(Field::Root("useIntlSite"));
    let label = tr(settings, "settings.use_intl_site");
    let row_ = super::setting("general-use-intl-row", "general-use-intl-label", &label)
        .child(ui::field::badge("general-use-intl-site-name", "www.pathofexile.com"));
    if forced {
        row_.child(super::switch_disabled("general-use-intl", checked))
    } else {
        row_.child(super::switch("general-use-intl", &label, checked, move |s: &mut S| {
            let checked = project(s).bool(Field::Root("useIntlSite"));
            project(s).set_bool(Field::Root("useIntlSite"), !checked);
        }))
    }
}

/// Font size: the design's stepper (`w-16` in the old template).
fn font_size_block<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    number_setting(
        settings,
        &tr(settings, "settings.font_size"),
        NumberField::new("general-font-size-input", Field::Root("fontSize"), Limit::Any),
        1.0,
        project,
    )
}

/// `restoreClipboard`.
fn restore_clipboard<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    switch_setting(
        settings,
        "general-restore-clipboard",
        &tr(settings, "settings.restore_clipboard"),
        Field::Root("restoreClipboard"),
        project,
    )
}

/// The `Client.txt` and game-config paths.
fn file_blocks<S: 'static>(settings: &Settings, project: Project<S>) -> Vec<El> {
    vec![
        file_setting(
            settings,
            "general-client-log",
            &tr(settings, "settings.poe_log_file"),
            Field::Root("clientLog"),
            project,
        ),
        file_setting(
            settings,
            "general-game-config",
            &tr(settings, "settings.poe_cfg_file"),
            Field::Root("gameConfig"),
            project,
        ),
    ]
}

/// The overlay-close behaviour boxes.
///
/// Upstream's "Background when the overlay is clickable" colour and its Transparent radio are
/// left out: Wraex draws no overlay dim, so the colour had no effect (and the radio could not
/// be turned off again). `overlayBackground` stays in the config as read.
fn overlay_options<S: 'static>(settings: &Settings, project: Project<S>) -> Vec<El> {
    let mut blocks = vec![
        switch_setting(
            settings,
            "general-overlay-background-close",
            &tr(settings, "settings.overlay_bg_focus_game"),
            Field::Root("overlayBackgroundClose"),
            project,
        ),
        switch_setting(
            settings,
            "general-attach-notification",
            &tr(settings, "settings.show_overlay_ready"),
            Field::Root("showAttachNotification"),
            project,
        ),
    ];
    if settings.game == GameId::Poe2 {
        blocks.push(switch_setting(
            settings,
            "general-overlay-always-close",
            &tr(settings, "settings.overlay_always_close"),
            Field::Root("overlayAlwaysClose"),
            project,
        ));
        blocks.push(switch_setting(
            settings,
            "general-hide-overlay-on-blur",
            &tr(settings, "settings.hide_overlay_on_blur"),
            Field::Root("hideOverlayOnBlur"),
            project,
        ));
        blocks.push(hint("general-hide-overlay-hint", &tr(settings, "settings.hide_overlay_on_blur_hint")));
    }
    blocks
}

/// The window title, with the "Restart required" badge after its row.
fn window_title_block<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    col().key("general-window-title").w_full().child(
        text_setting(
            settings,
            &tr(settings, "settings.window_title"),
            TextField::new("general-window-title-input", Field::Root("windowTitle"), Kind::Text),
            project,
        )
        .child(ui::field::badge("general-window-title-restart", "Restart required")),
    )
}

/// EE2's own boxes: Client.txt reading and the experimental features.
fn poe2_options<S: 'static>(settings: &Settings, project: Project<S>) -> Vec<El> {
    vec![
        section("general-experimental", "Experimental"),
        switch_setting(
            settings,
            "general-read-client-log",
            &tr(settings, "settings.read_client_log"),
            Field::Root("readClientLog"),
            project,
        ),
        hint("general-client-log-explain", &tr(settings, "settings.client_log_explain")),
        alphas_block(settings, project),
    ]
}

/// `enableAlphas` and, while it is on, the listed experimental features (`alphas`).
fn alphas_block<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let alphas_enabled = settings.bool(Field::Root("enableAlphas"));
    let mut alphas = col().key("general-alphas").w_full();
    alphas = alphas.child(switch_setting(
        settings,
        "general-enable-alphas",
        &tr(settings, "settings.enable_alphas"),
        Field::Root("enableAlphas"),
        project,
    ));
    if alphas_enabled {
        let library = has_library(settings);
        let label = tr(settings, "settings.alpha_library");
        alphas = alphas.child(row().key("general-library-alpha-row").w_full().child(super::switch_row(
            "general-library-alpha",
            "general-library-alpha-label",
            &label,
            library,
            move |s: &mut S| {
                let settings = project(s);
                let mut alphas: Vec<Value> = alphas_list(&settings.config).to_vec();
                if has_library(settings) {
                    alphas.retain(|alpha| !is_library(alpha));
                } else {
                    alphas.push(Value::String("library".to_owned()));
                }
                settings.set(Field::Root("alphas"), Value::Array(alphas));
            },
        )));
    }
    alphas
}

/// `config.alphas` (`AppConfig().alphas`), or the empty list.
fn alphas_list(config: &Value) -> &[Value] {
    match Field::Root("alphas").read(config) {
        Value::Array(alphas) => alphas,
        _ => &[],
    }
}

/// `alphas.includes('library')`
fn has_library(settings: &Settings) -> bool {
    alphas_list(&settings.config).iter().any(is_library)
}

/// Whether an `alphas` entry is the `'library'` flag.
fn is_library(alpha: &Value) -> bool {
    matches!(alpha, Value::String(value) if value == "library")
}

/// `preferredTradeSite`'s first option: the trade site the language's client uses
/// (`tradeUrl` in `settings.general`).
fn trade_url(language: &str, realm: &str) -> String {
    let host = match language {
        "ru" => "ru.pathofexile.com",
        "cmn-Hant" if realm == "pc-garena" => "pathofexile.tw",
        "ko" => "poe.kakaogames.com",
        "ja" => "jp.pathofexile.com",
        "de" => "de.pathofexile.com",
        "es" => "es.pathofexile.com",
        "pt" => "br.pathofexile.com",
        "fr" => "fr.pathofexile.com",
        _ => "www.pathofexile.com",
    };
    host.to_owned()
}

/// Open or close a `<select>`'s list.
fn toggle_select<S: 'static>(project: Project<S>, s: &mut S, key: &'static str) {
    let settings = project(s);
    settings.select_open = (settings.select_open != Some(key)).then_some(key);
    settings.recording = None;
}

/// `language`'s setter: a realm switch for Hant, and APT's `useIntlSite`.
fn pick_language(settings: &mut Settings, value: &str) {
    settings.set_string(Field::Root("language"), value);
    if value != "cmn-Hant" {
        settings.set_string(Field::Root("realm"), "pc-ggg");
    }
    if settings.game != GameId::Poe2 {
        let realm = settings.string(Field::Root("realm"));
        settings.set_bool(Field::Root("useIntlSite"), realm == "pc-ggg" && value == "cmn-Hant");
    }
    settings.select_open = None;
}

/// `realm`'s setter: APT's `useIntlSite` follows it.
fn pick_realm(settings: &mut Settings, value: &str) {
    settings.set_string(Field::Root("realm"), value);
    if settings.game != GameId::Poe2 {
        let language = settings.string(Field::Root("language"));
        settings.set_bool(Field::Root("useIntlSite"), value == "pc-ggg" && language == "cmn-Hant");
    }
}
