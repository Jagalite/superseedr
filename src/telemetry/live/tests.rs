// SPDX-FileCopyrightText: 2026 The superseedr Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::app::TorrentMetrics;
use crate::config::TorrentSortColumn;
use crate::telemetry::activity_history_telemetry::ActivityHistoryTelemetry;
use crate::telemetry::network_history_telemetry::NetworkHistoryTelemetry;
use crate::telemetry::ui_telemetry::SystemTelemetrySnapshot;
use std::time::Duration;

#[test]
fn independent_windows_and_eviction() {
    let mut state = AppState::default();
    let start = Instant::now();
    let settings = LiveRates {
        disk: RateWindow::Instantaneous,
        iops: RateWindow::Ms500,
        ..Default::default()
    };
    state.live_metrics.start(start, DataRate::Rate4s, settings);
    let mut total = 0;
    for (i, (bytes, expected)) in [(1, 32), (3, 64), (0, 43), (4, 64), (1, 64)]
        .into_iter()
        .enumerate()
    {
        total += bytes;
        UiTelemetry::on_metrics(
            &mut state,
            TorrentMetrics {
                info_hash: vec![1; 20],
                session_total_downloaded: total,
                ..Default::default()
            },
        );
        UiTelemetry::record_disk_writes(&mut state, &[1; 20], bytes, &[]);
        UiTelemetry::record_reads_finished(&mut state, usize::from(i == 0), None);
        state.live_metrics.advance(
            start + Duration::from_millis(250 * (i as u64 + 1)),
            DataRate::Rate4s,
            settings,
        );
        let rates = state.display_rates();
        assert_eq!(rates.network, [expected, 0]);
        assert_eq!(rates.disk, [0, bytes * 32]);
        assert_eq!(rates.iops, [[4, 0], [2, 0], [0, 0], [0, 0], [0, 0]][i]);
    }
    assert_eq!(state.session_total_downloaded, 9);
    assert_eq!(state.torrents[&vec![1; 20]].bytes_written_this_tick, 9);
    assert!(state.avg_download_history.is_empty());
}

#[test]
fn elapsed_time_and_early_draws() {
    let mut m = LiveMetrics::default();
    let start = Instant::now();
    let tick = |ms| start + Duration::from_millis(ms);
    let s = LiveRates::default();
    m.start(start, DataRate::Rate4s, s);
    m.pending.network = [30, 60];
    assert!(m.advance(tick(50), DataRate::Rate4s, s).is_none());
    m.advance(tick(300), DataRate::Rate4s, s);
    assert_eq!(m.network.value, [800, 1600]);
    m.advance(tick(500), DataRate::Rate4s, s);
    assert_eq!(m.network.value, [480, 960]);
    m.pending.network = [150, 0];
    m.advance(tick(2000), DataRate::Rate1s, s);
    assert_eq!(m.network.value, [800, 0]);
    m.advance(tick(3000), DataRate::Rate1s, s);
    assert_eq!(m.network.value, [0, 0]);
}

#[test]
fn whole_buckets_and_classic_fallback() {
    assert_eq!(RateWindow::Ms250.buckets(DataRate::Rate10s), 3);
    assert_eq!(RateWindow::Ms100.buckets(DataRate::RateQuarter), 1);
    assert_eq!(RateWindow::Sec10.buckets(DataRate::Rate60s), 600);
    let mut state = AppState::default();
    state.avg_download_history.push(42);
    state
        .live_metrics
        .start(Instant::now(), DataRate::Rate1s, LiveRates::default());
    state.live_metrics.settings.network = RateWindow::Classic;
    assert_eq!(state.display_rates().network, [42, 0]);
}

fn running(start: Instant, fps: DataRate, settings: LiveRates) -> AppState {
    let mut state = AppState {
        mode: AppMode::Normal,
        data_rate: fps,
        ..Default::default()
    };
    state.live_metrics.start(start, fps, settings);
    state
}

fn frame(state: &mut AppState, at: Instant, settings: LiveRates) {
    UiTelemetry::advance_rates(state, at, settings);
    UiTelemetry::refresh_views(state, at, |_| panic!("unexpected extra system sample"));
}

fn peer(id: u8, total: u64) -> PeerInfo {
    PeerInfo {
        address: format!("tcp://192.0.2.{id}:1234"),
        peer_id: vec![id; 20],
        total_downloaded: total,
        total_uploaded: total * 2,
        connection_count: 1,
        download_speed_bps: 47,
        upload_speed_bps: 93,
        ..Default::default()
    }
}

fn observe(state: &mut AppState, hash: u8, total: u64, peers: Vec<PeerInfo>) {
    UiTelemetry::on_metrics(
        state,
        TorrentMetrics {
            info_hash: vec![hash; 20],
            session_total_downloaded: total,
            session_total_uploaded: total * 2,
            // Deliberately unrelated to the cumulative counters.
            download_speed_bps: 1000 - u64::from(hash),
            upload_speed_bps: 2000 - u64::from(hash),
            bytes_downloaded_this_tick: 1,
            bytes_uploaded_this_tick: 2,
            number_of_successfully_connected_peers: peers.len(),
            peers,
            ..Default::default()
        },
    );
}

