# Rune issues

Problems found in Rune (pinned rev in `rust/Cargo.toml`) while building Wraex, with the
workaround in this repo. They are tracked here, not filed with Rune. When Rune is bumped,
re-check each entry: drop the workaround if the bug is gone.

## Partial frames leave old frames on a transparent Win32 window

- **Seen:** the first in-game Windows test (2026-11-25). The previous price-check card stayed
  beside the next one; copies of the widget menu stayed where it had been drawn; a closed card
  could stay on screen.
- **Cause:** Rune's Win32 windows present only the rectangles a frame changed (`Present1` dirty
  rectangles, `window/win32/damage.rs`). On the transparent overlay the pixels outside those
  rectangles kept earlier frames' contents.
- **Proof:** running with `RUNE_WHOLE_FRAMES=1` (Rune's own switch: every frame presented whole)
  made the ghosts go.
- **Workaround:** `wraex_app::main` sets `RUNE_WHOLE_FRAMES=1` for a live run on Windows before
  Rune starts, unless the user set it (`rust/crates/app/src/lib.rs`). The overlay draws a few
  cards, so whole frames cost little.

## Removed elements fade out by default

- **Seen:** the same test, before the entry above was understood.
- **Cause:** not a bug: every Rune element has a default exit transition (a 0.15 s fade) and
  layout moves spring, unless a commit is `Tx::instant`. Upstream's cards appear and close at
  once.
- **Workaround:** a live window's cards use `El::instant_changes()` (`crate::view`), so cards
  swap and close in the same frame; hover colours keep their springs.

## No window style to hide a window from the taskbar

- **Seen:** while porting the overlay (`skipTaskbar` upstream).
- **Cause:** `WindowOptions` has no taskbar option for an ordinary window.
- **Workaround:** `wraex_platform::window::configure_overlay` sets `WS_EX_TOOLWINDOW` itself and
  re-shows a window that was already visible, as the taskbar keeps the button of a window whose
  style changed while shown. (The taskbar button seen in the test turned out to be the console
  window; the release build is now a GUI program.)

## No text shadow

- **Seen:** porting the stopwatch (`.timer`'s `text-shadow: 0 1px 3px`).
- **Cause:** Rune has a box shadow (`El::shadow`) but no text shadow.
- **Workaround:** none; the stopwatch is drawn without it (accepted).

## Pointer handlers don't bubble

- **Seen:** porting `Widget.vue`'s `@mousedown` (the pressed card comes to the front) and its move
  handles. Vue's `mousedown` on a card's wrapper runs for a press on any child, a button included.
- **Cause:** Rune sends each press, drag and move to exactly one node — the topmost one that takes
  primary input (`primary_target`) — with no propagation. An ancestor's `on_press` runs only when
  the press lands on an element without a handler of its own (a label, a picture, blank space);
  an `El::on_drag` on a handle likewise keeps the card's `on_press` from running.
- **Workaround:** the card frame uses `on_press(...).press_on_down()` so a press on its blank parts
  or labels raises it as `mousedown` would, and a handle's drag calls `Overlay::bring_to_top`
  itself. Pressing one of a widget's own buttons does not raise the widget; that only shows when
  two cards overlap at that pixel (`rust/crates/app/src/widgets/mod.rs`). The image strip's
  "Paste or drop an image" tile now sits in the middle of its body, so a press there is the
  tile's, not the card's: the shell test raises the card from its header instead
  (`rust/crates/app/src/shell/tests.rs`).

## `open_url` refuses links with whitespace or JSON's characters

- **Seen:** the trade site's Browser button did nothing for a search that had not run, and a search
  by id broke for a league with a space ("Standard Hardcore"). `makeTradeLink` writes the raw
  `JSON.stringify` query into `?q=` and leaves Chromium to percent-encode it.
- **Cause:** `open_url`'s `check_link` (`crates/rune/src/open_url.rs`) refuses links longer than
  8192 bytes or containing whitespace, control characters, `` \ " < > ` ^ { | } ``, `[`/`]` after
  the host, or a `%` that is not a two-hex-digit escape (other than `%00`). The raw query has `"`,
  `{`, `}`, `[`, `]` and spaces.
- **Workaround:** `wraex_core::trade::site_link` percent-encodes the league and `q` with
  `encodeURIComponent`'s rules (`wraex_core::js::encode_uri_component`) — the trade site decodes
  `q` the same way — and falls back to the bare search/exchange page when the encoded link would
  exceed the limit (`MAX_LINK_LEN`). A refusal is logged with `wraex_platform::log!` instead of
  dropped (`rust/crates/core/src/trade/site_link.rs`, `rust/crates/app/src/poe{1,2}/price_check/trade/`).

## A text input draws its line at the top of a taller box

- **Seen:** the redesigned price-check filters (2026-11-29): a stat row's 28 pt min/max box
  showed its number against the top edge.
- **Cause:** `text_input` lays its single line out from the top of the element; a box taller
  than the line has no vertical centring.
- **Workaround:** pad the input by half the difference between the box and the font's line
  (`number_field` in `rust/crates/app/src/poe1/price_check/filters/mod.rs`).

## No vector path element

- **Seen:** drawing the redesign's header tiles (`docs/design/screens/03-map-check.html`,
  `04-ultimatum.html`), whose icons are inline SVG paths (`<path d="M12 3l7 4v10l-7 4-7-4V7z">`,
  a scroll rectangle).
- **Cause:** Rune's `El` has boxes and text, but no path/polyline/shape builder, so a mock's
  `stroke` SVG cannot be copied as-is.
- **Workaround:** the header tiles use the same Font Awesome font the rest of the app bundles
  (`ui::icon::map` / `ui::icon::scroll`), which keeps the mock's 30 pt tile, 7 pt radius and
  secondary ink.

## No baseline alignment in a row

- **Seen:** porting the quick-math result block (`docs/design/screens/09-quick-math.html`), whose
  `30px/700` value and `13px` "result" caption sit on one baseline (`align-items: baseline`).
- **Cause:** `El` rows lay children out with `items_start`, `items_center`, `items_end` or
  `items_stretch` (`crates/rune/src/el/layout.rs`); there is no baseline-aligned cross axis.
- **Workaround:** the quick bar's result row stacks the value over its caption (the rate it
  used), so nothing needs a shared baseline. (`El::border_dash` does exist, so the add rows'
  dashed `+` tiles need no workaround.) (`rust/crates/app/src/widgets/menu.rs`, `result_row`).

## No baseline alignment in a flex row

- **Seen:** the settings pages put a 16/600 page title beside a 13 pt muted hint
  (`docs/design/screens/06-settings-hotkeys.html`, `align-items: baseline`), so the two texts
  share a baseline.
- **Cause:** Rune's `El` has `items_center`/`items_start`/`items_end` but no baseline alignment
  for a row.
- **Workaround:** the title row centres its items (`rust/crates/app/src/settings/window.rs`); the
  two sizes' 22 pt and 18 pt lines centre closely enough that the difference is one point.
