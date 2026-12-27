// SPDX-FileCopyrightText: 2026 The superseedr Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::window::{Counter, Span};
use crate::app::{PeerInfo, TorrentDisplayState};
use std::collections::HashMap;

#[derive(Default, Clone, Debug)]
struct PeerRate {
    id: Vec<u8>,
    total: Option<[u64; 2]>,
    pending: [u64; 2],
    rate: Counter,
    seen: bool,
}

impl PeerRate {
    fn observe(&mut self, peer: &PeerInfo, baseline: bool) {
        let total = [peer.total_downloaded, peer.total_uploaded];
        // A new endpoint on its first connection starts at zero. Reconnects
        // can carry a transfer base from before the first observed sample.
        let first_connection = peer.connection_count <= 1 && peer.disconnect_count == 0;
        let previous = match self.total {
            // Before the handshake the ID can be an address placeholder.
            // Its replacement may arrive together with the first payload.
            Some([0, 0]) if first_connection => [0, 0],
            Some(last) if self.id != peer.peer_id || total[0] < last[0] || total[1] < last[1] => {
                *self = Self::default();
                total
            }
            Some(last) => last,
            None if baseline || !first_connection => total,
            None => [0, 0],
        };
        for i in 0..2 {
            self.pending[i] = self.pending[i].saturating_add(total[i] - previous[i]);
        }
        self.id.clone_from(&peer.peer_id);
        self.total = Some(total);
        self.seen = true;
    }
}

#[derive(Default, Clone, Debug)]
pub(crate) struct TorrentRates {
    pending: [u64; 2],
    transfer: Counter,
    peers: HashMap<String, PeerRate>,
    pub(super) graph_bps: u64,
    classic_torrent: bool,
    classic_peer: bool,
}

impl TorrentRates {
    pub(super) fn new(classic_torrent: bool, classic_peer: bool) -> Self {
        Self {
            classic_torrent,
            classic_peer,
            ..Default::default()
        }
    }

    pub(super) fn observe(&mut self, delta: [u64; 2], peers: &[PeerInfo]) {
        // Keep the open frame even in Classic. A profile switch takes effect
        // after snapshots have been drained, just like the network counter.
        for (pending, bytes) in self.pending.iter_mut().zip(delta) {
            *pending = pending.saturating_add(bytes);
        }
        if !self.classic_peer {
            self.observe_peers(peers, false);
        }
    }

    fn observe_peers(&mut self, peers: &[PeerInfo], baseline: bool) {
        if peers.is_empty() {
            self.peers = HashMap::new();
            return;
        }
        // A transport-qualified endpoint is scoped to one torrent. The remote
        // peer ID guards against replacement and never depends on row order.
        for peer in peers {
            if let Some(entry) = self.peers.get_mut(&peer.address) {
                entry.observe(peer, baseline);
            } else {
                let mut entry = PeerRate::default();
                entry.observe(peer, baseline);
                self.peers.insert(peer.address.clone(), entry);
            }
        }
        self.peers.retain(|_, rate| std::mem::take(&mut rate.seen));
    }

    pub(super) fn advance(
        &mut self,
        torrent: Span,
        peer: Span,
        classic_torrent: bool,
        classic_peer: bool,
        peers: &[PeerInfo],
    ) -> (bool, bool) {
        let mut torrent_changed = self.classic_torrent != classic_torrent;
        let mut peer_changed = self.classic_peer != classic_peer;
        if classic_torrent {
            self.pending = [0, 0];
            if torrent_changed {
                self.transfer = Counter::default();
            }
        } else {
            torrent_changed |= self
                .transfer
                .advance(torrent, std::mem::take(&mut self.pending), 8);
        }
        if peer_changed {
            if classic_peer {
                self.peers = HashMap::new();
            } else {
                // Returning from Classic: the first snapshot may be hours old.
                self.observe_peers(peers, true);
            }
        }
        self.classic_torrent = classic_torrent;
        self.classic_peer = classic_peer;
        for entry in self.peers.values_mut() {
            peer_changed |= entry
                .rate
                .advance(peer, std::mem::take(&mut entry.pending), 8);
        }
        (torrent_changed, peer_changed)
    }
}

impl TorrentDisplayState {
    pub(crate) fn display_speed(&self) -> [u64; 2] {
        match self.live.as_deref() {
            Some(live) if !live.classic_torrent => live.transfer.value,
            _ => [
                self.smoothed_download_speed_bps,
                self.smoothed_upload_speed_bps,
            ],
        }
    }

    pub(crate) fn graph_speed(&self) -> u64 {
        // A torrent added between graph updates has no published endpoint yet.
        self.live.as_deref().map_or(0, |live| live.graph_bps)
    }

    pub(crate) fn display_peer_speed(&self, peer: &PeerInfo) -> [u64; 2] {
        match self.live.as_deref() {
            Some(live) if !live.classic_peer => live
                .peers
                .get(&peer.address)
                .filter(|p| p.id == peer.peer_id)
                .map_or([0, 0], |p| p.rate.value),
            _ => [peer.download_speed_bps, peer.upload_speed_bps],
        }
    }
}