fn commit(state: &mut AppState, at: Instant, second: u64) {
    UiTelemetry::on_second_tick_with_system_snapshot(
        state,
        Some(SystemTelemetrySnapshot {
            cpu_usage: 5.0,
            ram_usage_percent: 1.0,
            app_ram_usage: 1024,
            run_time: second,
        }),
    );
    NetworkHistoryTelemetry::on_second_tick_at(state, second);
    ActivityHistoryTelemetry::on_second_tick_at(state, second);
    state.live_metrics.committed_at = Some(at);
}

#[test]
fn cumulative_deltas_are_per_torrent_per_peer_and_independent_of_row_order() {
    let start = Instant::now();
    let settings = LiveRates {
        torrent: RateWindow::Instantaneous,
        peer: RateWindow::Ms500,
        ..Default::default()
    };
    let mut state = running(start, DataRate::Rate4s, settings);
    observe(&mut state, 1, 10, vec![peer(1, 4), peer(2, 6)]);
    // A duplicate, an intermediate snapshot, and another torrent using the same address.
    observe(&mut state, 1, 10, vec![peer(1, 4), peer(2, 6)]);
    observe(&mut state, 1, 15, vec![peer(2, 9), peer(1, 6)]);
    observe(&mut state, 2, 20, vec![peer(1, 20)]);
    frame(&mut state, start + Duration::from_millis(250), settings);
    assert_eq!(state.display_rates().network, [1120, 2240]);
    let a = &state.torrents[&vec![1; 20]];
    assert_eq!(a.display_speed(), [480, 960]);
    assert_eq!(a.display_peer_speed(&peer(1, 6)), [192, 384]);
    assert_eq!(a.display_peer_speed(&peer(2, 9)), [288, 576]);
    assert_eq!(a.latest_state.peers[0].download_speed_bps, 47);
    assert_eq!(a.smoothed_download_speed_bps, 999);
    assert_eq!(
        state.torrents[&vec![2; 20]].display_peer_speed(&peer(1, 20)),
        [640, 1280]
    );
    state.torrent_sort = (
        TorrentSortColumn::Down,
        TorrentSortColumn::Down.default_direction(),
    );
    crate::app::sort_and_filter_torrent_list_state(&mut state);
    assert_eq!(state.torrent_list_order[0], vec![2; 20]);

    observe(&mut state, 1, 60, vec![peer(1, 51), peer(2, 9)]);
    frame(&mut state, start + Duration::from_millis(500), settings);
    assert_eq!(state.display_rates().network, [1280, 2560]);
    assert_eq!(state.torrents[&vec![1; 20]].display_speed(), [1440, 2880]);
    assert_eq!(state.torrents[&vec![2; 20]].display_speed(), [0, 0]);
    assert_eq!(
        state.torrents[&vec![1; 20]].display_peer_speed(&peer(1, 51)),
        [816, 1632]
    );
    frame(&mut state, start + Duration::from_millis(750), settings);
    assert_eq!(
        state.torrents[&vec![1; 20]].display_peer_speed(&peer(2, 9)),
        [0, 0]
    );
    assert_eq!(state.session_total_downloaded, 80);
}

#[test]
fn slow_frames_accumulate_across_history_ticks_and_ignore_input_paints() {
    let start = Instant::now();
    let settings = LiveRates {
        network: RateWindow::Ms100,
        ..Default::default()
    };
    let mut state = running(start, DataRate::RateQuarter, settings);
    let hash = vec![1; 20];
    for n in 1..=4 {
        let at = start + Duration::from_secs(n);
        observe(&mut state, 1, 10 * n, vec![]);
        UiTelemetry::record_disk_reads(&mut state, &hash, 20 * n, &[]);
        UiTelemetry::record_reads_finished(&mut state, n as usize, None);
        commit(&mut state, at, n);
        frame(&mut state, at, settings);
        assert_eq!(
            state.network_history_state.tiers.second_1s.len(),
            n as usize
        );
        if n < 4 {
            assert_eq!(state.display_rates(), Rates::default());
        }
    }
    let held = Rates {
        network: [80, 160],
        disk: [400, 0],
        iops: [3, 0],
    };
    assert_eq!(state.display_rates(), held);
    assert_eq!(state.torrents[&hash].display_speed(), held.network);
    state.cpu_usage = 80.0;
    state.app_ram_usage = 777;
    frame(&mut state, start + Duration::from_secs(5), settings);
    assert_eq!(state.display_rates(), held);
    assert_eq!(state.display_cpu(), 5.0);
    assert_eq!(state.display_ram().1, 1024);
    frame(&mut state, start + Duration::from_secs(8), settings);
    assert_eq!(state.display_rates(), Rates::default());
    assert_eq!(state.display_cpu(), 80.0);
    assert_eq!(state.display_ram().1, 777);
}

