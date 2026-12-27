// SPDX-FileCopyrightText: 2026 The superseedr Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::config::{LiveRates, RateWindow, RefreshInterval};

pub(super) const fn descriptor(
    metric: MetricSetting,
    label: &'static str,
) -> ConfigSettingDescriptor {
    use MetricSetting::*;
    let category = match metric {
        Profile => ConfigCategory::Ui,
        AllWindows | NetworkWindow | TorrentWindow | PeerWindow | DiskWindow | IopsWindow => {
            ConfigCategory::SpeedWindows
        }
        _ => ConfigCategory::Refresh,
    };
    ConfigSettingDescriptor {
        item: ConfigItem::Live(metric),
        category,
        label,
        control: ConfigControlKind::Enum,
        scope: ConfigScope::Shared,
    }
}

enum Field<'a> {
    Profile(&'a mut LiveRates),
    All(&'a mut LiveRates),
    Window(&'a mut RateWindow),
    Interval(&'a mut RefreshInterval),
}

fn common_window(r: &LiveRates) -> Option<RateWindow> {
    [r.torrent, r.peer, r.disk, r.iops]
        .iter()
        .all(|w| *w == r.network)
        .then_some(r.network)
}

fn set_all(r: &mut LiveRates, window: RateWindow) {
    r.network = window;
    r.torrent = window;
    r.peer = window;
    r.disk = window;
    r.iops = window;
}

impl MetricSetting {
    pub(super) fn visible(self, rates: LiveRates) -> bool {
        // A Classic rate is published by the existing source at its own cadence.
        let window = match self {
            Self::NetworkRefresh => rates.network,
            Self::TorrentRefresh => rates.torrent,
            Self::PeerRefresh => rates.peer,
            Self::DiskRefresh => rates.disk,
            Self::IopsRefresh => rates.iops,
            _ => return true,
        };
        window != RateWindow::Classic
    }

    fn field(self, r: &mut LiveRates) -> Field<'_> {
        use MetricSetting::*;
        match self {
            Profile => Field::Profile(r),
            AllWindows => Field::All(r),
            NetworkWindow => Field::Window(&mut r.network),
            TorrentWindow => Field::Window(&mut r.torrent),
            PeerWindow => Field::Window(&mut r.peer),
            DiskWindow => Field::Window(&mut r.disk),
            IopsWindow => Field::Window(&mut r.iops),
            NetworkRefresh => Field::Interval(&mut r.refresh.network),
            TorrentRefresh => Field::Interval(&mut r.refresh.torrent),
            PeerRefresh => Field::Interval(&mut r.refresh.peer),
            DiskRefresh => Field::Interval(&mut r.refresh.disk),
            IopsRefresh => Field::Interval(&mut r.refresh.iops),
            PeerStream => Field::Interval(&mut r.refresh.peer_stream),
            BlockStream => Field::Interval(&mut r.refresh.block_stream),
            Graph => Field::Interval(&mut r.refresh.graph),
            Cpu => Field::Interval(&mut r.refresh.cpu),
            Ram => Field::Interval(&mut r.refresh.ram),
            Fps => Field::Interval(&mut r.refresh.fps),
        }
    }

    pub(super) fn label(self, mut rates: LiveRates) -> &'static str {
        match self.field(&mut rates) {
            Field::Profile(r) if *r == LiveRates::default() => "Default",
            Field::Profile(r) if *r == LiveRates::classic() => "Classic",
            Field::Profile(_) => "Custom",
            Field::All(r) => common_window(r).map_or("Mixed", RateWindow::label),
            Field::Window(w) => w.label(),
            Field::Interval(i) => i.label(),
        }
    }

    pub(super) fn cycle(self, rates: &mut LiveRates, forward: bool) {
        match self.field(rates) {
            Field::Profile(r) => {
                *r = if *r == LiveRates::classic() || (*r != LiveRates::default() && !forward) {
                    LiveRates::default()
                } else {
                    LiveRates::classic()
                };
            }
            Field::All(r) => {
                let next = common_window(r).map_or(RateWindow::default(), |w| w.cycle(forward));
                set_all(r, next);
            }
            Field::Window(w) => *w = w.cycle(forward),
            Field::Interval(i) => {
                *i = i.cycle(
                    forward,
                    matches!(self, Self::PeerStream | Self::BlockStream | Self::Graph),
                )
            }
        }
    }

    pub(super) fn copy_from(self, target: &mut LiveRates, mut source: LiveRates) {
        match (self.field(target), self.field(&mut source)) {
            (Field::Profile(t), Field::Profile(s)) => *t = *s,
            (Field::All(t), Field::All(s)) => {
                *t = LiveRates {
                    refresh: t.refresh,
                    ..*s
                };
            }
            (Field::Window(t), Field::Window(s)) => *t = *s,
            (Field::Interval(t), Field::Interval(s)) => *t = *s,
            _ => unreachable!("the same metric always selects the same field"),
        }
    }

    fn description(self) -> &'static str {
        use MetricSetting::*;
        match self {
            Profile => "Default uses rolling speeds and live streams. Classic restores the original presentation. Changing any individual choice creates a custom profile.",
            AllWindows => "Change all five speed windows together. Each refresh interval stays as configured.",
            NetworkWindow | NetworkRefresh => "Combined download and upload rates for the dashboard and footer.",
            TorrentWindow | TorrentRefresh => "Download and upload rates for torrent rows, group totals and file activity.",
            PeerWindow | PeerRefresh => "Rates for each connected peer in the selected torrent.",
            DiskWindow | DiskRefresh => "Read and write throughput counts bytes submitted to disk.",
            IopsWindow | IopsRefresh => "Read and write operations finished per second.",
            PeerStream => "Preview discoveries, connections and disconnections in the current second.",
            BlockStream => "Preview blocks received and sent in the current second.",
            Graph => "Scroll short-range activity graphs and show the latest value at the right edge. Saved history stays unchanged.",
            Cpu => "Process CPU as a share of all cores. Faster updates use a separate system sampler.",
            Ram => "Process memory usage and its share of total memory.",
            Fps => "Count frames actually drawn during each measurement interval.",
        }
    }
}

