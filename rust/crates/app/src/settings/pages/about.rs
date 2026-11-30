//! `web/settings/about.vue`: the app's version, the update check's state and the links.
//!
//! The name and links are Wraex's own (the references' pages name their apps and issue
//! trackers); the layout follows `docs/design/screens/07-settings-about.html`.

use rune::tok::TextStyle;
use rune::{Align, Color, El, col, el, row, text};
use wraex_core::updates::{NoDownloadReason, UpdateInfo};

use crate::settings::pages::{caption, tr as t_key, tr_fmt};
use crate::settings::{Project, Settings};
use crate::theme::ds;

const RELEASES: &str = "https://github.com/Dumspy/wraex/releases";
const ISSUES: &str = "https://github.com/Dumspy/wraex/issues";

/// The brand mark's letter: `30/700` in white.
const MARK: TextStyle = TextStyle::new(30.0, 700.0).lh(36.0).features("'tnum' 1");

/// The app's name: `18/600`.
const NAME: TextStyle = TextStyle::new(18.0, 600.0).lh(24.0).features("'tnum' 1");

/// The banner and the link column's width (`420` in the mock).
const COLUMN: f32 = 420.0;

pub fn view<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let mut page = col().key("page-about").w_full().h_full().items_center().pt(24.0);
    page = page.child(brand(settings));

    // The update panel: gold while a restartable update waits, a neutral outline otherwise.
    let state = update_state(settings);
    let mut panel = row()
        .key("about-update")
        .w(COLUMN)
        .mt(20.0)
        .padding(14.0)
        .gap(14.0)
        .items_center()
        .radius(10.0)
        .fill(if state.restartable { ds::gold().alpha(0.08) } else { ds::control_fill() })
        .border(1.0, if state.restartable { ds::gold().alpha(0.3) } else { ds::border() })
        .border_layout();
    let mut copy = col()
        .key("about-update-lines")
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(state.first).key("about-update-name").font(ds::type_::BODY_MEDIUM).color(ds::fg()).truncate());
    copy = copy
        .child(text(state.second).key("about-update-state").font(ds::type_::BODY).color(ds::fg_secondary()).truncate());
    panel = panel.child(copy);
    if let Some(UpdateAction { key, label, run }) = state.action {
        panel = panel.child(
            row()
                .key("about-update-action")
                .px(12.0)
                .py(6.0)
                .radius(7.0)
                .fill(if state.restartable { ds::gold() } else { ds::segment_active() })
                .center_y()
                .focusable(true)
                .role("button")
                .label(label.clone())
                .on_press_tx(move |s: &mut S, tx: &mut rune::Tx| run(project(s), tx))
                .child(
                    text(label)
                        .key(key)
                        .font(if state.restartable { ds::type_::BODY_MEDIUM } else { ds::type_::BODY })
                        .color(if state.restartable { ds::surface() } else { ds::fg() }),
                ),
        );
    }
    page = page.child(panel);

    // The links, as rows with the site's name on the right.
    let mut link_column = col().key("about-links").w(COLUMN).mt(20.0);
    link_column = link_column.child(link_row::<S>(
        "about-release-notes",
        &t_key(settings, "app.release_notes"),
        "github.com",
        RELEASES,
    ));
    link_column =
        link_column.child(link_row::<S>("about-report-bug", &t_key(settings, "app.report_bug"), "github.com", ISSUES));
    let checked = match &settings.update {
        UpdateInfo::UpdateNotAvailable { checked_at } => {
            let now = crate::trade::now(settings.mode);
            Some(wraex_core::relative_time::to_relative_short(checked_at.cast_signed(), now.cast_signed()))
        }
        UpdateInfo::CheckingForUpdate => Some(t_key(settings, "updates.checking")),
        UpdateInfo::Error { .. } => Some(t_key(settings, "updates.error")),
        _ => None,
    };
    link_column = link_column.child(action_row::<S>(
        "about-check-now",
        "Check for updates",
        &checked.map_or_else(|| "Not checked yet".to_owned(), |when| format!("checked {when}")),
        project,
        check_now,
    ));
    page = page.child(link_column);

    page = page.child(el().grow(1.0));
    page.child(
        text("A Rust port of Awakened PoE Trade and Exiled Exchange 2")
            .key("about-credit")
            .font(ds::type_::CAPTION)
            .color(ds::fg_muted())
            .align(Align::Center),
    )
}

/// The brand tile, the app's name and its version.
fn brand(settings: &Settings) -> El {
    let version = env!("CARGO_PKG_VERSION");
    col()
        .key("about-brand")
        .items_center()
        .child(
            row()
                .key("about-icon")
                .size(64.0, 64.0)
                .radius(14.0)
                .fill(ds::brand())
                .center()
                .child(text("W").key("about-icon-mark").font(MARK).color(Color::WHITE)),
        )
        .child(
            col()
                .key("about-heading")
                .items_center()
                .pt(20.0)
                .gap(4.0)
                .child(text("Wraex").key("about-name").font(NAME).color(ds::fg()))
                .child(
                    text(tr_fmt(settings, "app.version", &[version]))
                        .key("about-version")
                        .font(ds::type_::BODY)
                        .color(ds::fg_secondary()),
                ),
        )
}

/// The action a state's button runs.
type Action = fn(&mut Settings, &mut rune::Tx);

