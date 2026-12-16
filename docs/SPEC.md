# Interlude — Product Spec

Shared spec for every handoff (01–04). Phase 01 copies it into the repo as `docs/SPEC.md`. When a handoff and this spec disagree, the handoff wins for that phase. Update the spec in the same change.

## What it is

**Interlude** is a Windows desktop app for a venue or event audio PC:

- Plays **ad spots** (sponsor reads, announcements) from a built-in audio library on a schedule, for example a break every *N* minutes with ads picked at random.
- **Ducks or pauses other apps** (Spotify by default) during a break, then brings them back.
- Optionally talks to a **Behringer/Midas X Air mixer** over OSC: it shows connection status and the configured PC channel's name, fader and mute, and checks that mixer-side ducking is set up.

It is generic. Nothing in the app is specific to one event. The first deployment is the FIM Escanaba District Event: one PC output into an XR12 on **channel 5**, with MIC1/MIC2 ducking channel 5 through a gate in DUCK mode keyed from **Bus 6**. Those are the mixer defaults.

**No accounts, no login, no web server, no network listener.** It's a single-user desktop app.

## Name and identifiers

| Thing | Value |
| --- | --- |
| Product name | `Interlude` |
| Publisher | `FIM District Escanaba Event` (same as Volunteer Check-In) |
| Install dir | `C:\Program Files\FIM District Escanaba Event\Interlude` |
| Data dir | `<install dir>\data` (`interlude.db`, `ads\`, `interlude.log`) |
| Executable | `interlude.exe` |
| Cargo package | `interlude` |
| Web package | `interlude-web` |
| Tauri identifier | `com.fimescanaba.interlude` |
| Startup entry / instance | `Interlude` (HKLM Run value), single instance through `tauri-plugin-single-instance` |
| Installer | `dist\Interlude-Setup-<version>.exe` |
| Inno AppId | **New GUID.** Never reuse Volunteer Check-In's. |

## Stack

- **Tauri v2** desktop app.
  - `app/`: the Rust crate (Tauri, `tauri.conf.json`, `build.rs`, `migrations/`).
  - `web/`: the frontend, the same stack as Volunteer Check-In: React 19 + TypeScript, Vite, Tailwind v4, shadcn/ui (`radix-nova`, lucide, Geist), react-router, oxlint.
  - `tauri.conf.json`: `frontendDist: ../web/dist`, `devUrl: http://localhost:5173`.
- Backend: Rust 2024, tokio, sqlx + SQLite (WAL, embedded migrations), tracing.
- Frontend ↔ backend: **Tauri commands** (`invoke`) for requests and **Tauri events** (`emit`) for live state. There's no HTTP and no SSE.
- Plugins: `single-instance`, `dialog` (file pickers, save dialog), `opener` if needed. Tray through Tauri's built-in `tray-icon` feature.
- Keep the logic in plain Rust modules (`core/`, `audio/`, `scheduler/`, `ducking/`, `xair/`) that know nothing about Tauri. `commands.rs` holds thin wrappers. Logic is unit-tested without Tauri.
- Packaging: **Inno Setup 6**, same pattern as Volunteer Check-In (`installer/setup.iss`, `scripts/build.ps1`, `scripts/make-icons.py`, `.github/workflows/release.yml`). Build the exe with `tauri build --no-bundle`, then let Inno package it. Don't use Tauri's own NSIS/MSI bundler.
- Windows-only at runtime. Windows APIs sit behind `#[cfg(windows)]` with stubs elsewhere, so logic tests run on any OS.

## Process model

- A normal window plus a **tray icon**. **Closing the window hides it to the tray.** The schedule keeps running. Only tray → **Quit** exits.
- Starts at logon for every user from `HKLM\...\Run` → `Interlude` = `"<install dir>\interlude.exe" --minimized` (starts in the tray, with no window).
- Single instance: a second launch focuses the existing window.
- Tray menu: Open, Play ad break now, Pause/Resume schedule, Quit. Quit restores any ducked apps before exiting.
- It runs as the logged-in user, which is required for per-app volume and media controls. The installer gives **BUILTIN\Users modify** on `data\`.
- WebView2 runtime is required. It's on current Windows 10/11 already, and the installer handles machines where it isn't.

## Explicitly out of scope

- **Virtual audio devices** (Voicemeeter-style inputs). They need a signed kernel-mode driver. Interlude plays the ads itself and controls other apps through Windows' per-app audio-session volume and media controls.
- Later and not planned: **per-process loopback capture** to mix other apps inside Interlude. Don't build it, and don't design anything that blocks it.
- Accounts, permissions, remote/LAN access.

## Pages (sidebar order)

1. **Now Playing** (home): current ad and progress, next-break countdown or the reason there isn't one, duck state for each target app, mixer card. Buttons: Play break now, Play this ad, Skip, Stop, Pause schedule (until resumed / 15, 30 or 60 minutes).
2. **Ads**: add files (picker or drag-and-drop onto the window), list, enable/disable, rename, preview, remove. Shows duration, loudness and applied gain.
3. **Schedule**: interval, ads per break, gap, active hours by weekday.
4. **Audio**: output device, ducking targets and mode, duck depth and ramps, loudness target, test buttons.
5. **Mixer**: X Air connection and channel config, discovery, live readout, ducking check.
6. **Play Log**: table plus CSV export through a save dialog.

## Handoff rules (apply to every phase)

- **Never commit**, either as Claude or as Cody. Cody commits.
- At each commit point listed in a handoff, stop and give a **one-line commit message**.
- `cargo test` and `cargo clippy` in `app/`, and `npm run build` and `npm run lint` in `web/`, must all pass at every commit point.
- Keep the README up to date in Volunteer Check-In's style: what it does, layout, dev, building, data, plus a commands/events table instead of an API table.
- Ask before adding a dependency that isn't named in a handoff, unless it's a small and obvious helper.
