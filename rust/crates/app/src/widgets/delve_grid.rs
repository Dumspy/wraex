//! `ref/apt/renderer/src/web/overlay/WidgetDelveGrid.vue` in Rune: the Delve grid overlay.
//!
//! An 11 × 9 grid of 1 pt-lined translucent cells in a 6 pt box with the design's gold
//! `rgba(227,181,91,0.5)` frame, sized to the game's map panel, so a route can be planned on the
//! Delve map underneath. Below it, the design's pill names the hotkey that hides it. The
//! reference is `readonly` and `move-handles: none`: it has no cell state at all — nothing
//! toggles a cell, and the only thing that happens is its hotkey showing and hiding it
//! (`widget-action` target `delve-grid`, or `toggleKey`). The port keeps exactly that: [`view`]
//! draws the grid, and [`crate::widgets::Overlay::widget_action`] toggles the widget.
//!
//! The geometry is the reference's arithmetic on the overlay's height (`wm.size.height`), so a
//! scene renders it at the 900 pt of `tools/golden/screens`'s page: 858 × 673 at the 900 pt
//! overlay, 81 pt cells, and the grid centred with whatever overflow the cells leave, which the
//! card's `overflow: hidden` crops.

use rune::{Color, El, col, el, row, text};
use serde::Deserialize;
use wraex_core::num::usize_to_f32;

use super::lenient;
use crate::theme::ds;
use crate::ui::ds::overlay_card;
use crate::widgets::{Overlay, Project, Widget};

/// The pill's height: the mock's `4 10` padding around the 20 pt keycap, plus its 1 pt outline.
pub const HINT_HEIGHT: f32 = 30.0;
/// The gap between the grid and the pill (the mock's placement above the overlay's bottom edge).
pub const HINT_GAP: f32 = 14.0;

/// `WidgetSpec.type`.
pub const WM_TYPE: &str = "delve-grid";

/// The rows and columns (`v-for="i in 9"`, `v-for="j in 11"`).
pub const ROWS: usize = 9;
pub const COLUMNS: usize = 11;

/// `WidgetDelveGrid.vue`'s `anchor` computed from the overlay's height, in points.
///
/// `height = round(h * 808 / 1080)`, `width = round(height * 1030 / 808)`,
/// `top = round(h * 67 / 1080)` and `cell = round(h * 97 / 1080)`; `top` is where the card sits
/// down the overlay, which only matters to the whole-overlay layout, not to a scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub width: f32,
    pub height: f32,
    pub top: f32,
    pub cell: f32,
}

impl Metrics {
    pub fn for_overlay(overlay_height: f32) -> Self {
        let height = (overlay_height * 808.0 / 1080.0).round();
        let width = (height * 1030.0 / 808.0).round();
        let top = (overlay_height * 67.0 / 1080.0).round();
        let cell = (overlay_height * 97.0 / 1080.0).round();
        Self { width, height, top, cell }
    }

    /// `top`/`left` of the inner grid, `(anchor.height - anchor.cell * 9) / 2` and
    /// `(anchor.width - anchor.cell * 11) / 2`: negative when the cells overflow the box, which
    /// is how the reference crops them.
    // `mul_add` would fuse the subtraction's rounding; the reference's CSS arithmetic rounds
    // each operation on its own.
    #[expect(clippy::suboptimal_flops, reason = "the reference's arithmetic is not fused")]
    pub fn offset(self) -> (f32, f32) {
        let columns = usize_to_f32(COLUMNS);
        let rows = usize_to_f32(ROWS);
        ((self.width - self.cell * columns) / 2.0, (self.height - self.cell * rows) / 2.0)
    }
}

/// The gold-framed grid with its 99 cells, and the pill that names the hotkey hiding it.
pub fn view<S: 'static>(_overlay: &Overlay, widget: &Widget, project: Project<S>) -> El {
    let id = widget.wm_id;
    let metrics = Metrics::for_overlay(crate::HEIGHT);
    let (left, top) = metrics.offset();
    let mut grid = col().key("delve-grid-cells").absolute(left, top);
    for row_index in 0..ROWS {
        let mut cells = row().key(format!("delve-grid-row-{row_index}"));
        for column in 0..COLUMNS {
            // The mock's cell: a translucent surface with 1 pt lines on its right and bottom,
            // and the middle cell tinted (the chart's centre).
            let centre = row_index == ROWS / 2 && column == COLUMNS / 2;
            cells = cells.child(
                el().key(format!("delve-grid-cell-{row_index}-{column}"))
                    .size(metrics.cell, metrics.cell)
                    .fill(if centre { ds::gold().alpha(0.18) } else { ds::surface().alpha(0.25) })
                    .border_sides([0.0, 1.0, 1.0, 0.0], Color::WHITE.alpha(0.18)),
            );
        }
        grid = grid.child(cells);
    }
    // `overflow: hidden` on a 6 pt radius; the frame is drawn over the cells (an `outline`, which
    // takes no layout space, as the mock's does).
    let frame = el()
        .key("delve-grid-frame")
        .absolute(0.0, 0.0)
        .size(metrics.width, metrics.height)
        .radius(6.0)
        .border(1.0, ds::gold().alpha(0.5));
    let box_ = row()
        .key("delve-grid-box")
        .size(metrics.width, metrics.height)
        .radius(6.0)
        .clip_rounded(6.0)
        .child(grid)
        .child(frame);
    col().key("delve-grid").items_center().gap(HINT_GAP).child(box_).child(hint(id, widget, project))
}

/// The widget's `toggleKey`, read leniently: a missing or empty one is `None`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToggleKey {
    #[serde(default, deserialize_with = "lenient")]
    toggle_key: Option<String>,
}

/// The hotkey the pill shows, or the mock's placeholder when the config binds none.
fn hotkey(widget: &Widget) -> String {
    ToggleKey::deserialize(&widget.config)
        .unwrap_or_default()
        .toggle_key
        .filter(|key| !key.is_empty())
        .unwrap_or_else(|| "hotkey".to_owned())
}

/// The pill under the grid: `Delve chart grid · [hotkey] hides it`. Pressing it hides the
/// widget, as its hotkey does.
fn hint<S: 'static>(id: u32, widget: &Widget, project: Project<S>) -> El {
    let hotkey = hotkey(widget);
    overlay_card("delve-grid-hint")
        .radius(8.0)
        .px(10.0)
        .py(4.0)
        .focusable(true)
        .role("button")
        .label("Delve chart grid")
        .hover(ds::row_hover())
        .on_press(move |s: &mut S| project(s).hide(id))
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(
                    text("Delve chart grid ·")
                        .key("delve-grid-hint-label")
                        .font(ds::type_::CAPTION)
                        .color(ds::fg_secondary()),
                )
                .child(
                    row()
                        .key("delve-grid-hint-key")
                        .px(6.0)
                        .py(1.0)
                        .radius(ds::RADIUS_KEYCAP)
                        .fill(ds::keycap())
                        .items_center()
                        .child(
                            text(hotkey.as_str())
                                .key("delve-grid-hint-key-label")
                                .font(ds::type_::SMALL.lh(18.0))
                                .color(ds::fg_secondary()),
                        ),
                )
                .child(text("hides it").key("delve-grid-hint-tail").font(ds::type_::CAPTION).color(ds::fg_secondary())),
        )
}
