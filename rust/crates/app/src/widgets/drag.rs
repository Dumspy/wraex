//! Dragging a widget's card, the way a window is moved.
//!
//! A card's anchor is its position, stored as percentages of the overlay plus the `pos` that
//! picks which corner (or edge) of the card the percentages name. Dragging changes the card's
//! top-left by the pointer's travel, clamps it inside the overlay and snaps it to the overlay's
//! edges and centre; [`dragged_anchor`] then picks the `pos` and percentages that put the card
//! back at that top-left.
//!
//! [`card_left_top`] is the same placement the shell draws a card with
//! (`crate::shell::App::cards_for`' `anchored_offset`), on `f32`, so the round trip
//! `card_left_top(dragged_anchor(..))` is the card staying where the pointer left it.

/// How close a card's edge or centre has to be to the overlay's for a drag to snap to it.
pub const SNAP: f32 = 8.0;

/// Where a card at `anchor` sits in the overlay, in points from the card's top-left.
///
/// The `x`/`y` percentages with the `translate` `pos` picks (`tl` none, `tc` half the card to
/// the left, `br` all of it, ...), clamped so the whole card stays inside the overlay.
pub fn card_left_top(pos: &str, anchor: (f32, f32), card: (f32, f32), overlay: (f32, f32)) -> (f32, f32) {
    let (width, height) = card;
    let x = overlay.0 * anchor.0 / 100.0;
    let y = overlay.1 * anchor.1 / 100.0;
    let left = match pos.chars().nth(1) {
        Some('c') => x - width / 2.0,
        Some('r') => x - width,
        _ => x,
    };
    let top = match pos.chars().next() {
        Some('c') => y - height / 2.0,
        Some('b') => y - height,
        _ => y,
    };
    let clamp = |value: f32, limit: f32| value.clamp(0.0, limit.max(0.0));
    (clamp(left, overlay.0 - width), clamp(top, overlay.1 - height))
}

/// The anchor a card dragged from `start_left_top` by `delta` should have: the clamped and
/// snapped top-left, then the `pos` and percentages that place the card back there.
pub fn dragged_anchor(
    start_left_top: (f32, f32),
    delta: (f32, f32),
    card: (f32, f32),
    overlay: (f32, f32),
) -> (String, f32, f32) {
    let (width, height) = card;
    let (overlay_width, overlay_height) = overlay;
    let left = snap((start_left_top.0 + delta.0).clamp(0.0, (overlay_width - width).max(0.0)), width, overlay_width);
    let top = snap((start_left_top.1 + delta.1).clamp(0.0, (overlay_height - height).max(0.0)), height, overlay_height);
    let (column, x) = third(left, width, overlay_width);
    let (row, y) = third(top, height, overlay_height);
    let row = match row {
        0 => 't',
        2 => 'b',
        _ => 'c',
    };
    let column = match column {
        0 => 'l',
        2 => 'r',
        _ => 'c',
    };
    let pos = format!("{row}{column}");
    (pos, x, y)
}

/// The snapped `left`/`top`: the overlay's near edge, its far edge or its centre when the card
/// is within [`SNAP`] points of one.
fn snap(value: f32, card: f32, overlay: f32) -> f32 {
    if value <= SNAP {
        0.0
    } else if value + card >= overlay - SNAP {
        (overlay - card).max(0.0)
    } else if (value + card / 2.0 - overlay / 2.0).abs() <= SNAP {
        overlay / 2.0 - card / 2.0
    } else {
        value
    }
}

/// Which third of the overlay the card's centre is in (`0` near, `1` middle, `2` far) and the
/// percentage the `pos` that goes with it stores.
fn third(start: f32, card: f32, overlay: f32) -> (usize, f32) {
    if !overlay.is_finite() || overlay <= 0.0 {
        return (1, 0.0);
    }
    let centre = start + card / 2.0;
    let (index, point) = if centre < overlay / 3.0 {
        (0, start)
    } else if centre > overlay * 2.0 / 3.0 {
        (2, start + card)
    } else {
        (1, centre)
    };
    (index, point / overlay * 100.0)
}

