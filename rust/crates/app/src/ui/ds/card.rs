//! The card frame, its header and its footer: the three bars every redesigned screen shares
//! (`docs/design/screens/00-price-check-bulk.html`, `02-item-check.html`).

use std::fmt;

use rune::{El, col, row, spacer, text};

use crate::theme::ds;
use crate::ui::ds::controls::keycap;

/// A card: the mock's window frame — surface fill, a 1 pt outline, a 12 pt radius and the
/// card shadow, clipping what the caller puts in it.
///
/// The caller adds the [`card_header`], the body and the [`footer`], and sets the width. The
/// shadow matches `0 24px 60px rgba(0,0,0,0.55)` with Rune's `.shadow(y, blur, colour)`.
pub fn card(key: &str) -> El {
    col()
        .key(key)
        .fill(ds::surface())
        .radius(ds::RADIUS_CARD)
        .border(1.0, ds::border())
        .border_layout()
        .clip_rounded(ds::RADIUS_CARD)
        .shadow(24.0, 60.0, ds::card_shadow())
}

/// A card's header: 56 pt tall, `0 12 0 14` padding and a 10 pt gap, over a bottom divider.
///
/// `icon` is the item's art or the header's badge, `title_color` the item's rarity colour
/// (`ds::currency`, `ds::unique`, ...), `subtitle` the muted second line and `trailing` the
/// caller's control (a select button or a price badge).
#[expect(
    clippy::too_many_arguments,
    reason = "the header's parts are the mock's own cells; grouping them in a struct would only rename them"
)]
pub fn card_header(
    key: &str,
    icon: Option<El>,
    title: &str,
    title_color: rune::Color,
    subtitle: Option<&str>,
    trailing: Option<El>,
) -> El {
    let mut bar = row()
        .key(key)
        .h(56.0)
        .pl(14.0)
        .pr(12.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], ds::divider());
    if let Some(icon) = icon {
        bar = bar.child(icon);
    }
    let mut titles = col()
        .grow(1.0)
        .min_w(0.0)
        .child(text(title).key(format!("{key}-title")).font(ds::type_::TITLE).color(title_color).truncate());
    if let Some(subtitle) = subtitle {
        titles = titles.child(
            text(subtitle).key(format!("{key}-subtitle")).font(ds::type_::CAPTION).color(ds::fg_secondary()).truncate(),
        );
    }
    bar = bar.child(titles);
    if let Some(trailing) = trailing {
        bar = bar.child(trailing);
    }
    bar
}

/// What a [`Hint`] runs when pressed.
type HintFn<S> = Box<dyn Fn(&mut S)>;

/// A footer hint: `<label> <keycap>`, e.g. `Copy whisper` `↵`.
///
/// `primary` draws the label in [`ds::fg`] at 500; otherwise it is [`ds::fg_secondary`]. The
/// element is a focusable button and runs `on_press`, so the hint is bound to the key it shows.
pub struct Hint<S = ()> {
    /// The hint element's key.
    pub key: String,
    /// The action's name, drawn before the keycap (`Copy 570` can change with the card).
    pub label: String,
    /// The keys to press, drawn in the keycap.
    pub keys: String,
    /// Whether the label is primary (the card's main action).
    pub primary: bool,
    /// What pressing the hint does.
    pub on_press: HintFn<S>,
}

impl<S> fmt::Debug for Hint<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Hint")
            .field("key", &self.key)
            .field("label", &self.label)
            .field("keys", &self.keys)
            .field("primary", &self.primary)
            .finish_non_exhaustive()
    }
}

impl<S: 'static> Hint<S> {
    /// A hint bound to `on_press`.
    pub fn new(
        key: impl Into<String>,
        label: impl Into<String>,
        keys: impl Into<String>,
        primary: bool,
        on_press: impl Fn(&mut S) + 'static,
    ) -> Self {
        Self { key: key.into(), label: label.into(), keys: keys.into(), primary, on_press: Box::new(on_press) }
    }

    /// The hint as one button: its label and its keycap.
    fn into_el(self) -> El {
        let Self { key, label, keys, primary, on_press } = self;
        let (font, color) =
            if primary { (ds::type_::BODY_MEDIUM, ds::fg()) } else { (ds::type_::BODY, ds::fg_secondary()) };
        row()
            .key(key.as_str())
            .gap(10.0)
            .items_center()
            .focusable(true)
            .role("button")
            .label(label.as_str())
            .on_press(move |state: &mut S| on_press(state))
            .child(text(label.as_str()).key(format!("{key}-label")).font(font).color(color))
            .child(keycap(&keys).key(format!("{key}-keycap")))
    }
}

/// A card's footer: 40 pt tall, `0 10 0 14` padding and a 10 pt gap over the footer fill and
/// a top divider.
///
/// `left` is the caller's status text, styled with [`ds::fg_secondary`] as the mocks do.
/// `hints` are right-aligned, a 1×14 pt `rgba(255,255,255,0.1)` separator between two of them.
pub fn footer<S: 'static>(key: &str, left: Option<El>, hints: Vec<Hint<S>>) -> El {
    let mut bar = row()
        .key(key)
        .h(40.0)
        .pl(14.0)
        .pr(10.0)
        .gap(10.0)
        .items_center()
        .fill(ds::footer())
        .border_sides([1.0, 0.0, 0.0, 0.0], ds::divider());
    if let Some(left) = left {
        bar = bar.child(left);
    }
    bar = bar.child(spacer());
    for (i, hint) in hints.into_iter().enumerate() {
        if i > 0 {
            bar = bar.child(rune::el().w(1.0).h(14.0).mx(2.0).fill(rune::Color::WHITE.alpha(0.1)));
        }
        bar = bar.child(hint.into_el());
    }
    bar
}
