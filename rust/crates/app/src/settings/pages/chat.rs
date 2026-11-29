//! `web/settings/chat.vue`: the chat commands, their Enter toggle and their hotkeys, one
//! block of design rows per command.

use rune::{El, row, text};
use wraex_core::js::json_value;
use wraex_core::widget::Command;

use crate::settings::hotkey::{HotkeyInput, Recording, hotkey_input};
use crate::settings::pages::{TextField, page, setting, switch_row, text_setting, tr};
use crate::settings::{Field, Project, Settings, commands_mut};
use crate::theme::ds;
use crate::ui::field::Kind;

pub fn view<S: 'static>(settings: &Settings, project: Project<S>) -> El {
    let mut root = page("page-chat");

    // Adding a command is the first thing on the page, so it stays reachable while the list
    // scrolls.
    root = root.child(
        row().key("chat-add-row").w_full().pb(6.0).child(
            row()
                .key("chat-add")
                .self_start()
                .px(10.0)
                .py(4.0)
                .radius(ds::RADIUS_CONTROL)
                .fill(ds::control_fill())
                .items_center()
                .gap(6.0)
                .focusable(true)
                .role("button")
                .label(tr(settings, "settings.chat_cmd_add"))
                .on_press(move |s: &mut S| {
                    let settings = project(s);
                    if let Some(commands) = commands_mut(&mut settings.config) {
                        commands.push(json_value(&Command { text: String::new(), hotkey: None, send: true }));
                    }
                    settings.seed_edits();
                })
                .child(
                    text(tr(settings, "settings.chat_cmd_add"))
                        .key("chat-add-label")
                        .font(ds::type_::BODY)
                        .color(ds::fg()),
                ),
        ),
    );

    let mut list = rune::col().key("chat-commands").w_full();
    for index in 0..settings.commands().len() {
        list = list.child(command_entry(settings, index, project));
    }
    root.child(list)
}

/// One command's block: its text, its Enter switch, its hotkey and Remove.
fn command_entry<S: 'static>(settings: &Settings, index: usize, project: Project<S>) -> El {
    let command = settings.command(index);
    let send = command.send();
    let hotkey = command.hotkey().map(str::to_owned);
    let mut entry = rune::col().key(format!("chat-command-{index}-block")).w_full();

    entry = entry.child(text_setting(
        settings,
        "Command",
        TextField::new(&format!("chat-command-{index}"), Field::Command(index, "text"), Kind::Text).width(360.0),
        project,
    ));
    entry = entry.child(switch_row(
        &format!("chat-command-{index}-send"),
        &format!("chat-command-{index}-send-label"),
        "Send command",
        send,
        move |s: &mut S| {
            let settings = project(s);
            settings.set_bool(Field::Command(index, "send"), !settings.bool(Field::Command(index, "send")));
        },
    ));

    let field = Field::Command(index, "hotkey");
    entry = entry.child(
        setting(&format!("chat-command-{index}-hotkey-row"), &format!("chat-command-{index}-hotkey-label"), "Hotkey")
            .child(hotkey_input(
                HotkeyInput {
                    key: &format!("chat-command-{index}-hotkey"),
                    value: hotkey.as_deref(),
                    placeholder: "Not set",
                    recording: super::hotkeys::is_recording(settings, field),
                },
                move |s: &mut S| {
                    let settings = project(s);
                    settings.recording = Some(Recording { field, required: false, no_mod_keys: false });
                    settings.select_open = None;
                },
            )),
    );

    entry.child(
        row().key(format!("chat-command-{index}-remove-row")).w_full().justify_end().py(4.0).child(
            row()
                .key(format!("chat-command-{index}-remove"))
                .px(8.0)
                .py(2.0)
                .radius(ds::RADIUS_CONTROL)
                .border(1.0, ds::border())
                .border_layout()
                .focusable(true)
                .role("button")
                .label(tr(settings, "Remove"))
                .on_press(move |s: &mut S| {
                    let settings = project(s);
                    if let Some(commands) = commands_mut(&mut settings.config)
                        && index < commands.len()
                    {
                        commands.remove(index);
                    }
                    settings.seed_edits();
                })
                .child(
                    text(tr(settings, "Remove"))
                        .key(format!("chat-command-{index}-remove-label"))
                        .font(ds::type_::BODY)
                        .color(ds::fg_secondary()),
                ),
        ),
    )
}
