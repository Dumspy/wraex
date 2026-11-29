//! `UnknownModifier.vue`: a modifier the parser did not recognize (`item.unknownModifiers`).
//!
//! The redesign draws it in the stat rows' shape, with the warning tile in
//! [`ds::orange`](crate::theme::ds::orange) instead of a check.

use rune::{El, col, row, text};
use wraex_poe1::parser::item::UnknownModifier;

use crate::poe1::i18n;
use crate::theme::ds;
use crate::ui::{self, icon};

/// `UnknownModifier.vue`.
pub fn view(key: &str, stat: &UnknownModifier) -> El {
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
}
