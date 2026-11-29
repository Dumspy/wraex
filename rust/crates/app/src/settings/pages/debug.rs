//! `web/settings/debug.vue`: the log-keys toggle over the host's log tail.
//!
//! The app has no log buffer yet (logging comes with the tray/updater wiring), so the log
//! area is drawn empty where upstream prints `Host.logs`.

use rune::{El, col, text};

use crate::settings::pages::{page, switch_setting, tr};
use crate::settings::{Field, Project, Settings};
use crate::theme::ds;

pub fn view<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    page("page-debug")
        .h_full()
        .min_h(0.0)
        .child(switch_setting(
            settings,
            "debug-log-keys",
            &tr(settings, "settings.debug_hotkeys"),
            Field::Root("logKeys"),
            project,
        ))
        .child(col().key("debug-logs").w_full().grow(1.0).min_h(0.0).pt(10.0).child(
            text(String::new()).key("debug-logs-text").font(ds::type_::SMALL).color(ds::fg_muted()).by_line().grow(1.0),
        ))
}
