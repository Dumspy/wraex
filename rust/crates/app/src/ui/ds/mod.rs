//! The design system's shared pieces: the card, its header and footer, and the controls
//! every redesigned screen is built from.
//!
//! Each function is a small builder over [`rune::El`], styled with [`crate::theme::ds`]. The
//! markup in `docs/design/screens/` is the spec for the sizes and colours: its inline styles
//! give points, and 1 CSS px is 1 Rune pt.

pub mod card;
pub mod check;
pub mod controls;
pub mod field;
pub mod header;
pub mod kit;
pub mod list;
pub mod mark;
pub mod overlay;

pub use card::{Hint, card, card_header, footer};
pub use check::check_tile;
pub use controls::{keycap, segmented, select_button, status_dot, stepper, switch};
pub use field::input_frame;
pub use header::card_header_slots;
pub use list::{icon_tile, list_row, section_label};
pub use mark::{Mark, mark_tile};
pub use overlay::overlay_card;

#[cfg(test)]
mod tests;
