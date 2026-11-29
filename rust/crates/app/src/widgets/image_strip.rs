//! `ref/apt/renderer/src/web/overlay/WidgetImageStrip.vue` in Rune: a titled strip of pictures.
//!
//! The default instance is "Cheat sheets" with one image, `syndicate.jpg` from the reference's
//! `public/images`, drawn `object-fit: cover` in the design's 200 × 140 card. Editing the widget
//! (its hover panel's `edit`) turns the title into an input and adds the per-image `fa-times`
//! remove button and the `fa-arrows-alt` drag handle. The "Paste or drop an image" tile asks the
//! shell for a file ([`Action::ImportImage`]); the file dialog, clipboard paste and the
//! drag-and-drop reordering are the shell's and are not ported.
//!
//! Each image is `{ id, url }`: a file name in the reference's `public/images` when it is
//! shorter than 32 characters, a full URL when it contains `://` (`FullscreenImage.vue`'s
//! `resolvedSrc`). The port draws the first through [`crate::ui::art`] and the second as CDN art;
//! an uploads path is the placeholder, as any picture the app cannot load is.

use rune::{Color, El, col, row, text};
use serde::Deserialize;
use serde_json::{Map, Value};

use super::lenient;
use crate::theme::ds;
use crate::ui::ds::{Hint, card, footer, input_frame};
use crate::widgets::{Action, Overlay, Project, Widget, icon};

/// `WidgetSpec.type`.
pub const WM_TYPE: &str = "image-strip";

/// The card's width: the mock's `width: 440px`.
const WIDTH: f32 = 440.0;
/// One picture's box: the mock's `width: 200px; height: 140px`.
const PICTURE: (f32, f32) = (200.0, 140.0);
/// The add tile's box: the mock's `width: 120px; height: 140px`.
const ADD_TILE: (f32, f32) = (120.0, 140.0);

/// One `images[]` entry (`WidgetImageStrip.vue`'s `{ id, url }`), read leniently: an odd entry is
/// a card with the fallbacks the widget has always used.
#[derive(Debug, Clone, Default, Deserialize)]
struct StripImage {
    #[serde(default, deserialize_with = "lenient")]
    id: Option<serde_json::Number>,
    #[serde(default, deserialize_with = "lenient")]
    url: Option<String>,
}

/// `config.images`'s field of the widget object.
#[derive(Debug, Deserialize)]
struct ImagesField {
    #[serde(default, deserialize_with = "lenient")]
    images: Option<Vec<Value>>,
}

/// `config.images`, in config order; an entry that is not an object is an empty one.
fn images(widget: &Widget) -> Vec<StripImage> {
    ImagesField::deserialize(&widget.config)
        .ok()
        .and_then(|field| field.images)
        .unwrap_or_default()
        .iter()
        .map(|image| StripImage::deserialize(image).unwrap_or_default())
        .collect()
}

/// `WidgetImageStrip.vue`'s mount: the default cheat sheet, `syndicate.jpg`.
pub fn default_images() -> Value {
    let mut image = Map::new();
    image.insert("id".to_owned(), Value::from(1_u32));
    image.insert("url".to_owned(), Value::String("syndicate.jpg".to_owned()));
    Value::Array(vec![Value::Object(image)])
}

/// `WidgetImageStrip.vue`: the header (title and count), the pictures and the footer's hint.
pub fn view<S: 'static>(overlay: &Overlay, widget: &Widget, project: Project<S>) -> El {
    let id = widget.wm_id;
    let editing = overlay.editing == Some(id);
    let images = images(widget);

    let mut header = row()
        .key("image-strip-header")
        .h(40.0)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], ds::divider());
    if editing {
        header = header.child(title_input(overlay, id, project));
    } else {
        let label = if widget.wm_title.is_empty() { "Untitled".to_owned() } else { widget.wm_title.clone() };
        header = header.child(
            text(label)
                .key("image-strip-title-text")
                .grow(1.0)
                .min_w(0.0)
                .font(ds::type_::BODY_MEDIUM)
                .color(ds::fg())
                .truncate(),
        );
    }
    header = header
        .child(text(count_label(images.len())).key("image-strip-count").font(ds::type_::CAPTION).color(ds::fg_muted()));

    let mut strip = row().key("image-strip-images").gap(8.0).flex_wrap();
    for (index, image) in images.iter().enumerate() {
        let url = image.url.clone().unwrap_or_default();
        let image_id = image
            .id
            .as_ref()
            .and_then(serde_json::Number::as_i64)
            .unwrap_or_else(|| i64::try_from(index).unwrap_or(i64::MAX));
        strip = strip.child(image_card(overlay, id, ImageCard { index, id: image_id, url: &url }, project));
    }
    // The mock's "Paste or drop an image" tile, always the last cell.
    strip = strip.child(add_tile(id, project));

    let footer = footer(
        "image-strip-footer",
        Some(
            text("Click an image to view it full screen")
                .key("image-strip-footer-label")
                .font(ds::type_::CAPTION)
                .color(ds::fg_secondary()),
        ),
        vec![Hint::new("image-strip-hint-paste", "Paste", "Ctrl V", false, move |s: &mut S| {
            project(s).actions.push(Action::ImportImage(id));
        })],
    )
    .h(36.0);
    card("image-strip")
        .w(WIDTH)
        .child(header)
        .child(col().key("image-strip-body").padding(10.0).child(strip))
        .child(footer)
}

