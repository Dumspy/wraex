//! `FilterBtnNumeric.vue` and `FilterBtnLogical.vue`: the chips above the stat rows.
//!
//! The redesign draws both as small pill toggles: [`ds::control_fill`] at rest,
//! [`ds::segment_active`] while the filter is on, 12 pt text and a 6 pt radius
//! (`docs/design/screens/00-price-check-bulk.html`'s segmented track).

use rune::{El, row, text};

use crate::poe1::i18n;
use crate::poe1::price_check::view::Project;
use crate::poe1::price_check::{InputField, NumericFilter, NumericPart, PriceCheck};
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
            NumberField {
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
            NumberField {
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

/// `FilterBtnLogical.vue`'s props: the chip's key, its label and whether it is on.
#[derive(Debug)]
pub struct Logical<'a> {
    /// The chip's element key (`btn-<key>`) and label.
    pub key: &'a str,
    pub label: &'a str,
    /// `filter.disabled` inverted: an on chip takes [`ds::segment_active`] and [`ds::fg`].
    pub active: bool,
    /// `statsVisibility.disabled` for the stats chip: its chevron is drawn only while the
    /// block is collapsed.
    pub collapse: Option<bool>,
    /// The chip's `img` prop (an influence badge).
    pub image: Option<art::Picture>,
}

impl<'a> Logical<'a> {
    /// A chip with no chevron and no image.
    pub const fn new(key: &'a str, label: &'a str, active: bool) -> Self {
        Self { key, label, active, collapse: None, image: None }
    }

    /// `:collapse="statsVisibility.disabled"`.
    #[must_use]
    pub const fn collapse(mut self, collapse: Option<bool>) -> Self {
        self.collapse = collapse;
        self
    }

    /// The chip's `img` prop.
    #[must_use]
    pub fn image(mut self, image: art::Picture) -> Self {
        self.image = Some(image);
        self
    }
}

/// `FilterBtnLogical.vue`: one boolean pill.
///
/// `collapse` is the stats chip's chevron: the reference passes `statsVisibility.disabled`,
/// so the chevron is drawn only while the block is collapsed, pointing down. `image` is the
/// chip's `img` prop (an influence badge).
pub fn logical<S: 'static>(chip: Logical<'_>, on_press: impl Fn(&mut S) + 'static) -> El {
    let Logical { key, label, active, collapse, image } = chip;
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
    pill = pill.child(text(label).key(format!("btn-{key}-label")).font(ds::type_::CAPTION).color(if active {
        ds::fg()
    } else {
        ds::fg_secondary()
    }));
    if collapse == Some(true) {
        pill = pill.child(icon::chevron(9.0, false, ds::fg_secondary()).key(format!("btn-{key}-chevron")));
    }
    pill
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