#[test]
fn a_manager_ema_without_a_byte_delta_never_becomes_a_live_rate() {
    let start = Instant::now();
    let settings = LiveRates::default();
    let mut state = running(start, DataRate::Rate4s, settings);
    observe(&mut state, 1, 0, vec![]);
    assert_eq!(state.torrents[&vec![1; 20]].display_speed(), [0, 0]);
    frame(&mut state, start + Duration::from_millis(250), settings);
    assert_eq!(state.torrents[&vec![1; 20]].display_speed(), [0, 0]);
    assert_eq!(
        state.torrents[&vec![1; 20]].smoothed_download_speed_bps,
        999
    );
    frame(
        &mut state,
        start + Duration::from_millis(500),
        LiveRates::classic(),
    );
    assert_eq!(state.torrents[&vec![1; 20]].display_speed(), [999, 1999]);
}

#[test]
fn leaving_classic_keeps_only_the_current_frame_and_new_graph_rows_wait_for_refresh() {
    let start = Instant::now();
    let legacy = LiveRates {
        refresh: RefreshRates {
            graph: RefreshInterval::Sec1,
            ..LiveRates::classic().refresh
        },
        ..LiveRates::classic()
    };
    let mut state = running(start, DataRate::Rate4s, legacy);
    let key = vec![1; 20];
    let tick = |ms| start + Duration::from_millis(ms);
    frame(&mut state, tick(250), legacy);
    observe(&mut state, 1, 0, vec![]);
    frame(&mut state, tick(500), legacy);
    assert_eq!(state.torrents[&key].display_speed(), [999, 1999]);
    assert_eq!(state.torrents[&key].graph_speed(), 0);
    observe(&mut state, 1, 10_000, vec![]);
    UiTelemetry::record_disk_reads(&mut state, &key, 10_000, &[]);
    frame(&mut state, tick(750), legacy);
    assert_eq!(state.torrents[&key].graph_speed(), 0);
    observe(&mut state, 1, 10_007, vec![]);
    UiTelemetry::record_disk_reads(&mut state, &key, 7, &[]);
    let current = LiveRates::default();
    frame(&mut state, tick(1000), current);
    assert_eq!(state.display_rates().network, [224, 448]);
    assert_eq!(state.torrents[&key].display_speed(), [224, 448]);
    assert_eq!(state.torrents[&key].graph_speed(), 672);
    assert_eq!(state.display_rates().disk, [224, 0]);
    assert_eq!(state.session_total_downloaded, 10_007);
}

#[test]
fn handshake_id_update_with_the_first_payload_keeps_the_first_peer_delta() {
    let start = Instant::now();
    let settings = LiveRates::default();
    let mut state = running(start, DataRate::Rate1s, settings);
    let mut connecting = peer(1, 0);
    connecting.connection_count = 0;
    connecting.peer_id = connecting.address.as_bytes().to_vec();
    observe(&mut state, 1, 0, vec![connecting]);
    let connected = peer(1, 4096);
    observe(&mut state, 1, 4096, vec![connected.clone()]);
    frame(&mut state, start + Duration::from_secs(1), settings);
    let torrent = &state.torrents[&vec![1; 20]];
    assert_eq!(torrent.display_peer_speed(&connected), [32_768, 65_536]);
    assert_eq!(
        torrent.display_peer_speed(&connected),
        torrent.display_speed()
    );
}

#[test]
fn reconnects_resets_and_switching_from_classic_do_not_replay_old_bytes() {
    let start = Instant::now();
    let settings = LiveRates::default();
    let mut state = running(start, DataRate::Rate1s, LiveRates::classic());
    let hash = vec![1; 20];
    let mut p = peer(1, 10_000);
    observe(&mut state, 1, 10_000, vec![p.clone()]);
    frame(
        &mut state,
        start + Duration::from_secs(1),
        LiveRates::classic(),
    );
    assert_eq!(state.torrents[&hash].display_peer_speed(&p), [47, 93]);
    assert_eq!(state.torrents[&hash].display_speed(), [999, 1999]);
    frame(&mut state, start + Duration::from_secs(2), settings);
    p.total_downloaded += 11;
    observe(&mut state, 1, 10_011, vec![p.clone()]);
    frame(&mut state, start + Duration::from_secs(3), settings);
    assert_eq!(state.torrents[&hash].display_peer_speed(&p), [88, 0]);

    observe(&mut state, 1, 10_011, vec![]);
    p.connection_count = 2;
    p.disconnect_count = 1;
    p.total_downloaded += 4000;
    observe(&mut state, 1, 10_011, vec![p.clone()]);
    frame(&mut state, start + Duration::from_secs(4), settings);
    assert_eq!(state.torrents[&hash].display_peer_speed(&p), [0; 2]);
    p.total_downloaded += 7;
    observe(&mut state, 1, 10_018, vec![p.clone()]);
    frame(&mut state, start + Duration::from_secs(5), settings);
    assert_eq!(state.torrents[&hash].display_peer_speed(&p), [56, 0]);

    p.peer_id = vec![2; 20];
    p.total_downloaded += 1000;
    observe(&mut state, 1, 0, vec![p.clone()]);
    frame(&mut state, start + Duration::from_secs(6), settings);
    assert_eq!(state.torrents[&hash].display_peer_speed(&p), [0; 2]);
    assert_eq!(state.display_rates().network, [0; 2]);
    observe(&mut state, 1, 3, vec![p.clone()]);
    frame(&mut state, start + Duration::from_secs(7), settings);
    assert_eq!(state.display_rates().network, [24, 48]);
    assert_eq!(state.session_total_downloaded, 10_021);
    frame(
        &mut state,
        start + Duration::from_secs(8),
        LiveRates::classic(),
    );
    assert_eq!(state.torrents[&hash].display_peer_speed(&p), [47, 93]);
    assert_eq!(state.torrents[&hash].display_speed(), [999, 1999]);
}

