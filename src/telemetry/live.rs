// SPDX-FileCopyrightText: 2026 The superseedr Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Presentation-only telemetry. The one-second history and control paths keep
//! their original data, timing and counter ownership.
mod streams;
mod transfers;
mod window;

pub(crate) use streams::StreamHistory;
pub(crate) use transfers::TorrentRates;
use window::{Clock, Counter, Durations, Frame, Span};

use super::ui_telemetry::UiTelemetry;
use crate::app::{AppMode, AppState, DataRate, PeerInfo, TorrentDisplayState};
use crate::config::{LiveRates, RateWindow, RefreshInterval, RefreshRates};
use web_time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub(crate) struct Rates {
    pub network: [u64; 2],
    pub disk: [u64; 2],
    pub iops: [u32; 2],
}

/// Optional display readings. RAM can be read immediately while process CPU
/// needs a second observation to establish a meaningful delta.
#[derive(Default)]
pub(crate) struct LiveSystemSample {
    pub cpu: Option<f32>,
    pub ram: Option<(f32, u64)>,
}

#[derive(Default)]
pub(super) struct Counts {
    pub network: [u64; 2],
    pub disk: [u64; 2],
    pub iops: [u64; 2],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct GraphFrame {
    pub network_second: u64,
    pub activity_second: u64,
    pub phase: f64,
    pub rates: Rates,
    pub cpu: f32,
    pub ram: u64,
    pub peers: u64,
}

#[derive(Default)]
pub(crate) struct LiveMetrics {
    pending: Counts,
    clock: Option<Clock>,
    settings: LiveRates,
    network: Counter,
    disk: Counter,
    iops: Counter,
    network_times: Durations,
    disk_times: Durations,
    iops_times: Durations,
    torrent_times: Durations,
    peer_times: Durations,
    frame: Option<Frame>,
    previous_refresh: RefreshRates,
    stream_owner: Option<Vec<u8>>,
    cpu: Option<f32>,
    ram: Option<(f32, u64)>,
    graph_peers: Option<u64>,
    pub(crate) graph: Option<GraphFrame>,
    pub(super) committed_at: Option<Instant>,
}

impl LiveMetrics {
    pub(crate) fn start(&mut self, now: Instant, fps: DataRate, settings: LiveRates) {
        self.clock = Some(Clock::new(now, fps));
        self.settings = settings;
    }

    pub(crate) fn graph_advanced(&self) -> bool {
        self.frame.is_some() && self.graph_peers.is_some()
    }

    /// Idle terminals can skip paints, but must still collect a requested
    /// subsecond system sample and let an active window age at frame cadence.
    pub(crate) fn idle_deadline(&self, fallback: Instant, fps: DataRate) -> Instant {
        // While changing FPS the old clock may still point into the past.
        let Some(clock) = self.clock.as_ref().filter(|clock| clock.fps == fps) else {
            return fallback;
        };
        let s = self.settings;
        let refresh = s.refresh;
        if (s.network != RateWindow::Classic && self.network.has_samples())
            || (s.disk != RateWindow::Classic && self.disk.has_samples())
            || (s.iops != RateWindow::Classic && self.iops.has_samples())
        {
            return fallback.min(clock.deadline(1));
        }
        let mut deadline = fallback;
        for buckets in [refresh.cpu.cpu_buckets(fps), refresh.ram.buckets(fps)] {
            if (buckets as f64) < fps.target_fps() {
                deadline = deadline.min(clock.deadline(buckets));
            }
        }
        // A visible Match FPS graph already requests its own redraw. Slower
        // graphs may be between refreshes on the frame that triggered idle.
        if !matches!(
            refresh.graph,
            RefreshInterval::MatchFps | RefreshInterval::Classic
        ) {
            deadline = deadline.min(clock.deadline(refresh.graph.buckets(fps)));
        }
        deadline
    }

    pub(super) fn collecting(&mut self) -> Option<&mut Counts> {
        self.clock.as_ref().map(|_| &mut self.pending)
    }

    pub(super) fn observe_transfer(
        &mut self,
        torrent: &mut TorrentDisplayState,
        delta: [u64; 2],
        peers: &[PeerInfo],
    ) {
        if self.clock.is_none() {
            return;
        }
        for (sum, bytes) in self.pending.network.iter_mut().zip(delta) {
            *sum = sum.saturating_add(bytes);
        }
        let classic_torrent = self.settings.torrent == RateWindow::Classic;
        let classic_peer = self.settings.peer == RateWindow::Classic;
        if torrent.live.is_none()
            && delta == [0, 0]
            && (classic_torrent || torrent.display_speed() == [0, 0])
            && (classic_peer || peers.is_empty())
        {
            return;
        }
        let live = torrent
            .live
            .get_or_insert_with(|| Box::new(TorrentRates::new(classic_torrent, classic_peer)));
        live.observe(delta, peers);
    }

