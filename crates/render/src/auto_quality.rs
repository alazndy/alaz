//! Lets the graphics settings follow the machine: when the frames stay slow, the quality steps down one notch; when the
//! machine has plenty to spare for a long time, it steps back up. The player's own choice is the ceiling, and a step
//! never changes a setting the player already made lighter.
//!
//! Only what the GPU pays for is on the ladder (far decor, shadows, pixel size). A slow processor is not helped by it.

use crate::quality::{PixelDetail, Quality, ShadowQuality};
use std::collections::VecDeque;

/// Frames slower than this count as slow (a little under 40 fps).
const SLOW: f32 = 0.025;
/// A frame faster than this is a sign of room to spare (over 105 fps).
const FAST: f32 = 0.0095;
/// How long the frames are judged over.
const WINDOW: f32 = 4.0;
/// The share of slow frames in the window that makes a step down.
const SLOW_SHARE: f32 = 0.5;
/// Nothing is judged for this long after a change: the renderer is rebuilding and the frames are not typical.
const SETTLE: f32 = 5.0;
/// A frame longer than this is loading, a dragged window or a pause, not the machine's speed.
const NOT_A_FRAME: f32 = 0.25;
/// Time of unbroken room to spare before a step up, and the least time since the last step down.
const CALM_FOR: f32 = 30.0;
const TRUST_AFTER_DROP: f32 = 60.0;
/// A step down this soon after a step up means the step up was too much: it is not tried again.
const TOO_SOON: f32 = 45.0;

/// From the player's quality to the lightest, each step lighter than the one before. Steps that would change nothing
/// (the player already chose lighter) are left out.
fn ladder(base: Quality) -> Vec<Quality> {
    let mut steps = vec![base];
    let mut q = base;
    let push = |q: Quality, steps: &mut Vec<Quality>| {
        if steps.last() != Some(&q) {
            steps.push(q);
        }
    };
    q.decor = false;
    push(q, &mut steps);
    if q.shadows == ShadowQuality::High {
        q.shadows = ShadowQuality::Low;
    }
    push(q, &mut steps);
    q.pixels = PixelDetail::Coarse;
    push(q, &mut steps);
    q.shadows = ShadowQuality::Off;
    push(q, &mut steps);
    steps
}

#[derive(Default)]
pub struct AutoQuality {
    base: Option<Quality>,
    level: usize,
    /// Frame times of the last WINDOW seconds, and their sum.
    frames: VecDeque<f32>,
    span: f32,
    quiet: f32,
    calm: f32,
    since_drop: f32,
    since_rise: f32,
    risen: bool,
    /// The level the machine was found not to keep up at after a step up: no step up goes below it again.
    hold: usize,
}

impl AutoQuality {
    pub fn new() -> AutoQuality {
        AutoQuality::default()
    }

    /// Forgets what it has seen (the player turned it off, or chose settings of their own).
    pub fn reset(&mut self) {
        *self = AutoQuality::default();
    }

    /// How many steps below the player's choice the game runs at (0: the choice itself).
    pub fn level(&self) -> usize {
        self.level
    }

    /// The quality to draw with now, without taking a frame in (a menu is up, so its frames say nothing).
    pub fn current(&self, base: Quality) -> Quality {
        if self.base == Some(base) {
            ladder(base)[self.level.min(ladder(base).len() - 1)]
        } else {
            base
        }
    }

    /// Takes one frame's time (seconds) and returns the quality to draw with.
    pub fn update(&mut self, dt: f32, base: Quality) -> Quality {
        if self.base != Some(base) {
            self.reset();
            self.base = Some(base);
        }
        let steps = ladder(base);
        self.level = self.level.min(steps.len() - 1);
        if !dt.is_finite() || dt > NOT_A_FRAME {
            self.frames.clear();
            self.span = 0.0;
            self.calm = 0.0;
            self.quiet = self.quiet.max(2.0);
            return steps[self.level];
        }
        self.since_drop += dt;
        self.since_rise += dt;
        if self.quiet > 0.0 {
            self.quiet -= dt;
            return steps[self.level];
        }
        self.frames.push_back(dt);
        self.span += dt;
        while self.span > WINDOW {
            self.span -= self.frames.pop_front().unwrap_or(0.0);
        }
        self.calm = if dt < FAST { self.calm + dt } else { 0.0 };

        let judged = self.span >= WINDOW * 0.9;
        let slow = self.frames.iter().filter(|&&f| f > SLOW).count() as f32 / self.frames.len().max(1) as f32;
        if judged && slow >= SLOW_SHARE && self.level + 1 < steps.len() {
            self.level += 1;
            if self.risen && self.since_rise < TOO_SOON {
                self.hold = self.level;
            }
            self.since_drop = 0.0;
            self.settle();
        } else if self.calm >= CALM_FOR && self.since_drop >= TRUST_AFTER_DROP && self.level > self.hold {
            self.level -= 1;
            self.since_rise = 0.0;
            self.risen = true;
            self.settle();
        }
        steps[self.level]
    }

