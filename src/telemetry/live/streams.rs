// SPDX-FileCopyrightText: 2026 The superseedr Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::window::Frame;
use crate::app::{AppState, TorrentDisplayState};
use crate::config::{RefreshInterval, RefreshRates};

/// Only the selected torrent holds a preview. The last column is provisional:
/// when the second commits it is replaced, never added to the counters again.
#[derive(Default, Debug, Clone)]
pub(crate) struct StreamHistory {
    peers: Option<[Vec<u64>; 3]>,
    blocks: Option<[Vec<u64>; 2]>,
}

fn capture<const N: usize>(
    view: &mut Option<[Vec<u64>; N]>,
    committed: [&[u64]; N],
    pending: [u64; N],
    interval: RefreshInterval,
    frame: Frame,
    force: bool,
) -> bool {
    if interval == RefreshInterval::Classic {
        return view.take().is_some();
    }
    if !force && view.is_some() && !frame.due(interval) {
        return false;
    }
    let mut changed = view.is_none();
    let samples = view.get_or_insert_with(|| std::array::from_fn(|_| Vec::new()));
    // Keep an empty live column between events at subsecond refresh rates.
    // At a second or slower retain the most recent committed column when idle.
    let partial = interval.duration(frame.fps).as_secs() == 0 || pending.iter().any(|&v| v > 0);
    for ((values, history), count) in samples.iter_mut().zip(committed).zip(pending) {
        if values.len() == history.len() + usize::from(partial)
            && values.starts_with(history)
            && (!partial || values.last() == Some(&count))
        {
            continue;
        }
        values.clear();
        values.extend_from_slice(history);
        if partial {
            values.push(count);
        }
        changed = true;
    }
    changed
}

pub(super) fn refresh_selected(
    state: &mut AppState,
    frame: Frame,
    refresh: RefreshRates,
    previous_refresh: RefreshRates,
) {
    let selected = state
        .torrent_list_order
        .get(state.ui.selected_torrent_index);
    let previous = &mut state.live_metrics.stream_owner;
    if previous.as_ref() != selected {
        if let Some(prev) = previous
            .take()
            .and_then(|hash| state.torrents.get_mut(&hash))
        {
            prev.live_streams = None;
        }
        *previous = selected.cloned();
    }
    let Some(t) = selected.and_then(|hash| state.torrents.get_mut(hash)) else {
        return;
    };
    if refresh.peer_stream == RefreshInterval::Classic
        && refresh.block_stream == RefreshInterval::Classic
    {
        t.live_streams = None;
        return;
    }
    let view = t.live_streams.get_or_insert_with(Default::default);
    state.ui.needs_redraw |= capture(
        &mut view.peers,
        [
            &t.peer_discovery_history,
            &t.peer_connection_history,
            &t.peer_disconnect_history,
        ],
        [
            t.peers_discovered_this_tick,
            t.peers_connected_this_tick,
            t.peers_disconnected_this_tick,
        ],
        refresh.peer_stream,
        frame,
        refresh.peer_stream != previous_refresh.peer_stream,
    );
    state.ui.needs_redraw |= capture(
        &mut view.blocks,
        [
            &t.latest_state.blocks_in_history,
            &t.latest_state.blocks_out_history,
        ],
        [
            t.latest_state.blocks_in_this_tick,
            t.latest_state.blocks_out_this_tick,
        ],
        refresh.block_stream,
        frame,
        refresh.block_stream != previous_refresh.block_stream,
    );
}

impl TorrentDisplayState {
    pub(crate) fn peer_history(&self) -> [&[u64]; 3] {
        match self.live_streams.as_deref().and_then(|s| s.peers.as_ref()) {
            Some([d, c, x]) => [d, c, x],
            None => [
                &self.peer_discovery_history,
                &self.peer_connection_history,
                &self.peer_disconnect_history,
            ],
        }
    }

    pub(crate) fn block_history(&self) -> [&[u64]; 2] {
        match self.live_streams.as_deref().and_then(|s| s.blocks.as_ref()) {
            Some([i, o]) => [i, o],
            None => [
                &self.latest_state.blocks_in_history,
                &self.latest_state.blocks_out_history,
            ],
        }
    }

    pub(crate) fn has_block_preview(&self) -> bool {
        self.live_streams
            .as_deref()
            .is_some_and(|s| s.blocks.is_some())
    }
}
