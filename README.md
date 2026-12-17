# Interlude

Plays ad spots on a schedule on a venue or event audio PC. During each break it ducks or pauses other apps (Spotify by default), then brings them back, and it can show a Behringer/Midas X Air mixer's status over OSC. It's a Windows desktop app with no accounts, no server and no network listener. The full product spec is [docs/SPEC.md](docs/SPEC.md).

- **Install it:** download `Interlude-Setup-<version>.exe` from [Releases](../../releases) and run it as an administrator.
- **Work on it:** see [Development](#development).

## How it runs

- A normal window plus a **tray icon**. **Closing the window hides it to the tray**, and the schedule keeps running. Left-click the tray icon, or choose **Open**, to bring the window back. The tray menu also has **Play ad break now** and **Pause schedule** / **Resume schedule**. Only tray → **Quit** exits.
- It **starts at sign-in for every user**, in the tray with no window (`interlude.exe --minimized`, from the `Interlude` value under `HKLM\Software\Microsoft\Windows\CurrentVersion\Run`).
- **Single instance:** launching it again (Start menu, desktop shortcut) shows the running copy's window.
- It runs as the signed-in user, which per-app volume and media controls need.
- **Shutdown cleanup** (restoring ducked apps, closing the database) runs on Quit and when Windows signs out or shuts down. A forced kill skips it; the next start restores from the database instead.

## Installing

The installer needs administrator rights. It:

- installs to `C:\Program Files\FIM District Escanaba Event\Interlude`
- adds Start menu and desktop shortcuts and the startup entry above
- installs the Microsoft Edge WebView2 Runtime if it's missing (current Windows 10/11 already has it; setup downloads it from Microsoft, so that machine needs internet)
- adds a Windows Firewall rule, **Interlude (mixer discovery)**, allowing inbound UDP from port 10024 to Interlude: the mixer answers Discover's broadcast from its own address, which the firewall otherwise drops (connecting to a typed address works without it)
- offers to launch Interlude when it finishes

Installing over an earlier version closes Interlude for every user, replaces the program and keeps all data. Uninstalling removes the program, shortcuts, startup entry and firewall rule, and keeps the `data` folder.

Volunteer Check-In installs under the same publisher folder; the two don't touch each other's files.

## Data

Everything lives in `data\` inside the install folder. Setup gives every user (BUILTIN\Users) modify access to it, since Interlude runs as whoever is signed in.

| File | What |
| --- | --- |
| `interlude.db` | SQLite database (WAL mode): settings, the ad library, the play log, and `duck_state` (what a break turned down, until it's restored) |
| `ads\` | the ad library's audio files, named `<uuid>.<ext>` |
| `interlude.log` | log; at 1 MiB it moves to `interlude.log.1` and a new one starts |

Ads are measured once when added (EBU R128 integrated loudness and true peak) and normalized to the loudness target (−14 LUFS by default, Spotify's level), at most ±12 dB, plus the ad trim. A look-ahead limiter (`app/src/audio/limiter.rs`, 5 ms look-ahead, 150 ms release) then holds peaks at −1 dBFS, so a quiet ad with sharp peaks still reaches the target instead of being held back by its peaks. The Ads page's Gain tooltip shows roughly how much limiting each ad gets. Preview in the Ads page plays through the webview from the `ads` folder only (the asset protocol is scoped to it at startup), on this computer's default speakers.

`INTERLUDE_DATA_DIR` overrides the folder. Debug builds use `app\data\`. `RUST_LOG` sets the log level (default `info`).

## Scheduling

A break is a few ads in a row. The timer plays one every *interval* minutes, counted from the **end** of the previous break, and only within the active hours (local time, per weekday; a day with no ranges is active all day; a range ending at or before its start runs past midnight). When the timer would land outside them, the count starts over when they next begin. Ads are picked from a shuffle bag: each enabled ad plays once before any repeats, and never twice in a row. **Play break now** and **Play this ad** work any time no break is playing, even while the schedule is paused. Pausing and the bag are kept in memory: restarting resumes the schedule and reshuffles.

Each break: duck other apps → wait for the duck ramp + 250 ms → ads, with the gap between them → restore other apps. Stopping a break still restores them. Every ad played goes in the play log with how it ended (completed, skipped, stopped, failed) and what started it.

## Ducking

During a break Interlude turns the target apps (`Spotify.exe` by default, matched by process name) down by the duck depth (−15 dB by default), relative to their own level, then back up. It uses each app's Windows session volume, the per-app level in the Volume Mixer, on every active output device, since Spotify may play somewhere other than the ad output. There's no virtual device and no audio capture. Ramps are linear in dB, in 20 ms steps (500 ms down, 1000 ms up by default). Sessions are found again at every break, and an app that starts mid-break is left alone. If someone changes a ducked app's volume during the break, Interlude leaves it where they put it.

In pause mode it pauses them through Windows media controls instead (what the media keys use), matching each app's media id against the targets; Spotify's is `Spotify.exe`. Only apps that are playing get paused, and at the end of the break only those are resumed, and only if they're still paused on the same track: if someone pressed play or changed tracks, they're left alone. When media controls aren't available or no target app has any, that break ducks instead. Run with `RUST_LOG=interlude_lib::ducking=debug` to log every media id seen, to find other apps' ids (browsers use a code, not their exe name).

Crash safety: what a break is about to change goes in the `duck_state` table first and is removed once restored. At startup, before the scheduler runs, leftover rows are restored (same pid first, then same process name; a volume moved off the duck ramp since counts as the user's and is left alone; paused apps are resumed if they're still paused), then cleared. Quit, sign-out and shutdown restore at once without the ramp, and so does a panic (best effort).

## Mixer

Optional, off by default: Interlude can connect to a Behringer X Air (XR12, XR16, XR18, X18) or Midas MR mixer over OSC (UDP 10024) to show and set the PC feed channel and check the mixer-side duck. Turned off, it sends nothing at all. One task owns the connection: it asks `/xinfo` (three tries, 2 s each, then "unreachable", retried with backoff up to 30 s), subscribes to changes made elsewhere with `/xremote` every 8 s, and polls `/xinfo` and the PC channel's name, fader and mute every 5 s. A missing mixer only changes its status; breaks play regardless.

The ducking check reads the PC channel's gate and the sends and lists, each as ok, warn or fail with the value read: the gate is on, in DUCK mode, keyed from the duck bus; threshold and range within ±3 dB of expected (times shown for information); each mic sends at least −1 dB post-fader to the duck bus (pre-fader warns: the mic would duck even when faded down); the PC channel doesn't send to the duck bus (it would duck itself); and the duck bus isn't on a physical aux out (warn).

**Apply recommended setup** shows exactly what it would change (from → to) and writes it after you confirm: gate on, DUCK, keyed from the duck bus, the expected threshold, range and times; mic sends post-fader, raised to 0 dB if below −1 dB; the PC channel's send to the duck bus to −∞. It never changes output routing. Every write is logged. It stays hidden until `WRITES_CONFIRMED` is set in `addr.rs`; until then the page shows the check only.

Every OSC address and value map is in `app/src/xair/addr.rs`, with where each came from. Reads and writes are confirmed on an XR12 (it reports `XR12W`, firmware 1.22) against X Air Edit (`READS_CONFIRMED`, `WRITES_CONFIRMED`), so Apply is available. Tests run against a fake X Air (`app/src/xair/fake.rs`). `RUST_LOG=interlude_lib::xair=trace` logs every message in and out.

## Pages

- **Now Playing**: the ad playing and its progress, which apps the break turned down or paused, the mixer's PC channel (connection, fader, mute; a dragged fader is sent at most every 50 ms) when the mixer is on, the next break or why there isn't one, Play break now, Skip, Stop, Pause (15, 30, 60 minutes or until resumed), and Play this ad.
- **Ads**: add files with the button or by dropping them on the window, then enable, rename, preview or remove each ad.
- **Schedule**: on/off, interval, ads per break, gap and active hours per weekday, with a one-line summary.
- **Audio**: output device, test tone, loudness target and ad trim; ducking mode, apps (typed, or picked from the apps using sound now), depth, fade times and a test.
- **Mixer**: on/off, address (typed or found with Discover), model, name and firmware, the PC, mic and duck bus numbers with the mixer's names beside them, the expected gate settings, and the ducking check with Re-run.
- **Play Log**: plays by date range, Export CSV.

Errors show as toasts in the corner. A banner on Now Playing and Audio says when ads are playing on a fallback device.

## Layout

```
app/          Rust crate (Tauri v2)
  src/core/       config, logging, shutdown, shared state (no Tauri)
  src/storage/    SQLite connection and typed settings (no Tauri)
  src/ipc/        Tauri commands and events: thin wrappers
  src/shell/      window, tray, close-to-tray and exit handling
  migrations/     SQL migrations, embedded at compile time
  icons/          app icon (made by scripts/make-icons.py)
  tauri.conf.json
web/          frontend: React 19, TypeScript, Vite, Tailwind v4, shadcn/ui
  src/lib/ipc.ts  typed commands and events, useStatus()
installer/    Inno Setup script
scripts/      build.ps1, make-icons.py
docs/SPEC.md  product spec
```

## Development

Needs Rust, Node.js 22 and the WebView2 runtime. For installers, also Inno Setup 6.

```powershell
cd web
npm install
npm run tauri dev        # Vite on :5173 plus the app; reloads on changes to either
```

`npm run tauri` runs the Tauri CLI against `../app` (see `web/scripts/tauri.mjs`). If you've installed `cargo install tauri-cli`, `cargo tauri dev` in `app\` works too.

Before each commit:

```powershell
cd app; cargo test; cargo clippy --all-targets
cd web; npm run build; npm run lint
```

The icon is drawn by `scripts/make-icons.py` (`pip install pillow`). Run it after changing the design and commit what it writes.

## Commands and events

The frontend talks to the backend only through these. Commands are in `app/src/ipc/commands.rs`, events in `app/src/ipc/events.rs`, and both are typed in `web/src/lib/ipc.ts`.

| Kind | Name | Arguments → result / payload | Notes |
| --- | --- | --- | --- |
| command | `app_info` | → `{ name, version, dataDir }` | sidebar footer shows the version |
| command | `status_get` | → `Status` | the snapshot `useStatus()` starts from |
| command | `audio_get` | → `AudioSettings` | `{ device, adTrimDb, targetLufs }`; `device: null` is the system default |
| command | `audio_set` | `{ settings }` → `AudioSettings` | validates, saves, switches the output device; a new `targetLufs` recomputes every ad's gain |
| command | `audio_devices` | → `string[]` | output devices by friendly name |
| command | `audio_test_tone` | → `null` | 1 s, 1 kHz, −20 dBFS on the output device |
| command | `ads_list` | → `Ad[]` | newest first; each has `appliedGainDb` (gain plus trim), `limitingDb` (about how far the limiter turns its loudest peak down) and `filePath` |
| command | `ads_add` | `{ paths }` → `ImportResult[]` | measures, copies to `data\ads\<uuid>.<ext>`; one result per file |
| command | `ads_update` | `{ id, title?, enabled? }` → `Ad` | rename, enable/disable |
| command | `ads_remove` | `{ id }` → `null` | stops it if playing, deletes the row and file |
| command | `control_break` | → `null` | a full break from the shuffle bag now; rejected while a break plays |
| command | `control_play_ad` | `{ id }` → `null` | one ad as its own break, leaving the bag alone; rejected while a break plays |
| command | `control_skip` | → `null` | the next ad, or the end of the break |
| command | `control_stop` | → `null` | ends the break; other apps are still restored |
| command | `control_pause` | `{ minutes }` → `null` | pauses the timer for 1–1440 minutes, or until resumed (`null`); manual breaks still play |
| command | `control_resume` | → `null` | |
| command | `schedule_get` | → `ScheduleSettings` | `{ enabled, intervalMinutes, adsPerBreak, gapMs, activeHours }` |
| command | `schedule_set` | `{ settings }` → `ScheduleSettings` | validates, saves, applies |
| command | `plays_list` | `{ from?, to?, limit? }` → `Play[]` | started in `[from, to)`, newest first; default limit 1000 |
| command | `plays_export_csv` | `{ from?, to?, path }` → `number` | writes a CSV (UTF-8 with BOM, local times) to `path`; returns the row count |
| command | `ducking_get` | → `DuckingSettings` | `{ mode, targets, duckDb, rampDownMs, rampUpMs }`; `mode` is `duck`, `pause` or `off` |
| command | `ducking_set` | `{ settings }` → `DuckingSettings` | validates (depth −40 to −3 dB, ramps up to 5000 ms), trims and dedupes targets, saves; from the next break |
| command | `ducking_sessions` | → `SessionView[]` | `{ processName, pid, device, volume, isTarget }` for every app's audio session on every output device |
| command | `ducking_test` | → `null` | ducks (or pauses) the targets, holds 3 s, restores; no ad plays; rejected during a break or when no target is playing |
| command | `mixer_get` | → `MixerSettings` | `{ enabled, host, pcChannel, micChannels, duckBus, expected }`; `expected` is `{ thresholdDb, rangeDb, attackMs, holdMs, releaseMs }` |
| command | `mixer_set` | `{ settings }` → `MixerSettings` | validates channel and bus numbers against the connected model, saves, reconnects if the host changed |
| command | `mixer_discover` | → `FoundMixer[]` | broadcasts `/xinfo` for 2 s; `{ ip, name, model, firmware }` per mixer |
| command | `mixer_set_pc_channel` | `{ faderDb?, muted? }` → `null` | moves the PC channel's fader (dB; `null` or −90 and below is −∞) and/or mutes it; logged; rejected unless connected |
| command | `mixer_ducking_check` | → `DuckingCheck` | `{ items, readsConfirmed, applyAvailable }`; each item is `{ label, level, actual, expected, note }` with `level` `ok`, `warn`, `fail` or `info`; rejected unless connected |
| command | `mixer_names` | `{ channels, buses }` → `MixerName[]` | `{ kind, number, name }` as the mixer names them; `name: null` where it didn't answer |
| command | `mixer_ducking_plan` | → `MixerChange[]` | the writes Apply would make, `{ label, address, from, to }`; rejected unless connected |
| command | `mixer_ducking_apply` | → `{ changes, check }` | plans afresh, writes each change (logged), reruns the check; **refused until `WRITES_CONFIRMED`** |
| event | `ads_progress` | `{ current, total, fileName }` | before each file of an `ads_add` is measured |
| event | `status` | `Status` | sent on every change; playback progress at most once a second |
| event | `hello` | `{ name, version }` | sent when a page finishes loading |

`Status` is `{ startedAt, engine, output, schedule, ducking, mixer }`. `engine` is `{ state: "idle" }` or `{ state: "playing", adId, startedAt, durationMs, positionMs }`; `output` is `{ selected, active, warning }`, where `warning` is set while the chosen device is missing and ads play on the system default. `schedule` is `{ phase, currentBreak, nextBreakAt, reason, paused, pausedUntil, enabledAds }`: `phase` is `idle`, `preBreak`, `playing`, `gap` or `postBreak`, and `reason` says why there's no timer break soon ("Disabled", "No enabled ads", "Paused until 14:30", "Outside active hours"). `ducking` is `{ mode, state, affected }`: `mode` is `duck`, `pause` or `off`, `state` is `idle`, `ducking`, `ducked` or `restoring`, and `affected` lists `{ name, kind, db }` for each app a break turned down (`kind: "duck"`) or paused. `mixer` is `{ state, model, name, firmware, since, lastError, warning, pcChannel }`: `state` is `disabled`, `connecting`, `connected` or `unreachable`, and `pcChannel` is `{ number, name, fader, faderDb, muted }` (`faderDb: null` is −∞). Commands that fail reject with a message meant for the user.

The audio tests that need a real output device are skipped by default; run them with `cargo test -- --ignored` (they make no sound; the ducking one only turns down the test's own silent audio session).

## Testing

`cargo test` and `npm run build` / `npm run lint` cover the logic. These need a real Windows PC with Spotify:

1. Spotify playing, mode **Turn down**: a break (Play break now) ducks it smoothly and brings it back.
2. Change Spotify's volume in the Volume Mixer mid-break: it's left where you put it after the break.
3. Kill `interlude.exe` in Task Manager mid-break, then start Interlude again: Spotify comes back to its volume (the log says what was restored).
4. Mode **Pause**: Spotify pauses for the break and resumes after. Press play in Spotify yourself mid-break: it keeps playing and isn't paused or resumed again.
5. Spotify not running: the break still plays and no error toast appears.
6. Unplug the ad output device: the warning banner shows and ads play on the system default; plug it back in and it switches back.

### Mixer (needs the XR12)

Confirming the OSC map (do this first, with `RUST_LOG=interlude_lib::xair=trace` to log every message):

1. Mixer page: Discover finds the XR12; its model, name and firmware show. Connect.
2. In X Air Edit, set channel 5's gate to known values (DUCK, key Bus 6, −40 dB, range 12, attack 1 ms, hold 500 ms, release 1 s) and the sends from channels 1 and 2 to Bus 6 (0 dB, POST). Run the ducking check: every value must read back as set. Change each one in X Air Edit (another mode, key source, tap, levels) and check the check follows.
3. Move channel 5's fader to −10 dB, 0 dB and +10 dB, and mute it: Now Playing shows the same values.
4. If all of that matches, set `READS_CONFIRMED` (done). To re-read a mixer without the app: `$env:INTERLUDE_XAIR_HOST="<ip>"; cargo test real_mixer -- --ignored --nocapture` in `app`. Then test the writes (done): `cargo test real_mixer_writes_1 -- --ignored --nocapture` saves the current values and writes deliberately wrong ones (gate off, mode EXP2, key Bus 1, −30 dB, range 30, 10/100/295 ms, mic sends −10 dB pre-fader, PC send −10 dB, PC fader −20 dB muted) for you to compare in X Air Edit; `real_mixer_writes_2` then runs Apply, checks the result and restores every saved value. If all match, set `WRITES_CONFIRMED`. Correct anything in `addr.rs` that doesn't match.

Then:

1. X Air Edit open at the same time: moving channel 5's fader or mute in either one shows in the other (Interlude within a second).
2. Drag the fader in Interlude: the mixer follows smoothly, and the last position sticks.
3. Pull the network cable (or leave the mixer's Wi-Fi): within ~15 s the mixer shows as unreachable, and breaks still play. Plug it back in: it reconnects by itself within 30 s.
4. Power-cycle the mixer: same as above; after it boots, the PC channel's values show again.
5. Turn the mixer off in Interlude: it shows "Off" and sends nothing (check with Wireshark if in doubt).

## Building and releasing

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1     # -SkipInstaller for just the exe
```

This runs `npm ci`, the frontend lint and `cargo test --release`, builds the app with `tauri build --no-bundle` (which builds the frontend and embeds it), downloads the WebView2 bootstrapper into `installer\redist\` if it isn't there, and writes `dist\Interlude-Setup-<version>.exe`.

To release, bump `version` in `app/Cargo.toml`, commit, and push a tag `v<version>`. The Release workflow builds the installer and attaches it to a GitHub release. Running the workflow by hand builds the installer without releasing.

## License

Proprietary, all rights reserved. See [LICENSE](LICENSE).