pub(super) fn details(
    render: &ConfigRenderContext<'_, '_>,
    metric: MetricSetting,
    width: u16,
) -> Vec<Line<'static>> {
    let ctx = render.screen.theme;
    let fps = render.screen.ui.data_rate;
    let mut rates = if config_item_is_locked(
        ConfigItem::Live(metric),
        render.shared_mode,
        render.shared_follower,
    ) {
        render.screen.settings.live_rates
    } else {
        render.settings.live_rates
    };
    let selected = ctx.apply(Style::default().fg(ctx.state_selected()).bold());
    let mut lines = vec![detail_row(
        "Selected",
        metric.label(rates).into(),
        selected,
        ctx,
    )];
    let effective = match metric.field(&mut rates) {
        Field::All(r) => common_window(r)
            .filter(|w| *w != RateWindow::Classic)
            .map(|w| w.buckets(fps)),
        Field::Window(w) if *w != RateWindow::Classic => Some(w.buckets(fps)),
        Field::Interval(i) if *i != RefreshInterval::Classic => {
            Some(if metric == MetricSetting::Cpu {
                i.cpu_buckets(fps)
            } else {
                i.buckets(fps)
            })
        }
        _ => None,
    };
    if let Some(n) = effective {
        let unit = if n == 1 { "frame" } else { "frames" };
        lines.push(detail_row(
            "Effective",
            format!("{n} {unit} ({:.3} s)", n as f64 / fps.target_fps()),
            ctx.apply(Style::default().fg(ctx.state_success())),
            ctx,
        ));
    }
    lines.push(detail_divider(width, ctx));
    lines.push(info_note_line(metric.description(), ctx));
    lines.push(Line::from(""));
    use MetricSetting::*;
    let note = match metric {
        Profile => "Changing profiles replaces all metric choices. Reset restores every default.",
        AllWindows | NetworkWindow | TorrentWindow | PeerWindow | DiskWindow | IopsWindow => {
            "Instantaneous uses one frame. Rolling windows round up to whole frames. Classic uses the original rates."
        }
        Cpu => "CPU usage needs two readings at least 250 ms apart for a stable estimate.",
        Ram => "Faster memory readings leave CPU sampling and saved history unchanged.",
        Graph | PeerStream | BlockStream => {
            "Match FPS updates every frame. Classic shows only committed history."
        }
        Fps => "Changing this interval leaves the target FPS unchanged.",
        _ => "A slower refresh holds the last rate between updates. The speed window still advances every frame.",
    };
    lines.push(info_note_line(note, ctx));
    lines
}
