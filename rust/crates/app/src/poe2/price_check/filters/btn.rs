//! `FilterBtnNumeric.vue` and `FilterBtnLogical.vue`: the chips above the stat rows.
//!
//! The redesign draws both as small pill toggles: [`ds::control_fill`] at rest,
//! [`ds::segment_active`] while the filter is on, 12 pt text and a 6 pt radius
//! (`docs/design/screens/00-price-check-bulk.html`'s segmented track).

use rune::{El, row, text};

use crate::poe2::i18n;
use crate::poe2::price_check::view::Project;
use crate::poe2::price_check::{InputField, NumericFilter, NumericPart, PriceCheck};
use crate::theme::ds;
use crate::ui::art;
use crate::ui::icon;

use super::{FieldStyle, NumberField, number_field, number_width};

/// A chip's text: [`ds::type_::CAPTION`]'s 12/16 line with the pill's 1 pt padding above and
/// below, so the pill is 18 pt tall.
const CHIP_HEIGHT: f32 = 18.0;

/// The chip's image (an influence badge), 12 pt so it sits inside the 16 pt line.
const CHIP_IMAGE: f32 = 12.0;

/// `FilterBtnNumeric.vue`: the label toggles the filter, the min/max fields edit it.
///
/// The chip is a pill: the label is [`ds::fg_secondary`] and the value [`ds::fg`], as the
/// design draws a labelled value (`Item Level:` `85`).
pub fn numeric<S: 'static>(check: &PriceCheck, which: NumericFilter, project: Project<S>) -> El {
    let Some(filter) = check.numeric(which) else {
        return row().key(format!("btn-{}", which.key()));
    };
    let active = !filter.disabled;
    let has_max = filter.max.is_some();
    let min_field = InputField::Numeric(which, NumericPart::Min);
    let min_width = number_width(check.input(&min_field.key()).map_or("", |edit| edit.text.as_str()));
    let mut chip = row()
        .key(format!("btn-{}", which.key()))
        .h(CHIP_HEIGHT)
        .pl(8.0)
        .pr(8.0)
        .gap(3.0)
        .items_center()
        .radius(ds::RADIUS_CONTROL)
        .fill(if active { ds::segment_active() } else { ds::control_fill() })
        .child(
            row()
                .key(format!("btn-{}-name", which.key()))
                .h_full()
                .items_center()
                .focusable(true)
                .role("button")
                .label(numeric_label(which))
                .on_press(move |s: &mut S| project(s).toggle_numeric(which))
                .child(
                    text(numeric_label(which))
                        .key(format!("btn-{}-label", which.key()))
                        .font(ds::type_::CAPTION)
                        .color(ds::fg_secondary()),
                ),
        )
        .child(number_field(
            check,
            &NumberField {
                field: min_field,
                width: min_width,
                placeholder: "",
                label: &numeric_label(which),
                color: chip_text(active),
                style: FieldStyle::Chip,
            },
            project,
        ));
    if has_max {
        let max_field = InputField::Numeric(which, NumericPart::Max);
        let max_width = number_width(check.input(&max_field.key()).map_or("", |edit| edit.text.as_str()));
        chip = chip.child(text("–").font(ds::type_::CAPTION).color(ds::fg_muted())).child(number_field(
            check,
            &NumberField {
                field: max_field,
                width: max_width,
                placeholder: "…",
                label: &numeric_label(which),
                color: chip_text(active),
                style: FieldStyle::Chip,
            },
            project,
        ));
    }
    chip
}

/// `FilterBtnLogical.vue`'s optional props.
///
/// `active` overrides the filter's own state for the chips that are always on (Mirrored,
/// Sanctified); `collapse` draws the chevron of the stats chip; `image` is the chip's `img`
/// (an influence badge).
#[derive(Debug, Default)]
pub struct Chip {
    pub active: Option<bool>,
    pub collapse: Option<bool>,
    pub image: Option<art::Picture>,
}

/// `FilterBtnLogical.vue`: one boolean pill.
///
/// `active` overrides the filter's own state for the chips that are always on; a `readonly`
/// chip does nothing (`btn::readonly`).
pub fn logical<S: 'static>(key: &str, label: &str, chip: Chip, on_press: impl Fn(&mut S) + 'static) -> El {
    let Chip { active, collapse, image } = chip;
    let active = active == Some(true);
    let mut pill = row()
        .key(format!("btn-{key}"))
        .h(CHIP_HEIGHT)
        .pl(8.0)
        .pr(8.0)
        .gap(4.0)
        .items_center()
        .radius(ds::RADIUS_CONTROL)
        .fill(if active { ds::segment_active() } else { ds::control_fill() })
        .focusable(true)
        .role("button")
        .label(label)
        .on_press(on_press);
    if let Some(image) = image {
        pill = pill.child(super::image(&image, CHIP_IMAGE));
    }
    pill = pill.child(text(label).key(format!("btn-{key}-label")).font(ds::type_::CAPTION).color(chip_text(active)));
    // `v-if="collapse"` draws the chevron only while the block is collapsed, and its class
    // is `filter.disabled ? fa-chevron-down : fa-chevron-up` for `statsVisibility`, which is
    // disabled exactly then: always the down chevron.
    if collapse == Some(true) {
        pill = pill.child(icon::chevron(9.0, false, ds::fg_secondary()).key(format!("btn-{key}-chevron")));
    }
    pill
}

/// A read-only chip: `:readonly` and `:filter="{ disabled: false }"` in `FiltersBlock.vue`,
/// so it is drawn as active and a press does nothing.
pub fn readonly<S: 'static>(key: &str, label: &str) -> El {
    logical::<S>(key, label, Chip { active: Some(true), ..Chip::default() }, |_: &mut S| {})
}

/// A chip's value: [`ds::fg`] while the filter is on, [`ds::fg_secondary`] while it is off.
fn chip_text(active: bool) -> rune::Color {
    if active { ds::fg() } else { ds::fg_secondary() }
}

/// `t('item.item_level')` without its `{0}`: the value is the chip's own field.
fn numeric_label(which: NumericFilter) -> String {
    let message = i18n::t(&format!("item.{}", which.key()));
    message.replace("{0}", "").trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chip_label_drops_the_value_placeholder() {
        assert_eq!(numeric_label(NumericFilter::AreaLevel), "Area Level:");
        assert_eq!(numeric_label(NumericFilter::AscendancyPoints), "Points:");
        assert_eq!(numeric_label(NumericFilter::RequiresLevel), "Req. Level:");
    }
}
