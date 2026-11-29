//! The list pieces: a section heading, a row and the icon tile that starts one
//! (`docs/design/screens/02-item-check.html`, `08-widget-menu.html`).

use rune::{El, row, text};

use crate::theme::ds;

/// The muted 12 pt heading above a group ("Look up", "Widgets", "Appearance"): 12/500 in
/// [`ds::fg_muted`], with the mock's `6 8 4` padding.
pub fn section_label(label: &str) -> El {
    row().pl(8.0).pr(8.0).pt(6.0).pb(4.0).child(text(label).font(ds::type_::LABEL).color(ds::fg_muted()))
}

/// A list row's base: 32 pt tall, `0 8` padding, a 7 pt radius and the hover/selected fill.
///
/// The caller adds the row's children. Rune's `.hover` draws the fill while the pointer is
/// over it; `selected` keeps the same `rgba(255,255,255,0.06)` on at rest. A menu row is the
/// same builder with `.h(36.0)` (the mocks' taller menus).
pub fn list_row(key: &str, selected: bool) -> El {
    let row = row().key(key).h(32.0).px(8.0).gap(10.0).items_center().radius(ds::RADIUS_ROW).hover(ds::row_hover());
    if selected { row.fill(ds::row_hover()) } else { row }
}

/// A 22 pt rounded-square badge with a short label (`W`, `DB`, `CE`, `$`, `XP`): the mock's
/// `rgba(255,255,255,0.06)` fill, 5 pt radius and 11/600 secondary letter.
pub fn icon_tile(label: &str) -> El {
    row()
        .size(22.0, 22.0)
        .radius(5.0)
        .fill(ds::row_hover())
        .center()
        .child(text(label).font(ds::type_::TILE).color(ds::fg_secondary()))
}
