//! Sprite animation phases: a port of `Animator` / `FrameDuration` from
//! `source/graphics.cpp` (itself borrowed from OTClient).
//!
//! Time is explicit (`now_ms`, milliseconds on a monotonic clock, like
//! `GraphicManager::getElapsedTime`) instead of read from a global timer,
//! and each animator carries its own seeded `std::mt19937` port
//! ([`crate::mt19937`]) instead of drawing from the original's one
//! process-global generator seeded from `random_device`; the engine and
//! the `uniform_random` distribution are bit-exact, only the seeding and
//! sharing differ, which keeps sequences reproducible in tests.
//!
//! Deviations from the original, all fixing dead code paths:
//! - `Animator::reset` in the original sets `async = false`, and both the
//!   constructor and the loaders call `reset`, so the asynchronous branch
//!   of `setFrame`/`getFrame` can never run and the protobuf
//!   `synchronized` flag is ignored. Here `reset` preserves `async`.
//! - The original ignores `ANIMATION_LOOP_TYPE_PINGPONG` (`loop_type`
//!   -1): it passes only `loop_count` (unsigned) to `Animator`, whose
//!   ping-pong branch needs a negative count. [`Animator::from_animation`]
//!   maps ping-pong to a negative count, as the data intends.
//! - The original ignores `random_start_phase`; here it selects the
//!   random start frame (`-1`) the `Animator` already supports.

use crate::appearances::SpriteAnimation;
use crate::mt19937::Mt19937;

/// Default phase length (`ITEM_FRAME_DURATION`) before real durations
/// are installed.
pub const ITEM_FRAME_DURATION: i32 = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameDuration {
    pub min: i32,
    pub max: i32,
}

impl FrameDuration {
    pub fn new(min: i32, max: i32) -> Self {
        Self { min, max }
    }