#[test]
fn sustained_transfers_across_torrents_keep_independent_ten_second_windows() {
    let start = Instant::now();
    let fps = DataRate::Rate60s;
    let settings = LiveRates {
        network: RateWindow::Sec10,
        torrent: RateWindow::Sec10,
        peer: RateWindow::Sec10,
        ..Default::default()
    };
    let mut state = running(start, fps, settings);
    state.torrent_list_order = (1..=8).map(|id| vec![id; 20]).collect();
    // A ten-second stream followed by one more frame exercises ring eviction.
    for n in 1..=601_u32 {
        let bytes = 128 * u64::from(n);
        for hash in 1..=8 {
            let peers = (1..=16).map(|id| peer(id, bytes)).collect();
            observe(&mut state, hash, bytes * 16, peers);
        }
        frame(&mut state, start + fps.frame_interval() * n, settings);
    }
    assert_eq!(state.display_rates().network, [7_864_320, 15_728_640]);
    assert_eq!(state.session_total_downloaded, 8 * 16 * 601 * 128);
    for t in state.torrents.values() {
        assert_eq!(t.display_speed(), [983_040, 1_966_080]);
        for p in &t.latest_state.peers {
            assert_eq!(t.display_peer_speed(p), [61_440, 122_880]);
        }
    }
    assert_eq!(
        state
            .torrents
            .values()
            .filter(|t| t.live_streams.is_some())
            .count(),
        1
    );
    // A stalled wake supplies no new bytes. All old samples expire together.
    frame(&mut state, start + Duration::from_secs(21), settings);
    assert_eq!(state.display_rates().network, [0; 2]);
    assert!(state.torrents.values().all(|t| t.display_speed() == [0; 2]
        && t.latest_state
            .peers
            .iter()
            .all(|p| t.display_peer_speed(p) == [0; 2])));
}