/// The update panel's two lines, whether it is the gold "restartable" panel, and its button.
struct UpdateState {
    /// `updates.maybe_outdated` / `updates.latest` / `updates.available`.
    first: String,
    /// The check's state line.
    second: String,
    /// Whether the update can be restarted into (the gold panel).
    restartable: bool,
    /// The button, when the state offers one.
    action: Option<UpdateAction>,
}

/// The update panel's button: its label's element key, its label and what a press runs.
struct UpdateAction {
    key: &'static str,
    label: String,
    run: Action,
}

/// `info`: the two lines and the optional action (`about.vue`'s computed).
fn update_state(settings: &Settings) -> UpdateState {
    let check = t_key(settings, "updates.check_now");
    let downloads = t_key(settings, "updates.downloads_page");
    let check_action = Some(UpdateAction { key: "about-check-now-label", label: check, run: check_now });
    let downloads_action =
        || Some(UpdateAction { key: "about-downloads-label", label: downloads.clone(), run: open_downloads });
    match &settings.update {
        UpdateInfo::Initial => UpdateState {
            first: t_key(settings, "updates.maybe_outdated"),
            second: t_key(settings, "updates.never_checked"),
            restartable: false,
            action: check_action,
        },
        UpdateInfo::CheckingForUpdate => UpdateState {
            first: t_key(settings, "updates.checking"),
            second: t_key(settings, "please_wait"),
            restartable: false,
            action: None,
        },
        UpdateInfo::UpdateNotAvailable { checked_at } => {
            let now = crate::trade::now(settings.mode);
            let when = wraex_core::relative_time::to_relative_short(checked_at.cast_signed(), now.cast_signed());
            UpdateState {
                first: t_key(settings, "updates.latest"),
                second: tr_fmt(settings, "updates.last_checked", &[&when]),
                restartable: false,
                action: check_action,
            }
        }
        UpdateInfo::Error { .. } => UpdateState {
            first: t_key(settings, "updates.maybe_outdated"),
            second: t_key(settings, "updates.error"),
            restartable: false,
            action: downloads_action(),
        },
        // No reason means the launcher can install it: the app only has to restart.
        UpdateInfo::UpdateAvailable { version, no_download_reason: None } => UpdateState {
            first: tr_fmt(settings, "updates.available", &[version]),
            second: t_key(settings, "updates.installs_on_restart"),
            restartable: true,
            action: Some(UpdateAction {
                key: "about-restart-label",
                label: t_key(settings, "updates.restart_to_update"),
                run: restart_now,
            }),
        },
        UpdateInfo::UpdateAvailable { version, no_download_reason: Some(reason) } => UpdateState {
            first: tr_fmt(settings, "updates.available", &[version]),
            second: match reason {
                NoDownloadReason::NotSupported => t_key(settings, "updates.download_manually"),
                NoDownloadReason::DisabledByFlag => t_key(settings, "updates.download_disabled"),
            },
            restartable: false,
            action: downloads_action(),
        },
    }
}

/// `checkForUpdates`: [`UpdateInfo::CheckingForUpdate`] shows at once. A live window asks the
/// shell's worker (see [`Settings::begin_update_check`]); a scene's check lands in
/// [`Settings::poll`].
fn check_now(settings: &mut Settings, _tx: &mut rune::Tx) {
    settings.begin_update_check();
}

/// The "Restart to update" button and the footer's hint: the shell restarts through the
/// launcher, which installs the newer release ([`Settings::requests`]). A scene only sets the
/// flag.
pub const fn request_restart(settings: &mut Settings) {
    settings.requests.restart = true;
}

/// The panel's restart action, in the [`Action`] shape.
const fn restart_now(settings: &mut Settings, _tx: &mut rune::Tx) {
    request_restart(settings);
}

/// `openDownloadPage`: the Wraex releases page, for a copy that cannot restart into the update
/// itself (a failed check, a portable build, or `--no-updates`).
fn open_downloads(_settings: &mut Settings, tx: &mut rune::Tx) {
    if let Err(error) = tx.open_url(RELEASES) {
        wraex_platform::log!("could not open {RELEASES}: {error}");
    }
}

/// A link row: the label on the left, the site's name on the right, under a divider.
fn link_row<S: 'static>(key: &str, label: &str, value: &str, url: &'static str) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .h(38.0)
        .gap(12.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], ds::divider())
        .border_layout()
        .focusable(true)
        .role("link")
        .label(label.to_owned())
        .on_press_tx(move |_s: &mut S, tx: &mut rune::Tx| {
            if let Err(error) = tx.open_url(url) {
                wraex_platform::log!("could not open {url}: {error}");
            }
        })
        .child(text(label.to_owned()).key(format!("{key}-label")).font(ds::type_::BODY).grow(1.0).min_w(0.0))
        .child(caption(&format!("{key}-value"), value))
}

/// A row that runs a settings action when pressed (the "Check for updates" line).
fn action_row<S: 'static>(key: &str, label: &str, value: &str, project: Project<S>, run: Action) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .h(38.0)
        .gap(12.0)
        .items_center()
        .focusable(true)
        .role("button")
        .label(label.to_owned())
        .on_press_tx(move |s: &mut S, tx: &mut rune::Tx| run(project(s), tx))
        .child(text(label.to_owned()).key(format!("{key}-label")).font(ds::type_::BODY).grow(1.0).min_w(0.0))
        .child(caption(&format!("{key}-value"), value))
}
