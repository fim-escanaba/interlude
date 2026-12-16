import { useCallback, useEffect, useState } from 'react'
import { save } from '@tauri-apps/plugin-dialog'
import { Download, ScrollText } from 'lucide-react'
import { toast } from 'sonner'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { formatDateTime, formatDuration, isoDate, parseIsoDate } from '@/lib/format'
import { command, onEvent, type Outcome, type Play, type Trigger } from '@/lib/ipc'
import { run } from '@/lib/run'

const OUTCOMES: Record<Outcome, { label: string; variant: 'secondary' | 'outline' | 'destructive' }> = {
  completed: { label: 'Completed', variant: 'secondary' },
  skipped: { label: 'Skipped', variant: 'outline' },
  stopped: { label: 'Stopped', variant: 'outline' },
  failed: { label: 'Failed', variant: 'destructive' },
}

const TRIGGERS: Record<Trigger, string> = {
  schedule: 'Schedule',
  manual_break: 'Play break now',
  manual_ad: 'Play this ad',
}

/** `[from, to)` as instants, from inclusive local dates. */
function range(from: string, to: string): { from?: string; to?: string } {
  const end = to ? parseIsoDate(to) : undefined
  end?.setDate(end.getDate() + 1)
  return {
    from: from ? parseIsoDate(from).toISOString() : undefined,
    to: end?.toISOString(),
  }
}

export function PlayLog() {
  const [today] = useState(() => isoDate(new Date()))
  const [from, setFrom] = useState(today)
  const [to, setTo] = useState(today)
  const [plays, setPlays] = useState<Play[]>()

  const load = useCallback(
    () => run(command('plays_list', { ...range(from, to), limit: 1000 })).then((p) => p && setPlays(p)),
    [from, to],
  )
  useEffect(() => {
    load()
  }, [load])
  // New plays appear as each ad ends.
  useEffect(() => {
    let phase = ''
    return onEvent('status', (s) => {
      const adIndex = s.schedule.currentBreak?.adIndex ?? 0
      const now = `${s.schedule.phase}:${adIndex}`
      if (now !== phase) {
        phase = now
        load()
      }
    })
  }, [load])

  async function exportCsv() {
    const path = await save({
      defaultPath: `interlude-plays-${isoDate(new Date())}.csv`,
      filters: [{ name: 'CSV', extensions: ['csv'] }],
    })
    if (!path) return
    const count = await run(command('plays_export_csv', { ...range(from, to), path }))
    if (count !== undefined) toast.success(`Exported ${count} play${count === 1 ? '' : 's'}.`)
  }

  return (
    <div className="flex max-w-5xl flex-col gap-4">
      <div className="flex flex-wrap items-end gap-3">
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="from">From</Label>
          <Input id="from" type="date" value={from} max={to || undefined} onChange={(e) => setFrom(e.target.value)} />
        </div>
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="to">To</Label>
          <Input id="to" type="date" value={to} min={from || undefined} onChange={(e) => setTo(e.target.value)} />
        </div>
        <Button
          variant="ghost"
          onClick={() => {
            setFrom('')
            setTo('')
          }}
        >
          All dates
        </Button>
        <div className="flex-1" />
        <Button variant="outline" onClick={exportCsv}>
          <Download /> Export CSV
        </Button>
      </div>

      {plays && plays.length === 0 ? (
        <Card>
          <CardContent className="flex flex-col items-center gap-2 py-10 text-muted-foreground">
            <ScrollText className="size-8" />
            No plays in this range.
          </CardContent>
        </Card>
      ) : (
        plays && (
          <Card className="py-0">
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead className="pl-4">Started</TableHead>
                  <TableHead>Ad</TableHead>
                  <TableHead className="text-right">Played</TableHead>
                  <TableHead>Outcome</TableHead>
                  <TableHead className="pr-4">Trigger</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {plays.map((p) => (
                  <TableRow key={p.id}>
                    <TableCell className="pl-4 tabular-nums">{formatDateTime(p.startedAt)}</TableCell>
                    <TableCell className="max-w-72 truncate" title={p.adTitle}>
                      {p.adTitle}
                    </TableCell>
                    <TableCell className="text-right tabular-nums">
                      {formatDuration(new Date(p.endedAt).getTime() - new Date(p.startedAt).getTime())}
                    </TableCell>
                    <TableCell>
                      <Badge variant={OUTCOMES[p.outcome].variant} title={p.error ?? undefined}>
                        {OUTCOMES[p.outcome].label}
                      </Badge>
                      {p.error && <span className="ml-2 text-xs text-muted-foreground">{p.error}</span>}
                    </TableCell>
                    <TableCell className="pr-4 text-muted-foreground">{TRIGGERS[p.trigger]}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </Card>
        )
      )}
      {plays && plays.length === 1000 && (
        <p className="text-xs text-muted-foreground">Showing the latest 1000. Export CSV has them all.</p>
      )}
    </div>
  )
}