#[test]
fn synthetic_60_fps_rates_reconcile_every_frame_with_cumulative_totals() {
    // Generate two torrents with two peers each. The same addresses appear on
    // both torrents. A block downloaded causes a write and two blocks uploaded
    // cause two reads. Leave a full ten seconds idle so every window expires.
    const BLOCK: u64 = 16_384;
    let mut trace = vec![[0_u64; 4]];
    for i in 1..=1260 {
        let mut totals = *trace.last().unwrap();
        if i <= 660 && !(145..=230).contains(&i) {
            for (j, blocks) in totals.iter_mut().enumerate() {
                if i % (j + 2) == 0 {
                    *blocks += if i % 19 == 0 { 7 } else { 1 };
                }
            }
        }
        trace.push(totals);
    }

    let dt = Duration::from_nanos(16_666_667);
    let start = Instant::now();
    for (window, count) in [
        (RateWindow::Instantaneous, 1),
        (RateWindow::Ms100, 6),
        (RateWindow::Ms250, 15),
        (RateWindow::Ms500, 30),
        (RateWindow::Sec1, 60),
        (RateWindow::Sec2, 120),
        (RateWindow::Sec5, 300),
        (RateWindow::Sec10, 600),
    ] {
        let settings = LiveRates {
            network: window,
            torrent: window,
            peer: window,
            disk: window,
            iops: window,
            ..Default::default()
        };
        let mut state = running(start, DataRate::Rate60s, settings);
        state.torrent_list_order = vec![vec![1; 20], vec![2; 20]];
        for (i, totals) in trace.iter().enumerate().skip(1) {
            let at = start + dt * i as u32;
            for (j, pair) in totals.chunks_exact(2).enumerate() {
                let id = j as u8 + 1;
                let peers = vec![peer(1, pair[0] * BLOCK), peer(2, pair[1] * BLOCK)];
                let bytes = (pair[0] + pair[1]) * BLOCK;
                observe(&mut state, id, bytes, peers.clone());
                if i % 11 == 0 {
                    observe(&mut state, id, bytes, peers);
                }
                let prior = &trace[i - 1][j * 2..j * 2 + 2];
                let blocks = pair[0] + pair[1] - prior[0] - prior[1];
                UiTelemetry::record_disk_reads(&mut state, &[id; 20], blocks * 2 * BLOCK, &[]);
                UiTelemetry::record_disk_writes(&mut state, &[id; 20], blocks * BLOCK, &[]);
                UiTelemetry::record_reads_finished(&mut state, blocks as usize * 2, None);
                UiTelemetry::record_writes_finished(&mut state, blocks as usize, None);
            }
            if i % 60 == 0 {
                commit(&mut state, at, 1800 + i as u64 / 60);
            }
            frame(&mut state, at, settings);

            // Use only the two endpoints of the generated trace, independent of
            // the rolling queues. Round each row separately, as the TUI does.
            let first = i.saturating_sub(count);
            let seconds = (dt * (i - first) as u32).as_secs_f64();
            let rate = |amount: u64| (amount as f64 / seconds).round() as u64;
            let speeds = |blocks| [rate(blocks * BLOCK * 8), rate(blocks * BLOCK * 16)];
            let blocks: [u64; 4] = std::array::from_fn(|j| totals[j] - trace[first][j]);
            let all = blocks.iter().sum::<u64>();
            let [down, up] = speeds(all);
            let expected = Rates {
                network: [down, up],
                disk: [up, down],
                iops: [rate(2 * all) as u32, rate(all) as u32],
            };
            assert_eq!(state.display_rates(), expected, "{window:?} frame {i}");
            assert_eq!(state.live_metrics.graph.unwrap().rates, expected);
            for (j, hash) in state.torrent_list_order.iter().enumerate() {
                let t = &state.torrents[hash];
                let [a, b] = [blocks[2 * j], blocks[2 * j + 1]];
                assert_eq!(t.display_speed(), speeds(a + b));
                assert_eq!(t.graph_speed(), speeds(a + b).iter().sum::<u64>());
                for (p, n) in t.latest_state.peers.iter().zip([a, b]) {
                    assert_eq!(t.display_peer_speed(p), speeds(n));
                }
            }
            let bytes = totals.iter().sum::<u64>() * BLOCK;
            assert_eq!(state.session_total_downloaded, bytes);
            assert_eq!(state.session_total_uploaded, 2 * bytes);
        }
        assert_eq!(state.display_rates(), Rates::default());
        assert_eq!(state.disk_write_history.len(), 21);
        assert_eq!(
            state.disk_write_history.iter().sum::<u64>(),
            state.session_total_downloaded * 8
        );
        assert_eq!(
            state.disk_read_history.iter().sum::<u64>(),
            state.session_total_uploaded * 8
        );
    }
}

#[test]
fn synthetic_60_fps_refreshes_hold_the_right_frame_without_replaying_activity() {
    use RefreshInterval::*;
    let start = Instant::now();
    let dt = Duration::from_nanos(16_666_667);
    let settings = LiveRates {
        network: RateWindow::Instantaneous,
        torrent: RateWindow::Instantaneous,
        peer: RateWindow::Instantaneous,
        disk: RateWindow::Instantaneous,
        iops: RateWindow::Instantaneous,
        refresh: RefreshRates {
            network: Sec2,
            torrent: Ms100,
            peer: MatchFps,
            disk: Ms250,
            iops: Ms500,
            peer_stream: Ms100,
            block_stream: Ms250,
            graph: Sec5,
            cpu: MatchFps,
            ram: MatchFps,
            fps: Sec10,
        },
    };
    let mut state = running(start, DataRate::Rate60s, settings);
    let hash = vec![1; 20];
    state.torrent_list_order.push(hash.clone());
    let mut bytes = 0;
    for i in 1..=620_u32 {
        // Each frame carries its own index in bytes, making stale values visible.
        let n = u64::from(i);
        bytes += n;
        observe(&mut state, 1, bytes, vec![peer(1, bytes)]);
        UiTelemetry::record_disk_writes(&mut state, &hash, n, &[]);
        UiTelemetry::record_reads_finished(&mut state, i as usize, None);
        UiTelemetry::record_peer_activity(&mut state, &hash, 1, 0, 0, 2, 0);
        let at = start + dt * i;
        if i % 60 == 0 {
            commit(&mut state, at, 1800 + n / 60);
        }
        UiTelemetry::advance_rates(&mut state, at, settings);
        UiTelemetry::refresh_views(&mut state, at, |read_cpu| {
            assert_eq!(read_cpu, i % 15 == 0);
            LiveSystemSample {
                cpu: read_cpu.then_some(i as f32),
                ram: Some((0.0, n)),
            }
        });

        let last = |period: u64| n - n % period;
        let rates = state.display_rates();
        let torrent = &state.torrents[&hash];
        let p = &torrent.latest_state.peers[0];
        assert_eq!(rates.network[0], last(120) * 480);
        assert_eq!(torrent.display_speed()[0], last(6) * 480);
        assert_eq!(torrent.display_peer_speed(p)[0], n * 480);
        assert_eq!(rates.disk[1], last(15) * 480);
        assert_eq!(rates.iops[0], last(30) as u32 * 60);
        assert_eq!(state.display_cpu(), last(15) as f32);
        assert_eq!(state.display_ram().1, n);
        assert_eq!(std::mem::take(&mut state.ui.fps_sample_due), i % 600 == 0);

        // The first graph snapshot contains the initial, unpublished zero rates.
        let graph_slot = last(300);
        assert_eq!(torrent.graph_speed(), graph_slot * 1440);
        assert_eq!(
            state.live_metrics.graph.unwrap().rates.network[0],
            graph_slot / 120 * 120 * 480
        );
        // Streams have a preview on frame one. It must never double count
        // events when the same activity becomes part of committed history.
        assert_eq!(
            torrent.peer_history()[0].iter().sum::<u64>(),
            last(6).max(1)
        );
        assert_eq!(
            torrent.block_history()[0].iter().sum::<u64>(),
            2 * last(15).max(1)
        );
        assert_eq!(torrent.peer_discovery_history.len(), i as usize / 60);
    }
}

