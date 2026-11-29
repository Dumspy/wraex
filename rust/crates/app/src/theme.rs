//! Wraex's look: the design system in [`ds`], and the Tailwind palette the unported
//! screens still copy.
//!
//! Every widget in `ref/apt/renderer/src/web` is styled with the Tailwind classes and
//! the palette in `tailwind.config.js`. The functions at this level hold those values
//! as Rune colours, sizes and [`TextStyle`]s so a port can copy a class (`p-4`,
//! `text-sm`, `bg-gray-800`) instead of inventing numbers. Nothing here is PoE-specific:
//! the PoE2 widgets use the same palette (EE2 keeps upstream's `tailwind.config.js`).
//!
//! The redesign ([issue #5](https://github.com/Dumspy/wraex/issues/5)) replaces that
//! look screen by screen. Its tokens, type styles and radii live in [`ds`], from
//! `docs/design/README.md`; both sets stay until the last upstream-styled screen is
//! ported.

use rune::Color;
use rune::color::hex;
use rune::tok::{Family, TextStyle};

/// The root font size. Upstream sets `html { font-size: <AppConfig().fontSize>px }`
/// (`web/Config.ts`), and a fresh install's `fontSize` is 16.
pub const REM: f32 = 16.0;

/// Tailwind's `p-4`, `w-40`, ... in points, at upstream's root font size.
pub fn rem(n: f32) -> f32 {
    n * REM
}

/// Tailwind's `rounded` (0.25 rem).
pub const ROUNDED: f32 = 0.25 * REM;

#[expect(clippy::panic, reason = "every colour here is a `#rrggbb` literal in this module; a bad one is a typo")]
fn c(value: &str) -> Color {
    hex(value).unwrap_or_else(|| panic!("`{value}` is not a `#rrggbb` colour"))
}

/// Panic for a shade `config`'s `tailwind.config.js` has no entry for: the shades are written
/// by the widgets that use them, so a miss is a programming error.
#[expect(clippy::panic, reason = "every shade a widget asks for is in the palette; a miss is a programming error")]
fn missing(name: &str, shade: u16, config: &str) -> ! {
    panic!("no `{name}.{shade}` in {config}'s tailwind.config.js")
}

/// Tailwind's `gray` ramp.
pub fn gray(shade: u16) -> Color {
    c(match shade {
        100 => "#f7fafc",
        200 => "#edf2f7",
        300 => "#e2e8f0",
        400 => "#cbd5e0",
        500 => "#a0aec0",
        600 => "#718096",
        700 => "#4a5568",
        800 => "#2d3748",
        900 => "#1a202c",
        other => missing("gray", other, "upstream"),
    })
}

/// Tailwind's `red` ramp; the shades the ported widgets use so far.
pub fn red(shade: u16) -> Color {
    c(match shade {
        100 => "#fff5f5",
        400 => "#fc8181",
        500 => "#f56565",
        600 => "#e53e3e",
        700 => "#c53030",
        800 => "#9b2c2c",
        other => missing("red", other, "upstream"),
    })
}

/// Tailwind's `yellow` ramp (`filters` tier badges, `variant` tags).
pub fn yellow(shade: u16) -> Color {
    c(match shade {
        100 => "#fffff0",
        500 => "#ecc94b",
        700 => "#b7791f",
        other => missing("yellow", other, "upstream"),
    })
}

/// Tailwind's `orange` ramp (a fractured tag, an afk seller, a warned online filter).
pub fn orange(shade: u16) -> Color {
    c(match shade {
        300 => "#fbd38d",
        400 => "#f6ad55",
        500 => "#ed8936",
        600 => "#dd6b20",
        700 => "#c05621",
        other => missing("orange", other, "upstream"),
    })
}

/// Tailwind's `blue` ramp (crafted and synthesised tags, a listing's quality).
pub fn blue(shade: u16) -> Color {
    c(match shade {
        100 => "#ebf8ff",
        400 => "#4299e1",
        600 => "#3182ce",
        other => missing("blue", other, "upstream"),
    })
}

/// Tailwind's `green` ramp (`PriceTrend.vue`'s up chevrons, EE2's desecrated tag).
pub fn green(shade: u16) -> Color {
    c(match shade {
        100 => "#f0fff4",
        500 => "#48bb78",
        600 => "#38a169",
        700 => "#2f855a",
        900 => "#22543d",
        other => missing("green", other, "upstream"),
    })
}

