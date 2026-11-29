//! The quick-math bar (issue #6): Wraex's own spot to do trade maths —
//! `1.5k / 3 + (20 - 2.5) * 4` — before copying the result.
//!
//! Neither reference has this, so there is nothing to port. The evaluator is
//! [`wraex_core::quick_math`], which knows numbers, `+ - * /`, parentheses and the `k`/`m`
//! suffixes; this module holds the bar's state and its card
//! (`docs/design/screens/09-quick-math.html`): an expression row, the live value and its
//! caption, the history list and the Enter/Escape footer.
//!
//! [`evaluate`] is the one place an expression is evaluated, so the two follow-ups plug in
//! there and nowhere else: issue #9 (saved snippets) looks a command up before evaluating
//! it, and issue #7 (currency-aware maths) calls
//! [`wraex_core::quick_math::evaluate_with`] with its own [`Units`](wraex_core::quick_math::Units).
//!
//! The live shell ([`crate::shell`]) wires the bar to the config's `quickMathKey`: a hotkey
//! opens it at the cursor as one more card in the overlay, without taking the game's focus.
//! On Windows the global keyboard hook holds back the keys that type into it until the overlay
//! takes the focus, then types them again ([`wraex_platform::window::retype`]); Enter copies
//! the plain value through the shell's clipboard, not `restoreClipboard`.

use rune::tok::TextStyle;
use rune::{Color, El, col, row, text, text_input};
use serde::Deserialize;
use wraex_core::quick_math::{QuickMathError, format_grouped};

use crate::theme::ds as tokens;
use crate::ui::ds::{Hint, card, footer, list_row, section_label};

/// The scene/card name, as `--scene quick-math` and the overlay's widget list spell it.
pub const WM_TYPE: &str = "quick-math";

/// The config's root key holding the bar's hotkey. Wraex's own: neither reference has a bar.
pub const CONFIG_KEY: &str = "quickMathKey";

/// The hotkey a config without [`CONFIG_KEY`] gets. No default hotkey of either reference uses it.
pub const DEFAULT_KEY: &str = "Alt + M";

/// Give a config the bar's default hotkey when it has no [`CONFIG_KEY`] at all. An explicit
/// `null` or `""` is the user clearing it (the settings recorder writes `null` on Backspace),
/// and is kept.
pub fn fill_defaults(config: &mut serde_json::Value) {
    if let serde_json::Value::Object(object) = config {
        object.entry(CONFIG_KEY.to_owned()).or_insert_with(|| serde_json::Value::String(DEFAULT_KEY.to_owned()));
    }
}

/// The config fields the bar reads: Wraex's own, which neither reference has.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfigView {
    /// `quickMathKey`; missing until [`fill_defaults`] adds it, and `null` when cleared.
    #[serde(default)]
    quick_math_key: Option<String>,
}

/// The configured hotkey, if the config has a non-empty one.
pub fn configured_key(config: &serde_json::Value) -> Option<String> {
    let view = ConfigView::deserialize(config).ok()?;
    view.quick_math_key.filter(|key| !key.is_empty())
}

/// How many submitted expressions ArrowUp/ArrowDown walk; older ones fall off the front.
pub const HISTORY: usize = 20;

/// The card's width: 480 pt, the mock's `width: 480px`.
pub const WIDTH: f32 = 480.0;

/// The card's height: the mock's 222 pt card (a 52 pt expression row, the 64 pt value block,
/// the 64 pt history section and the 40 pt footer, plus the 1 pt frame on each side).
pub const HEIGHT: f32 = 222.0;

/// What the empty field shows before anything is typed.
const PLACEHOLDER: &str = "1.5k / 3 + 20";

/// What the result caption says while nothing is typed: the two keys the footer names.
const HINT: &str = "Enter copies \u{b7} Esc closes";

