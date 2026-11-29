//! `UnidentifiedResolver.vue`: the picker that asks which unique an unidentified one is.
//!
//! Upstream draws it in the price check's body, above `CheckedItem.vue` and only while that
//! component's `show` is false: an unidentified unique whose base type several uniques use has
//! no filters to price until one is picked. The design has no mock for it, so the note and the
//! grid are built from the card body's tokens (`docs/design/README.md`) and the item search's
//! unique rows.
//!
//! Shared with PoE2, which ports the same component later: the caller supplies the note, its
//! own candidates and what a press does with one.

use std::rc::Rc;

use rune::{El, col, row, text};
use wraex_core::GameId;

use crate::theme::ds;
use crate::ui::art;

/// A candidate's art size: the reference's `w-12`.
const ART: f32 = 48.0;

/// One unique a base type can be: what the grid draws and what a press picks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// `match.name`.
    pub name: String,
    /// `match.icon`, an item's art on the game's CDN.
    pub icon: String,
}

impl Candidate {
    pub fn new(name: impl Into<String>, icon: impl Into<String>) -> Self {
        Self { name: name.into(), icon: icon.into() }
    }
}

/// The resolver: the note naming the base type, then the candidates in a two-column grid.
///
/// `note` is the caller's `item.identification` text with the base type filled in (the game's
/// own translation table); `on_pick` takes the candidate's position in `candidates`.
pub fn unique_picker<S: 'static>(
    base: &str,
    note: &str,
    candidates: &[Candidate],
    game: GameId,
    on_pick: impl Fn(&mut S, usize) + 'static,
) -> El {
    let on_pick = Rc::new(on_pick);
    let mut grid = col().key("unique-picker-grid").w_full().equal_columns(2).gap(8.0);
    for (index, candidate) in candidates.iter().enumerate() {
        let pick = Rc::clone(&on_pick);
        grid = grid.child(
            row()
                .key(format!("unique-picker-{index}"))
                .gap(12.0)
                .padding(8.0)
                .min_w(0.0)
                .items_center()
                .radius(ds::RADIUS_CONTROL)
                .fill(ds::control_fill())
                .hover(ds::row_hover())
                .focusable(true)
                .role("button")
                .label(candidate.name.clone())
                .on_press(move |s: &mut S| pick(s, index))
                .child(candidate_art(game, &candidate.icon))
                .child(
                    text(candidate.name.clone())
                        .key(format!("unique-picker-{index}-name"))
                        .font(ds::type_::BODY)
                        .color(ds::fg())
                        .truncate(),
                ),
        );
    }
    col()
        .key("unique-picker")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(16.0)
        .gap(12.0)
        .child(
            text(note)
                .key("unique-picker-note")
                .w_full()
                .wrap()
                .px(8.0)
                .py(4.0)
                .radius(ds::RADIUS_CONTROL)
                .fill(ds::control_fill())
                .font(ds::type_::BODY)
                .color(ds::fg_secondary()),
        )
        .child(grid.role("group").label(format!("Uniques using {base}")))
}

/// A candidate's art. `UiItemImg.vue` draws `404.png` for an item the data has no icon for
/// (EE2's empty icon and `%NOT_FOUND%`), so the shared picker keeps that fallback for both games.
fn candidate_art(game: GameId, icon: &str) -> El {
    let size = (ART, ART);
    if icon.is_empty() || icon == "%NOT_FOUND%" {
        art::local_sized(game, "404.png", size)
    } else {
        art::cdn(game, icon, size)
    }
}