/// Tailwind's `slate` ramp (EE2's `settings.general` experimental-features box).
pub fn slate(shade: u16) -> Color {
    c(match shade {
        800 => "#1e293b",
        other => missing("slate", other, "EE2"),
    })
}

/// `.table-stripped tbody tr:nth-child(odd)` in `web/App.vue`: #353f52, between
/// `gray-800` and `gray-700`.
pub fn table_stripe() -> Color {
    c("#353f52")
}

/// What an overlay widget is drawn over.
///
/// `OverlayWindow.vue` paints `AppConfig()`'s `overlayBackground` (`rgba(129, 139, 149, 0.15)`
/// on a fresh install) over the page's dark canvas (`<meta name="color-scheme"
/// content="dark">`), and the screenshot harness's page flattens that to this. A widget scene
/// fills its window with it, so a translucent widget (the delve grid, the stopwatch) composites
/// as the reference's screenshot does.
pub fn overlay_background() -> Color {
    c("#232426")
}

/// Tailwind's `indigo` ramp (an enchant tag).
pub fn indigo(shade: u16) -> Color {
    c(match shade {
        200 => "#c3dafe",
        other => missing("indigo", other, "upstream"),
    })
}

/// Tailwind's `pink` ramp (`account-status.online` in EE2's `TradeListing.vue`).
pub fn pink(shade: u16) -> Color {
    c(match shade {
        400 => "#f687b3",
        other => missing("pink", other, "EE2"),
    })
}

/// Tailwind's `purple` ramp (an enchant tag in EE2's `FilterModifier.vue`).
pub fn purple(shade: u16) -> Color {
    c(match shade {
        100 => "#faf5ff",
        600 => "#805ad5",
        other => missing("purple", other, "EE2"),
    })
}

/// Tailwind's `rose` ramp (a mutated tag in EE2's `FilterModifier.vue`).
pub fn rose(shade: u16) -> Color {
    c(match shade {
        900 => "#881337",
        other => missing("rose", other, "EE2"),
    })
}

/// EE2's `colors.fire` (`#c80000`): the elemental-dps option button. APT's
/// `tailwind.config.js` has no elemental colours, so these only appear in a PoE2 window.
pub fn fire() -> Color {
    c("#c80000")
}

/// EE2's `colors.cold` (`#5aadff`).
pub fn cold() -> Color {
    c("#5aadff")
}

/// EE2's `colors.lightning` (`#ffff00`).
pub fn lightning() -> Color {
    c("#ffff00")
}

/// Tailwind's `text-*` sizes: font size and line height, both in points.
pub mod text {
    use rune::tok::TextStyle;

    /// `text-xs` (0.75 rem / 1 rem)
    pub const XS: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);
    /// `text-sm` (0.875 rem / 1.25 rem), the app's base size (`App.vue`).
    pub const SM: TextStyle = TextStyle::new(14.0, 400.0).lh(20.0);
    /// `text-base` (1 rem / 1.5 rem)
    pub const BASE: TextStyle = TextStyle::new(16.0, 400.0).lh(24.0);
    /// `text-lg` (1.125 rem / 1.75 rem)
    pub const LG: TextStyle = TextStyle::new(18.0, 400.0).lh(28.0);
    /// `text-xl` (1.25 rem / 1.75 rem)
    pub const XL: TextStyle = TextStyle::new(20.0, 400.0).lh(28.0);
    /// `text-2xl` (1.5 rem / 2 rem)
    pub const XXL: TextStyle = TextStyle::new(24.0, 400.0).lh(32.0);
}

/// `leading-none`: the line box is exactly the font size.
pub const fn leading_none(style: TextStyle) -> TextStyle {
    style.lh(style.size)
}

/// Inter, standing in for upstream's `font-poe-sc`.
///
/// Kept so the upstream-styled screens still compile: the redesign draws everything in
/// Inter ([`FAMILIES`]), and a screen drops this constant when it adopts the new look.
pub const FAMILY_POE_SC: Family = Family::Named("Inter");
/// Inter, standing in for upstream's `font-poe`.
pub const FAMILY_POE: Family = Family::Named("Inter");
/// Inter, standing in for upstream's `font-exo2` (the rolled-number face).
pub const FAMILY_EXO2: Family = Family::Named("Inter");
/// Font Awesome's family (`@fortawesome/fontawesome-free`): `fas`/`far` in upstream's
/// templates, weight 900 for solid and 400 for regular, both under the same family name.
pub const FAMILY_FA: Family = Family::Named("Font Awesome 6 Free");