#[test]
fn same_events_leave_history_session_and_control_inputs_unchanged() {
    fn replay(settings: Option<LiveRates>) -> AppState {
        let start = Instant::now();
        let mut state = match settings {
            Some(rates) => running(start, DataRate::Rate4s, rates),
            None => AppState {
                mode: AppMode::Normal,
                data_rate: DataRate::Rate4s,
                ..Default::default()
            },
        };
        state.torrent_list_order.push(vec![3; 20]);
        let mut total = 0;
        for n in 1..=4 * 65 {
            let at = start + Duration::from_millis(250 * n);
            total += n % 5;
            observe(&mut state, 3, total, vec![peer(9, total)]);
            UiTelemetry::record_disk_reads(&mut state, &[3; 20], n % 3, &[]);
            UiTelemetry::record_disk_writes(&mut state, &[3; 20], n % 5, &[]);
            UiTelemetry::record_peer_activity(&mut state, &[3; 20], n % 7, 1, 2, n % 2, 3);
            let latency = Some(Duration::from_millis(n % 11));
            UiTelemetry::record_reads_finished(&mut state, 1, latency);
            UiTelemetry::record_writes_finished(&mut state, 2, latency);
            UiTelemetry::record_writes_completed(&mut state, n % 4, latency, 1);
            UiTelemetry::record_disk_backoff(&mut state, Duration::from_millis(n % 17));
            if let Some(rates) = settings {
                frame(&mut state, at, rates);
            }
            if n % 4 == 0 {
                commit(&mut state, at, 1800 + n / 4);
            }
        }
        state
    }
    let base = replay(None);
    for settings in [
        LiveRates::classic(),
        LiveRates::default(),
        LiveRates {
            disk: RateWindow::Instantaneous,
            network: RateWindow::Sec10,
            torrent: RateWindow::Sec5,
            peer: RateWindow::Ms500,
            refresh: RefreshRates {
                graph: RefreshInterval::Sec2,
                disk: RefreshInterval::Sec5,
                ..Default::default()
            },
            ..Default::default()
        },
    ] {
        let state = replay(Some(settings));
        assert_eq!(
            state.session_total_downloaded,
            base.session_total_downloaded
        );
        assert_eq!(state.session_total_uploaded, base.session_total_uploaded);
        assert_eq!(state.avg_download_history, base.avg_download_history);
        assert_eq!(state.avg_upload_history, base.avg_upload_history);
        assert_eq!(state.network_history_state, base.network_history_state);
        assert_eq!(state.activity_history_state, base.activity_history_state);
        assert_eq!(state.network_history_rollups, base.network_history_rollups);
        assert_eq!(
            state.activity_history_rollups,
            base.activity_history_rollups
        );
        assert_eq!(
            state.avg_disk_write_completed_bps,
            base.avg_disk_write_completed_bps
        );
        assert_eq!(state.disk_health_ema, base.disk_health_ema);
        assert_eq!(state.disk_health_state_level, base.disk_health_state_level);
        assert_eq!(state.recv_to_write_p95, base.recv_to_write_p95);
        assert_eq!(
            state.global_disk_thrash_score,
            base.global_disk_thrash_score
        );
        assert_eq!(
            state.effective_download_limit_bps,
            base.effective_download_limit_bps
        );
        assert_eq!(
            state.torrents[&vec![3; 20]].latest_state,
            base.torrents[&vec![3; 20]].latest_state
        );
        assert_eq!(
            serde_json::to_value(state.session_stats.summary()).unwrap(),
            serde_json::to_value(base.session_stats.summary()).unwrap()
        );
    }
}

