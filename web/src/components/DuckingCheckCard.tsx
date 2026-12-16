import { useCallback, useEffect, useState } from 'react'
import { AlertTriangle, CheckCircle2, Info, RefreshCw, XCircle } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { command, type CheckLevel, type DuckingCheck } from '@/lib/ipc'
import { run } from '@/lib/run'

const ICONS: Record<CheckLevel, React.ReactNode> = {
  ok: <CheckCircle2 className="size-4 text-emerald-500" />,
  warn: <AlertTriangle className="size-4 text-amber-500" />,
  fail: <XCircle className="size-4 text-red-500" />,
  info: <Info className="size-4 text-muted-foreground" />,
}

/** The mixer-side ducking checklist, run on open and on Re-run. */
export function DuckingCheckCard({
  connected,
  settingsKey,
  children,
}: {
  connected: boolean
  /** Changes when the saved settings do, to run the check again. */
  settingsKey: string
  /** Shown under the checklist (the Apply section). */
  children?: (check: DuckingCheck, update: (check: DuckingCheck) => void) => React.ReactNode
}) {
  const [check, setCheck] = useState<DuckingCheck>()
  const [running, setRunning] = useState(false)

  const rerun = useCallback(async () => {
    setRunning(true)
    const result = await run(command('mixer_ducking_check'))
    setRunning(false)
    if (result) setCheck(result)
  }, [])

  // On connect and when the settings change; errors here stay quiet (the
  // card says what's wrong), unlike a Re-run click.
  useEffect(() => {
    if (!connected) return
    let current = true
    command('mixer_ducking_check')
      .then((result) => current && setCheck(result))
      .catch(() => {})
    return () => {
      current = false
    }
  }, [connected, settingsKey])

  const counts = (check?.items ?? []).reduce(
    (acc, i) => ({ ...acc, [i.level]: acc[i.level] + 1 }),
    { ok: 0, warn: 0, fail: 0, info: 0 } as Record<CheckLevel, number>,
  )

  return (
    <Card>
      <CardHeader className="flex flex-row items-start justify-between gap-4">
        <div className="flex flex-col gap-1.5">
          <CardTitle>Ducking check</CardTitle>
          <CardDescription>
            Whether the mics turn the PC feed down on the mixer: mic sends to the duck bus, and the PC channel&apos;s gate
            in DUCK mode keyed from it.
          </CardDescription>
        </div>
        <Button variant="outline" size="sm" onClick={rerun} disabled={!connected || running}>
          <RefreshCw className={running ? 'animate-spin' : undefined} /> Re-run
        </Button>
      </CardHeader>
      <CardContent className="flex flex-col gap-3">
        {!connected && <p className="text-sm text-muted-foreground">Connect to the mixer to run the check.</p>}
        {connected && check && (
          <>
            <p className="text-sm">
              {counts.fail > 0
                ? `${counts.fail} problem${counts.fail === 1 ? '' : 's'} to fix`
                : counts.warn > 0
                  ? `Set up, with ${counts.warn} thing${counts.warn === 1 ? '' : 's'} to look at`
                  : 'Set up correctly'}
            </p>
            <ul className="flex flex-col divide-y rounded-md border">
              {check.items.map((item) => (
                <li key={item.label} className="flex gap-3 px-3 py-2">
                  <span className="mt-0.5">{ICONS[item.level]}</span>
                  <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                    <div className="flex flex-wrap justify-between gap-x-4">
                      <span className="text-sm">{item.label}</span>
                      <span className="text-sm tabular-nums">{item.actual}</span>
                    </div>
                    {item.level !== 'ok' && item.expected && (
                      <span className="text-xs text-muted-foreground">Expected {item.expected}</span>
                    )}
                    {item.note && <span className="text-xs text-muted-foreground">{item.note}</span>}
                  </div>
                </li>
              ))}
            </ul>
            {!check.readsConfirmed && (
              <p className="text-xs text-muted-foreground">
                The mixer values Interlude reads haven&apos;t been confirmed on a real mixer yet. If something looks
                wrong, compare it with X Air Edit.
              </p>
            )}
            {children?.(check, setCheck)}
          </>
        )}
      </CardContent>
    </Card>
  )
}
