//! `ref/apt/renderer/src/web/stopwatch/WidgetTimer.vue` in Rune: the overlay's stopwatch.
//!
//! A translucent card over the game with `HH:MM:SS` in large Inter tabular digits, a `Paused`
//! badge while it is stopped, and a play/pause and a reset button. A running stopwatch keeps its
//! `invisible-on-blur` flag cleared, so the overlay may lose focus without hiding it; a stopped
//! one under a second re-arms it, as `stop()` does.
//!
//! `toggleKey` and `resetKey` are bound by the platform; the events they produce reach
//! [`crate::widgets::Overlay::widget_action`] as `stopwatch-start-stop:<wmId>` and
//! `stopwatch-reset:<wmId>`, which this widget's state answers.
//!
//! The clock is the runtime's: `AppSpec::poll` hands the app `clock` (virtual in headless runs),
//! and the widget advances `millis` by the difference, exactly as `Date.now()` does upstream;
//! the buttons take the same clock through `Tx::clock()`. A test can therefore start it and
//! `frame(1.0)` to see `00:00:01`.

use rune::tok::TextStyle;
use rune::{El, row, text};
use std::time::Duration;
use wraex_core::num::f64_to_u64;

use crate::theme::ds;
use crate::ui::ds::overlay_card;
use crate::widgets::{Overlay, Project, Widget, icon};

/// `WidgetSpec.type`; the config calls the widget `timer` and the menu calls it Stopwatch.
pub const WM_TYPE: &str = "timer";

/// The clock: 28/32 at 600 with tabular figures (the design's root sets `tabular-nums`) and the
/// mock's `-0.01em` tracking. Every digit advances one cell, so the clock never jitters.
const TIME: TextStyle = TextStyle::new(28.0, 600.0).lh(32.0).tracking(-0.28).features("'tnum' 1");

/// The `Paused` badge's 11/600 label, on the keycap's 18 pt line so the pill is 20 pt tall.
const BADGE: TextStyle = TextStyle::new(11.0, 600.0).lh(18.0);

/// `WidgetTimer.vue`'s state: `isRunning`, `millis` and `prevTick`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Timer {
    pub running: bool,
    /// `millis`: milliseconds accumulated while running (the unit `Date.now()` returns).
    pub millis: f64,
    /// `prevTick`: the clock reading the last span was measured from, in milliseconds.
    pub prev_tick: f64,
}

impl Timer {
    /// `start()`: run from `now`.
    pub const fn start(&mut self, now_ms: f64) {
        self.running = true;
        self.prev_tick = now_ms;
    }

    /// `reset()`: zero it, or restart at one second while running (`(isRunning) ? 1000 : 0`).
    pub const fn reset(&mut self, now_ms: f64) {
        self.prev_tick = now_ms;
        self.millis = if self.running { 1000.0 } else { 0.0 };
    }

    /// `updateTime()`: add the time since the last tick. True when a displayed second changed
    /// (upstream re-renders `formatted` from a one-second interval; the port redraws on the
    /// second, not on every frame).
    pub fn update(&mut self, now_ms: f64) -> bool {
        if !self.running {
            return false;
        }
        let before = self.seconds();
        // The runtime's clock is seconds as `f64`, so a frame's milliseconds can land a hair
        // under a whole one (59.999… s after sixty 1 s frames); `Date.now()`'s are integers, so
        // round to the millisecond the reference would have had.
        self.millis = (self.millis + (now_ms - self.prev_tick).max(0.0)).round();
        self.prev_tick = now_ms;
        self.seconds() != before
    }

    /// The whole seconds counted, `Duration.fromMillis(millis)`'s `h * 3600 + m * 60 + s`.
    fn seconds(&self) -> u64 {
        f64_to_u64((self.millis / 1000.0).floor().max(0.0))
    }

    /// The time until the displayed second changes, measured from `now_ms` (milliseconds), or
    /// `None` when the clock is stopped.
    ///
    /// Nothing redraws between frames on its own, so a running clock has to ask for the frame
    /// its next second lands in ([`crate::widgets::Overlay::next_tick_in`]): once a second, not
    /// once a frame. `millis` only moves in [`Timer::update`], so a caller that runs before the
    /// frame's poll (the shell's) still gets the remainder the clock really has.
    pub fn next_tick_in(&self, now_ms: f64) -> Option<Duration> {
        if !self.running {
            return None;
        }
        let elapsed = self.millis + (now_ms - self.prev_tick).max(0.0);
        let into_second = elapsed.rem_euclid(1000.0);
        // A whole second is left on a boundary, and at least a millisecond otherwise: a wake that
        // is already due would only redraw the second that is on screen.
        let left_ms = (1000.0 - into_second).max(1.0);
        Some(Duration::from_secs_f64(left_ms / 1000.0))
    }