#[cfg(test)]
mod tests {
    use super::{SNAP, card_left_top, dragged_anchor, snap, third};

    /// A plain move picks the middle anchor: the card is far from every edge and the centre.
    #[test]
    fn a_plain_move_keeps_the_middle_anchor() {
        let card = (200.0, 100.0);
        let overlay = (1600.0, 1200.0);
        let (pos, x, y) = dragged_anchor((500.0, 400.0), (100.0, 50.0), card, overlay);
        assert_eq!(pos, "cc");
        assert!((x - 43.75).abs() < 1e-4, "{x}");
        assert!((y - 41.666_67).abs() < 1e-4, "{y}");
        let (left, top) = card_left_top(&pos, (x, y), card, overlay);
        assert!((left - 600.0).abs() < 1e-3 && (top - 450.0).abs() < 1e-3, "{left}, {top}");
    }

    /// A drag past an edge clamps the card inside the overlay; the anchor names the near side.
    #[test]
    fn a_drag_clamps_at_each_edge() {
        let card = (200.0, 100.0);
        let overlay = (1600.0, 1200.0);
        let left = dragged_anchor((500.0, 400.0), (-900.0, 0.0), card, overlay);
        assert_eq!(left.0, "cl", "the left edge is the overlay's");
        assert!((left.1).abs() < 1e-4, "{left:?}");
        let top = dragged_anchor((500.0, 400.0), (0.0, -900.0), card, overlay);
        assert_eq!(top.0, "tc", "the top edge is the overlay's");
        assert!((top.2).abs() < 1e-4, "{top:?}");
        let right = dragged_anchor((500.0, 400.0), (2000.0, 0.0), card, overlay);
        assert_eq!(right.0, "cr");
        assert!((right.1 - 100.0).abs() < 1e-4, "{right:?}");
        let bottom = dragged_anchor((500.0, 400.0), (0.0, 2000.0), card, overlay);
        assert_eq!(bottom.0, "bc");
        assert!((bottom.2 - 100.0).abs() < 1e-4, "{bottom:?}");
        for (pos, x, y) in [left, top, right, bottom] {
            let (left, top) = card_left_top(&pos, (x, y), card, overlay);
            assert!(left >= 0.0 && top >= 0.0, "{pos}: {left}, {top}");
        }
    }

    /// Within [`SNAP`] of an edge the card snaps to it, not just where the pointer ended.
    #[test]
    fn a_drag_snaps_to_the_edges_and_centre() {
        let card = (200.0, 100.0);
        let overlay = (1600.0, 1200.0);
        // Six points from the left: snap to 0.
        let (pos, x, _) = dragged_anchor((100.0, 400.0), (-94.0, 0.0), card, overlay);
        assert_eq!((pos.as_str(), card_left_top(&pos, (x, 0.0), card, overlay).0), ("cl", 0.0));
        // Six points from the right edge of the card to the overlay's: snap to 1400.
        let (pos, x, _) = dragged_anchor((100.0, 400.0), (1294.0, 0.0), card, overlay);
        assert_eq!((pos.as_str(), card_left_top(&pos, (x, 0.0), card, overlay).0), ("cr", 1400.0));
        // Six points from the centre: snap the card's centre onto the overlay's.
        let (pos, x, _) = dragged_anchor((100.0, 400.0), (606.0, 0.0), card, overlay);
        assert_eq!((pos.as_str(), card_left_top(&pos, (x, 0.0), card, overlay).0), ("cc", 700.0));
        // The same vertically.
        let (pos, _, y) = dragged_anchor((500.0, 100.0), (0.0, -94.0), card, overlay);
        assert_eq!((pos.as_str(), card_left_top(&pos, (0.0, y), card, overlay).1), ("tc", 0.0));
        let (pos, _, y) = dragged_anchor((500.0, 100.0), (0.0, 1094.0), card, overlay);
        assert_eq!((pos.as_str(), card_left_top(&pos, (0.0, y), card, overlay).1), ("bc", 1100.0));
        let (pos, _, y) = dragged_anchor((500.0, 100.0), (0.0, 456.0), card, overlay);
        assert_eq!((pos.as_str(), card_left_top(&pos, (0.0, y), card, overlay).1), ("cc", 550.0));
    }

