//! Minimap window behaviour (`minimap_window.cpp`): the delayed
//! refresh timer, the view-box gate and click-to-centre. The pixel
//! raster itself (1 px per tile, `tile->getMiniMapColor()`) and the
//! window bounds live in `rme-data::minimap`; the GUI owns the
//! texture and feeds this state machine monotonic millisecond
//! timestamps.

/// `MinimapWindow::DelayedUpdate` / `OnDelayedUpdate`: a one-shot
/// timer restarted on every update request, so the minimap only
/// repaints once actions have stopped for `MINIMAP_UPDATE_DELAY`
/// milliseconds (default 333). `GUI::UpdateMinimap(true)` and the
/// click handler repaint immediately instead.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MinimapUpdateTimer {
    deadline_ms: Option<u64>,
}

impl MinimapUpdateTimer {
    pub fn new() -> Self {
        Self::default()
    }

    /// `DelayedUpdate`: (re)start the one-shot timer. Restarting a
    /// running `wxTimer` resets its countdown, so continuous
    /// painting/scrolling keeps deferring the repaint. A
    /// non-positive delay is due immediately.
    pub fn request(&mut self, now_ms: u64, delay_ms: i32) {
        self.deadline_ms = Some(now_ms.saturating_add(delay_ms.max(0) as u64));
    }

    /// Whether a repaint is pending.
    pub fn pending(&self) -> bool {
        self.deadline_ms.is_some()
    }

    /// Milliseconds until the pending repaint is due, for scheduling
    /// the GUI's next frame; `None` when nothing is pending.
    pub fn remaining_ms(&self, now_ms: u64) -> Option<u64> {
        self.deadline_ms
            .map(|deadline| deadline.saturating_sub(now_ms))
    }

    /// `OnDelayedUpdate`: true (once) when the deadline has passed,
    /// consuming the pending repaint.
    pub fn take_due(&mut self, now_ms: u64) -> bool {
        match self.deadline_ms {
            Some(deadline) if now_ms >= deadline => {
                self.deadline_ms = None;
                true
            }
            _ => false,
        }
    }

    /// An immediate repaint (`UpdateMinimap(true)`, click, resize)
    /// supersedes any pending delayed one.
    pub fn cancel(&mut self) {
        self.deadline_ms = None;
    }
}

/// Whether the white view box is drawn: `MINIMAP_VIEW_BOX`
/// (default on) in `MinimapWindow::OnPaint`.
pub fn minimap_view_box_visible(setting: i32) -> bool {
    setting != 0
}

/// `MinimapWindow::OnMouseClick`: the clicked minimap pixel maps
/// 1:1 to a tile offset from the window's last start corner, and
/// the canvas centres there on the current floor.
pub fn minimap_click_centre(
    last_start_x: i32,
    last_start_y: i32,
    click_x: i32,
    click_y: i32,
) -> (i32, i32) {
    (last_start_x + click_x, last_start_y + click_y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_update_restarts_and_fires_once() {
        let mut timer = MinimapUpdateTimer::new();
        assert!(!timer.pending());
        assert!(!timer.take_due(10_000));

        timer.request(1_000, 333);
        assert!(timer.pending());
        assert_eq!(timer.remaining_ms(1_100), Some(233));
        assert!(!timer.take_due(1_332));

        // A new request while painting restarts the countdown
        // instead of letting the first deadline fire.
        timer.request(1_300, 333);
        assert!(!timer.take_due(1_333));
        assert_eq!(timer.remaining_ms(1_300), Some(333));
        assert!(timer.take_due(1_633));
        assert!(!timer.pending());
        assert!(!timer.take_due(2_000));
        assert_eq!(timer.remaining_ms(2_000), None);
    }

    #[test]
    fn immediate_repaint_cancels_and_zero_delay_is_due() {
        let mut timer = MinimapUpdateTimer::new();
        timer.request(500, 333);
        timer.cancel();
        assert!(!timer.take_due(10_000));

        timer.request(500, 0);
        assert!(timer.take_due(500));
        timer.request(500, -10);
        assert!(timer.take_due(500));
    }

    #[test]
    fn view_box_gate_and_click_centre() {
        assert!(minimap_view_box_visible(1));
        assert!(minimap_view_box_visible(-1));
        assert!(!minimap_view_box_visible(0));
        assert_eq!(minimap_click_centre(100, 200, 5, 7), (105, 207));
    }
}
