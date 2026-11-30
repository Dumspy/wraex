//! The settings window's frame (`docs/design/screens/05-settings-general.html`): one card
//! holding the sidebar, the selected page and the Save/Cancel footer.
//!
//! Save and Cancel are real keys as well as footer buttons: Escape closes the window the way
//! the close button does (a live shell re-reads the file it saved last), and Ctrl S writes the
//! working copy through [`Settings::save`]. A hotkey that is capturing keys hears Escape first,
//! so it records it as a hotkey instead of closing the window.

use rune::tok::TextStyle;
use rune::{Cx, El, Key, KeyEvent, col, el, row, text};
use wraex_core::GameId;
use wraex_core::updates::UpdateInfo;

use crate::settings::hotkey;
use crate::settings::pages::about;
use crate::settings::{Page, Project, Settings, t};
use crate::theme::ds;
use crate::trade::Mode;
use crate::ui::ds::{Hint, card, footer, list_row};

/// The sidebar's width (`216`, docs/design).
const SIDEBAR: f32 = 216.0;

/// A nav item's height (`30`).
const NAV_ROW: f32 = 30.0;

/// The nav's own title: `14/600`.
const TITLE: TextStyle = TextStyle::new(14.0, 600.0).lh(18.0).features("'tnum' 1");

/// A page's title: `16/600`.
const PAGE_TITLE: TextStyle = TextStyle::new(16.0, 600.0).lh(22.0).features("'tnum' 1");

/// The settings window: the card's sidebar, the page under it and the footer.
pub fn view<S: 'static>(settings: &Settings, cx: &mut Cx<S>, project: Project<S>) -> El {
    if !settings.open {
        return el().key("settings");
    }
    cx.foreground(ds::fg());

    let body = row()
        .key("settings-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(menu(settings, project))
        .child(content(settings, project));

    let frame = card("settings-window")
        .w(crate::settings::WIDTH - 20.0)
        .h(crate::settings::HEIGHT - 20.0)
        .child(body)
        .child(footer_bar(settings, project));

    // The window's own keys: Escape closes, Ctrl S saves, and About's Enter restarts into an
    // available update. They sit on the scene's root, so they work with nothing focused as well
    // as from a control; a field that is recording a hotkey keeps Escape, which the release
    // recorder hears instead.
    let root = col().key("settings").w_full().h_full();
    // A live window floats over the game: it paints no backdrop and sits at the top centre,
    // where upstream put it. A scene centres the card on the backdrop for the screenshots.
    let root = match settings.mode {
        Mode::Live => root.items_center(),
        Mode::Replay => root.center().fill(ds::backdrop()),
    };
    root.on_key(move |s: &mut S, event: &KeyEvent, _tx: &mut rune::Tx| {
        let settings = project(s);
        if settings.recording.is_some() {
            return false;
        }
        if event.key == Key::Escape {
            settings.cancel();
            return true;
        }
        if event.key == Key::Enter && settings.page == Page::About && restartable_version(&settings.update).is_some() {
            about::request_restart(settings);
            return true;
        }
        if event.is_command('s')
            || ((event.mods.ctrl || event.mods.cmd)
                && matches!(&event.key, Key::Text(text) if text.eq_ignore_ascii_case("s")))
        {
            if let Err(error) = settings.save() {
                settings.save_error = Some(format!("Save failed: {error}"));
            }
            return true;
        }
        false
    })
    .on_key_up(move |s: &mut S, event: &KeyEvent, tx: &mut rune::Tx| {
        // A hotkey that is capturing keys hears the release, Escape included.
        if hotkey::record(project(s), event, tx.physical_key()) {
            return true;
        }
        // About's hint names ↵; a release reaches the root even with nothing focused.
        let settings = project(s);
        if event.key == Key::Enter && settings.page == Page::About && restartable_version(&settings.update).is_some() {
            about::request_restart(settings);
            return true;
        }
        false
    })
    .child(frame)
}

/// The sidebar: the title, the page groups with their dividers and the Quit row.
fn menu<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let mut column = col()
        .key("settings-menu")
        .w(SIDEBAR)
        .h_full()
        .fill(ds::footer())
        .border_sides([0.0, 1.0, 0.0, 0.0], ds::divider())
        .border_layout()
        .px(8.0)
        .py(12.0)
        .gap(2.0);

    column = column.child(
        row()
            .key("settings-menu-title")
            .w_full()
            .px(10.0)
            .pt(4.0)
            .pb(10.0)
            .child(text("Settings").key("settings-menu-title-text").font(TITLE).color(ds::fg())),
    );

    let groups = menu_groups(settings.game);
    for (group, (heading, pages)) in groups.into_iter().enumerate() {
        if group > 0 {
            column = column.child(
                row().key(format!("settings-menu-separator-{group}")).h(1.0).mx(10.0).my(6.0).fill(ds::divider()),
            );
        }
        if let Some(heading) = heading {
            column = column.child(
                row()
                    .key(format!("settings-menu-heading-{group}"))
                    .w_full()
                    .px(10.0)
                    .pt(4.0)
                    .pb(2.0)
                    .child(text(heading).font(ds::type_::SMALL).color(ds::fg_muted())),
            );
        }
        for page in pages.iter().copied() {
            column = column.child(nav_item(settings, page, project));
        }
    }

    // `App.quit`: the tray's Quit action. A live window hands it to the shell, a plain quit; a
    // scene quits at once.
    column.child(el().grow(1.0)).child(
        list_row("settings-quit", false)
            .h(NAV_ROW)
            .px(10.0)
            .gap(8.0)
            .focusable(true)
            .role("button")
            .label("Quit Wraex")
            .on_press_tx(move |s: &mut S, tx: &mut rune::Tx| {
                let settings = project(s);
                match settings.mode {
                    Mode::Live => settings.requests.quit = true,
                    Mode::Replay => tx.quit(),
                }
            })
            .child(text("Quit Wraex").key("settings-quit-label").font(ds::type_::BODY).color(ds::fg_secondary())),
    )
}

