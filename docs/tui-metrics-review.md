# TUI metric review

See [Live dashboard metrics](configuration-and-backups.md#live-dashboard-metrics)
for the implemented controls and examples. The inventory below links to the
original source at `42cebd7b` and records the design options considered during review.

## Implementation and scope

The local native terminal uses [UiTelemetry](../src/telemetry/ui_telemetry.rs)
to observe existing totals and events. Its [live display state](../src/telemetry/live.rs)
closes buckets on configured frame deadlines after draining manager snapshots.
It uses elapsed time for rate denominators and retains only nonzero deltas
per torrent or peer. Extra input paints reuse the latest published value.
A slower refresh holds the last result while the underlying window advances.
Changing FPS resets the rolling spans and consumes pending activity once.

- Network, torrent, peer, disk throughput and IOPS each have an independent
  window and refresh interval. Speed sorts use the displayed values. The cursor
  keeps its existing row policy when the list reorders.
- The selected torrent alone holds provisional peer and block history. Graphs
  add a moving endpoint to a copy of the displayed second-resolution series.
  Stored samples, rollups and the tuning graph stay unchanged.
- Default CPU and RAM readings reuse the statistics tick. Optional subsecond
  readings use a separate system sampler. The display clock controls the
  measured FPS interval and counts actual draws. Idle redraws can be skipped
  while active windows age and requested system samples stay on schedule.
- TorrentManager emits one connection event per successful session. Snapshot
  cadence, manager command timing, adaptive control, session accounting and
  ETA calculations are unchanged.
  Engine totals provide aggregate volume even for departed peers. A reappearing
  peer with a reconnect base first establishes a baseline.
- The browser, attached client and daemon transport retain their existing
  behavior. Producer-side counters, per-operation IDs, guaranteed delivery
  and transport changes are deferred. Exact timestamps within coalesced
  snapshots and events lost before delivery cannot be reconstructed here.

### Counting peer connections

The Peer Stream legend counts successful session starts in the visible history.
The Details pane shows the current peer count. A peer that disconnects and
reconnects contributes two connection events and occupies one active slot.

Both incoming and outgoing [peer sessions](../src/networking/session.rs#L406)
report a successful handshake to the manager. The [manager state](../src/torrent_manager/state.rs#L1558)
emits `PeerConnected` when it first increments the registered session's
connection count. Routing an incoming socket, repeating a success notification
or reporting success for a removed peer adds no event. This preserves separate
connections that arrive in the same frame. Event delivery still uses the
existing [best-effort channel](../src/torrent_manager/manager.rs#L1493).

## Original behavior and design options

### Clocks and boundaries

- [Display rates](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/app/display_rate.rs#L9) include 0.25, 0.5, 1, 2, 4, 10, 20, 30 and 60 FPS. The default is 1. Manager intervals at 30 and 60 are rounded to 33 and 17 ms. Render deadlines use a separate frame interval. Do not assume one manager message per frame.
- [Manager tick](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/torrent_manager/manager.rs#L4076) starts from the UI rate. [SetDataRate](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/torrent_manager/manager.rs#L4234) resets its timer and elapsed origin. [Tick](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/torrent_manager/state.rs#L855) also drives maintenance and tracker work. Leave this existing coupling alone. A metric preference must never send SetDataRate.
- [Main loop](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/app/native/runtime.rs#L255) runs statistics separately from the [frame path](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/app/native/runtime.rs#L305). [Draw policy](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/app/native/presentation.rs#L9) permits input-driven redraws, skips idle frames and backs off idle normal checks to at least 100 ms. Journal and peer management redraw on invalidation. Welcome targets 60 FPS and Zen targets 1. A draw call is an unreliable clock for bucket boundaries.
- [Second tick](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/app/native/resources.rs#L127) also drives backpressure, resource limits, startup observations, auto-sort and historical aggregation. Leave all these inputs and tuning unchanged. [Browser session](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/web_integration/session/telemetry.rs#L196) shares the reducers but supplies its own sample times and batched events. Avoid introducing a second native clock there.

### Transfers

| Surface | Original measurement and source | Design option |
|---|---|---|
| Torrent DL and UL | [State tick](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/torrent_manager/state.rs#L872) converts interval bytes to bits/s using elapsed milliseconds, then applies an exponential moving average with a 5 s time constant. [UI reducer](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/telemetry/ui_telemetry.rs#L341) copies that rate into smoothed fields. | Derive live rates from cumulative session byte differences per manager lifetime. Preserve engine EMA for internal consumers and Classic. |
| Peer DL and UL | Same EMA. [Peer snapshots](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/torrent_manager/manager.rs#L3649) include cumulative totals with reconnect bases. | Track per torrent and peer identity with lifetime/reset handling. Include departed peers for final accounting. Never treat an old reconnect base as new traffic. |
| Aggregate DL and UL | [Second aggregation](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/telemetry/ui_telemetry.rs#L488) sums torrent EMAs. Footer, graph current value, stats, power and config use history tails. [Torrent screen](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/tui/screens/torrents.rs#L2354) sums row rates separately. | Sum raw deltas over common boundaries before rounding. Compute filtered group totals over matching membership. Different window settings can legitimately produce different displayed totals. |
| Speed-dependent visuals | [Torrent cells](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/tui/screens/normal.rs#L2592), [peer cells and comparators](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/tui/screens/normal.rs#L6181), tui/layout/common.rs, tui/peer_stream.rs, [file waves](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/tui/screens/normal.rs#L6943), tui/render.rs and tui/animation.rs read different rate fields. | Use one read-only display projection for labels, colors and effects. Explicit speed sorts should follow visible values and preserve selected identity. Keep automatic policy decisions separate. |
| Progress, verified files, ETA, ratio and session/lifetime totals | [Torrent model](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/app/torrent_model.rs#L44) separates pieces, verified bytes, session totals, ETA and file activity. [Download accounting](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/torrent_manager/state.rs#L1697) excludes completed or writing pieces. It does not prove unique verified bytes. | Preserve exact counters and existing ETA semantics. Keep ETA labeled as an estimate if the displayed rate changes. Never integrate rounded display rates into totals. |

[Publication](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/telemetry/manager_telemetry.rs#L16) suppresses unchanged snapshots and [watch receivers](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/app/native/torrent_runtime.rs#L244) read the latest value. Summing bytes_this_tick can miss intermediate messages. Cumulative differences preserve volume across coalescing but cannot reconstruct its timing. For accurate short windows, capture monotonic timestamps and counters at the producer, including the final interval before removal. Use an explicit generation on reset. A snapshot first observed mid-session establishes a baseline.

### Disk and event streams

| Surface | Original source | Design option |
|---|---|---|
| Disk read/write speed | [Start events](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/telemetry/ui_telemetry.rs#L172) credit requested lengths. [Second aggregation](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/telemetry/ui_telemetry.rs#L422) multiplies bytes by eight and clears counters. The 60-entry histories do not average the current label. | Preserve started-byte semantics for comparability. Clearly distinguish submitted work from actual successful throughput. Count bytes directly before event dispatch. |
| Completed writes and IOPS | Completed writes have separate bytes. Read/write **finished** events increment operation counts, including finishes without a successful write. Reads lack completed lengths in the finish event. | Separate bytes started, bytes successfully completed and operations finished. A successful read throughput option needs a new outcome and byte count. Convert operations to ops/s using actual duration. |
| Latency and p95 | [Latency](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/telemetry/ui_telemetry.rs#L28) uses an operation EMA. Native start/finish queues push and pop at the front, so overlapping operations may be mismatched. Write p95 measures start to completion by torrent and piece, despite the receive-oriented field name. | Keep these as latency statistics. Use per-operation identity and producer timestamps for exact attribution. Do not average percentiles. |
| Seek, thrash, backoff and disk health | Last 100 global and 50 per-torrent operations per direction feed seek scores. Backoff is a maximum. [Health](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/telemetry/ui_telemetry.rs#L696) has EMA, peak hold and hysteresis. [Orb](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/tui/component_visualizations.rs#L31) mixes network and disk signals. | Animate from live signals. Retain health thresholds, warning state and control samples on their existing clock. Applying fixed EMA coefficients every frame would change behavior. |
| Peer Stream | [Event counters](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/telemetry/ui_telemetry.rs#L51) accumulate discoveries, connects and disconnects. [Classic stream](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/tui/screens/normal.rs#L4840) reads committed history. Other variants also use current peers. | Add a live partial column and independent events/s if desired. Preserve exact legend counts and distinguish connected peers from connection events. |
| Block Stream | [History commit](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/telemetry/ui_telemetry.rs#L455) records inbound/outbound block counts once per second, retaining 200 entries. [Rendering](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/tui/screens/normal.rs#L5667) also has per-frame effects. | Keep a stable visible time span. Overlay current counts without appending 60 history rows per second. Do not infer bytes from block counts. |

**Loss risk.** [Manager event forwarding](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/torrent_manager/manager.rs#L1485), [reads](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/torrent_manager/manager.rs#L1974) and [writes](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/torrent_manager/manager.rs#L2617) use ignored try_send results. A saturated channel can lose activity. Add bounded cumulative producer counters for live totals and dropped-event diagnostics. Keep existing event consumers for compatibility and avoid counting both paths. Verify under forced saturation before claiming conservation.

### Graphs, system and other indicators

| Surface | Original behavior | Recommendation |
|---|---|---|
| Network, disk, CPU, RAM, peer, tuning, single and multi-torrent graphs | [Chart](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/tui/screens/normal.rs#L3179) aligns to whole Unix seconds. Network, disk, CPU, RAM and torrent overlays apply another five-point EMA with alpha 1/3. Peers preserve second counts. | Animate the viewport and draw a provisional endpoint from live measurements. Avoid applying the chart EMA again to an instantaneous endpoint. Replace the provisional point on commit. Never insert interpolated samples into storage. Keep tuning untouched. |
| History and auto range | [Network](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/telemetry/network_history_telemetry.rs#L34) ingests aggregate rates and maximum backoff. [Activity](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/telemetry/activity_history_telemetry.rs#L20) records peer count, CPU, RAM, disk, tuning and torrent rates. Tiers cover seconds, minutes, quarter hours and hours. Auto evaluation uses 5 s intervals and 20 s minimum dwell. | Preserve existing series, scale factors, retention, restore and rollups. At sub-1 FPS a display bucket spans multiple historical ticks. The two paths must remain independent. |
| CPU, RAM and uptime | [System sample](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/app/native/resources.rs#L297) normalizes process CPU by CPU count, uses process footprint or resident memory and reports its share of system memory. Zen samples every fifth runtime second. | Default to 1 s. Offer slower presentation. Faster genuine samples need an independent sampler and platform validation. Never substitute repeated readings for new measurements. |
| Target and measured FPS, draw cost and wake lag | [Frame accounting](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/app/browser_model.rs#L43) divides rendered frame count by elapsed time after at least one second. Responsiveness uses separate EMAs. | Keep target distinct from actual. Default measured FPS to 1 s or the first available longer frame. Leave scheduler feedback alone. |
| Session receipt, peaks, active seconds, completion and unique peers | [Session stats](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/telemetry/session_stats.rs#L12) mixes counters, high-water marks and bounded identity tracking. | Preserve definitions. A peak one-second sample and a peak single frame are different metrics. |
| Swarm, transport and peer state | [Peer bitfields](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/app/torrent_model.rs#L28) reflect connected observations. Availability revisions invalidate caches. TCP, uTP, useful peers, choking, interest, reconnects, restrictions and last activity are state or counts. | Refresh on new observations. Do not average flags or present local availability as global rarity. Keep the manager rarity timer separate. |
| DHT, connectivity and file animation | [DHT wave](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/dht/model.rs#L64) mixes active queries, demand and a 10 s unique-peer window. [Animation](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/tui/animation.rs#L122) advances on elapsed time. Port flags, file highlights and availability flashes have independent state. | Preserve the 10 s definition and expiry times. Refresh effects at frame cadence without changing network polling. |
| Journal, RSS, tracker announces, queue counts, progress, limits and diagnostics | Event records, deadlines, snapshots or control state. [RSS](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/tui/screens/rss.rs#L421) throttles manual sync requests. [Diagnostics](https://github.com/Jagalite/superseedr/blob/42cebd7b54200b82643547c2787f5a5a00367812/src/telemetry/download_diagnostics.rs#L154) have separate bounded capture. | Keep scheduling and capture intact. Format ages from timestamps. Refresh gauges on changes. No speed-mode selector for these values. |

## Verification

The [window tests](../src/telemetry/live/window.rs) compare maintained sums with
direct recomputation at every supported FPS. The [replay tests](../src/telemetry/live/tests.rs)
compare the same events with live display disabled, default, Classic and custom
settings, including a minute rollup. Additional tests cover keyboard settings,
rendered effective durations, manager commands and measured FPS.

Run `cargo test --locked synthetic_60_fps` to exercise the full display path
from telemetry inputs to the values supplied to widgets. The simulated clock
advances through bursts, duplicate snapshots and idle periods. Each frame is
checked against cumulative counters at the start and end of its window.
The separate refresh test checks held values, stream previews, graph endpoints
and system sampling schedules.

For a 60 FPS terminal check, transfer an 8 MiB generated file in two bursts
with a pause longer than one second. Use 16 KiB blocks and 64 KiB pieces.
With a single peer and no retries, expect 512 blocks, 128 piece writes on
download and 512 block reads on upload. Compare the received file and the
saved byte delta exactly. To estimate bytes from instantaneous bit rates,
multiply each rate by the elapsed seconds for that frame and divide by eight.
Allow for display rounding and terminal delivery time. Rolling windows
overlap, so adding the bytes in each window would count the same data
multiple times.

For a terminal check, send a generated 2 MiB file from a loopback peer at
10 FPS. Send the first MiB in less than one second, pause for three seconds,
then send the rest. Use a two-second network window, a one-second torrent
window and instantaneous peer and disk windows. Allow the windows to fill
with idle samples before sending.

During the pause, the peer and disk rates should clear first. While the
entire burst is still in each window, expect approximately 8.39 Mbps on the
torrent and 4.19 Mbps on the dashboard. The elapsed frame times affect the
last digits. Both should reach zero before the second burst. Check the
received file byte for byte and confirm the saved transfer total increased
by exactly 2,097,152 bytes.

The broader checks below include follow-up work requiring changes to producers
or the attached client.

| Check | Pass condition |
|---|---|
| Deterministic clock | At 4 FPS, successive decimal MB deltas 1, 3, 0, 4, 1 yield instantaneous Mbps 32, 96, 0, 128, 32 and 1 s rolling Mbps 32, 64, 128/3, 64, 64 before formatting. |
| Independent oracle | Compare optimized sums with direct recomputation for every supported FPS, jitter, stalls, empty windows, exact boundaries, low rates, large totals and window changes. Test that changing refresh never changes collected bytes. |
| Lifecycle | Coalesce snapshots, disconnect/reconnect, pause/resume, replace managers, remove torrents, change FPS and reconnect clients. No double credit, negative deltas or fabricated spikes. Verify raw sums against producer totals within a generation. |
| Overload | Force full event queues, skipped draws and delayed snapshots. Verify recoverable totals and explicit loss of resolution. Check final counter flush and memory reclamation. |
| Regression | Replay identical inputs and timestamps across display modes. Compare persisted samples, session counters, effective limits and tuning inputs exactly. Include [existing disk and stream tests](../src/telemetry/ui_telemetry.rs#L1330), snapshot gap tests and browser batch equivalence. |
| UI and performance | Check labels, units, cursor policy, filtered sums, colors and chart endpoints in normal, compact, Zen and attached modes. Measure CPU, memory, frame cost and attach bandwidth with idle and busy workloads at 1 and 60 FPS. |
