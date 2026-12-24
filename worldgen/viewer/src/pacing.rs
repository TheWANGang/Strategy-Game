//! How often the world view draws: about 120 frames a second at most, however fast the screen is.
//! `?fps=` / `VIEWER_FPS` sets another cap, 0 none. Input still draws at once, and may go over
//! the cap.
//!
//! A cap that merely waits a sixtieth of a second loses frames on a 60 Hz screen, whenever the
//! wait ends just after the refresh it was meant for. So the wait is always for a whole number
//! of refreshes, the fewest that come to nearly the cap's time, and a screen that needs only
//! one is not held back at all.

use std::time::Duration;

use web_time::Instant;

/// The cap unless the page or the environment gives another (frames a second).
pub const FPS: f32 = 120.0;

/// The caps to choose from under View.
pub const CAPS: [f32; 2] = [60.0, 120.0];

/// How much sooner than the cap's time a frame may come: half a refresh at 120 Hz, so every
/// refresh of a 60 Hz screen and every second one of a 120 Hz screen counts, with room to spare.
/// Less for caps over 60, never more than a quarter of the frame.
fn slack_s(frame_s: f64) -> f64 {
    (1.0 / 240.0_f64).min(frame_s / 4.0)
}

/// Natively nothing ties the timer to the screen: slightly fast, it lets the screen hold the
/// frames up should the screen turn out slower than it says; slightly slow, it would miss some.
#[cfg(not(target_arch = "wasm32"))]
const EARLY: f64 = 0.995;

pub struct Pacing {
    /// Seconds a frame is to last; none without a cap.
    frame_s: Option<f64>,
    /// When the next frame that no input asks for is due.
    #[cfg(not(target_arch = "wasm32"))]
    due: Option<Instant>,
}

impl Pacing {
    pub fn new(fps: f32) -> Self {
        Self {
            frame_s: (fps.is_finite() && fps > 0.0).then(|| 1.0 / f64::from(fps.max(0.1))),
            #[cfg(not(target_arch = "wasm32"))]
            due: None,
        }
    }

    /// How long to wait before the next frame. The browser only draws at a refresh, the first
    /// after the wait is over, so its rate need not be known. The wait counts from this frame's
    /// refresh: from when the browser came round to us, a few milliseconds late on a busy
    /// machine, it could run past the next one and lose it.
    #[cfg(target_arch = "wasm32")]
    pub fn wait(&mut self, _began: Instant, _refresh_hz: Option<f32>) -> Duration {
        let Some(frame_s) = self.frame_s else { return Duration::ZERO };
        let since_refresh_s = web_sys::window()
            .and_then(|w| {
                let refresh_ms = w.document()?.timeline().current_time()?;
                Some((w.performance()?.now() - refresh_ms) / 1000.0)
            })
            .unwrap_or(0.0);
        Duration::from_secs_f64((frame_s - slack_s(frame_s) - since_refresh_s.max(0.0)).max(0.0))
    }

    /// How long to wait before the next frame, after one begun at `began`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn wait(&mut self, began: Instant, refresh_hz: Option<f32>) -> Duration {
        let Some(step) = self.frame_s.and_then(|s| timer_s(s, refresh_hz)) else {
            return Duration::ZERO;
        };
        let step = Duration::from_secs_f64(step);
        // Counted from when this frame was due, not from when it came, or every late wake-up
        // would add to the frame. A frame that input brought forward leaves the time as it was.
        let due = match self.due {
            Some(due) if due > began => due.min(began + step),
            Some(due) if due + step > began => due + step,
            _ => began + step,
        };
        self.due = Some(due);
        due.saturating_duration_since(Instant::now())
    }
}

/// Seconds between frames that a timer has to keep; none where the screen itself is slow enough.
#[cfg(not(target_arch = "wasm32"))]
fn timer_s(frame_s: f64, refresh_hz: Option<f32>) -> Option<f64> {
    let Some(hz) = refresh_hz.map(f64::from).filter(|hz| *hz >= 1.0) else {
        return Some(frame_s * EARLY);
    };
    let refreshes = ((frame_s - slack_s(frame_s)) * hz).ceil();
    (refreshes > 1.0).then(|| refreshes / hz * EARLY)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rate a cap comes to on a screen; none where the screen alone sets the pace.
    fn rate(fps: f64, hz: f32) -> Option<f64> {
        timer_s(1.0 / fps, Some(hz)).map(|s| (EARLY / s).round())
    }

    #[test]
    fn slow_screens_are_not_held_back() {
        for hz in [30.0, 50.0, 59.94, 60.0, 60.02, 75.0] {
            assert_eq!(rate(60.0, hz), None, "{hz} Hz");
        }
        for hz in [60.0, 119.88, 120.0, 120.02, 144.0] {
            assert_eq!(rate(120.0, hz), None, "{hz} Hz");
        }
    }

    #[test]
    fn fast_screens_draw_every_nth_refresh() {
        assert_eq!(rate(60.0, 119.88), Some(60.0));
        assert_eq!(rate(60.0, 120.0), Some(60.0));
        assert_eq!(rate(60.0, 144.0), Some(72.0));
        assert_eq!(rate(60.0, 165.0), Some(55.0));
        assert_eq!(rate(30.0, 60.0), Some(30.0));
        assert_eq!(rate(120.0, 240.0), Some(120.0));
        assert_eq!(rate(120.0, 360.0), Some(120.0));
    }

    #[test]
    fn late_frames_do_not_add_up() {
        let mut pacing = Pacing::new(10.0);
        let start = Instant::now();
        let step = Duration::from_secs_f64(0.1 * EARLY);
        pacing.wait(start, None);
        assert_eq!(pacing.due, Some(start + step));
        // Drawn early for some input: the time stands.
        pacing.wait(start + step / 2, None);
        assert_eq!(pacing.due, Some(start + step));
        // Woken a little late.
        pacing.wait(start + step + step / 10, None);
        assert_eq!(pacing.due, Some(start + step * 2));
        // Far behind: start again from here rather than hurry to catch up.
        pacing.wait(start + step * 9, None);
        assert_eq!(pacing.due, Some(start + step * 10));
    }

    #[test]
    fn no_cap() {
        for fps in [0.0, -1.0, f32::NAN] {
            assert_eq!(Pacing::new(fps).wait(Instant::now(), Some(120.0)), Duration::ZERO);
        }
    }
}