/// The menu's groups with the design's heading, in order: Hotkeys and Chat, General, the
/// checks, League mechanics (Ultimatum), Leveling, then Debug and About.
fn menu_groups(game: GameId) -> Vec<(Option<&'static str>, Vec<Page>)> {
    Page::MENU
        .iter()
        .zip(Page::MENU_HEADINGS)
        .map(|(pages, heading)| {
            let pages = pages.iter().copied().filter(|page| page.applies_to(game)).collect::<Vec<Page>>();
            (heading, pages)
        })
        .filter(|(_, pages)| !pages.is_empty())
        .collect()
}

/// One nav item: a selected row for the page on screen.
fn nav_item<S: 'static>(settings: &Settings, page: Page, project: Project<S>) -> El {
    let active = settings.page == page;
    let label = t(settings.game, page.title_key());
    list_row(&format!("settings-menu-{}", page.slug()), active)
        .h(NAV_ROW)
        .px(10.0)
        .gap(8.0)
        .focusable(true)
        .role("button")
        .a11y_value(if active { "selected" } else { "not selected" })
        .label(label.clone())
        .on_press(move |s: &mut S| project(s).open_page(page))
        .child(
            text(label)
                .key(format!("settings-menu-{}-label", page.slug()))
                .font(ds::type_::BODY)
                .color(if active { ds::fg() } else { ds::fg_secondary() })
                .truncate(),
        )
}

/// The content column: the page title with its hint, then the scrolling page.
fn content<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let mut heading = row().key("settings-page-title-row").w_full().gap(10.0).items_center().mb(12.0).child(
        text(t(settings.game, settings.page.title_key())).key("settings-page-title").font(PAGE_TITLE).color(ds::fg()),
    );
    if let Some(hint) = page_hint(settings) {
        heading = heading.child(text(hint).key("settings-page-hint").font(ds::type_::BODY).color(ds::fg_muted()));
    }
    col().key("settings-content").grow(1.0).min_w(0.0).min_h(0.0).px(24.0).pt(16.0).pb(16.0).child(heading).child(
        col()
            .key("settings-page-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(rune::ScrollSpec { stick_bottom: false })
            .child(crate::settings::pages::view(settings, project)),
    )
}

/// The muted note after a page's title, where the design gives one.
const fn page_hint(settings: &Settings) -> Option<&'static str> {
    match settings.page {
        Page::Hotkeys => Some("Backspace clears a hotkey"),
        _ => None,
    }
}

/// The footer: the page's status on the left, Cancel and Save on the right, and on About the
/// restart hint while a restartable update waits.
fn footer_bar<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let restartable = restartable_version(&settings.update);
    let status = footer_status(settings, restartable.as_deref());
    let hints = if settings.page == Page::About && restartable.is_some() {
        vec![Hint::new("settings-restart", "Restart to update", "↵", true, move |s: &mut S| {
            about::request_restart(project(s));
        })]
    } else {
        vec![
            Hint::new("settings-cancel", "Cancel", "Esc", false, move |s: &mut S| project(s).cancel()),
            Hint::new("settings-save", "Save", "Ctrl S", true, move |s: &mut S| {
                if let Err(error) = project(s).save() {
                    project(s).save_error = Some(format!("Save failed: {error}"));
                }
            }),
        ]
    };
    footer("settings-footer", status, hints)
}

/// The version of an update the About page can restart into: a newer release with no
/// [`wraex_core::updates::NoDownloadReason`], because the app runs under the launcher.
fn restartable_version(update: &UpdateInfo) -> Option<String> {
    match update {
        UpdateInfo::UpdateAvailable { version, no_download_reason: None } => Some(version.clone()),
        _ => None,
    }
}

/// The footer's left text: the hotkeys instruction, the About update state, else whether the
/// working copy differs from the saved config.
fn footer_status(settings: &Settings, restartable: Option<&str>) -> Option<El> {
    if let Some(error) = &settings.save_error {
        return Some(text(error.clone()).key("settings-status").font(ds::type_::BODY).color(ds::red()));
    }
    let message: Option<String> = match settings.page {
        Page::Hotkeys => Some("Click a shortcut, then press the new keys".to_owned()),
        Page::About => restartable.map_or_else(
            || {
                Some(match &settings.update {
                    UpdateInfo::CheckingForUpdate => "Checking for updates".to_owned(),
                    UpdateInfo::Error { .. } => "The update check failed".to_owned(),
                    UpdateInfo::UpdateNotAvailable { .. } => "Up to date".to_owned(),
                    _ => "Not checked for updates yet".to_owned(),
                })
            },
            |version| Some(format!("{} → {version} available", env!("CARGO_PKG_VERSION"))),
        ),
        _ if settings.config != settings.saved => Some("Unsaved changes".to_owned()),
        _ => None,
    };
    message.map(|message| text(message).key("settings-status").font(ds::type_::BODY).color(ds::fg_secondary()))
}
