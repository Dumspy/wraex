//! The design's input box (`docs/design/screens/05-settings-general.html`).

use rune::El;

use crate::theme::ds;

/// Styles an existing field as the mock's input: control fill, 6 pt radius, 32 pt high and
/// `0 10` padding.
///
/// This only changes the box; the edit handling stays in [`crate::ui::field::text_field`]. Rune
/// draws an input's line at the top of its box, so the vertical padding centres the body's
/// 18 pt line (`docs/rune-issues.md`); a caller with another font or height sets its own.
pub fn input_frame(field: El) -> El {
    field.px(10.0).py(7.0).h(32.0).radius(ds::RADIUS_CONTROL).fill(ds::control_fill()).font(ds::type_::BODY)
}
