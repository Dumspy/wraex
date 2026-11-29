//! A card header whose title and subtitle are the caller's own elements, for the screens
//! whose header is interactive (the price check's item name toggles the search accuracy).

use rune::{El, col, row};

use crate::theme::ds;

/// [`crate::ui::ds::card_header`] with slots instead of strings: the same 56 pt bar, 10 pt
/// gap and `0 12 0 14` padding over a bottom divider.
///
/// `title` and `subtitle` are the caller's elements (a pressable name, a corruption chip),
/// `icon` the item's art and `trailing` the header's controls. Every part is optional.
pub fn card_header_slots(key: &str, icon: Option<El>, title: El, subtitle: Option<El>, trailing: Option<El>) -> El {
    let mut bar = row()
        .key(key)
        .h(56.0)
        .pl(14.0)
        .pr(12.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], ds::divider());
    if let Some(icon) = icon {
        bar = bar.child(icon);
    }
    let mut titles = col().grow(1.0).min_w(0.0).child(title);
    if let Some(subtitle) = subtitle {
        titles = titles.child(subtitle);
    }
    bar = bar.child(titles);
    if let Some(trailing) = trailing {
        bar = bar.child(trailing);
    }
    bar
}
