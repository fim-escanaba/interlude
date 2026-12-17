/**
 * Typed access to the backend: Tauri commands (`invoke`) for requests and
 * Tauri events (`listen`) for live state. Every command and event the backend
 * has is listed here, matching app/src/ipc/ and the README's table.
 */
import { convertFileSrc, invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { useEffect, useState } from 'react'

export interface AppInfo {
  name: string
  version: string
  dataDir: string
}

export type EngineState =
  | { state: 'idle' }
  | { state: 'playing'; adId: number; startedAt: string; durationMs: number; positionMs: number }

export interface OutputState {
  /** The device chosen in settings; null is the system default. */
  selected: string | null
  /** The device actually playing; null when there's none at all. */
  active: string | null
  /** Set while the chosen device isn't the one in use. */
  warning: string | null
}

export type Trigger = 'schedule' | 'manual_break' | 'manual_ad'
export type Outcome = 'completed' | 'skipped' | 'stopped' | 'failed'
export type Phase = 'idle' | 'preBreak' | 'playing' | 'gap' | 'postBreak'

export interface BreakStatus {
  trigger: Trigger
  adCount: number
  /** 1-based; 0 before the first ad. */
  adIndex: number
  adId: number | null
  adTitle: string | null
}

export interface ScheduleStatus {
  phase: Phase
  currentBreak: BreakStatus | null
  /** When the timer plays the next break (RFC 3339). */
  nextBreakAt: string | null
  /** Why there's no timer break soon: "Disabled", "No enabled ads", "Paused until 14:30"... */
  reason: string | null
  paused: boolean
  /** Null while paused means until resumed. */
  pausedUntil: string | null
  enabledAds: number
}

/** The live state the Now Playing page shows. Later phases add to it. */
export interface Status {
  /** When this run of the app started (RFC 3339). */
  startedAt: string
  engine: EngineState
  output: OutputState
  schedule: ScheduleStatus
  ducking: DuckingStatus
  mixer: MixerStatus
}

export type MixerState = 'disabled' | 'connecting' | 'connected' | 'unreachable'

export interface MixerChannel {
  number: number
  name: string | null
  /** Fader position 0–1. */
  fader: number | null
  /** null with a fader of 0 is −∞. */
  faderDb: number | null
  muted: boolean | null
}

export interface MixerStatus {
  state: MixerState
  model: string | null
  name: string | null
  firmware: string | null
  /** Unreachable since (RFC 3339). */
  since: string | null
  lastError: string | null
  /** Unknown model, or a channel the model doesn't have. */
  warning: string | null
  pcChannel: MixerChannel | null
}

export interface MixerExpected {
  thresholdDb: number
  /** Negative: how far the gate cuts. */
  rangeDb: number
  attackMs: number
  holdMs: number
  releaseMs: number
}

export interface MixerSettings {
  enabled: boolean
  host: string
  pcChannel: number
  micChannels: number[]
  duckBus: number
  expected: MixerExpected
}

export type CheckLevel = 'ok' | 'warn' | 'fail' | 'info'

export interface CheckItem {
  label: string
  level: CheckLevel
  actual: string
  expected: string | null
  /** Why it matters, when it isn't ok. */
  note: string | null
}

export interface DuckingCheck {
  items: CheckItem[]
  /** Whether the read mappings are confirmed on a real mixer. */
  readsConfirmed: boolean
  /** Whether Apply may run (write mappings confirmed). */
  applyAvailable: boolean
}

/** One write Apply would make. */
export interface MixerChange {
  label: string
  address: string
  from: string
  to: string
}

export interface MixerApplied {
  changes: MixerChange[]
  check: DuckingCheck
}

export interface MixerName {
  kind: 'channel' | 'bus'
  number: number
  name: string | null
}

/** A mixer that answered discovery. */
export interface FoundMixer {
  ip: string
  name: string
  model: string
  firmware: string
}

export type DuckMode = 'duck' | 'pause' | 'off'

export interface DuckingSettings {
  mode: DuckMode
  /** Process names (`Spotify.exe`), matched ignoring case. */
  targets: string[]
  /** −40 to −3, relative to the app's own volume. */
  duckDb: number
  rampDownMs: number
  rampUpMs: number
}

/** An app's audio session on one output device. */
export interface SessionView {
  processName: string
  pid: number
  device: string
  /** 0–1, the Volume Mixer level. */
  volume: number
  isTarget: boolean
}

export interface DuckingStatus {
  mode: DuckMode
  state: 'idle' | 'ducking' | 'ducked' | 'restoring'
  /** Apps the current break turned down or paused. */
  affected: { name: string; kind: 'duck' | 'pause'; db: number | null }[]
}

export interface TimeRange {
  /** "HH:MM", local time. An end at or before the start runs past midnight. */
  start: string
  end: string
}

export type Weekday = 'mon' | 'tue' | 'wed' | 'thu' | 'fri' | 'sat' | 'sun'

export interface ScheduleSettings {
  enabled: boolean
  /** Minutes from the end of one break to the start of the next, 1–240. */
  intervalMinutes: number
  /** 1–5. */
  adsPerBreak: number
  gapMs: number
  /** No ranges on a day: active all day. */
  activeHours: Record<Weekday, TimeRange[]>
}

export interface Play {
  id: number
  adId: number | null
  adTitle: string
  startedAt: string
  endedAt: string
  outcome: Outcome
  trigger: Trigger
  error: string | null
}

export interface AudioSettings {
  /** Friendly name; null is the system default. */
  device: string | null
  adTrimDb: number
  targetLufs: number
}

export interface Ad {
  id: number
  title: string
  originalFilename: string
  storedName: string
  durationMs: number
  loudnessLufs: number
  truePeakDbtp: number
  /** Loudness normalization to the target. */
  gainDb: number
  /** What it plays at: gainDb plus the ad trim. */
  appliedGainDb: number
  /** About how far the limiter turns its loudest peak down (0: none). */
  limitingDb: number
  enabled: boolean
  createdAt: string
  filePath: string
}

export interface ImportResult {
  path: string
  fileName: string
  ad: Ad | null
  error: string | null
}

export interface ImportProgress {
  current: number
  total: number
  fileName: string
}

/** File types the ad library takes. */
export const AD_EXTENSIONS = ['mp3', 'wav', 'flac', 'ogg']

/** A URL the webview can play an ad's file from (preview). */
export function adSrc(ad: Ad): string {
  return convertFileSrc(ad.filePath)
}

export interface Hello {
  name: string
  version: string
}

/** Commands: name → [arguments, result]. */
interface Commands {
  app_info: [Record<string, never>, AppInfo]
  status_get: [Record<string, never>, Status]
  audio_get: [Record<string, never>, AudioSettings]
  audio_set: [{ settings: AudioSettings }, AudioSettings]
  audio_devices: [Record<string, never>, string[]]
  audio_test_tone: [Record<string, never>, null]
  ads_list: [Record<string, never>, Ad[]]
  ads_add: [{ paths: string[] }, ImportResult[]]
  ads_update: [{ id: number; title?: string; enabled?: boolean }, Ad]
  ads_remove: [{ id: number }, null]
  control_break: [Record<string, never>, null]
  control_play_ad: [{ id: number }, null]
  control_skip: [Record<string, never>, null]
  control_stop: [Record<string, never>, null]
  /** minutes: null pauses until resumed. */
  control_pause: [{ minutes: number | null }, null]
  control_resume: [Record<string, never>, null]
  schedule_get: [Record<string, never>, ScheduleSettings]
  schedule_set: [{ settings: ScheduleSettings }, ScheduleSettings]
  plays_list: [{ from?: string; to?: string; limit?: number }, Play[]]
  /** Returns how many plays it wrote. */
  plays_export_csv: [{ from?: string; to?: string; path: string }, number]
  ducking_get: [Record<string, never>, DuckingSettings]
  ducking_set: [{ settings: DuckingSettings }, DuckingSettings]
  ducking_sessions: [Record<string, never>, SessionView[]]
  /** Ducks (or pauses) the targets for 3 s, then restores them. */
  ducking_test: [Record<string, never>, null]
  mixer_get: [Record<string, never>, MixerSettings]
  mixer_set: [{ settings: MixerSettings }, MixerSettings]
  /** Broadcasts for 2 s. */
  mixer_discover: [Record<string, never>, FoundMixer[]]
  /** faderDb: null (or −90 and below) is −∞; leave a field out to keep it. */
  mixer_set_pc_channel: [{ faderDb?: number | null; muted?: boolean }, null]
  mixer_ducking_check: [Record<string, never>, DuckingCheck]
  /** Names for channel and bus numbers; null where the mixer didn't answer. */
  mixer_names: [{ channels: number[]; buses: number[] }, MixerName[]]
  mixer_ducking_plan: [Record<string, never>, MixerChange[]]
  /** Refused until the write mappings are confirmed on hardware. */
  mixer_ducking_apply: [Record<string, never>, MixerApplied]
}

/** Events: name → payload. */
interface Events {
  hello: Hello
  status: Status
  ads_progress: ImportProgress
}

/** Calls a backend command. Rejects with the command's error message. */
export function command<K extends keyof Commands>(
  name: K,
  ...args: Commands[K][0] extends Record<string, never> ? [] : [Commands[K][0]]
): Promise<Commands[K][1]> {
  return invoke<Commands[K][1]>(name, args[0])
}

/**
 * Listens for a backend event until the returned function is called. Made for
 * `useEffect(() => onEvent(...), [])`: it unlistens even if cleanup runs before
 * the listener is registered.
 */
export function onEvent<K extends keyof Events>(
  name: K,
  handler: (payload: Events[K]) => void,
): () => void {
  let stopped = false
  let unlisten: (() => void) | undefined
  listen<Events[K]>(name, (event) => handler(event.payload))
    .then((fn) => {
      if (stopped) fn()
      else unlisten = fn
    })
    .catch((err) => console.error(`couldn't listen for ${name}`, err))
  return () => {
    stopped = true
    unlisten?.()
  }
}

/**
 * The current status: fetched once with `status_get`, then kept current from
 * `status` events. Undefined until the first snapshot arrives.
 */
export function useStatus(): Status | undefined {
  const [status, setStatus] = useState<Status>()
  useEffect(() => {
    let live = false
    const stop = onEvent('status', (next) => {
      live = true
      setStatus(next)
    })
    command('status_get')
      // An event that arrived first is newer than this snapshot.
      .then((snapshot) => {
        if (!live) setStatus(snapshot)
      })
      .catch((err) => console.error("couldn't get status", err))
    return stop
  }, [])
  return status
}

/** The app's name, version and data folder, from `app_info`. */
export function useAppInfo(): AppInfo | undefined {
  const [info, setInfo] = useState<AppInfo>()
  useEffect(() => {
    command('app_info')
      .then(setInfo)
      .catch((err) => console.error("couldn't get app info", err))
  }, [])
  return info
}