/// The expression row's 16/24 type, as the mock's header.
const INPUT: TextStyle = TextStyle::new(16.0, 400.0).lh(24.0).features("'tnum' 1");
/// The value's 30/34 bold, as the mock's `570`.
const VALUE: TextStyle = TextStyle::new(30.0, 700.0).lh(34.0).features("'tnum' 1");
/// An error in the value's place: 18/24 at 500, red.
const ERROR: TextStyle = TextStyle::new(18.0, 500.0).lh(24.0).features("'tnum' 1");

/// The bar's state: whether it is open, what is typed, and the history.
#[derive(Debug, Clone, Default)]
pub struct QuickMath {
    /// Whether the card is drawn at all.
    pub open: bool,
    /// The expression field.
    pub input: rune::TextEdit,
    /// The submitted expressions, oldest first, consecutive duplicates collapsed and capped at
    /// [`HISTORY`].
    history: Vec<String>,
    /// The index into [`QuickMath::history`] ArrowUp/Down walk, while they walk it.
    browsing: Option<usize>,
    /// What was typed before the walk started; walking past the newest entry restores it.
    draft: String,
    /// What Enter produced, for the shell to copy. [`QuickMath::take_copied`] hands it over.
    copied: Option<String>,
}

impl QuickMath {
    /// Summon the bar: open it with an empty field. The history is kept. The field takes the
    /// keyboard as soon as the window has it: Rune focuses a text field through its model, which
    /// is what makes the first typed key land in the bar rather than the game.
    pub fn open(&mut self) {
        self.open = true;
        self.input.focused = true;
        self.input.replace_text("");
        self.stop_browsing();
    }

    /// Dismiss the bar. The field keeps what was typed, as a hidden widget's state does.
    pub const fn close(&mut self) {
        self.open = false;
    }

    /// `open ? close : open`.
    pub fn toggle(&mut self) {
        if self.open {
            self.close();
        } else {
            self.open();
        }
    }

    /// Replace the field's contents (scenes and tests), with the caret at the end.
    pub fn set_input(&mut self, text: &str) {
        self.input.replace_text(text);
        self.stop_browsing();
    }

    /// What is typed.
    pub fn text(&self) -> &str {
        &self.input.text
    }

    /// The field's value, or why it is not a number yet.
    pub fn result(&self) -> Result<f64, QuickMathError> {
        evaluate(self.text())
    }

    /// Enter: on a value, record the expression, hand [`format_plain`] to the shell, close, and
    /// return it. Anything else changes nothing.
    ///
    /// [`format_plain`]: wraex_core::quick_math::format_plain
    pub fn submit(&mut self) -> Option<String> {
        let Ok(value) = self.result() else {
            return None;
        };
        let expression = self.text().trim().to_owned();
        if self.history.last() != Some(&expression) {
            if self.history.len() == HISTORY {
                self.history.remove(0);
            }
            self.history.push(expression);
        }
        self.stop_browsing();
        self.close();
        let copied = wraex_core::quick_math::format_plain(value);
        self.copied = Some(copied.clone());
        Some(copied)
    }

    /// The value Enter produced, once.
    pub const fn take_copied(&mut self) -> Option<String> {
        self.copied.take()
    }

    /// `ArrowUp`: the previous expression into the field. The first Up saves the draft; Up at
    /// the oldest entry does nothing and answers false.
    pub fn history_back(&mut self) -> bool {
        let next = match self.browsing {
            Some(index) if index > 0 => index.saturating_sub(1),
            Some(_) => return false,
            None if self.history.is_empty() => return false,
            None => {
                self.draft = self.text().to_owned();
                self.history.len().saturating_sub(1)
            }
        };
        self.browsing = Some(next);
        let Some(expression) = self.history.get(next).cloned() else {
            return false;
        };
        self.input.replace_text(expression);
        true
    }

    /// `ArrowDown`: the next expression, or the draft after the newest one. False while the
    /// walk has not started.
    pub fn history_forward(&mut self) -> bool {
        let Some(index) = self.browsing else {
            return false;
        };
        let next = index.saturating_add(1);
        if let Some(expression) = self.history.get(next).cloned() {
            self.browsing = Some(next);
            self.input.replace_text(expression);
        } else {
            self.browsing = None;
            let draft = std::mem::take(&mut self.draft);
            self.input.replace_text(draft);
        }
        true
    }

