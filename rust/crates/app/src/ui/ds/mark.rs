//! A map or Ultimatum modifier's mark: the 18 pt badge and the row tint
//! (`docs/design/screens/03-map-check.html`, `04-ultimatum.html`).

use rune::{Color, El, row, text};

use crate::theme::ds;

/// How a modifier is marked for the current profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// No decision: an empty tile and the row's secondary text.
    None,
    /// `d`: a red `!` tile over a red tint.
    Dangerous,
    /// `w`: an orange `!` tile over an orange tint.
    Warning,
    /// `g`: a green `✓` tile over no tint.
    Good,
    /// `s`: seen, drawn like [`Mark::None`] (the new-mod icons distinguish it).
    Seen,
}

impl Mark {
    /// The mark a map-check decision character stands for.
    pub const fn of(decision: Option<char>) -> Self {
        match decision {
            Some('d') => Self::Dangerous,
            Some('w') => Self::Warning,
            Some('g') => Self::Good,
            Some('s') => Self::Seen,
            _ => Self::None,
        }
    }

    /// The tint behind the row, or `None` for a transparent row.
    pub fn tint(self) -> Option<Color> {
        match self {
            Self::Dangerous => Some(ds::red_tint()),
            Self::Warning => Some(ds::orange_tint()),
            _ => None,
        }
    }

    /// The badge's fill.
    fn badge_fill(self) -> Color {
        match self {
            Self::Dangerous => ds::red().alpha(0.20),
            Self::Warning => ds::orange().alpha(0.20),
            Self::Good => ds::green().alpha(0.18),
            Self::None | Self::Seen => Color::WHITE.alpha(0.05),
        }
    }

    /// The badge's ink.
    fn badge_ink(self) -> Color {
        match self {
            Self::Dangerous => ds::red(),
            Self::Warning => ds::orange(),
            Self::Good => ds::green(),
            Self::None | Self::Seen => ds::fg_muted(),
        }
    }

    /// The badge's glyph.
    const fn glyph(self) -> &'static str {
        match self {
            Self::Dangerous | Self::Warning => "!",
            Self::Good => "\u{2713}",
            Self::None | Self::Seen => "",
        }
    }
}

/// The 18 pt rounded badge in front of a modifier: red or orange `!`, a green `✓`, or an empty
/// muted tile.
pub fn mark_tile(mark: Mark) -> El {
    row()
        .size(18.0, 18.0)
        .radius(5.0)
        .fill(mark.badge_fill())
        .center()
        .child(text(mark.glyph()).font(ds::type_::TILE).color(mark.badge_ink()))
}