#[test]
fn provisional_streams_commit_once_follow_selection_and_respect_individual_cadence() {
    let start = Instant::now();
    let settings = LiveRates {
        refresh: RefreshRates {
            block_stream: RefreshInterval::Ms500,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut state = running(start, DataRate::Rate4s, settings);
    let a = vec![1; 20];
    let b = vec![2; 20];
    state.torrent_list_order = vec![a.clone(), b.clone()];
    observe(&mut state, 1, 0, vec![]);
    observe(&mut state, 2, 0, vec![]);
    UiTelemetry::record_peer_activity(&mut state, &a, 1, 2, 3, 4, 5);
    let tick = |ms| start + Duration::from_millis(ms);
    frame(&mut state, tick(250), settings);
    assert_eq!(state.torrents[&a].peer_history()[0], &[1]);
    assert_eq!(state.torrents[&a].block_history()[1], &[5]);
    assert!(state.torrents[&b].live_streams.is_none());
    assert!(state.torrents[&a]
        .latest_state
        .blocks_out_history
        .is_empty());
    frame(&mut state, tick(500), settings);
    UiTelemetry::record_peer_activity(&mut state, &a, 0, 1, 2, 3, 4);
    frame(&mut state, tick(750), settings);
    assert_eq!(state.torrents[&a].peer_history()[1], &[3]);
    assert_eq!(state.torrents[&a].block_history()[1], &[5]);
    assert_eq!(state.torrents[&a].latest_state.blocks_out_this_tick, 9);
    commit(&mut state, tick(1000), 20);
    frame(&mut state, tick(1000), settings);
    assert_eq!(state.torrents[&a].peer_history()[2], &[5, 0]);
    assert_eq!(state.torrents[&a].block_history()[0], &[7, 0]);
    assert_eq!(state.torrents[&a].block_history()[1], &[9, 0]);
    assert_eq!(state.torrents[&a].latest_state.blocks_out_history, vec![9]);
    UiTelemetry::record_peer_activity(&mut state, &b, 9, 0, 0, 8, 0);
    state.ui.selected_torrent_index = 1;
    frame(&mut state, tick(1250), settings);
    assert!(state.torrents[&a].live_streams.is_none());
    assert_eq!(state.torrents[&b].peer_history()[0], &[0, 9]);
    assert_eq!(state.torrents[&b].block_history()[0], &[0, 8]);
    frame(&mut state, tick(1500), LiveRates::classic());
    assert!(state.torrents[&b].live_streams.is_none());
    assert_eq!(state.torrents[&b].peer_history()[0], &[0]);
    assert_eq!(state.torrents[&b].block_history()[0], &[0]);
}

#[test]
fn graph_refresh_holds_live_endpoints_without_appending_to_either_series() {
    let start = Instant::now();
    let settings = LiveRates {
        network: RateWindow::Instantaneous,
        torrent: RateWindow::Instantaneous,
        refresh: RefreshRates {
            graph: RefreshInterval::Ms500,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut state = running(start, DataRate::Rate4s, settings);
    let hash = vec![1; 20];
    let tick = |ms| start + Duration::from_millis(ms);
    observe(&mut state, 1, 0, vec![]);
    commit(&mut state, start, 40);
    observe(&mut state, 1, 4, vec![peer(1, 4)]);
    frame(&mut state, tick(250), settings);
    let graph = state.live_metrics.graph.unwrap();
    assert_eq!(
        (graph.network_second, graph.activity_second, graph.phase),
        (40, 40, 0.25)
    );
    assert_eq!(graph.peers, 1);
    observe(&mut state, 1, 6, vec![]);
    frame(&mut state, tick(500), settings);
    assert_eq!(state.live_metrics.graph.unwrap().rates.network, [64, 128]);
    assert_eq!(state.torrents[&hash].graph_speed(), 192);
    frame(&mut state, tick(750), settings);
    assert_eq!(state.display_rates().network, [0, 0]);
    assert_eq!(state.torrents[&hash].display_speed(), [0, 0]);
    assert_eq!(state.live_metrics.graph.unwrap().phase, 0.5);
    assert_eq!(state.torrents[&hash].graph_speed(), 192);
    assert_eq!(state.network_history_state.tiers.second_1s.len(), 1);
    assert_eq!(state.activity_history_state.cpu.tiers.second_1s.len(), 1);
    commit(&mut state, tick(1000), 41);
    frame(&mut state, tick(1000), settings);
    assert_eq!(state.live_metrics.graph.unwrap().phase, 0.0);
    assert_eq!(state.live_metrics.graph.unwrap().network_second, 41);
    assert_eq!(state.torrents[&hash].graph_speed(), 0);
    frame(&mut state, tick(1250), LiveRates::classic());
    assert!(state.live_metrics.graph.is_none());
    assert_eq!(state.network_history_state.tiers.second_1s.len(), 2);
}

#[test]
fn extra_system_samples_are_opt_in_rate_limited_and_isolated() {
    let start = Instant::now();
    let settings = LiveRates {
        refresh: RefreshRates {
            cpu: RefreshInterval::MatchFps,
            ram: RefreshInterval::Ms500,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut state = running(start, DataRate::Rate20s, settings);
    commit(&mut state, start, 1);
    let mut sampled = Vec::new();
    for n in 1..=20 {
        let at = start + Duration::from_millis(n * 50);
        UiTelemetry::advance_rates(&mut state, at, settings);
        UiTelemetry::refresh_views(&mut state, at, |read_cpu| {
            assert!(read_cpu);
            sampled.push(n);
            LiveSystemSample {
                cpu: Some(20.0 + n as f32),
                ram: Some((n as f32, n)),
            }
        });
        if n == 15 {
            assert_eq!(state.display_cpu(), 35.0);
            assert_eq!(state.display_ram(), (10.0, 10));
        }
    }
    assert_eq!(sampled, vec![5, 10, 15, 20]);
    assert_eq!(
        (state.cpu_usage, state.app_ram_usage, state.run_time),
        (5.0, 1024, 1)
    );
    assert_eq!(state.live_metrics.graph.unwrap().ram, 20);
    assert_eq!(
        state
            .activity_history_state
            .ram
            .tiers
            .second_1s
            .last()
            .unwrap()
            .primary,
        1024
    );
    let slow = LiveRates {
        refresh: RefreshRates {
            ram: RefreshInterval::Sec2,
            ..Default::default()
        },
        ..Default::default()
    };
    frame(&mut state, start + Duration::from_millis(1050), slow);
    state.app_ram_usage = 2048;
    frame(&mut state, start + Duration::from_millis(1500), slow);
    assert_eq!(state.display_ram().1, 1024);
    frame(&mut state, start + Duration::from_millis(2000), slow);
    assert_eq!(state.display_ram().1, 2048);
    state.mode = AppMode::PowerSaving;
    frame(&mut state, start + Duration::from_millis(2250), settings);
}

#[test]
fn idle_wakes_keep_active_windows_and_explicit_sampling_on_their_deadlines() {
    let start = Instant::now();
    let fps = DataRate::Rate60s;
    let dt = fps.frame_interval();
    let wake = |state: &AppState, slot| {
        state.live_metrics.idle_deadline(
            start + dt * slot + Duration::from_millis(100),
            state.data_rate,
        )
    };
    let mut settings = LiveRates::default();
    let mut state = running(start, fps, settings);
    frame(&mut state, start + dt, settings);
    assert_eq!(wake(&state, 1), start + dt + Duration::from_millis(100));
    observe(&mut state, 1, 32, vec![]);
    frame(&mut state, start + dt * 2, settings);
    assert_eq!(wake(&state, 2), start + dt * 3);
    frame(&mut state, start + dt * 62, settings);
    assert_eq!(
        wake(&state, 62),
        start + dt * 62 + Duration::from_millis(100)
    );
    settings.refresh.graph = RefreshInterval::Ms100;
    frame(&mut state, start + dt * 63, settings);
    assert_eq!(wake(&state, 63), start + dt * 66);
    settings.refresh.ram = RefreshInterval::MatchFps;
    UiTelemetry::advance_rates(&mut state, start + dt * 64, settings);
    assert_eq!(wake(&state, 64), start + dt * 65);
    state.data_rate = DataRate::Rate1s;
    UiTelemetry::advance_rates(&mut state, start + dt * 66, settings);
    let fallback = start + Duration::from_secs(2);
    assert_eq!(
        state.live_metrics.idle_deadline(fallback, state.data_rate),
        fallback
    );
    assert_eq!(
        LiveMetrics::default().idle_deadline(fallback, fps),
        fallback
    );
}

#[test]
fn frame_rate_memory_sampling_does_not_force_cpu_or_override_its_default() {
    let start = Instant::now();
    let fps = DataRate::Rate60s;
    let settings = LiveRates {
        refresh: RefreshRates {
            ram: RefreshInterval::MatchFps,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut state = running(start, fps, settings);
    commit(&mut state, start, 1);
    for n in 1..=61 {
        let at = start + fps.frame_interval() * n;
        UiTelemetry::advance_rates(&mut state, at, settings);
        UiTelemetry::refresh_views(&mut state, at, |read_cpu| {
            assert!(!read_cpu);
            LiveSystemSample {
                cpu: None,
                ram: Some((2.0, u64::from(n))),
            }
        });
        assert_eq!(state.display_ram().1, u64::from(n));
        assert_eq!(state.display_cpu(), 5.0);
    }
    assert_eq!(state.app_ram_usage, 1024);
}