    fn advance(
        &mut self,
        now: Instant,
        fps: DataRate,
        settings: LiveRates,
    ) -> Option<(Frame, Span, Span, bool)> {
        self.frame = self.clock.as_mut()?.advance(now, fps);
        let frame = self.frame?;
        let old = self.settings;
        self.previous_refresh = old.refresh;
        self.settings = settings;
        let refresh = settings.refresh;
        let pending = std::mem::take(&mut self.pending);
        let mut redraw = old != settings || frame.restarted;
        let span = |times: &mut Durations, window, before, interval, previous| {
            // Returning from Classic starts every live window with the same
            // open frame. Do not blend in counters from the previous profile.
            if before == RateWindow::Classic && window != before {
                *times = Durations::default();
            }
            times.advance(
                frame,
                window,
                window != before || interval != previous || frame.due(interval),
            )
        };
        let network = span(
            &mut self.network_times,
            settings.network,
            old.network,
            refresh.network,
            old.refresh.network,
        );
        let disk = span(
            &mut self.disk_times,
            settings.disk,
            old.disk,
            refresh.disk,
            old.refresh.disk,
        );
        let iops = span(
            &mut self.iops_times,
            settings.iops,
            old.iops,
            refresh.iops,
            old.refresh.iops,
        );
        redraw |= self.network.advance(network, pending.network, 8)
            && settings.network != RateWindow::Classic;
        redraw |= self.disk.advance(disk, pending.disk, 8) && settings.disk != RateWindow::Classic;
        redraw |= self.iops.advance(iops, pending.iops, 1) && settings.iops != RateWindow::Classic;
        let torrent = span(
            &mut self.torrent_times,
            settings.torrent,
            old.torrent,
            refresh.torrent,
            old.refresh.torrent,
        );
        let peer = span(
            &mut self.peer_times,
            settings.peer,
            old.peer,
            refresh.peer,
            old.refresh.peer,
        );
        Some((frame, torrent, peer, redraw))
    }
}

impl UiTelemetry {
    /// Runs once after the latest manager snapshots have been reduced, before
    /// the existing batch sort. A decaying window can reorder an otherwise idle list.
    pub(crate) fn advance_rates(state: &mut AppState, now: Instant, settings: LiveRates) -> bool {
        let old = state.live_metrics.settings;
        let Some((frame, torrent_span, peer_span, redraw)) =
            state.live_metrics.advance(now, state.data_rate, settings)
        else {
            return false;
        };
        state.ui.needs_redraw |= redraw;
        if frame.restarted || old.refresh.fps != settings.refresh.fps {
            state.ui.measured_fps = None;
            state.ui.fps_sample_started_at = None;
            state.ui.fps_sample_due = false;
        }
        state.ui.fps_sample_due |= frame.due(settings.refresh.fps);
        let mut resort = false;
        let classic_torrent = settings.torrent == RateWindow::Classic;
        let classic_peer = settings.peer == RateWindow::Classic;
        let enable_peer = old.peer == RateWindow::Classic && !classic_peer;
        // Capture graph values in the same pass as row rates. A slower graph
        // holds its own endpoint even if rate labels refresh more frequently.
        let live = &mut state.live_metrics;
        let graph_due = settings.refresh.graph != RefreshInterval::Classic
            && !matches!(state.mode, AppMode::PowerSaving | AppMode::Welcome)
            && (old.refresh.graph != settings.refresh.graph
                || live.graph.is_none()
                || frame.due(settings.refresh.graph));
        live.graph_peers = graph_due.then_some(0);
        for torrent in state.torrents.values_mut() {
            if let Some(peers) = &mut live.graph_peers {
                *peers += torrent.latest_state.number_of_successfully_connected_peers as u64;
            }
            if torrent.live.is_none()
                && ((enable_peer && !torrent.latest_state.peers.is_empty())
                    || ((!classic_torrent || graph_due) && torrent.display_speed() != [0, 0]))
            {
                torrent.live = Some(Box::new(TorrentRates::new(
                    old.torrent == RateWindow::Classic,
                    old.peer == RateWindow::Classic,
                )));
            }
            let Some(live) = torrent.live.as_deref_mut() else {
                continue;
            };
            let (torrent_changed, peer_changed) = live.advance(
                torrent_span,
                peer_span,
                classic_torrent,
                classic_peer,
                &torrent.latest_state.peers,
            );
            if graph_due {
                let [dl, ul] = torrent.display_speed();
                if let Some(live) = torrent.live.as_deref_mut() {
                    live.graph_bps = dl.saturating_add(ul);
                }
            }
            resort |= torrent_changed;
            state.ui.needs_redraw |= torrent_changed || peer_changed;
        }
        resort
    }

