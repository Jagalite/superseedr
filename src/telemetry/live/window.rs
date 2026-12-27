// SPDX-FileCopyrightText: 2026 The superseedr Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::app::DataRate;
use crate::config::{RateWindow, RefreshInterval};
use std::collections::VecDeque;
use std::time::Duration;
use web_time::Instant;

#[derive(Debug)]
pub(super) struct Clock {
    last: Instant,
    due: Instant,
    pub fps: DataRate,
    slot: u64,
    sequence: u64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Frame {
    pub fps: DataRate,
    pub elapsed: Duration,
    pub sequence: u64,
    pub restarted: bool,
    previous_slot: u64,
    slot: u64,
}

impl Clock {
    pub fn new(now: Instant, fps: DataRate) -> Self {
        Self {
            last: now,
            due: now + fps.frame_interval(),
            fps,
            slot: 0,
            sequence: 0,
        }
    }

    /// Next nominal boundary, even if the last render was skipped.
    pub fn deadline(&self, buckets: usize) -> Instant {
        let remaining = buckets as u64 - 1 - self.slot % buckets as u64;
        self.due + self.fps.frame_interval() * remaining as u32
    }

    pub fn advance(&mut self, now: Instant, fps: DataRate) -> Option<Frame> {
        let restarted = self.fps != fps;
        let interval = fps.frame_interval();
        let due = if restarted {
            self.last + interval
        } else {
            self.due
        };
        // Extra paints triggered by input cannot close the measurement bucket early.
        if now < due {
            return None;
        }
        let elapsed = now.saturating_duration_since(self.last);
        let late = now.duration_since(due);
        let missed = late.as_nanos() / interval.as_nanos();
        let previous_slot = if restarted { 0 } else { self.slot };
        self.slot = previous_slot.saturating_add(1 + missed as u64);
        self.sequence += 1;
        self.fps = fps;
        self.last = now;
        // Keep normal wakes in phase. Collapse long stalls into one real observation.
        let remainder = Duration::from_nanos((late.as_nanos() % interval.as_nanos()) as u64);
        self.due = now + (interval - remainder);
        Some(Frame {
            fps,
            elapsed,
            sequence: self.sequence,
            restarted,
            previous_slot,
            slot: self.slot,
        })
    }
}

impl Frame {
    pub fn due(self, refresh: RefreshInterval) -> bool {
        self.due_after(refresh.buckets(self.fps))
    }

    pub fn due_after(self, frames: usize) -> bool {
        self.restarted || self.previous_slot / frames as u64 != self.slot / frames as u64
    }
}

/// All counters for the same metric share a denominator, including idle frames.
/// For example a thousand peer windows need only one ring of elapsed times.
#[derive(Default)]
pub(super) struct Durations {
    samples: VecDeque<Duration>,
    elapsed: Duration,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Span {
    sequence: u64,
    first: u64,
    max_buckets: usize,
    elapsed: Duration,
    pub publish: bool,
}

impl Durations {
    pub fn advance(&mut self, frame: Frame, window: RateWindow, publish: bool) -> Span {
        if frame.restarted {
            self.samples.clear();
            self.elapsed = Duration::ZERO;
        }
        let count = window.buckets(frame.fps);
        let limit = frame.fps.frame_interval() * count as u32;
        self.samples.push_back(frame.elapsed);
        self.elapsed += frame.elapsed;
        // Exclude samples wholly outside the window after a missed wake.
        while self.samples.len() > count || self.elapsed - self.samples[0] >= limit {
            self.elapsed -= self.samples.pop_front().unwrap();
        }
        Span {
            sequence: frame.sequence,
            first: frame.sequence + 1 - self.samples.len() as u64,
            max_buckets: count,
            elapsed: self.elapsed,
            publish,
        }
    }
}

/// Idle frames advance the shared span without allocating per-entity samples.
#[derive(Debug, Default, Clone)]
pub(super) struct Counter {
    samples: VecDeque<(u64, [u64; 2])>,
    sums: [u128; 2],
    pub value: [u64; 2],
}

impl Counter {
    pub fn has_samples(&self) -> bool {
        !self.samples.is_empty()
    }

