/**
 * Typed access to the backend: Tauri commands (`invoke`) for requests and
 * Tauri events (`listen`) for live state. Every command and event the backend
 * has is listed here, matching app/src/ipc/ and the README's table.
 */
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { useEffect, useState } from 'react'

export interface AppInfo {
  name: string
  version: string
  dataDir: string
}

/** The live state the Now Playing page shows. Later phases add to it. */
export interface Status {
  /** When this run of the app started (RFC 3339). */
  startedAt: string
}

export interface Hello {
  name: string
  version: string
}

/** Commands: name → [arguments, result]. */
interface Commands {
  app_info: [Record<string, never>, AppInfo]
  get_status: [Record<string, never>, Status]
}

/** Events: name → payload. */
interface Events {
  hello: Hello
  status: Status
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
 * The current status: fetched once with `get_status`, then kept current from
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
    command('get_status')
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