    /// The submitted expressions, oldest first.
    pub fn history(&self) -> &[String] {
        &self.history
    }

    /// End a history walk without touching the field, as typing does.
    fn stop_browsing(&mut self) {
        self.browsing = None;
        self.draft.clear();
    }
}

/// The one place an expression is evaluated: #9's snippet lookup and #7's units plug in here.
fn evaluate(text: &str) -> Result<f64, QuickMathError> {
    wraex_core::quick_math::evaluate(text)
}

/// The bar: the expression row on top, the value under it, the history and the footer.
/// [`WIDTH`] wide and [`HEIGHT`] tall.
pub fn view<S: 'static>(state: &QuickMath, project: fn(&mut S) -> &mut QuickMath) -> El {
    let input = text_input(&state.input, INPUT)
        .key("quick-math-input")
        .w_full()
        .min_w(0.0)
        .h(INPUT.line_px())
        .single_line()
        // Upstream's fields are transparent on their card; only the card has a fill.
        .fill(Color::TRANSPARENT)
        .caret(tokens::gold(), tokens::gold().alpha(0.35))
        .color(tokens::fg())
        .label("Quick math")
        // The window's card is the only thing to type into, so it takes the keyboard when the
        // window gets focus.
        .autofocus()
        .placeholder(PLACEHOLDER, tokens::fg_muted())
        .placeholder_font(INPUT)
        .on_edit(move |s: &mut S| &mut project(s).input)
        // Whatever changed the text — a key, a paste — ends a history walk.
        .on_input_change(move |s: &mut S, _tx: &mut rune::Tx| project(s).stop_browsing())
        .on_submit(move |s: &mut S, _tx: &mut rune::Tx| {
            project(s).submit();
        })
        .on_input_key(move |s: &mut S, event: &rune::KeyEvent, _tx: &mut rune::Tx| {
            let math = project(s);
            match &event.key {
                rune::Key::Up => math.history_back(),
                rune::Key::Down => math.history_forward(),
                rune::Key::Escape => {
                    math.close();
                    true
                }
                // Typing starts a new expression: the walk is over before the edit lands.
                rune::Key::Text(_) | rune::Key::Backspace | rune::Key::Delete => {
                    math.stop_browsing();
                    false
                }
                _ => false,
            }
        });

    let copy = state.result().map_or_else(|_| "Copy".to_owned(), |value| format!("Copy {}", format_grouped(value)));
    card(WM_TYPE)
        .w(WIDTH)
        .h(HEIGHT)
        .child(
            row()
                .key("quick-math-input-row")
                .h(52.0)
                .px(16.0)
                .gap(10.0)
                .items_center()
                .border_sides([0.0, 0.0, 1.0, 0.0], tokens::divider())
                .child(text("=").key("quick-math-equals").font(INPUT).color(tokens::fg_muted()))
                .child(input),
        )
        .child(body(state))
        .child(footer(
            "quick-math-footer",
            Some(
                text("\u{2191}\u{2193} history")
                    .key("quick-math-footer-note")
                    .font(tokens::type_::BODY)
                    .color(tokens::fg_secondary()),
            ),
            vec![
                Hint::new("quick-math-hint-copy", copy, "\u{21b5}", true, move |s: &mut S| {
                    project(s).submit();
                }),
                Hint::new("quick-math-hint-close", "Close", "Esc", false, move |s: &mut S| {
                    project(s).close();
                }),
            ],
        ))
}