    pub fn advance(&mut self, span: Span, delta: [u64; 2], scale: u128) -> bool {
        while self.samples.front().is_some_and(|(id, _)| *id < span.first) {
            let (_, expired) = self.samples.pop_front().unwrap();
            self.sums[0] -= u128::from(expired[0]);
            self.sums[1] -= u128::from(expired[1]);
        }
        if self.samples.is_empty() && delta == [0, 0] {
            if self.samples.capacity() > 16 {
                self.samples = VecDeque::new();
            }
            return span.publish && std::mem::take(&mut self.value) != [0, 0];
        }
        // Avoid retaining a ten-second ring for every active peer after an
        // FPS/window reduction. Bound the final growth step on dense streams.
        if self.samples.capacity() > (2 * span.max_buckets).max(16) {
            self.samples.shrink_to(span.max_buckets);
        }
        if delta != [0, 0] {
            let len = self.samples.len();
            if len == self.samples.capacity() && len * 2 > span.max_buckets {
                self.samples.reserve_exact(span.max_buckets - len);
            }
            self.samples.push_back((span.sequence, delta));
            self.sums[0] += u128::from(delta[0]);
            self.sums[1] += u128::from(delta[1]);
        }
        if !span.publish {
            return false;
        }
        let ns = span.elapsed.as_nanos();
        let next = self.sums.map(|value| {
            ((value * scale * 1_000_000_000 + ns / 2) / ns).min(u64::MAX as u128) as u64
        });
        std::mem::replace(&mut self.value, next) != next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolling_sums_match_direct_recomputation_across_all_frame_rates() {
        // Nominal window lengths expressed independently of the production conversion.
        use DataRate::*;
        use RateWindow::*;
        for (fps, per_second) in [
            (RateQuarter, 0.25),
            (RateHalf, 0.5),
            (Rate1s, 1.0),
            (Rate2s, 2.0),
            (Rate4s, 4.0),
            (Rate10s, 10.0),
            (Rate20s, 20.0),
            (Rate30s, 30.0),
            (Rate60s, 60.0),
        ] {
            for (window, seconds) in [
                (Instantaneous, 0.0_f64),
                (Ms100, 0.1),
                (Ms250, 0.25),
                (Ms500, 0.5),
                (Sec1, 1.0),
                (Sec2, 2.0),
                (Sec5, 5.0),
                (Sec10, 10.0),
            ] {
                let count = ((per_second * seconds).ceil() as usize).max(1);
                assert_eq!(window.buckets(fps), count);
                let dt = fps.frame_interval();
                let start = Instant::now();
                let mut clock = Clock::new(start, fps);
                let mut durations = Durations::default();
                let mut counter = Counter::default();
                let mut log = vec![(Duration::ZERO, [0_u64; 2])];
                let mut slot = 0;
                for n in 1..=2 * count + 80 {
                    // Jitter the observed time, occasionally coalescing several deadlines.
                    slot += if n % 43 == 0 { 5 } else { 1 };
                    let elapsed = dt * slot + dt * (n % 3) as u32 / 6;
                    let frame = clock.advance(start + elapsed, fps).unwrap();
                    assert_eq!(frame.slot, u64::from(slot));
                    let span = durations.advance(frame, window, true);
                    let delta = [if n % 7 == 0 { n as u64 * 31 } else { 0 }, (n % 5) as u64];
                    counter.advance(span, delta, 8);
                    log.push((elapsed, delta));

                    // Sum each retained observation from scratch. Samples ending on
                    // the left boundary expire; a delayed sample stays indivisible.
                    let mut first = n.saturating_sub(count);
                    while log[first + 1].0 + dt * count as u32 <= elapsed {
                        first += 1;
                    }
                    let ns = (elapsed - log[first].0).as_nanos();
                    for direction in 0..2 {
                        let bytes: u128 = log[first + 1..]
                            .iter()
                            .map(|(_, pair)| u128::from(pair[direction]))
                            .sum();
                        let bits = bytes * 8_000_000_000;
                        let expected = bits / ns + u128::from(2 * (bits % ns) >= ns);
                        assert_eq!(
                            u128::from(counter.value[direction]),
                            expected,
                            "{fps:?} {window:?}, frame {n}"
                        );
                    }
                    assert!(counter.samples.len() <= count);
                    assert!(durations.samples.len() <= count);
                }
            }
        }
    }

    #[test]
    fn refresh_and_window_are_independent_and_extra_paints_do_not_advance_either() {
        let start = Instant::now();
        let fps = DataRate::Rate10s;
        let mut clock = Clock::new(start, fps);
        let mut times = Durations::default();
        let mut counter = Counter::default();
        for n in 1..=10 {
            let now = start + Duration::from_millis(n * 100);
            assert!(clock.advance(now - Duration::from_millis(1), fps).is_none());
            let frame = clock.advance(now, fps).unwrap();
            let publish = frame.due(RefreshInterval::Ms500);
            let span = times.advance(frame, RateWindow::Sec1, publish);
            counter.advance(span, [u64::from(n == 1), n], 8);
            assert_eq!(
                counter.value,
                match n {
                    1..=4 => [0, 0],
                    5..=9 => [16, 240],
                    _ => [8, 440],
                }
            );
        }
        let late = clock
            .advance(start + Duration::from_millis(2560), fps)
            .unwrap();
        assert!(late.due(RefreshInterval::Ms500));
        let span = times.advance(late, RateWindow::Sec1, true);
        counter.advance(span, [0; 2], 8);
        assert_eq!(counter.value, [0; 2]);
        assert!(clock
            .advance(start + Duration::from_millis(2600), fps)
            .is_some());
    }

    #[test]
    fn dense_high_fps_windows_release_storage_on_shrink_and_idle() {
        let fps = DataRate::Rate60s;
        let start = Instant::now();
        let mut clock = Clock::new(start, fps);
        let mut times = Durations::default();
        let mut counter = Counter::default();
        let mut idle = Counter::default();
        for n in 1..=1801 {
            let frame = clock
                .advance(start + fps.frame_interval() * n, fps)
                .unwrap();
            let window = if n == 601 {
                RateWindow::Instantaneous
            } else {
                RateWindow::Sec10
            };
            let span = times.advance(frame, window, true);
            counter.advance(span, if n <= 1201 { [1000, 20] } else { [0, 0] }, 8);
            idle.advance(span, [0, 0], 8);
            assert_eq!(idle.samples.capacity(), 0);
            if n <= 1201 {
                assert_eq!(counter.value, [480_000, 9_600]);
            }
            if n == 600 || n == 1201 {
                assert_eq!(counter.samples.len(), 600);
                assert!(counter.samples.capacity() <= 600);
            } else if n == 601 {
                assert_eq!(counter.samples.len(), 1);
                assert!(counter.samples.capacity() <= 16);
            }
        }
        assert_eq!(counter.value, [0, 0]);
        assert_eq!(counter.samples.capacity(), 0);
    }

    #[test]
    fn saturation_is_at_publication_and_expires_without_corrupting_the_next_value() {
        let start = Instant::now();
        let fps = DataRate::Rate4s;
        let mut clock = Clock::new(start, fps);
        let mut times = Durations::default();
        let mut counter = Counter::default();
        for (i, amount) in [u64::MAX, u64::MAX, 2, 0].into_iter().enumerate() {
            let frame = clock
                .advance(start + fps.frame_interval() * (i + 1) as u32, fps)
                .unwrap();
            let span = times.advance(frame, RateWindow::Ms500, true);
            counter.advance(span, [amount; 2], 8);
            assert_eq!(counter.value, [if i == 3 { 32 } else { u64::MAX }; 2]);
        }
    }
}
