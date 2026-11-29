//! The design system's behaviour: a footer hint and a segmented control run their callbacks.
//!
//! The `design-kit` scene (`--scene design-kit`) draws the same builders for visual review;
//! these tests drive them with a tiny state of their own and read the element tree.

use rune::runtime::ElementInfo;
use rune::text::TextSystem;
use rune::{Cx, El, Env, Runtime, col, row};

use crate::theme;
use crate::ui::ds;

/// What the test view's handlers write.
#[derive(Debug, Default)]
struct State {
    /// The hint's presses.
    presses: usize,
    /// The last segment picked.
    picked: String,
}

/// A column with a footer hint and a segmented control, keyed for `Runtime::find`.
fn view(_state: &State, _cx: &mut Cx<State>) -> El {
    col()
        .w_full()
        .h_full()
        .fill(theme::ds::backdrop())
        .child(ds::footer(
            "test-footer",
            None,
            vec![ds::Hint::new("test-hint", "Copy whisper", "↵", true, |state: &mut State| {
                state.presses = state.presses.saturating_add(1);
            })],
        ))
        .child(row().padding(8.0).child(ds::segmented(
            "test-seg",
            &[("chaos", "Chaos"), ("exalted", "Exalted")],
            "chaos",
            |state: &mut State, id: &str| state.picked = id.to_owned(),
        )))
}

fn runtime() -> Runtime<State> {
    let text = TextSystem::new(theme::FONTS, theme::FAMILIES);
    let mut runtime = Runtime::with_text(State::default(), view, (600.0, 640.0), Env::new(true, 1.0), text);
    runtime.frame(0.0);
    runtime
}

fn click(runtime: &mut Runtime<State>, key: &str) {
    let (x, y) = runtime.find(key).unwrap_or_else(|| panic!("no element keyed `{key}`"));
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(1.0 / 60.0);
}

fn element<'a>(elements: &'a [ElementInfo], key: &str) -> Option<&'a ElementInfo> {
    elements.iter().find(|element| element.key.as_deref() == Some(key))
}

fn text_of(runtime: &Runtime<State>, key: &str) -> Option<String> {
    let elements = runtime.elements();
    element(&elements, key)?.text.clone()
}

/// `footer`: the hint is a button with a keycap, and pressing it runs `on_press`.
#[test]
fn a_footer_hint_is_pressable() {
    let mut runtime = runtime();
    assert_eq!(text_of(&runtime, "test-hint-label").as_deref(), Some("Copy whisper"));
    assert!(runtime.find("test-hint-keycap").is_some(), "no keycap in the hint");
    click(&mut runtime, "test-hint");
    assert_eq!(runtime.state.presses, 1);
}

/// `segmented`: pressing a segment calls `on_pick` with that segment's id.
#[test]
fn a_segment_reports_its_id() {
    let mut runtime = runtime();
    click(&mut runtime, "test-seg-exalted");
    assert_eq!(runtime.state.picked, "exalted");
    click(&mut runtime, "test-seg-chaos");
    assert_eq!(runtime.state.picked, "chaos");
}
