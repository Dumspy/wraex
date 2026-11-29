//! `UnknownModifier.vue`: a modifier the parser did not recognize, with the button that
//! reloads the trade site's data (`fallback/ReloadTradeData.vue`).
//!
//! The redesign draws it in the stat rows' shape, with the warning tile in
//! [`ds::orange`](crate::theme::ds::orange) instead of a check.

use rune::{El, col, row, text};
use wraex_poe2::parser::item::UnknownModifier;

use crate::poe2::i18n;
use crate::poe2::price_check::view::Project;
use crate::theme::ds;
use crate::ui::{self, icon};

/// `UnknownModifier.vue`.
pub fn view<S: 'static>(key: &str, stat: &UnknownModifier, _item_text: &str, _project: Project<S>) -> El {
    row()
        .key(key)
        .w_full()
        .px(6.0)
        .py(5.0)
        .gap(8.0)
        .items_start()
        .radius(ds::RADIUS_ROW)
        .border_sides([0.0, 0.0, 1.0, 0.0], ds::divider())
        .border_layout()
        .child(
            row()
                .key(format!("{key}-icon"))
                .size(22.0, 22.0)
                .radius(6.0)
                .center()
                .shrink()
                .fill(ds::orange_tint())
                .child(icon::warning(11.0, ds::orange())),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    ui::item_modifier_text_colored(&format!("{key}-text"), &stat.text, None, ds::type_::BODY, ds::fg())
                        .truncate(),
                )
                .child(
                    row()
                        .key(format!("{key}-reason"))
                        .items_center()
                        .gap(4.0)
                        .child(
                            text(format!("{} —", i18n::t(stat.kind.as_str())))
                                .key(format!("{key}-type"))
                                .font(ds::type_::SMALL)
                                .color(ds::fg_muted()),
                        )
                        .child(
                            text(i18n::t("Not recognized modifier"))
                                .key(format!("{key}-unrecognized"))
                                .font(ds::type_::SMALL)
                                .color(ds::orange()),
                        ),
                ),
        )
        .child(reload_trade_data::<S>(&format!("{key}-reload")))
}

/// `ReloadTradeData.vue`'s first state: the button that asks for the trade site's data
/// again.
///
/// The app loads that data once per run (`price_check::data`), so the button is drawn
/// where the reference has it but cannot refresh it yet — its label wraps in the narrow
/// column the row leaves it, as the reference's does.
fn reload_trade_data<S: 'static>(key: &str) -> El {
    let label = i18n::t("Reload fallback data");
    col().key(key.to_owned()).w(68.0).mx(4.0).my(4.0).child(
        row()
            .key(format!("{key}-button"))
            .w_full()
            .px(6.0)
            .py(4.0)
            .justify_center()
            .radius(ds::RADIUS_KEYCAP)
            .fill(ds::keycap())
            .focusable(true)
            .role("button")
            .label(label.clone())
            .on_press(|_: &mut S| {})
            .child(
                text(label).key(format!("{key}-label")).font(ds::type_::SMALL).color(ds::fg_secondary()).w(60.0).wrap(),
            ),
    )
}
