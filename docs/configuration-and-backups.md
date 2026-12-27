# Configuration and Backup Files

This page describes where Superseedr keeps configuration files, which backup
files it writes, and how often those backups are refreshed.

For the exact paths on a specific machine, prefer:

```bash
superseedr show-configs
superseedr show-configs --all
superseedr --json show-configs --all
```

`show-configs` is the source of truth because config roots differ by operating
system, install type, environment variables, and shared-mode setup.

## Custom terminal themes

Superseedr exports a TOML palette for each built-in theme to `themes/templates/`
under the local config directory. Run `superseedr show-configs --all` to find
that directory.

1. Copy a template into the parent `themes/` directory, for example from
   `themes/templates/aurora.toml` to `themes/Evening Sky.toml`.
2. Edit the copy. Use quoted colors such as `"#79C0FF"`, `"Red"`, or `"Reset"`.
   The file includes text and surface colors, speed and IP palettes, heatmap
   colors, stream colors, and categorical colors. Keep the palette sections and
   array lengths from the template.
3. Use `<` or `>` in the terminal UI to cycle through built-in and custom themes
   in alphabetical order. Custom copies use the filename as their label. The terminal
   watches the themes directory and applies saves to the active palette after a
   short debounce. New copies appear in the cycle after the directory refreshes.

Files in `themes/templates/` are kept as starting points, and Superseedr leaves
existing files intact. Custom filenames can use ASCII letters, numbers, spaces,
hyphens, and underscores. Use regular files and directories, with each palette
no larger than 64 KiB. The `base` setting supplies the theme's animation
behavior. Effects with their own colors, such as Show's animated backgrounds,
still supply those colors. Flicker, wave, and particle settings come from the
base theme.

New templates declare `schema_version = 1`. Existing files without a version
are read as version 1 and kept as written. Leave the version at 1 when editing
colors. If the app encounters an unsupported version, it skips the palette and
logs the error.

The regular terminal UI remembers its selection. To select a custom theme
directly, set `ui_custom_theme = "Evening Sky"` in `settings.toml` using the
filename without `.toml`. An attached terminal can cycle themes for its current
session. For shared configurations, install the
same custom file in each host's local themes directory. If the saved custom
theme is missing or invalid at startup, Superseedr uses the saved built-in
theme. Invalid palette files are logged. While the terminal is running, a bad
edit or deletion keeps the last valid colors. Restoring a valid file reloads
the palette automatically.

## Opt-in XDG Directories

Use `superseedr --xdg-dirs` to select the XDG layout at launch, or set
`SUPERSEEDR_XDG_DIRS=true` in the environment of every client and CLI invocation.
The default remains the existing platform layout. `--xdg-dirs=false` overrides
the environment for one invocation.

```bash
superseedr --xdg-dirs --json show-configs --all
superseedr --xdg-dirs
superseedr --xdg-dirs status
```

| Content | XDG location | Default base when unset, empty, or relative |
| --- | --- | --- |
| Settings, metadata, settings backups, launcher sidecars | `$XDG_CONFIG_HOME/superseedr/` | `$HOME/.config` |
| Saved torrent files, default watch and processed folders | `$XDG_DATA_HOME/superseedr/` | `$HOME/.local/share` |
| Local logs, status, journal, lock, recovery mirrors (`backups/`) | `$XDG_STATE_HOME/superseedr/` | `$HOME/.local/state` |