    /// One sampled duration: `min` when fixed, else uniform in
    /// `min..=max` (`FrameDuration::getDuration` + `uniform_random`,
    /// which swaps a reversed range).
    fn sample(&self, animator: &mut Animator) -> i64 {
        if self.min == self.max {
            i64::from(self.min)
        } else {
            i64::from(animator.uniform_random(self.min, self.max))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    Forward,
    Backward,
}

/// Animation state for one item/outfit type, shared by every instance
/// drawn (the original keeps one `Animator` per `GameSprite`).
#[derive(Debug, Clone)]
pub struct Animator {
    frame_count: usize,
    start_frame: i32,
    /// 0 = loop forever, >0 = that many loops, <0 = ping-pong.
    loop_count: i32,
    is_async: bool,
    durations: Vec<FrameDuration>,
    current_frame: usize,
    current_loop: i32,
    /// Milliseconds left in the current frame.
    current_duration: i64,
    /// Sum of the maximum phase durations (`reset`).
    total_duration: i64,
    direction: Direction,
    last_time: i64,
    is_complete: bool,
    rng: Mt19937,
}

impl Animator {
    /// `Animator(frame_count, start_frame, loop_count, async)` with
    /// default 500 ms phases, reset at `now_ms`. `start_frame` -1 means
    /// a random start. Install real durations with
    /// [`Animator::set_frame_duration`] and call [`Animator::reset`]
    /// again, as the original loaders do, or use
    /// [`Animator::from_animation`].
    pub fn new(
        frame_count: usize,
        start_frame: i32,
        loop_count: i32,
        is_async: bool,
        seed: u64,
        now_ms: i64,
    ) -> Self {
        let mut animator = Self {
            frame_count,
            start_frame,
            loop_count,
            is_async,
            durations: vec![
                FrameDuration::new(ITEM_FRAME_DURATION, ITEM_FRAME_DURATION);
                frame_count
            ],
            current_frame: 0,
            current_loop: 0,
            current_duration: 0,
            total_duration: 0,
            direction: Direction::Forward,
            last_time: 0,
            is_complete: false,
            // The original seeds from `random_device` (a `uint32_t`);
            // the explicit seed truncates the same way.
            rng: Mt19937::new(seed as u32),
        };
        animator.reset(now_ms);
        animator
    }

    /// Build from a protobuf `SpriteAnimation`
    /// (`loadItemSpriteMetadata` / `loadOutfitSpriteMetadata`):
    /// asynchronous when not synchronized, start phase from
    /// `default_start_phase` (cast through `i8` as in the original) or
    /// random when `random_start_phase` is set. `None` when the
    /// animation carries no phases.
    pub fn from_animation(animation: &SpriteAnimation, seed: u64, now_ms: i64) -> Option<Self> {
        if animation.phases.is_empty() {
            return None;
        }
        let start_frame = if animation.random_start_phase {
            -1
        } else {
            i32::from(animation.default_start_phase as u8 as i8)
        };
        let loop_count = if animation.loop_type < 0 {
            -1
        } else {
            animation.loop_count.min(i32::MAX as u32) as i32
        };
        let mut animator = Self::new(
            animation.phases.len(),
            start_frame,
            loop_count,
            !animation.synchronized,
            seed,
            now_ms,
        );
        for (index, phase) in animation.phases.iter().enumerate() {
            animator.set_frame_duration(
                index,
                phase.duration_min.min(i32::MAX as u32) as i32,
                phase.duration_max.min(i32::MAX as u32) as i32,
            );
        }
        animator.reset(now_ms);
        Some(animator)
    }

    pub fn frame_count(&self) -> usize {
        self.frame_count
    }

    pub fn current_frame(&self) -> usize {
        self.current_frame
    }

    pub fn is_complete(&self) -> bool {
        self.is_complete
    }

    pub fn is_async(&self) -> bool {
        self.is_async
    }

    pub fn loop_count(&self) -> i32 {
        self.loop_count
    }

    pub fn total_duration(&self) -> i64 {
        self.total_duration
    }

    pub fn durations(&self) -> &[FrameDuration] {
        &self.durations
    }

    /// `getFrameDuration(frame)->setValues(min, max)`; out-of-range
    /// frames are ignored instead of asserted.
    pub fn set_frame_duration(&mut self, frame: usize, min: i32, max: i32) {
        if let Some(duration) = self.durations.get_mut(frame) {
            *duration = FrameDuration::new(min, max);
        }
    }

    /// `getStartFrame`: the configured start, or a random frame when
    /// it is -1. Clamped into range (the original only asserts).
    pub fn start_frame(&mut self) -> usize {
        if self.frame_count == 0 {
            return 0;
        }
        if self.start_frame > -1 {
            (self.start_frame as usize).min(self.frame_count - 1)
        } else {
            self.uniform_random(0, self.frame_count as i32 - 1) as usize
        }
    }

    /// `Animator::getFrame` at `now_ms`: advance at most one frame per
    /// call (a synchronous animator that fell further behind
    /// recalculates its phase from the clock instead).
    pub fn get_frame(&mut self, now_ms: i64) -> usize {
        if self.frame_count == 0 {
            return 0;
        }
        if now_ms != self.last_time && !self.is_complete {
            let elapsed = now_ms - self.last_time;
            if elapsed >= self.current_duration {
                let frame = if self.loop_count < 0 {
                    self.ping_pong_frame()
                } else {
                    self.loop_frame()
                };
                if self.current_frame != frame {
                    let duration = self.duration_of(frame) - (elapsed - self.current_duration);
                    if duration < 0 && !self.is_async {
                        self.calculate_synchronous(now_ms);
                    } else {
                        self.current_frame = frame;
                        self.current_duration = duration.max(0);
                    }
                } else {
                    self.is_complete = true;
                }
            } else {
                self.current_duration -= elapsed;
            }
            self.last_time = now_ms;
        }
        self.current_frame
    }

    /// `Animator::setFrame`: -1 = start frame, 254 = random frame,
    /// 255 = first frame (async restart), a valid index = that frame;
    /// synchronous animators ignore the argument and recalculate.
    pub fn set_frame(&mut self, frame: i32, now_ms: i64) {
        if self.frame_count == 0 || self.current_frame as i32 == frame {
            return;
        }
        if self.is_async {
            self.current_frame = match frame {
                255 => 0,
                254 => self.uniform_random(0, self.frame_count as i32 - 1) as usize,
                frame if frame >= 0 && (frame as usize) < self.frame_count => frame as usize,
                _ => self.start_frame(),
            };
            self.is_complete = false;
            self.last_time = now_ms;
            self.current_duration = self.duration_of(self.current_frame);
            self.current_loop = 0;
        } else {
            self.calculate_synchronous(now_ms);
        }
    }

    /// `Animator::reset`: recompute the total duration and restart.
    /// Unlike the original this keeps the async flag (see module docs).
    pub fn reset(&mut self, now_ms: i64) {
        self.total_duration = self
            .durations
            .iter()
            .map(|duration| i64::from(duration.max))
            .sum();
        self.is_complete = false;
        self.direction = Direction::Forward;
        self.current_loop = 0;
        self.set_frame(-1, now_ms);
    }

    fn duration_of(&mut self, frame: usize) -> i64 {
        match self.durations.get(frame).copied() {
            Some(duration) => duration.sample(self),
            None => 0,
        }
    }

    fn ping_pong_frame(&mut self) -> usize {
        let mut count: i32 = match self.direction {
            Direction::Forward => 1,
            Direction::Backward => -1,
        };
        let next = self.current_frame as i32 + count;
        if next < 0 || next >= self.frame_count as i32 {
            self.direction = match self.direction {
                Direction::Forward => Direction::Backward,
                Direction::Backward => Direction::Forward,
            };
            count *= -1;
        }
        (self.current_frame as i32 + count).clamp(0, self.frame_count.saturating_sub(1) as i32)
            as usize
    }

    fn loop_frame(&mut self) -> usize {
        let next = self.current_frame + 1;
        if next < self.frame_count {
            return next;
        }
        if self.loop_count == 0 {
            return 0;
        }
        if self.current_loop < self.loop_count - 1 {
            self.current_loop += 1;
            return 0;
        }
        self.current_frame
    }

    /// Phase from the absolute clock, so every synchronized animation
    /// of the same length is in step (`calculateSynchronous`).
    fn calculate_synchronous(&mut self, now_ms: i64) {
        if now_ms > 0 && self.total_duration > 0 {
            let elapsed = now_ms % self.total_duration;
            let mut total_time = 0i64;
            for frame in 0..self.frame_count {
                let duration = self.duration_of(frame);
                if elapsed >= total_time && elapsed < total_time + duration {
                    self.current_frame = frame;
                    self.current_duration = duration - (elapsed - total_time);
                    break;
                }
                total_time += duration;
            }
            self.last_time = now_ms;
        }
    }

    /// Uniform in `min..=max` (`common.cpp`'s `uniform_random` over
    /// the `std::mt19937` port; equal bounds draw nothing, reversed
    /// bounds swap).
    fn uniform_random(&mut self, min: i32, max: i32) -> i32 {
        self.rng.uniform_random(min, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearances::SpritePhase;

    fn make_animator(
        durations: &[(i32, i32)],
        start_frame: i32,
        loop_count: i32,
        is_async: bool,
        now_ms: i64,
    ) -> Animator {
        let mut animator = Animator::new(
            durations.len(),
            start_frame,
            loop_count,
            is_async,
            42,
            now_ms,
        );
        for (index, (min, max)) in durations.iter().enumerate() {
            animator.set_frame_duration(index, *min, *max);
        }
        animator.reset(now_ms);
        animator
    }

    #[test]
    fn synchronous_phase_comes_from_the_clock() {
        // Phases 100/200/300, total 600; created at t=1000 the clock
        // phase is 400, inside frame 2 (300..600) with 200 ms left.
        let mut animator = make_animator(&[(100, 100), (200, 200), (300, 300)], 0, 0, false, 1000);
        assert_eq!(animator.total_duration(), 600);
        assert_eq!(animator.current_frame(), 2);
        assert_eq!(animator.get_frame(1100), 2);
        assert_eq!(animator.get_frame(1199), 2);
        // Frame 2 ends at t=1200; the loop wraps to frame 0.
        assert_eq!(animator.get_frame(1200), 0);
        assert_eq!(animator.get_frame(1299), 0);
        assert_eq!(animator.get_frame(1300), 1);
        // Falling far behind recalculates from the clock instead of
        // stepping: 10000 % 600 = 400, frame 2 again.
        assert_eq!(animator.get_frame(10_000), 2);
        assert!(!animator.is_complete());
    }

    #[test]
    fn asynchronous_advances_from_start_frame_one_step_per_call() {
        let mut animator = make_animator(&[(100, 100), (100, 100), (100, 100)], 1, 0, true, 0);
        assert_eq!(animator.current_frame(), 1);
        assert_eq!(animator.get_frame(99), 1);
        assert_eq!(animator.get_frame(100), 2);
        assert_eq!(animator.get_frame(200), 0);
        // Overshoot: an async animator still moves only one frame and
        // clamps the remaining duration to 0, so the next call (even
        // 1 ms later) advances again.
        assert_eq!(animator.get_frame(10_000), 1);
        assert_eq!(animator.get_frame(10_001), 2);
    }

    #[test]
    fn counted_loops_complete_on_the_last_frame() {
        let mut animator = make_animator(&[(100, 100), (100, 100)], 0, 2, true, 0);
        assert_eq!(animator.get_frame(100), 1);
        assert_eq!(animator.get_frame(200), 0);
        assert_eq!(animator.get_frame(300), 1);
        assert!(!animator.is_complete());
        // Second loop exhausted: stays on the last frame, complete.
        assert_eq!(animator.get_frame(400), 1);
        assert!(animator.is_complete());
        assert_eq!(animator.get_frame(10_000), 1);
        // set_frame restarts an async animator.
        animator.set_frame(255, 10_000);
        assert_eq!(animator.current_frame(), 0);
        assert!(!animator.is_complete());
        assert_eq!(animator.get_frame(10_100), 1);
    }

    #[test]
    fn ping_pong_reverses_at_both_ends() {
        let mut animator = make_animator(&[(100, 100); 3], 0, -1, true, 0);
        let frames: Vec<usize> = (1..=6).map(|step| animator.get_frame(step * 100)).collect();
        assert_eq!(frames, vec![1, 2, 1, 0, 1, 2]);
        assert!(!animator.is_complete());
    }

    #[test]
    fn random_and_special_start_frames_stay_in_range() {
        let mut animator = make_animator(&[(100, 100); 4], -1, 0, true, 0);
        assert!(animator.current_frame() < 4);
        for step in 0..20 {
            animator.set_frame(254, step * 1000);
            assert!(animator.current_frame() < 4);
        }
        // Out-of-range start frames clamp instead of asserting.
        let clamped = make_animator(&[(100, 100); 2], 7, 0, true, 0);
        assert_eq!(clamped.current_frame(), 1);
        // No frames at all is inert, not a panic.
        let mut empty = Animator::new(0, -1, 0, true, 1, 100);
        assert_eq!(empty.get_frame(200), 0);
        empty.set_frame(254, 200);
        assert_eq!(empty.current_frame(), 0);
    }

    #[test]
    fn sampled_durations_stay_within_min_max() {
        let mut animator = make_animator(&[(50, 150), (50, 150)], 0, 0, true, 0);
        // total_duration sums the maxima, as in the original.
        assert_eq!(animator.total_duration(), 300);
        let mut now = 0;
        for _ in 0..50 {
            now += 200;
            assert!(animator.get_frame(now) < 2);
        }
        // Reversed ranges are swapped by uniform_random.
        let mut reversed = make_animator(&[(150, 50), (100, 100)], 0, 0, true, 0);
        assert!(reversed.get_frame(200) < 2);
    }

    #[test]
    fn from_animation_maps_protobuf_fields() {
        let animation = SpriteAnimation {
            default_start_phase: 2,
            synchronized: false,
            random_start_phase: false,
            loop_type: -1,
            loop_count: 0,
            phases: vec![
                SpritePhase {
                    duration_min: 100,
                    duration_max: 100,
                },
                SpritePhase {
                    duration_min: 200,
                    duration_max: 300,
                },
                SpritePhase {
                    duration_min: 100,
                    duration_max: 100,
                },
            ],
        };
        let animator = Animator::from_animation(&animation, 7, 0).unwrap();
        assert!(animator.is_async());
        assert_eq!(animator.loop_count(), -1, "ping-pong");
        assert_eq!(animator.current_frame(), 2, "default start phase");
        assert_eq!(animator.total_duration(), 500);
        assert_eq!(animator.durations()[1], FrameDuration::new(200, 300));

        let synchronized = SpriteAnimation {
            synchronized: true,
            loop_type: 1,
            loop_count: 3,
            ..animation.clone()
        };
        let animator = Animator::from_animation(&synchronized, 7, 1000).unwrap();
        assert!(!animator.is_async());
        assert_eq!(animator.loop_count(), 3);

        assert!(Animator::from_animation(&SpriteAnimation::default(), 7, 0).is_none());
    }
}
