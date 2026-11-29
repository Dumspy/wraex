//! The `design-kit` scene: every shared piece on one card, for visual review.
//!
//! Its window is 600×640 (`crate::scene_size`), so `--snap --scene design-kit` renders the
//! components over the design's backdrop. It is not a real window: nothing it draws runs.

use rune::{El, col, row, spacer, text};

use crate::App;
use crate::theme::ds as tokens;
use crate::ui::ds::{
    Hint, card, card_header, footer, icon_tile, keycap, list_row, section_label, segmented, select_button, status_dot,
    stepper, switch,
};

/// The scene's slug (`--scene design-kit`).
pub const SCENE: &str = "design-kit";

/// The card's width, a tenth narrower than the scene's window.
const WIDTH: f32 = 560.0;

/// The kit's window size: the mock's 600×640 price-check frame.
pub const SIZE: (f32, f32) = (600.0, 640.0);

/// The scene: a backdrop-filled window with one card holding every shared component.
pub fn view() -> El {
    col()
        .key(SCENE)
        .w_full()
        .h_full()
        .center()
        .fill(tokens::backdrop())
        .child(card("design-kit-card").w(WIDTH).child(header()).child(body()).child(footer_bar()))
}

/// The card's header: an icon, a title and subtitle, and a select button.
fn header() -> El {
    card_header(
        "design-kit-header",
        Some(icon_tile("W")),
        "Design kit",
        tokens::fg(),
        Some("Shared components"),
        Some(select_button("design-kit-select", "Standard", |_app: &mut App| {})),
    )
}

/// A row of the settings' shape: a label, a spacer and a control.
fn setting(key: &str, label: &str, control: El) -> El {
    row()
        .key(key)
        .h(40.0)
        .gap(12.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], tokens::divider())
        .child(text(label).font(tokens::type_::BODY).grow(1.0))
        .child(control)
}

/// The card's body: section labels, list rows, the segmented control, switches and a stepper.
fn body() -> El {
    col()
        .key("design-kit-body")
        .pt(6.0)
        .px(8.0)
        .pb(8.0)
        .child(section_label("Rows"))
        .child(
            list_row("design-kit-row-wiki", false)
                .child(icon_tile("W"))
                .child(text("Open wiki").font(tokens::type_::BODY))
                .child(spacer())
                .child(text("poewiki.net").font(tokens::type_::BODY).color(tokens::fg_muted()))
                .child(keycap("↵")),
        )
        .child(
            list_row("design-kit-row-poedb", true)
                .child(icon_tile("DB"))
                .child(text("Open poedb").font(tokens::type_::BODY))
                .child(spacer())
                .child(text("poedb.tw").font(tokens::type_::BODY).color(tokens::fg_muted()))
                .child(status_dot(tokens::green())),
        )
        .child(
            list_row("design-kit-row-price", false)
                .child(icon_tile("$"))
                .child(text("Price check").font(tokens::type_::BODY))
                .child(spacer())
                .child(text("15 div on poe.ninja").font(tokens::type_::BODY).color(tokens::fg_muted()))
                .child(status_dot(tokens::green())),
        )
        .child(section_label("Payment"))
        // A row so the control sizes to its segments instead of the column's full width.
        .child(row().child(segmented(
            "design-kit-pay",
            &[("chaos", "Chaos"), ("exalted", "Exalted")],
            "chaos",
            |_app: &mut App, _id: &str| {},
        )))
        .child(section_label("Appearance"))
        .child(setting(
            "design-kit-switch-on",
            "Restore clipboard after a check",
            switch("design-kit-toggle-on", "Restore clipboard after a check", true, |_app: &mut App| {}),
        ))
        .child(setting(
            "design-kit-switch-off",
            "Notify when the overlay finds a PoE window",
            switch("design-kit-toggle-off", "Notify when the overlay finds a PoE window", false, |_app: &mut App| {}),
        ))
        .child(setting(
            "design-kit-size",
            "Font size",
            stepper("design-kit-stepper", "16", |_app: &mut App| {}, |_app: &mut App| {}),
        ))
}

/// The card's footer: a status on the left and two hints on the right.
fn footer_bar() -> El {
    footer(
        "design-kit-footer",
        Some(text("Design kit").font(tokens::type_::BODY).color(tokens::fg_secondary())),
        vec![
            Hint::new("design-kit-hint-copy", "Copy whisper", "↵", true, |_app: &mut App| {}),
            Hint::new("design-kit-hint-actions", "Actions", "Ctrl K", false, |_app: &mut App| {}),
        ],
    )
}
