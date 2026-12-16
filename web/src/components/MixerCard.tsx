import { useEffect, useRef, useState } from 'react'
import { Volume2, VolumeX } from 'lucide-react'
import { Link } from 'react-router'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Slider } from '@/components/ui/slider'
import { command, type MixerStatus } from '@/lib/ipc'
import { STATE_DOTS, STATE_LABELS, channelLabel, faderToDb, formatFaderDb } from '@/lib/mixer'
import { run } from '@/lib/run'

/** How often a dragged fader is sent to the mixer. */
const SEND_EVERY_MS = 50

/** The connection dot and its label. */
export function MixerDot({ mixer }: { mixer: MixerStatus }) {
  return (
    <span className="flex items-center gap-1.5 text-sm text-muted-foreground">
      <span className={`size-2 rounded-full ${STATE_DOTS[mixer.state]}`} />
      {STATE_LABELS[mixer.state]}
    </span>
  )
}

/**
 * Sends the latest fader position at most every 50 ms while dragging, and
 * always the last one.
 */
function useThrottledFader() {
  const last = useRef(0)
  const timer = useRef<number | undefined>(undefined)
  const latest = useRef(0)

  useEffect(() => () => window.clearTimeout(timer.current), [])

  function send() {
    last.current = Date.now()
    timer.current = undefined
    run(command('mixer_set_pc_channel', { faderDb: faderToDb(latest.current) }))
  }

  return (position: number) => {
    latest.current = position
    if (timer.current !== undefined) return
    const wait = last.current + SEND_EVERY_MS - Date.now()
    if (wait <= 0) send()
    else timer.current = window.setTimeout(send, wait)
  }
}

/** Now Playing: the mixer's PC channel. Hidden while the mixer is off. */
export function MixerCard({ mixer }: { mixer: MixerStatus | undefined }) {
  const sendFader = useThrottledFader()
  // While dragging (and briefly after), the slider shows the local value.
  const [dragging, setDragging] = useState<number | null>(null)
  const settle = useRef<number | undefined>(undefined)
  useEffect(() => () => window.clearTimeout(settle.current), [])

  if (!mixer || mixer.state === 'disabled') return null
  const pc = mixer.pcChannel
  const connected = mixer.state === 'connected' && pc !== null
  const position = dragging ?? pc?.fader ?? 0
  const db = dragging !== null ? faderToDb(dragging) : (pc?.faderDb ?? null)

  return (
    <Card>
      <CardHeader className="flex flex-row items-center justify-between gap-4">
        <div className="flex flex-col gap-1">
          <CardDescription>Mixer{mixer.model ? ` · ${mixer.model}` : ''}</CardDescription>
          <CardTitle>{pc ? channelLabel(pc) : 'PC channel'}</CardTitle>
        </div>
        <MixerDot mixer={mixer} />
      </CardHeader>
      <CardContent className="flex flex-col gap-3">
        {connected ? (
          <div className="flex items-center gap-4">
            <Button
              variant={pc.muted ? 'destructive' : 'outline'}
              size="sm"
              className="w-24"
              onClick={() => run(command('mixer_set_pc_channel', { muted: !pc.muted }))}
            >
              {pc.muted ? <VolumeX /> : <Volume2 />} {pc.muted ? 'Muted' : 'Mute'}
            </Button>
            <Slider
              aria-label="PC channel fader"
              className="flex-1"
              min={0}
              max={1}
              step={1 / 1023}
              value={[position]}
              onValueChange={([v]) => {
                window.clearTimeout(settle.current)
                setDragging(v)
                sendFader(v)
              }}
              onValueCommit={() => {
                settle.current = window.setTimeout(() => setDragging(null), 1000)
              }}
            />
            <span className="w-20 text-right text-sm tabular-nums">{formatFaderDb(db)}</span>
          </div>
        ) : (
          <p className="text-sm text-muted-foreground">
            {mixer.state === 'unreachable'
              ? `Can't reach the mixer${mixer.lastError ? `: ${mixer.lastError}` : '.'} Ads still play.`
              : 'Connecting to the mixer…'}{' '}
            <Link to="/mixer" className="underline underline-offset-2">
              Mixer settings
            </Link>
          </p>
        )}
        {mixer.warning && <p className="text-xs text-amber-500">{mixer.warning}</p>}
      </CardContent>
    </Card>
  )
}
