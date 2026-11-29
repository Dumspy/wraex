//! The frame an overlay widget draws over the game.
//!
//! `docs/design/screens/12-stopwatch.html`, `14-delve-grid.html` and `15-xp-tracker.html` put a
//! translucent card over the game, with a tighter shadow than a window's.

use rune::{El, col};

use crate::theme::ds;

/// An overlay widget's card: `rgba(28,28,31,0.88)`, a 1 pt outline, a 12 pt radius and the
/// mocks' `0 12px 30px rgba(0,0,0,0.5)` shadow, clipping what the caller puts in it.
///
/// The returned box is a column so the caller chooses its padding and gap; a horizontal widget
/// puts one row inside it. The mocks' smaller pills override the radius with [`rune::El::radius`].
pub fn overlay_card(key: &str) -> El {
    col()
        .key(key)
        .radius(ds::RADIUS_CARD)
        .fill(ds::surface_translucent())
        .border(1.0, ds::border())
        .border_layout()
        .clip_rounded(ds::RADIUS_CARD)
        .shadow(12.0, 30.0, ds::overlay_shadow())
}