    /// Outside the snap distance nothing moves beyond the clamp.
    #[test]
    fn a_drag_just_outside_the_snap_distance_keeps_its_place() {
        let close = |got: f32, want: f32| assert!((got - want).abs() < 1e-4, "{got} != {want}");
        close(snap(SNAP + 1.0, 200.0, 1600.0), SNAP + 1.0);
        close(snap(SNAP, 200.0, 1600.0), 0.0);
        close(snap(1600.0 - 200.0 - SNAP, 200.0, 1600.0), 1400.0);
        close(snap(1600.0 - 200.0 - SNAP - 1.0, 200.0, 1600.0), 1600.0 - 200.0 - SNAP - 1.0);
    }

    /// The anchor names the third the card's centre is in, horizontally and vertically.
    #[test]
    fn the_anchor_names_the_third_the_card_is_in() {
        let card = (90.0, 90.0);
        let overlay = (900.0, 900.0);
        let anchor = |left: f32, top: f32| dragged_anchor((left, top), (0.0, 0.0), card, overlay).0;
        assert_eq!(anchor(0.0, 0.0), "tl", "centre 45 is in the first third");
        assert_eq!(anchor(100.0, 100.0), "tl", "centre 145 is still short of 300");
        assert_eq!(anchor(300.0, 300.0), "cc", "centre 345 is in the middle third");
        assert_eq!(anchor(500.0, 500.0), "cc");
        assert_eq!(anchor(720.0, 720.0), "br", "centre 765 is past 600");
        assert_eq!(anchor(810.0, 810.0), "br", "clamped to 810, centre 855");
        // The middle anchor stores the centre, the near one the near edge, the far one the far
        // edge: `card_left_top` reads every one of them back.
        for (left, top) in [(0.0, 0.0), (300.0, 300.0), (720.0, 720.0)] {
            let (pos, x, y) = dragged_anchor((left, top), (0.0, 0.0), card, overlay);
            let (back_left, back_top) = card_left_top(&pos, (x, y), card, overlay);
            assert!((back_left - left).abs() < 1e-3 && (back_top - top).abs() < 1e-3, "{pos} {left},{top}");
        }
    }

    /// The percentages and `pos` `dragged_anchor` writes place the card exactly where the
    /// clamped, snapped drag put it.
    #[test]
    fn the_anchor_round_trips_through_the_cards_placement() {
        let card = (293.0, 50.0);
        let overlay = (1600.0, 1200.0);
        for start in [(0.0, 0.0), (653.5, 575.0), (1300.0, 1150.0), (400.0, 300.0)] {
            for delta in [(0.0, 0.0), (12.0, 7.0), (-500.0, 400.0), (2000.0, 2000.0), (-2000.0, -2000.0)] {
                let (pos, x, y) = dragged_anchor(start, delta, card, overlay);
                let expected = (
                    (start.0 + delta.0).clamp(0.0, overlay.0 - card.0),
                    (start.1 + delta.1).clamp(0.0, overlay.1 - card.1),
                );
                let expected = (snap(expected.0, card.0, overlay.0), snap(expected.1, card.1, overlay.1));
                let back = card_left_top(&pos, (x, y), card, overlay);
                assert!(
                    (back.0 - expected.0).abs() < 1e-3 && (back.1 - expected.1).abs() < 1e-3,
                    "{pos} at {x},{y}: {back:?} != {expected:?}"
                );
            }
        }
        // A zero-sized overlay has no percentages to write; the middle anchor is the safe one.
        assert_eq!(third(10.0, 20.0, 0.0), (1, 0.0));
        assert_eq!(card_left_top("cc", (0.0, 0.0), card, (0.0, 0.0)), (0.0, 0.0));
    }
}
