# Wraex design

The redesign from [issue #5](https://github.com/Dumspy/wraex/issues/5) replaces upstream's look
(Tailwind's palette, Fontin and Friz Quadrata) outright. `screens/` holds the mock-ups: for each
screen a PNG render and the mock's markup (inline styles, with the font faces and images
stripped). The markup is the spec for sizes and colours; the PNG shows the intended result.

| # | Screen | Mock size |
|---|---|---|
| 00 | Price check, bulk (Divine Orb) | 600x640 |
| 01 | Price check, errors (unknown item, rate limited) | 600x640 |
| 02 | Item check (actions list) | 600x460 |
| 03 | Map check (waystone, I/II/III marks) | 600x600 |
| 04 | Ultimatum inspector (PoE1) | 600x780 |
| 05 | Settings, General | 920x620 |
| 06 | Settings, Hotkeys | 920x620 |
| 07 | Settings, About (update ready) | 920x620 |
| 08 | Widget menu (search bar, widget list) | 600x480 |
| 09 | Quick math | 600x320 |
| 10 | Stash search | 440x440 |
| 11 | Item search | 600x480 |
| 12 | Stopwatch | 360x220 |
| 13 | Image strip | 520x320 |
| 14 | Delve grid | 440x440 |
| 15 | XP tracker (PoE2) | 360x220 |

The mocks sit on a backdrop (`#0f1013`, or a game screenshot for the overlay widgets); the
backdrop is not part of the widget.

## Tokens

All of them live in `rust/crates/app/src/theme.rs`.

| Token | Value | Use |
|---|---|---|
| backdrop | `#0f1013` | behind a card in a scene |
| surface | `#1c1c1f` | a card |
| surface, translucent | `rgba(28,28,31,0.88)` | an overlay widget over the game |
| footer | `#19191c` | a card's footer bar |
| border | `rgba(255,255,255,0.08)` | a card's 1 px outline |
| divider | `rgba(255,255,255,0.06)` | between header, body and footer, and between list rows |
| hover / selected row | `rgba(255,255,255,0.06)` | |
| control fill | `rgba(255,255,255,0.05)` | a segmented control's track, an input |
| keycap | `rgba(255,255,255,0.09)` | `↵`, `Ctrl K`, ... |
| active segment | `rgba(255,255,255,0.1)` | |
| text | `#ececee` | primary |
| text, secondary | `#9a9ba3` | labels, buttons at rest |
| text, muted | `#76777f` | captions, column heads, placeholders |
| red | `#f07a6a` | errors, falling prices, dangerous mods (tint `rgba(240,122,106,0.10)`) |
| orange | `#e8a04f` | warnings (tint `rgba(232,160,79,0.08)`) |
| green | `#5fc88f` | online, good mods, rising prices |
| gold | `#e3b55b` | the accent: toggles on, an update, the delve grid's frame |
| unique | `#d4925a` | a unique item's name |
| rare | `#f2e27a` | a rare item's name |
| currency | `#d8cfb4` | a currency's name |
| brand | `#4f46e5` | the `W` mark |

Type is Inter (OFL): 13/18 body, 11 for column heads and keycaps, 12 for captions, 14 for card
titles, 26 to 32 bold for a headline number. Radii: 12 for a card, 7 for a row, 6 for a control,
4 for a keycap. A card has a `0 24px 60px rgba(0,0,0,0.55)` shadow.

## Shared pieces

Every card is built from the same parts (`rust/crates/app/src/ui/`): a header (icon, title,
subtitle, trailing control), a body of rows, and a footer of key hints (a label and its keycap,
with a thin separator between hints). The footer names real actions: each hint is bound to the
key it shows.