/// The platform monospaced families, most preferred first: Tailwind's `font-mono` stack
/// without the generic `ui-monospace`, whose installed names Rune appends itself.
const SYSTEM_MONO: &str = "Menlo, Monaco, Consolas, Liberation Mono, Courier New, DejaVu Sans Mono";

/// `font-mono`'s face (`WidgetTimer.vue`), and the design system's mono slot.
///
/// Upstream bundles no monospaced font, so the port names the platform's own families in
/// Tailwind's order and Rune loads the first one installed: Menlo (what the reference's
/// Chromium screenshots draw) on macOS, Consolas on Windows, Liberation Mono or DejaVu Sans
/// Mono on Linux. A machine with none of them falls back to the sans slot.
pub const FAMILY_SYSTEM_MONO: Family = Family::Named(SYSTEM_MONO);

/// The sans and mono slots.
///
/// The sans slot is Inter, the design's text face (`docs/design/README.md`).
///
/// The mono slot is Inter too. It used to hold Exo 2, a sans face, which the unported screens
/// reach through the `mono` flag (`ItemModifierText.vue`'s rolled numbers, a listing's age), so
/// a monospaced face there would turn those spans into code. A widget that wants real monospace
/// names [`FAMILY_SYSTEM_MONO`] instead; Rune resolves a `Family::Named` list from the platform
/// even with `system_fonts: false`. (The redesigned stopwatch keeps Inter and asks for tabular
/// figures, `'tnum'`, so its clock holds its width without a second face.)
pub const FAMILIES: (&str, &str) = ("Inter", "Inter");

/// The fonts the widgets draw with, compiled in.
///
/// The four Inter faces of the design (`assets/inter/`, SIL OFL 1.1), then Font Awesome's
/// solid and regular faces. Inter is Wraex's own face; Font Awesome is upstream's
/// `node_modules` dependency, so the two faces the templates use are vendored in
/// `assets/fontawesome/` (`fas` = weight 900, `far` = 400, one family name).
pub const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/inter/Inter-Regular.ttf"),
    include_bytes!("../assets/inter/Inter-Medium.ttf"),
    include_bytes!("../assets/inter/Inter-SemiBold.ttf"),
    include_bytes!("../assets/inter/Inter-Bold.ttf"),
    include_bytes!("../assets/fontawesome/fa-solid-900.ttf"),
    include_bytes!("../assets/fontawesome/fa-regular-400.ttf"),
];

/// The design system's tokens, type styles and radii (`docs/design/README.md`).
///
/// One function per colour token so the values stay in one place and a later screen can
/// read the same name its mock's inline style uses. The upstream Tailwind ramps above stay
/// for the screens that have not been ported yet.
pub mod ds {
    use rune::Color;

    /// The `#0f1013` behind a card in a scene (not part of the widget).
    pub fn backdrop() -> Color {
        super::c("#0f1013")
    }

    /// A card's `#1c1c1f` background.
    pub fn surface() -> Color {
        super::c("#1c1c1f")
    }

    /// A card's background over the game: `rgba(28,28,31,0.88)`.
    pub fn surface_translucent() -> Color {
        surface().alpha(0.88)
    }

    /// A card's footer bar: `#19191c`.
    pub fn footer() -> Color {
        super::c("#19191c")
    }

    /// A card's 1 pt outline: `rgba(255,255,255,0.08)`.
    pub fn border() -> Color {
        Color::WHITE.alpha(0.08)
    }

    /// A divider between header, body and footer, or between list rows:
    /// `rgba(255,255,255,0.06)`.
    pub fn divider() -> Color {
        Color::WHITE.alpha(0.06)
    }

    /// A list row's hover and selected fill: `rgba(255,255,255,0.06)`.
    pub fn row_hover() -> Color {
        Color::WHITE.alpha(0.06)
    }

    /// A segmented control's track, or an input: `rgba(255,255,255,0.05)`.
    pub fn control_fill() -> Color {
        Color::WHITE.alpha(0.05)
    }

    /// A keycap's fill (`↵`, `Ctrl K`): `rgba(255,255,255,0.09)`.
    pub fn keycap() -> Color {
        Color::WHITE.alpha(0.09)
    }

    /// The active segment of a segmented control: `rgba(255,255,255,0.1)`.
    pub fn segment_active() -> Color {
        Color::WHITE.alpha(0.10)
    }

    /// Primary text: `#ececee`.
    pub fn fg() -> Color {
        super::c("#ececee")
    }

    /// Labels and buttons at rest: `#9a9ba3`.
    pub fn fg_secondary() -> Color {
        super::c("#9a9ba3")
    }

