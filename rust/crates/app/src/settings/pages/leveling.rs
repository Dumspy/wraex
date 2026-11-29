//! `ref/ee2/renderer/src/web/leveling/settings-leveling.vue`: EE2's Leveling page.
//!
//! It repeats the general page's `Client.txt` fields (EE2 has them on both pages) and adds the
//! experience tracker's `showExp` switch with its two explanatory paragraphs. The
//! `PoE-Leveling-Guide` link is drawn as plain text: the settings pages have no external-link
//! control yet (EE2 opens it with `shell.openExternal`).

use rune::{El, text};

use crate::settings::pages::{file_setting, hint, page, section, switch_setting, tr};
use crate::settings::{Field, Project, Settings};
use crate::theme::ds;

pub fn view<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let mut page = page("page-leveling");

    page = page.child(
        text(tr(settings, "leveling.enable_read_client_logs"))
            .key("leveling-enable-read-client-logs")
            .font(ds::type_::BODY)
            .color(ds::fg_secondary())
            .pb(10.0)
            .wrap(),
    );

    page = page.child(file_setting(
        settings,
        "leveling-client-log",
        &tr(settings, "settings.poe_log_file"),
        Field::Root("clientLog"),
        project,
    ));
    page = page.child(switch_setting(
        settings,
        "leveling-read-client-log",
        &tr(settings, "settings.read_client_log"),
        Field::Root("readClientLog"),
        project,
    ));
    page = page.child(hint("leveling-client-log-explain", &tr(settings, "settings.client_log_explain")));

    page = page.child(section("leveling-exp-tracking-section", &tr(settings, "leveling.exp_tracking")));
    page = page.child(
        text(tr(settings, "leveling.exp_tracking_help_tldr"))
            .key("leveling-exp-tracking-tldr")
            .font(ds::type_::BODY)
            .color(ds::fg_secondary())
            .pb(6.0)
            .wrap(),
    );
    page = page.child(hint("leveling-exp-tracking-help", &tr(settings, "leveling.exp_tracking_help")));
    page = page
        .child(hint("leveling-exp-inspire", &format!("{}PoE-Leveling-Guide", tr(settings, "leveling.exp_inspire"))));
    page = page.child(switch_setting(
        settings,
        "leveling-show-exp",
        &tr(settings, "leveling.show_exp"),
        Field::Widget("experience-tracker", "showExp"),
        project,
    ));
    page.child(hint("leveling-exp-astrict", &tr(settings, "leveling.exp_astrict")))
}