/// The card's body: the value block over the history section, which takes the rest.
fn body(state: &QuickMath) -> El {
    let mut history = col().key("quick-math-history-section").px(8.0).pb(8.0).grow(1.0).min_h(0.0);
    history = history.child(section_label("History").key("quick-math-history-header"));
    let mut list =
        col().key("quick-math-history").grow(1.0).min_h(0.0).scroll(rune::ScrollSpec { stick_bottom: false });
    // Newest first: ArrowUp walks the same order from the field.
    for (index, expression) in state.history().iter().enumerate().rev() {
        list = list.child(history_row(index, expression));
    }
    history = history.child(list);
    col().key("quick-math-body").grow(1.0).min_h(0.0).child(result_block(state)).child(history)
}

/// The value block: the grouped value (or the error, or the empty state's dash) and its caption.
fn result_block(state: &QuickMath) -> El {
    let (value, color, style, caption) = match state.result() {
        Ok(value) => (format_grouped(value), tokens::fg(), VALUE, "result"),
        Err(QuickMathError::Empty) => ("\u{2014}".to_owned(), tokens::fg_muted(), VALUE, HINT),
        // `5 +` and `(1 + 2`: the user is mid-expression, which is not an error yet.
        Err(QuickMathError::UnexpectedEnd | QuickMathError::UnclosedParen { .. }) => {
            ("\u{2026}".to_owned(), tokens::fg_muted(), VALUE, "result")
        }
        Err(error) => (error.to_string(), tokens::red(), ERROR, "result"),
    };
    row()
        .key("quick-math-result-row")
        .px(16.0)
        .pt(16.0)
        .pb(14.0)
        .gap(10.0)
        .items_center()
        .child(text(value).key("quick-math-result").font(style).color(color).truncate().min_w(0.0).max_w(WIDTH - 64.0))
        .child(text(caption).key("quick-math-result-caption").font(tokens::type_::BODY).color(tokens::fg_muted()))
}

/// One history row: the expression on the left, its value on the right.
fn history_row(index: usize, expression: &str) -> El {
    let key = format!("quick-math-history-{index}");
    let value = evaluate(expression).map(format_grouped).unwrap_or_default();
    list_row(&key, false)
        .h(30.0)
        .child(
            text(expression)
                .key(format!("{key}-expression"))
                .font(tokens::type_::BODY)
                .color(tokens::fg_secondary())
                .grow(1.0)
                .truncate(),
        )
        .child(text(value).key(format!("{key}-value")).font(tokens::type_::BODY).color(tokens::fg_secondary()))
}

#[cfg(test)]
#[expect(clippy::disallowed_macros, reason = "expected JSON written as literals")]
mod tests {
    use super::*;

    /// A bar that submitted `expressions`, oldest first.
    fn submitted(expressions: &[&str]) -> QuickMath {
        let mut bar = QuickMath::default();
        for expression in expressions {
            bar.set_input(expression);
            assert!(bar.submit().is_some(), "{expression:?} should evaluate");
        }
        bar
    }

    #[test]
    fn opening_clears_the_field_but_keeps_the_history() {
        let mut bar = submitted(&["1+1"]);
        bar.open();
        assert!(bar.open);
        assert_eq!(bar.text(), "");
        assert_eq!(bar.history(), ["1+1"]);
    }

    #[test]
    fn submit_copies_the_plain_value_and_closes() {
        let mut bar = QuickMath::default();
        bar.open();
        bar.set_input("1.5k / 3");
        assert_eq!(bar.submit().as_deref(), Some("500"));
        assert!(!bar.open);
        assert_eq!(bar.history(), ["1.5k / 3"]);
        assert_eq!(bar.take_copied().as_deref(), Some("500"));
        assert_eq!(bar.take_copied(), None, "handed over once");
    }

    #[test]
    fn submit_of_an_invalid_expression_changes_nothing() {
        let mut bar = QuickMath::default();
        bar.open();
        bar.set_input("5 / 0");
        assert_eq!(bar.submit(), None);
        assert!(bar.open, "the bar stays up so the expression can be fixed");
        let empty: &[String] = &[];
        assert_eq!(bar.history(), empty);
        assert_eq!(bar.take_copied(), None);

        bar.set_input("");
        assert_eq!(bar.submit(), None);
        assert_eq!(bar.history(), empty);
    }