    /// Refresh only local presentation state after sorting has resolved the selected row.
    pub(crate) fn refresh_views(
        state: &mut AppState,
        now: Instant,
        sample: impl FnOnce(bool) -> LiveSystemSample,
    ) {
        let Some(frame) = state.live_metrics.frame else {
            return;
        };
        if matches!(state.mode, AppMode::PowerSaving | AppMode::Welcome) {
            return;
        }
        let refresh = state.live_metrics.settings.refresh;
        let previous = state.live_metrics.previous_refresh;
        streams::refresh_selected(state, frame, refresh, previous);
        let cpu_frames = refresh.cpu.cpu_buckets(frame.fps);
        let ram_frames = refresh.ram.buckets(frame.fps);
        let cpu_due = previous.cpu != refresh.cpu || frame.due_after(cpu_frames);
        let ram_due = previous.ram != refresh.ram || frame.due_after(ram_frames);
        let faster = |frames: usize| (frames as f64) < frame.fps.target_fps();
        let read_cpu = cpu_due && faster(cpu_frames);
        let read_ram = ram_due && faster(ram_frames);
        let fresh = if read_cpu || read_ram {
            sample(read_cpu)
        } else {
            LiveSystemSample::default()
        };
        if cpu_due {
            let cpu = fresh.cpu.filter(|_| read_cpu).unwrap_or(state.cpu_usage);
            state.ui.needs_redraw |= state.live_metrics.cpu.replace(cpu) != Some(cpu);
        }
        if ram_due {
            let ram = fresh
                .ram
                .filter(|_| read_ram)
                .unwrap_or((state.ram_usage_percent, state.app_ram_usage));
            state.ui.needs_redraw |= state.live_metrics.ram.replace(ram) != Some(ram);
        }

        if refresh.graph == RefreshInterval::Classic {
            state.live_metrics.graph = None;
        } else if let Some(peers) = state.live_metrics.graph_peers {
            let fallback = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let network_second = state
                .network_history_state
                .tiers
                .second_1s
                .last()
                .map_or(fallback, |p| p.ts_unix);
            let activity_second = state
                .activity_history_state
                .cpu
                .tiers
                .second_1s
                .last()
                .map_or(fallback, |p| p.ts_unix);
            let phase = state.live_metrics.committed_at.map_or(0.0, |at| {
                now.saturating_duration_since(at).as_secs_f64().min(1.0)
            });
            state.live_metrics.graph = Some(GraphFrame {
                network_second,
                activity_second,
                phase,
                rates: state.display_rates(),
                cpu: state.display_cpu(),
                ram: state.display_ram().1,
                peers,
            });
        }
    }
}

impl AppState {
    pub(crate) fn display_cpu(&self) -> f32 {
        if self.live_metrics.settings.refresh.cpu == RefreshInterval::Sec1
            && self.data_rate.target_fps() >= 1.0
        {
            return self.cpu_usage;
        }
        self.live_metrics.cpu.unwrap_or(self.cpu_usage)
    }

    pub(crate) fn display_ram(&self) -> (f32, u64) {
        if self.live_metrics.settings.refresh.ram == RefreshInterval::Sec1
            && self.data_rate.target_fps() >= 1.0
        {
            return (self.ram_usage_percent, self.app_ram_usage);
        }
        self.live_metrics
            .ram
            .unwrap_or((self.ram_usage_percent, self.app_ram_usage))
    }

    pub(crate) fn display_rates(&self) -> Rates {
        let live = &self.live_metrics;
        let settings = live.settings;
        Rates {
            network: if live.clock.is_some() && settings.network != RateWindow::Classic {
                live.network.value
            } else {
                [
                    self.avg_download_history.last().copied().unwrap_or(0),
                    self.avg_upload_history.last().copied().unwrap_or(0),
                ]
            },
            disk: if live.clock.is_some() && settings.disk != RateWindow::Classic {
                live.disk.value
            } else {
                [self.avg_disk_read_bps, self.avg_disk_write_bps]
            },
            iops: if live.clock.is_some() && settings.iops != RateWindow::Classic {
                live.iops.value.map(|v| v.min(u32::MAX as u64) as u32)
            } else {
                [self.read_iops, self.write_iops]
            },
        }
    }
}

#[cfg(test)]
mod tests;
