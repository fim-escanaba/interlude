import { useEffect, useState } from 'react'
import { ChevronDown, Pause, Play, Square, SkipForward, Timer, Volume1 } from 'lucide-react'
import { Combobox } from '@/components/Combobox'
import { DeviceWarning } from '@/components/DeviceWarning'
import { MixerCard } from '@/components/MixerCard'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Progress } from '@/components/ui/progress'
import { useNow } from '@/hooks/use-now'
import { appName, formatDuration, formatTime } from '@/lib/format'
import { command, onEvent, useStatus, type Ad, type Status } from '@/lib/ipc'
import { run } from '@/lib/run'

export function NowPlaying() {
  const status = useStatus()
  const busy = status !== undefined && status.schedule.phase !== 'idle'

  return (
    <div className="flex max-w-3xl flex-col gap-4">
      <DeviceWarning output={status?.output} />
      <CurrentCard status={status} />
      <NextBreakCard status={status} />
      <MixerCard mixer={status?.mixer} />
      <Card>
        <CardHeader>
          <CardTitle>Controls</CardTitle>
        </CardHeader>
        <CardContent className="flex flex-col gap-4">
          <div className="flex flex-wrap gap-2">
            <Button disabled={busy} onClick={() => run(command('control_break'))}>
              <Play /> Play break now
            </Button>
            <Button variant="outline" disabled={!busy} onClick={() => run(command('control_skip'))}>
              <SkipForward /> Skip
            </Button>
            <Button variant="outline" disabled={!busy} onClick={() => run(command('control_stop'))}>
              <Square /> Stop
            </Button>
            <PauseButton paused={status?.schedule.paused ?? false} />
          </div>
          <PlayThisAd disabled={busy} />
        </CardContent>
      </Card>
    </div>
  )
}

function CurrentCard({ status }: { status: Status | undefined }) {
  const now = useNow(250)
  const schedule = status?.schedule
  const engine = status?.engine
  const brk = schedule?.currentBreak

  let title = 'Nothing playing'
  let detail: string | null = null
  if (schedule?.phase === 'preBreak') title = 'Starting a break…'
  else if (schedule?.phase === 'gap') title = 'Next ad coming up…'
  else if (schedule?.phase === 'postBreak') title = 'Ending the break…'
  else if (schedule?.phase === 'playing') title = brk?.adTitle ?? 'Playing'
  if (brk && brk.adCount > 1 && brk.adIndex > 0) detail = `Ad ${brk.adIndex} of ${brk.adCount}`

  // Progress moves smoothly between the once-a-second status updates.
  let elapsed = 0
  let duration = 0
  if (engine?.state === 'playing') {
    duration = engine.durationMs
    const sinceStart = now - new Date(engine.startedAt).getTime()
    elapsed = Math.min(duration || Infinity, Math.max(engine.positionMs, sinceStart))
  }

  return (
    <Card>
      <CardHeader>
        <CardDescription>Now playing</CardDescription>
        <CardTitle className="text-xl">{title}</CardTitle>
        {detail && <CardDescription>{detail}</CardDescription>}
        <Ducked status={status} />
      </CardHeader>
      {engine?.state === 'playing' && (
        <CardContent className="flex flex-col gap-2">
          <Progress value={duration ? (elapsed / duration) * 100 : 0} className="h-2" />
          <div className="flex justify-between text-sm tabular-nums text-muted-foreground">
            <span>{formatDuration(elapsed)}</span>
            <span>−{formatDuration(Math.max(0, duration - elapsed))}</span>
          </div>
        </CardContent>
      )}
    </Card>
  )
}

/** "Spotify ducked −15 dB" / "Spotify paused" while a break has them. */
function Ducked({ status }: { status: Status | undefined }) {
  const affected = status?.ducking.affected ?? []
  if (affected.length === 0) return null
  const text = affected
    .map((a) =>
      a.kind === 'pause'
        ? `${appName(a.name)} paused`
        : `${appName(a.name)} ducked${a.db === null ? '' : ` −${Math.abs(Math.round(a.db))} dB`}`,
    )
    .join(', ')
  return (
    <p className="flex items-center gap-1.5 text-xs text-muted-foreground">
      <Volume1 className="size-3.5" /> {text}
    </p>
  )
}

function NextBreakCard({ status }: { status: Status | undefined }) {
  const now = useNow(1000)
  const schedule = status?.schedule
  if (!schedule) return null
  const next = schedule.nextBreakAt ? new Date(schedule.nextBreakAt) : null

  return (
    <Card>
      <CardHeader>
        <CardDescription>Next break</CardDescription>
        {next && !schedule.reason ? (
          <CardTitle className="flex items-baseline gap-3 text-xl tabular-nums">
            in {formatDuration(Math.max(0, next.getTime() - now))}
            <span className="text-sm font-normal text-muted-foreground">at {formatTime(next.toISOString())}</span>
          </CardTitle>
        ) : (
          <CardTitle className="text-xl">{schedule.reason ?? 'Not scheduled'}</CardTitle>
        )}
        {next && schedule.reason && (
          <CardDescription>
            Next at {next.toLocaleString([], { weekday: 'short', hour: 'numeric', minute: '2-digit' })}
          </CardDescription>
        )}
      </CardHeader>
    </Card>
  )
}

const PAUSES: { label: string; minutes: number | null }[] = [
  { label: 'For 15 minutes', minutes: 15 },
  { label: 'For 30 minutes', minutes: 30 },
  { label: 'For 60 minutes', minutes: 60 },
]

function PauseButton({ paused }: { paused: boolean }) {
  if (paused) {
    return (
      <Button variant="outline" onClick={() => run(command('control_resume'))}>
        <Play /> Resume schedule
      </Button>
    )
  }
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="outline">
          <Pause /> Pause schedule <ChevronDown />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start">
        {PAUSES.map(({ label, minutes }) => (
          <DropdownMenuItem key={label} onSelect={() => run(command('control_pause', { minutes }))}>
            <Timer /> {label}
          </DropdownMenuItem>
        ))}
        <DropdownMenuSeparator />
        <DropdownMenuItem onSelect={() => run(command('control_pause', { minutes: null }))}>
          <Pause /> Until resumed
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** Searchable list of ads; plays the chosen one as a one-ad break. */
function PlayThisAd({ disabled }: { disabled: boolean }) {
  const [ads, setAds] = useState<Ad[]>([])
  const [text, setText] = useState('')

  useEffect(() => {
    const load = () => command('ads_list').then(setAds).catch(() => {})
    load()
    // Titles may change while this page is open; refresh after each break.
    return onEvent('status', (s) => {
      if (s.schedule.phase === 'idle') load()
    })
  }, [])

  const chosen = ads.find((ad) => ad.title === text.trim())

  return (
    <div className="flex flex-col gap-1.5">
      <label htmlFor="play-this-ad" className="text-sm font-medium">
        Play this ad
      </label>
      <div className="flex gap-2">
        <div className="flex-1">
          <Combobox
            id="play-this-ad"
            value={text}
            onChange={setText}
            options={ads.map((ad) => ({ value: ad.title, hint: formatDuration(ad.durationMs) }))}
            placeholder="Search ads…"
            emptyText="No ad has that title."
          />
        </div>
        <Button
          variant="secondary"
          disabled={disabled || !chosen}
          onClick={() => chosen && run(command('control_play_ad', { id: chosen.id }))}
        >
          <Play /> Play
        </Button>
      </div>
    </div>
  )
}