    fn settle(&mut self) {
        self.frames.clear();
        self.span = 0.0;
        self.calm = 0.0;
        self.quiet = SETTLE;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(a: &mut AutoQuality, base: Quality, secs: f32, dt: f32) -> Quality {
        let mut q = base;
        for _ in 0..(secs / dt) as usize {
            q = a.update(dt, base);
        }
        q
    }

    #[test]
    fn a_machine_that_keeps_up_is_left_alone() {
        let (mut a, base) = (AutoQuality::new(), Quality::default());
        assert_eq!(run(&mut a, base, 60.0, 1.0 / 60.0), base);
        assert_eq!(a.level(), 0);
    }

    #[test]
    fn slow_frames_step_down_one_notch_at_a_time_to_the_lightest_and_no_further() {
        let (mut a, base) = (AutoQuality::new(), Quality::default());
        let steps = ladder(base);
        assert_eq!(steps.len(), 5, "decor, shadows, pixels, shadows off");
        run(&mut a, base, 6.0, 0.045);
        assert_eq!(a.level(), 1, "one notch after the first window");
        assert!(!steps[1].decor && steps[1].shadows == ShadowQuality::High);
        run(&mut a, base, 120.0, 0.045);
        assert_eq!(a.level(), 4);
        let lightest = run(&mut a, base, 30.0, 0.045);
        assert_eq!((lightest.pixels, lightest.shadows, lightest.decor), (PixelDetail::Coarse, ShadowQuality::Off, false));
    }

    #[test]
    fn a_hitch_or_a_loading_screen_is_not_the_machines_speed() {
        let (mut a, base) = (AutoQuality::new(), Quality::default());
        for i in 0..2000 {
            a.update(if i % 400 == 0 { 1.5 } else { 1.0 / 60.0 }, base);
        }
        assert_eq!(a.level(), 0);
    }

    #[test]
    fn plenty_of_room_for_long_enough_steps_back_up_but_not_at_once() {
        let (mut a, base) = (AutoQuality::new(), Quality::default());
        run(&mut a, base, 6.0, 0.045);
        assert_eq!(a.level(), 1);
        run(&mut a, base, 40.0, 0.006);
        assert_eq!(a.level(), 1, "not trusted yet, a minute has not passed since the drop");
        run(&mut a, base, 40.0, 0.006);
        assert_eq!(a.level(), 0);
    }

    #[test]
    fn a_step_up_that_does_not_hold_is_not_tried_again() {
        let (mut a, base) = (AutoQuality::new(), Quality::default());
        run(&mut a, base, 6.0, 0.045);
        // (steps up a minute after the drop, then is slow again about half a minute later)
        run(&mut a, base, 90.0, 0.006);
        assert_eq!(a.level(), 0);
        run(&mut a, base, 8.0, 0.045);
        assert_eq!(a.level(), 1);
        run(&mut a, base, 300.0, 0.006);
        assert_eq!(a.level(), 1, "stays where the machine was found to cope");
    }

    #[test]
    fn steps_never_make_a_setting_heavier_than_the_player_chose() {
        let base = Quality { pixels: PixelDetail::Coarse, shadows: ShadowQuality::Low, decor: false };
        let steps = ladder(base);
        assert_eq!(steps.len(), 2, "only shadows off is left to take away");
        assert!(steps.iter().all(|q| q.pixels == PixelDetail::Coarse && !q.decor && q.shadows != ShadowQuality::High));
    }

    #[test]
    fn a_new_choice_by_the_player_starts_over() {
        let (mut a, base) = (AutoQuality::new(), Quality::default());
        run(&mut a, base, 6.0, 0.045);
        assert_eq!(a.level(), 1);
        let other = Quality { shadows: ShadowQuality::Low, ..base };
        assert_eq!(a.update(1.0 / 60.0, other), other);
        assert_eq!(a.level(), 0);
    }
}