    /// Captions, column heads and placeholders: `#76777f`.
    pub fn fg_muted() -> Color {
        super::c("#76777f")
    }

    /// Errors, falling prices and dangerous mods: `#f07a6a`.
    pub fn red() -> Color {
        super::c("#f07a6a")
    }

    /// [`red`]'s background tint: `rgba(240,122,106,0.10)`.
    pub fn red_tint() -> Color {
        red().alpha(0.10)
    }

    /// Warnings: `#e8a04f`.
    pub fn orange() -> Color {
        super::c("#e8a04f")
    }

    /// [`orange`]'s background tint: `rgba(232,160,79,0.08)`.
    pub fn orange_tint() -> Color {
        orange().alpha(0.08)
    }

    /// Online, good mods and rising prices: `#5fc88f`.
    pub fn green() -> Color {
        super::c("#5fc88f")
    }

    /// The accent: toggles on, an update, the delve grid's frame: `#e3b55b`.
    pub fn gold() -> Color {
        super::c("#e3b55b")
    }

    /// A unique item's name: `#d4925a`.
    pub fn unique() -> Color {
        super::c("#d4925a")
    }

    /// A skill gem's name: the gem text's `#1ba29b`.
    ///
    /// The design's table has no row for it; the item search draws a gem's name in the colour
    /// the game uses for gem names, as the item check does.
    pub fn gem() -> Color {
        super::c("#1ba29b")
    }

    /// A rare item's name: `#f2e27a`.
    pub fn rare() -> Color {
        super::c("#f2e27a")
    }

    /// A currency's name: `#d8cfb4`.
    pub fn currency() -> Color {
        super::c("#d8cfb4")
    }

    /// The `W` mark: `#4f46e5`.
    pub fn brand() -> Color {
        super::c("#4f46e5")
    }

    /// A card's `0 24px 60px rgba(0,0,0,0.55)` shadow's colour.
    pub fn card_shadow() -> Color {
        Color::BLACK.alpha(0.55)
    }

    /// An overlay widget's `0 12px 30px rgba(0,0,0,0.5)` shadow's colour, tighter than a
    /// window's: the widget hangs over the game and must not swallow the screen.
    pub fn overlay_shadow() -> Color {
        Color::BLACK.alpha(0.5)
    }

    /// A card's corner radius.
    pub const RADIUS_CARD: f32 = 12.0;
    /// A list row's corner radius.
    pub const RADIUS_ROW: f32 = 7.0;
    /// A control's (segmented track, input, button) corner radius.
    pub const RADIUS_CONTROL: f32 = 6.0;
    /// A keycap's corner radius.
    pub const RADIUS_KEYCAP: f32 = 4.0;

    /// The design's type scale, in points: size, weight and line height.
    ///
    /// Every style turns on tabular figures (`'tnum' 1`): the mocks set
    /// `font-variant-numeric: tabular-nums` on their root, so price columns line up.
    pub mod type_ {
        use rune::tok::TextStyle;

        /// 13/18 at 400: body text and list rows.
        pub const BODY: TextStyle = TextStyle::new(13.0, 400.0).lh(18.0).features("'tnum' 1");
        /// 13/18 at 500: a row's emphasised label and a primary footer hint.
        pub const BODY_MEDIUM: TextStyle = TextStyle::new(13.0, 500.0).lh(18.0).features("'tnum' 1");
        /// 12/16 at 400: a card header's subtitle.
        pub const CAPTION: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0).features("'tnum' 1");
        /// 12/16 at 500: the muted heading above a group (`section_label`).
        pub const LABEL: TextStyle = TextStyle::new(12.0, 500.0).lh(16.0).features("'tnum' 1");
        /// 11/14 at 400: a column head. (A keycap sets it on the body's 18 pt line instead;
        /// see [`crate::ui::ds::keycap`].)
        pub const SMALL: TextStyle = TextStyle::new(11.0, 400.0).lh(14.0).features("'tnum' 1");
        /// 11/14 at 600: the letter in an icon tile (`W`, `DB`, `XP`).
        pub const TILE: TextStyle = TextStyle::new(11.0, 600.0).lh(14.0).features("'tnum' 1");
        /// 14/18 at 500: a card header's title.
        pub const TITLE: TextStyle = TextStyle::new(14.0, 500.0).lh(18.0).features("'tnum' 1");
        /// 26/30 at 700: a headline number.
        pub const HEADLINE: TextStyle = TextStyle::new(26.0, 700.0).lh(30.0).features("'tnum' 1");
    }
}
