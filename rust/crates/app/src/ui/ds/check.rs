//! The check tile that starts a filter row (`docs/design/screens/03-map-check.html`).

use rune::{El, row};

use crate::theme::ds;
use crate::ui::icon;

/// A 22 pt rounded-square check tile: [`ds::green`]'s 18% tint with a green tick when
/// `checked`, `rgba(255,255,255,0.06)` with no mark otherwise.
///
/// The tile is drawn by its row, so it takes no press handler of its own; a caller that makes
/// it pressable wraps it in its own keyed button.
pub fn check_tile(checked: bool) -> El {
    let mut tile = row().size(22.0, 22.0).radius(6.0).center();
    tile = if checked { tile.fill(ds::green().alpha(0.18)) } else { tile.fill(ds::row_hover()) };
    if checked { tile.child(icon::check(11.0, ds::green())) } else { tile }
}