    #[test]
    fn a_consecutive_duplicate_is_recorded_once() {
        let mut bar = QuickMath::default();
        for _ in 0..3 {
            bar.set_input("2+2");
            assert!(bar.submit().is_some());
        }
        assert_eq!(bar.history(), ["2+2"]);
    }

    #[test]
    fn the_history_is_capped_at_its_limit() {
        let expressions: Vec<String> = (0..HISTORY + 5).map(|n| format!("{n}+0")).collect();
        let mut bar = QuickMath::default();
        for expression in &expressions {
            bar.set_input(expression);
            assert!(bar.submit().is_some());
        }
        assert_eq!(bar.history().len(), HISTORY);
        assert_eq!(bar.history().first().map(String::as_str), Some("5+0"), "the oldest five fell off");
        assert_eq!(bar.history().last().map(String::as_str), Some("24+0"));
    }

    #[test]
    fn the_history_walk_restores_the_draft_after_the_newest() {
        let mut bar = submitted(&["1+1", "2+2"]);
        bar.open();
        bar.set_input("9+9");

        assert!(bar.history_back());
        assert_eq!(bar.text(), "2+2");
        assert!(bar.history_back());
        assert_eq!(bar.text(), "1+1");
        assert!(!bar.history_back(), "there is nothing older");
        assert_eq!(bar.text(), "1+1");

        assert!(bar.history_forward());
        assert_eq!(bar.text(), "2+2");
        assert!(bar.history_forward());
        assert_eq!(bar.text(), "9+9", "the draft came back");
        assert!(!bar.history_forward(), "not walking any more");
    }

    #[test]
    fn back_with_no_history_answers_false() {
        let mut bar = QuickMath::default();
        bar.open();
        assert!(!bar.history_back());
        assert_eq!(bar.text(), "");
    }

    #[test]
    fn forward_without_a_walk_answers_false() {
        let mut bar = submitted(&["1+1"]);
        bar.open();
        assert!(!bar.history_forward());
        assert_eq!(bar.text(), "");
    }

    #[test]
    fn opening_ends_a_walk() {
        let mut bar = submitted(&["1+1"]);
        bar.open();
        assert!(bar.history_back());
        assert_eq!(bar.text(), "1+1");
        bar.close();
        bar.open();
        assert_eq!(bar.text(), "");
        assert!(!bar.history_forward(), "the walk is over");
    }

    #[test]
    fn toggle_flips_the_open_state() {
        let mut bar = QuickMath::default();
        assert!(!bar.open, "closed by default");
        bar.toggle();
        assert!(bar.open);
        bar.toggle();
        assert!(!bar.open);
    }

    #[test]
    fn giving_a_config_the_default_key_leaves_a_cleared_one_alone() {
        // A config without the key gets the default.
        let mut config = serde_json::json!({ "overlayKey": "Shift + Space" });
        fill_defaults(&mut config);
        assert_eq!(configured_key(&config).as_deref(), Some(DEFAULT_KEY));
        assert_eq!(config[CONFIG_KEY], serde_json::json!(DEFAULT_KEY));

        // `null` and `""` are the user clearing it: both stay.
        let mut cleared = serde_json::json!({ CONFIG_KEY: null });
        fill_defaults(&mut cleared);
        assert_eq!(cleared[CONFIG_KEY], serde_json::Value::Null);
        assert_eq!(configured_key(&cleared), None);
        let mut empty = serde_json::json!({ CONFIG_KEY: "" });
        fill_defaults(&mut empty);
        assert_eq!(configured_key(&empty), None);

        // A configured key is kept, including one that is not the default.
        let mut custom = serde_json::json!({ CONFIG_KEY: "Ctrl + Q" });
        fill_defaults(&mut custom);
        assert_eq!(configured_key(&custom).as_deref(), Some("Ctrl + Q"));
        assert_eq!(configured_key(&serde_json::json!({})), None);
    }
}