Only absolute XDG base paths are accepted, following the
[XDG Base Directory Specification](https://specifications.freedesktop.org/basedir/latest/).
There is currently no separate disposable cache directory, so `XDG_CACHE_HOME`
is not used. Shared config and host runtime paths remain under the selected
shared mount; local CLI logs and recovery mirrors use the XDG state directory.
If an XDG directory cannot be created, startup fails instead of silently
selecting the platform layout.

On first use, if the XDG configuration is absent, Superseedr imports the existing
platform configuration automatically. Settings, torrent metadata, launcher host
identity, theme files, saved torrent files, and default watch/processed queues
are copied.
The legacy `persistence/` directory is copied into the XDG state directory,
preserving peer restrictions, RSS state, activity/network history, the event
journal, and other persisted runtime state. Runtime locks and logs are not copied.
Conflicting destination files stop the import before settings are published;
existing XDG configurations are not supplemented with stale legacy state.
Symlinked files are copied as regular files. Broken links and nested directory
symlinks stop the import with an error. Host-ID import is recorded independently,
so clearing the imported host ID remains effective in shared mode too.
Managed torrent-source paths in the imported settings are rewritten to their new
XDG data locations. Explicit watch-folder overrides, external torrent sources,
magnet URLs, and payload download paths remain unchanged. If the old launcher
selects shared configuration, that selection and host identity are copied; the
shared catalog remains on its existing mount. An environment or working-directory
shared selection takes precedence, so unrelated standalone settings are not imported.
Missing torrent sources keep their original references; they do not block importing
other settings and remain unavailable until repaired.

Original files are retained. Existing XDG settings always take precedence, even
if empty or invalid; invalid configuration is reported rather than replaced.
A failed import stops startup and can be retried. Once imported, subsequent XDG
launches use and save the XDG configuration without re-importing the old settings.
Launching without the flag or environment setting still uses the old layout.
Stop the old client before switching layouts. Standalone import holds its runtime
lock and refuses to copy while that client is active. Destination directories are
checked after resolving symlinks to prevent recursively copying into the source.

Use the same layout for the running client and its CLI commands. Installed app
and protocol-handler launches also need the environment option in their launch
environment; a shell export does not configure a desktop launcher automatically.

## Per-torrent download diagnostics

Native downloads write bounded JSON Lines diagnostics under the host runtime log
directory in `torrents/<info-hash>.jsonl` (with two rotated segments). The default
detail is `debug` during metadata acquisition and downloading. Collection stops
on pause or when the selected download completes. Use `superseedr show-configs --all`
to find the runtime log directory for the current host.
The browser build has no persistent torrent diagnostic files. A native process
must own the runtime log directory before it starts the diagnostic writer.

The settings file accepts a global policy and optional overrides keyed by a
canonical lowercase 40-character info hash:

```toml
[download_diagnostics.global]
detail = "debug" # off, summary, debug, trace
scope = "downloads_only" # or always, to continue while seeding

[download_diagnostics.torrents."0707070707070707070707070707070707070707"]
detail = "trace"
```

Omitted override fields inherit the global value. Settings reload applies level
changes to active sessions without restarting them. `trace` is explicit and
bounded to at most 100 detailed request events per torrent per second. Each
torrent retains up to three 2 MiB segments; the host diagnostic directory is
pruned toward a 128 MiB total and seven-day retention. Ordinary application logs
keep their separate policy.

To capture five minutes of Trace for a running torrent without changing its
saved policy, run `superseedr trace-torrent <info-hash>`. Use `--seconds N` for a
duration from 1 to 3600 seconds. The override expires automatically; the same
session then resumes its saved detail level. The command requires a running
native client.
The `download_diagnostics` map in a runtime status snapshot shows each registered
torrent's effective policy, collection epoch, remaining temporary Trace time,
log path, and loss counters.
Log records also group suppressed details by session, peer, capacity, request,
discovery, storage, and other reasons.

## Standalone Mode

Standalone mode uses the normal per-user application config and data
directories.

| File or directory | Purpose |
| --- | --- |
| `<config-dir>/settings.toml` | Primary standalone settings file. |
| `<config-dir>/torrent_metadata.toml` | Runtime metadata cache for torrent names, file lists, sizes, and file priorities. |
| `<config-dir>/backups_settings_files/` | Timestamped standalone settings backups. |
| `<data-dir>/torrents/` | Persisted copies of added `.torrent` files, named by info hash. |

The exact `<config-dir>` and `<data-dir>` are platform-specific. Use
`superseedr show-configs --all` to print them.

## Launcher Sidecars

These per-user files live in the normal `<config-dir>` even when shared mode is
active. They let installed app launches and protocol-handler launches enter
shared mode without relying on shell environment variables.

| File | Purpose |
| --- | --- |
| `<config-dir>/launcher_shared_config.toml` | Persisted shared mount root from `superseedr set-shared-config`. |
| `<config-dir>/launcher_host_id.toml` | Persisted shared host id from `superseedr set-host-id`. |

## macOS Handler Diagnostics

The signed macOS package keeps protocol-handler diagnostics under the always-local
application log directory, including when Superseedr uses shared mode:

| File | Purpose |
| --- | --- |
| `<data-dir>/logs/handler/installer.log` | Soft-failure-safe default-handler registration and verification results from package installation. |
| `<data-dir>/logs/handler/handler.log` | Native magnet and `.torrent` handler launches, registration outcomes, and forwarding errors. |

These logs record handler types, bundle identifiers, process IDs, and error codes.
They do not record magnet URLs, torrent filenames, or source paths.

## Shared Mode

Shared mode stores cluster-wide configuration under the shared mount root:

```text
<mount-root>/superseedr-config/
```

| File or directory | Purpose |
| --- | --- |
| `<mount-root>/superseedr-config/settings.toml` | Cluster-wide shared settings. |
| `<mount-root>/superseedr-config/catalog.toml` | Cluster-wide torrent catalog. |
| `<mount-root>/superseedr-config/torrent_metadata.toml` | Shared runtime metadata cache for torrent names, file lists, sizes, and file priorities. |
| `<mount-root>/superseedr-config/hosts/<host-id>/config.toml` | Host-specific settings such as client port and watch folder. |
| `<mount-root>/superseedr-config/torrents/` | Canonical shared copies of added `.torrent` files, named by info hash. |
| `<mount-root>/superseedr-config/cluster.revision` | Revision marker used by running nodes to notice shared config changes. |
| `<mount-root>/superseedr-config/backups/catalog/` | Time-bucketed shared catalog safety snapshots. |

The shared mount root can come from `SUPERSEEDR_SHARED_CONFIG_DIR`, current
working directory discovery, persisted launcher config, or an explicit
conversion command. Use `superseedr show-shared-config` to see which source is
active.

## Critical Recovery Mirrors

Superseedr also writes a best-effort critical recovery mirror under the normal
user home directory:

```text
~/.superseedr/backups/
```

With `--xdg-dirs`, these mirrors instead live under
`$XDG_STATE_HOME/superseedr/backups/` (default
`$HOME/.local/state/superseedr/backups/`).

These mirrors are fully refreshed. Superseedr builds a complete temporary
`latest` tree and swaps it into place, so stale files from older mirror contents
are removed on a successful refresh.

### Standalone Critical Mirror

```text
~/.superseedr/backups/local-config/latest/
├─ settings.toml
└─ torrents/
   └─ <info-hash>.torrent
```

### Shared Critical Mirror

```text
~/.superseedr/backups/shared-config/latest/
├─ settings.toml
├─ catalog.toml
├─ hosts/
│  └─ <host-id>/
│     └─ config.toml
├─ backups/
│  └─ catalog/
│     └─ catalog_YYYYMMDD_HH.toml
└─ torrents/
   └─ <info-hash>.torrent
```

The critical mirror intentionally excludes non-critical runtime files:

- `torrent_metadata.toml`
- `cluster.revision`
- logs, status snapshots, journals, and other runtime telemetry
- downloaded payload data

The mirror is meant to help recover the configuration and the persisted
`.torrent` sources needed to reload torrents. It is not a full runtime-state or
download-data backup.

## Backup Cadence

| Backup | Cadence | Retention |
| --- | --- | --- |
| Standalone timestamped settings backups | Every standalone settings save. | Latest 64 `settings_*.toml` files. |
| Standalone critical mirror | Best-effort refresh after each successful standalone settings save. Metadata-only updates do not refresh it. | One fully refreshed `latest` tree. |
| Shared critical mirror | Every running shared-mode node schedules its first best-effort local refresh after 15 minutes and repeats it every 15 minutes. The filesystem work runs in a background worker and shared-config saves do not trigger additional refreshes. | One fully refreshed `latest` tree per node. |
| Shared catalog safety snapshots | Before overwriting a changed shared `catalog.toml`, at most once per active time bucket. | Depends on catalog size; see below. |

Shared catalog safety snapshots are stored as:

```text
<mount-root>/superseedr-config/backups/catalog/catalog_YYYYMMDD_HH.toml
```

The bucket size and retention scale with catalog size:

| Torrent count | Snapshot bucket | Retained snapshots |
| --- | --- | --- |
| 0-999 | 1 hour | 16,384 |
| 1,000-9,999 | 3 hours | 4,096 |
| 10,000-99,999 | 6 hours | 1,024 |
| 100,000-999,999 | 12 hours | 256 |
| 1,000,000+ | 24 hours | 64 |

## Recovery Notes

Start with `superseedr show-configs --all` on the target machine so you know
which local and shared paths are active.

For standalone recovery, the critical files are:

- `settings.toml`
- any referenced `.torrent` files from `torrents/`

For shared recovery, the critical files are:

- `settings.toml`
- `catalog.toml`
- `hosts/<host-id>/config.toml`
- time-bucketed catalog snapshots from `backups/catalog/`
- any referenced `.torrent` files from `torrents/`

If a shared catalog was accidentally overwritten or truncated, first inspect the
time-bucketed catalog snapshots under `superseedr-config/backups/catalog/`.
Each running shared-mode node also mirrors those snapshots to its own
`~/.superseedr/backups/shared-config/latest/backups/catalog/`, so the normal
config directory keeps a recent local copy of both the latest critical state and
the catalog snapshot history.

Configuration and `.torrent` files can include tracker URLs, folder names, and
other operational details. Treat backup copies as private operational data.

## Graph history

Graph history is saved across sessions by default. To disable loading and saving
both network and activity graph history, set this top-level option in
`settings.toml` (or the shared settings file in shared mode), then restart:

```toml
persist_graph_history = false
```

Live graphs continue collecting data for the current session. Existing history
files are retained but are neither loaded nor updated while this option is false.
Set it to `true` to restore the default behavior. Torrent state, RSS history, and
lifetime transfer totals continue to be saved.

Graph range selectors adapt to the current panel's available history. `AUTO` and
`1m` are always available; larger ranges appear when samples extend beyond the
preceding range. Idle (zero-valued) samples count as history. Keyboard navigation
skips hidden ranges, and unavailable selections display the `1m` view.

## Live dashboard metrics

In the local terminal, use `[` and `]` to lower or raise the target FPS.
Press `C` and select **Metrics Profile** under **UI**.
Use the left and right arrows or Space to cycle choices. Press `r` then `Y` to
reset the selected setting. Resetting the profile restores all metric defaults.

- **Default** refreshes speeds, peer and block activity, and short-range graphs
  at the configured FPS. It uses a one-second rolling window for speeds.
  CPU, RAM and measured FPS update once per second by default.
- **Classic** restores the manager's smoothed rates, the original one-second
  aggregates, and the committed graph and event histories.
- **Custom** appears when the individual choices differ from both presets.
  Switching profiles replaces all custom metric choices.

| Display | Default refresh | What the number represents |
|---|---|---|
| Network, torrent and peer speeds | Match FPS | Bits transferred over the last second, divided by elapsed time |
| Disk speed and IOPS | Match FPS | Bits submitted and operations finished over the last second, divided by elapsed time |
| Peer and block streams | Match FPS | Committed history plus events in the current second |
| Short-range graphs | Match FPS | A scrolling view with a live endpoint |
| CPU and RAM | 1 s | The latest process sample |
| Measured FPS | 1 s | Actual frames drawn divided by elapsed time |
| Saved history | Fixed at 1 s | One observation per second, rolled into longer periods |

One-second windows smooth short bursts while keeping the display responsive.
The CPU and RAM defaults reuse the existing system sample and avoid extra
system calls. A one-second FPS reading makes skipped frames easier to spot.
History keeps a fixed time scale when the target FPS changes.

Use **Speed windows** to choose how much activity goes into each rate. Choose
**All Speed Windows** to change the five windows together, or edit network,
torrent, peer, disk and disk IOPS independently. **Instantaneous** uses the
latest frame interval. Other windows sum the activity across whole frame
intervals and divide by the elapsed time, including idle time. Disk throughput
counts bytes submitted for reading or writing. IOPS counts finished operations.

The network and disk counters can move on different frames. For example,
a write request can reach the dashboard before the next torrent snapshot
reports the downloaded block. A transfer rate can also include duplicate
blocks, while progress counts verified data. Different windows and refresh
intervals can make the sum of the visible rows differ from the network total.

The shortest window is one frame. A 250 ms preference takes three frames at
10 FPS (300 ms), one frame at 1 FPS (1 s), and one frame at 0.25 FPS (4 s).
The details pane shows the effective duration. Changing FPS preserves the saved
preference and starts a new window. The display uses the observations available
during warm-up. A delayed frame counts as one longer measurement.

Use **Refresh intervals** to choose how often each result appears. A slower refresh
holds the last value while the window keeps moving. For example, a one-second
window refreshed every 250 ms includes the last second at each update. An
instantaneous window refreshed every second only shows the latest frame and can
miss a short burst. Select a window at least as long as the refresh interval
to see every interval represented. A Classic speed uses its original cadence
and hides its refresh control.

Peer and block streams preview the unfinished second on the selected torrent.
Graphs through the one-hour view scroll between committed points and show a
live right edge. Larger ranges retain their original rollups. CPU readings
use a minimum 250 ms interval. RAM can follow the configured FPS independently.
Subsecond readings use a separate sampler.
Measured FPS counts actual draws. Idle redraws may be skipped and Zen mode
retains its one-frame-per-second limit.

### Configuration example

In shared mode these preferences follow the shared UI settings. Omitted keys
use their defaults. With all defaults selected, the application omits the
`live_rates` section when saving. This example shows instantaneous disk and
peer speeds, a longer torrent window and a half-second graph refresh.

```toml
[live_rates]
network = "Sec1"
torrent = "Sec2"
peer = "Instantaneous"
disk = "Instantaneous"
iops = "Ms500"

[live_rates.refresh]
network = "MatchFps"
torrent = "MatchFps"
peer = "MatchFps"
disk = "MatchFps"
iops = "MatchFps"
peer_stream = "MatchFps"
block_stream = "MatchFps"
graph = "Ms500"
cpu = "Sec1"
ram = "Sec1"
fps = "Sec1"
```

Both groups accept `Ms100`, `Ms250`, `Ms500`, `Sec1`, `Sec2`, `Sec5` and
`Sec10`. Windows also accept `Instantaneous` and `Classic`. Refresh intervals
also accept `MatchFps`, with `Classic` available for streams and graphs.

The local UI measures the activity it receives. If a manager coalesces several
snapshots, their byte difference lands in one observed interval. The UI cannot
recover the original timing or missing disk and stream events. History,
session totals, tuning, manager scheduling, the browser and attached clients
keep their existing data sources.

The [metric review](tui-metrics-review.md) maps each reading to its source and
explains how to check the calculations.
