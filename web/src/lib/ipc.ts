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

/** The live state the Now Playing page shows. Later phases add to it. */
export interface Status {
  /** When this run of the app started (RFC 3339). */
  startedAt: string
  engine: EngineState
  output: OutputState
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
  /** What it plays at: gainDb plus the ad trim, limited by its true peak. */
  appliedGainDb: number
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