    /// `formatted`: `(hours, minutes, seconds)`, each `String(...).padStart(2, '0')` (the seconds
    /// floored, as `Math.floor(dur.seconds)` does).
    pub fn formatted(&self) -> (String, String, String) {
        let total = self.seconds();
        (format!("{:02}", total / 3600), format!("{:02}", (total % 3600) / 60), format!("{:02}", total % 60))
    }
}

/// The translucent card with the clock, the `Paused` badge and the controls.
pub fn view<S: 'static>(overlay: &Overlay, widget: &Widget, project: Project<S>) -> El {
    let id = widget.wm_id;
    let timer = overlay.timer(id);
    let running = timer.is_some_and(|timer| timer.running);
    let (hours, minutes, seconds) = timer.map(Timer::formatted).unwrap_or_default();
    // The design's badge is a status pill, titled: `Paused`, not the sentence-case i18n string.
    let paused = crate::settings::t(overlay.game, "stopwatch.paused");
    let paused = capitalised(&paused);

    let digits = |key: &str, value: String| text(value).key(key.to_owned()).font(TIME).color(ds::fg());
    let colon = |key: &str| text(":").key(key.to_owned()).font(TIME).color(ds::fg());
    let mut content = row().key("stopwatch").gap(12.0).items_center().child(
        row()
            .key("stopwatch-time")
            .items_center()
            .child(digits("stopwatch-time-hours", hours))
            .child(colon("stopwatch-time-colon-0"))
            .child(digits("stopwatch-time-minutes", minutes))
            .child(colon("stopwatch-time-colon-1"))
            .child(digits("stopwatch-time-seconds", seconds)),
    );
    if !running {
        // The mock's `Paused`: an orange tint with a lighter orange label, 1/6 padding.
        content = content.child(
            row()
                .key("stopwatch-paused")
                .px(6.0)
                .py(1.0)
                .radius(ds::RADIUS_KEYCAP)
                .fill(ds::orange().alpha(0.18))
                .items_center()
                .child(text(paused).key("stopwatch-paused-label").font(BADGE).color(ds::orange())),
        );
    }
    // The controls stay while the widget is moved: they are in flow here, so hiding them would
    // resize the card (and slide the hover panel out from under the pointer).
    content = content.child(controls(overlay, id, running, project));
    overlay_card("stopwatch-card").pl(14.0).pr(8.0).py(8.0).child(content)
}

/// `.controls`: the play/pause and reset buttons, 30 pt squares beside the clock.
fn controls<S: 'static>(overlay: &Overlay, id: u32, running: bool, project: Project<S>) -> El {
    /// One 30 pt square button: `rgba(255,255,255,0.08)`, an 8 pt radius, its glyph centred.
    fn button<S: 'static>(key: &str, glyph: El, press: impl Fn(&mut S, &mut rune::Tx) + 'static) -> El {
        row()
            .key(key)
            .size(30.0, 30.0)
            .radius(8.0)
            .fill(rune::Color::WHITE.alpha(0.08))
            .hover(rune::Color::WHITE.alpha(0.12))
            .center()
            .focusable(true)
            .role("button")
            .on_press_tx(move |s: &mut S, tx: &mut rune::Tx| press(s, tx))
            .child(glyph)
    }
    let (play_pause_key, play_pause_icon) = if running {
        ("stopwatch-pause", icon::pause(12.0, ds::fg()))
    } else {
        ("stopwatch-play", icon::play(12.0, ds::fg()))
    };
    row()
        .key("stopwatch-controls")
        .gap(12.0)
        .child(
            button(play_pause_key, play_pause_icon, move |s: &mut S, tx: &mut rune::Tx| {
                let now = tx.clock() * 1000.0;
                project(s).timer_toggle(id, now);
            })
            .label(crate::settings::t(overlay.game, "stopwatch.toggle_key")),
        )
        .child(
            button("stopwatch-reset", icon::redo(13.0, ds::fg()), move |s: &mut S, tx: &mut rune::Tx| {
                let now = tx.clock() * 1000.0;
                project(s).timer_reset(id, now);
            })
            .label(crate::settings::t(overlay.game, "stopwatch.reset_key")),
        )
}

/// A status label with its first letter raised, for the design's `Paused` pill (`text-transform:
/// capitalize` is not a Rune style).
fn capitalised(label: &str) -> String {
    let mut characters = label.chars();
    characters.next().map_or_else(String::new, |first| first.to_uppercase().chain(characters).collect())
}