/// `1 image` / `2 images`.
fn count_label(count: usize) -> String {
    format!("{count} image{}", if count == 1 { "" } else { "s" })
}

/// The title input while editing: the design's field frame over the widget's own title model.
fn title_input<S: 'static>(overlay: &Overlay, id: u32, project: Project<S>) -> El {
    let placeholder = crate::settings::t(overlay.game, "widget.title");
    row().key("image-strip-title-edit").grow(1.0).min_w(0.0).child(input_frame(
        rune::text_input(&overlay.title, ds::type_::BODY)
            .key("image-strip-title-input")
            .single_line()
            .grow(1.0)
            .min_w(0.0)
            .color(ds::fg())
            .caret(ds::fg_secondary(), Color::WHITE.alpha(0.2))
            .placeholder(placeholder.clone(), ds::fg_muted())
            .placeholder_font(ds::type_::BODY)
            .label(placeholder)
            .on_edit(move |s: &mut S| &mut project(s).title)
            .on_input_change(move |s: &mut S, _tx: &mut rune::Tx| {
                let overlay = project(s);
                let title = overlay.title.text.clone();
                overlay.set_title(id, &title);
            }),
    ))
}

/// One image's card: the config entry's `{ id, url }` and the index its element keys count from.
#[derive(Clone, Copy)]
struct ImageCard<'a> {
    index: usize,
    id: i64,
    url: &'a str,
}

/// One picture's rounded card; while editing, its remove button on top and the drag handle in
/// the middle.
fn image_card<S: 'static>(overlay: &Overlay, wm_id: u32, image: ImageCard<'_>, project: Project<S>) -> El {
    let ImageCard { index, id: image_id, url } = image;
    // The widget's `Widget.vue` modes: edit draws the remove button and drag handle, and the
    // handle hides while the widget is being moved.
    let editing = overlay.editing == Some(wm_id);
    let moving = overlay.moving == Some(wm_id);
    let mut cell =
        row().key(format!("image-strip-image-{index}")).size(PICTURE.0, PICTURE.1).radius(8.0).clip_rounded(8.0).child(
            crate::widgets::strip_picture(overlay.game, url, PICTURE)
                .key(format!("image-strip-picture-{index}-img"))
                .radius(8.0),
        );
    if editing {
        // `bg-gray-800 absolute top-0 right-0 rounded-bl text-red-500 px-2 py-1`.
        cell = cell.child(
            row()
                .key(format!("image-strip-remove-{index}"))
                .pin(None, Some(0.0), Some(0.0), None)
                .px(6.0)
                .py(2.0)
                .corners([0.0, 8.0, 0.0, 6.0])
                .fill(ds::surface())
                .focusable(true)
                .role("button")
                .label("remove image")
                .on_press(move |s: &mut S| project(s).remove_image(wm_id, image_id))
                .child(icon::times(12.0, ds::red())),
        );
        // `fa-arrows-alt` in a 32 pt box at the card's centre.
        if !moving {
            let handle = 32.0;
            cell = cell.child(
                row()
                    .key(format!("image-strip-drag-{index}"))
                    .absolute((PICTURE.0 - handle) / 2.0, (PICTURE.1 - handle) / 2.0)
                    .size(handle, handle)
                    .radius(ds::RADIUS_CONTROL)
                    .fill(ds::surface())
                    .center()
                    .child(icon::arrows_alt(16.0, ds::fg_secondary())),
            );
        }
    }
    cell
}

/// The dashed "Paste or drop an image" tile: the widget's way to add a picture.
fn add_tile<S: 'static>(wm_id: u32, project: Project<S>) -> El {
    row()
        .key("image-strip-choose-file")
        .size(ADD_TILE.0, ADD_TILE.1)
        .radius(8.0)
        .border(1.0, Color::WHITE.alpha(0.18))
        .border_dash(4.0, 4.0)
        .hover(ds::row_hover())
        .center()
        .focusable(true)
        .role("button")
        .label("Paste or drop an image")
        .on_press(move |s: &mut S| project(s).actions.push(Action::ImportImage(wm_id)))
        .child(
            col()
                .items_center()
                .gap(6.0)
                .child(text("+").key("image-strip-choose-file-plus").font(crate::theme::text::LG).color(ds::fg_muted()))
                .child(
                    // The mock breaks the line after `drop`.
                    text("Paste or drop\nan image")
                        .key("image-strip-choose-file-label")
                        .align(rune::Align::Center)
                        .font(ds::type_::CAPTION)
                        .color(ds::fg_muted()),
                ),
        )
}
