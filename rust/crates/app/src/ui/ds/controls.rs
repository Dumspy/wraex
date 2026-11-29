//! The small controls: keycaps, segmented controls, switches, select buttons and steppers
//! (`docs/design/screens/00-price-check-bulk.html`, `05-settings-general.html`).

use std::rc::Rc;

use rune::tok::TextStyle;
use rune::{Align, El, text};

use crate::theme::ds;
use crate::ui::icon;

/// A keycap's text: 11 pt on the body's 18 pt line, which is what the mocks inherit, so the
/// box is 20 pt tall (1 pt padding above and below an 18 pt line). [`ds::type_::SMALL`]'s own
/// 14 pt line would draw it 16 pt tall, short of the PNG.
const KEYCAP: TextStyle = ds::type_::SMALL.lh(18.0);

/// A keycap (`↵`, `Ctrl K`, `Esc`): `1 6` padding, a 4 pt radius, [`ds::keycap`] fill, 11 pt
/// secondary text.
pub fn keycap(label: &str) -> El {
    rune::row()
        .px(6.0)
        .py(1.0)
        .radius(ds::RADIUS_KEYCAP)
        .fill(ds::keycap())
        .items_center()
        .child(text(label).font(KEYCAP).color(ds::fg_secondary()))
}

/// A segmented control (`Chaos`/`Exalted`, `I`/`II`/`III`): a control-filled 6 pt track with
/// 2 pt padding, holding 4 pt segments at `1 8` padding.
///
/// The segment whose id is `active` gets [`ds::segment_active`] and [`ds::fg`]; the others are
/// transparent and [`ds::fg_secondary`]. Pressing one calls `on_pick` with its id.
pub fn segmented<S: 'static>(
    key: &str,
    options: &[(&str, &str)],
    active: &str,
    on_pick: impl Fn(&mut S, &str) + 'static,
) -> El {
    let on_pick = Rc::new(on_pick);
    let mut control =
        rune::row().key(key).padding(2.0).radius(ds::RADIUS_CONTROL).fill(ds::control_fill()).items_center();
    for (id, label) in options {
        let id_owned = (*id).to_owned();
        let is_active = *id == active;
        let pick = Rc::clone(&on_pick);
        control = control.child(
            rune::row()
                .key(format!("{key}-{id}"))
                .px(8.0)
                .py(1.0)
                .radius(ds::RADIUS_KEYCAP)
                .items_center()
                .fill(if is_active { ds::segment_active() } else { rune::Color::TRANSPARENT })
                .focusable(true)
                .role("button")
                .label(*label)
                .on_press(move |state: &mut S| pick(state, &id_owned))
                .child(text(*label).key(format!("{key}-{id}-label")).font(ds::type_::BODY).color(if is_active {
                    ds::fg()
                } else {
                    ds::fg_secondary()
                })),
        );
    }
    control
}

/// The settings toggle: a 32×18 pt pill, [`ds::gold`] when on and `rgba(255,255,255,0.1)`
/// when off, with a white 14 pt knob inset 2 pt.
pub fn switch<S: 'static>(key: &str, label: &str, on: bool, on_press: impl Fn(&mut S) + 'static) -> El {
    rune::row()
        .key(key)
        .size(32.0, 18.0)
        .radius(9.0)
        .fill(if on { ds::gold() } else { rune::Color::WHITE.alpha(0.1) })
        .items_center()
        .pl(if on { 16.0 } else { 2.0 })
        .focusable(true)
        .role("button")
        .label(label)
        .on_press(on_press)
        .child(rune::el().size(14.0, 14.0).radius(7.0).fill(rune::Color::WHITE))
}

/// The `Standard ⌄` / `English ⌄` select button: a secondary label and a Font Awesome
/// chevron-down in a 6 pt-radius, `4 8`-padded button.
pub fn select_button<S: 'static>(key: &str, label: &str, on_press: impl Fn(&mut S) + 'static) -> El {
    rune::row()
        .key(key)
        .px(8.0)
        .py(4.0)
        .gap(6.0)
        .radius(ds::RADIUS_CONTROL)
        .items_center()
        .focusable(true)
        .role("button")
        .label(label)
        .on_press(on_press)
        .child(text(label).font(ds::type_::BODY).color(ds::fg_secondary()))
        .child(icon::chevron(10.0, false, ds::fg_secondary()))
}

/// The `− 16 +` number control: a control-filled 6 pt track with 28×26 pt step buttons and a
/// 28 pt centred value.
pub fn stepper<S: 'static>(
    key: &str,
    value: &str,
    on_dec: impl Fn(&mut S) + 'static,
    on_inc: impl Fn(&mut S) + 'static,
) -> El {
    /// One glyph button of the stepper.
    fn step<S: 'static>(key: String, glyph: &str, aria: &str, on_press: impl Fn(&mut S) + 'static) -> El {
        rune::row()
            .key(key)
            .size(28.0, 26.0)
            .center()
            .focusable(true)
            .role("button")
            .label(aria)
            .on_press(on_press)
            .child(text(glyph).font(ds::type_::BODY).color(ds::fg_secondary()))
    }
    rune::row()
        .key(key)
        .radius(ds::RADIUS_CONTROL)
        .fill(ds::control_fill())
        .items_center()
        .child(step(format!("{key}-dec"), "−", "Smaller", on_dec))
        .child(
            text(value).key(format!("{key}-value")).w(28.0).align(Align::Center).font(ds::type_::BODY).color(ds::fg()),
        )
        .child(step(format!("{key}-inc"), "+", "Larger", on_inc))
}

/// A 6 pt status dot in `color` (`ds::green` online, a muted dot when hidden).
pub fn status_dot(color: rune::Color) -> El {
    rune::el().size(6.0, 6.0).radius(3.0).fill(color)
}
