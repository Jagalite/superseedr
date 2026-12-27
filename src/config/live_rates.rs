// SPDX-FileCopyrightText: 2026 The superseedr Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Local presentation preferences. A speed window and a refresh interval
//! answer different questions: how much to measure, and when to show it.
use super::DataRate;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RateWindow {
    Classic,
    Instantaneous,
    Ms100,
    Ms250,
    Ms500,
    #[default]
    Sec1,
    Sec2,
    Sec5,
    Sec10,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RefreshInterval {
    /// Use the unmodified committed series for charts and event streams.
    Classic,
    #[default]
    MatchFps,
    Ms100,
    Ms250,
    Ms500,
    Sec1,
    Sec2,
    Sec5,
    Sec10,
}

fn cycle<T: Copy + Eq>(current: T, choices: &[T], forward: bool) -> T {
    let Some(i) = choices.iter().position(|&value| value == current) else {
        return choices[0];
    };
    let n = choices.len();
    choices[(i + if forward { 1 } else { n - 1 }) % n]
}

impl RateWindow {
    const OPTIONS: [Self; 9] = [
        Self::Classic,
        Self::Instantaneous,
        Self::Ms100,
        Self::Ms250,
        Self::Ms500,
        Self::Sec1,
        Self::Sec2,
        Self::Sec5,
        Self::Sec10,
    ];

    pub(crate) fn cycle(self, forward: bool) -> Self {
        cycle(self, &Self::OPTIONS, forward)
    }

    fn interval(self) -> RefreshInterval {
        match self {
            Self::Classic => RefreshInterval::Classic,
            Self::Instantaneous => RefreshInterval::MatchFps,
            Self::Ms100 => RefreshInterval::Ms100,
            Self::Ms250 => RefreshInterval::Ms250,
            Self::Ms500 => RefreshInterval::Ms500,
            Self::Sec1 => RefreshInterval::Sec1,
            Self::Sec2 => RefreshInterval::Sec2,
            Self::Sec5 => RefreshInterval::Sec5,
            Self::Sec10 => RefreshInterval::Sec10,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Instantaneous => "Instantaneous",
            _ => self.interval().label(),
        }
    }

    pub(crate) fn buckets(self, fps: DataRate) -> usize {
        self.interval().buckets(fps)
    }
}

impl RefreshInterval {
    const OPTIONS: [Self; 9] = [
        Self::Classic,
        Self::MatchFps,
        Self::Ms100,
        Self::Ms250,
        Self::Ms500,
        Self::Sec1,
        Self::Sec2,
        Self::Sec5,
        Self::Sec10,
    ];

    pub(crate) fn cycle(self, forward: bool, supports_classic: bool) -> Self {
        cycle(
            self,
            &Self::OPTIONS[usize::from(!supports_classic)..],
            forward,
        )
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::MatchFps => "Match FPS",
            Self::Ms100 => "100 ms",
            Self::Ms250 => "250 ms",
            Self::Ms500 => "500 ms",
            Self::Sec1 => "1 s",
            Self::Sec2 => "2 s",
            Self::Sec5 => "5 s",
            Self::Sec10 => "10 s",
        }
    }

    pub(crate) fn buckets(self, fps: DataRate) -> usize {
        let ms = match self {
            Self::MatchFps => return 1,
            Self::Ms100 => 100,
            Self::Ms250 => 250,
            Self::Ms500 => 500,
            Self::Classic | Self::Sec1 => 1000,
            Self::Sec2 => 2000,
            Self::Sec5 => 5000,
            Self::Sec10 => 10000,
        };
        // Do not use the manager's rounded millisecond interval at 30/60 FPS.
        (ms as f64 * fps.target_fps() / 1000.0).ceil() as usize
    }

    pub(crate) fn duration(self, fps: DataRate) -> Duration {
        Duration::from_secs_f64(self.buckets(fps) as f64 / fps.target_fps())
    }

    /// Avoid invalid CPU deltas and repeated system calls at high display rates.
    pub(crate) fn cpu_buckets(self, fps: DataRate) -> usize {
        self.buckets(fps).max(Self::Ms250.buckets(fps))
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(default)]
pub struct RefreshRates {
    pub network: RefreshInterval,
    pub torrent: RefreshInterval,
    pub peer: RefreshInterval,
    pub disk: RefreshInterval,
    pub iops: RefreshInterval,
    pub peer_stream: RefreshInterval,
    pub block_stream: RefreshInterval,
    pub graph: RefreshInterval,
    pub cpu: RefreshInterval,
    pub ram: RefreshInterval,
    pub fps: RefreshInterval,
}

impl Default for RefreshRates {
    fn default() -> Self {
        use RefreshInterval::{MatchFps, Sec1};
        Self {
            network: MatchFps,
            torrent: MatchFps,
            peer: MatchFps,
            disk: MatchFps,
            iops: MatchFps,
            peer_stream: MatchFps,
            block_stream: MatchFps,
            graph: MatchFps,
            cpu: Sec1,
            ram: Sec1,
            fps: Sec1,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(default)]
pub struct LiveRates {
    pub network: RateWindow,
    pub torrent: RateWindow,
    pub peer: RateWindow,
    pub disk: RateWindow,
    pub iops: RateWindow,
    pub refresh: RefreshRates,
}

impl LiveRates {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn classic() -> Self {
        use RateWindow::Classic;
        Self {
            network: Classic,
            torrent: Classic,
            peer: Classic,
            disk: Classic,
            iops: Classic,
            refresh: RefreshRates {
                peer_stream: RefreshInterval::Classic,
                block_stream: RefreshInterval::Classic,
                graph: RefreshInterval::Classic,
                ..Default::default()
            },
        }
    }
}
