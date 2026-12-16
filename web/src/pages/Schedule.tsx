import { useEffect, useMemo, useState } from 'react'
import { CopyCheck, Plus, Save, X } from 'lucide-react'
import { toast } from 'sonner'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { command, type ScheduleSettings, type Weekday } from '@/lib/ipc'
import { run } from '@/lib/run'
import { summary, validate, WEEKDAYS } from '@/lib/schedule'

export function Schedule() {
  const [saved, setSaved] = useState<ScheduleSettings>()
  const [draft, setDraft] = useState<ScheduleSettings>()

  useEffect(() => {
    run(command('schedule_get')).then((s) => {
      if (s) {
        setSaved(s)
        setDraft(s)
      }
    })
  }, [])

  const errors = useMemo(() => (draft ? validate(draft) : []), [draft])
  if (!draft || !saved) return null
  const dirty = JSON.stringify(draft) !== JSON.stringify(saved)

  function set(patch: Partial<ScheduleSettings>) {
    setDraft((d) => d && { ...d, ...patch })
  }

  async function save() {
    if (!draft) return
    const result = await run(command('schedule_set', { settings: draft }))
    if (result) {
      setSaved(result)
      setDraft(result)
      toast.success('Schedule saved.')
    }
  }

  return (
    <div className="flex max-w-3xl flex-col gap-4">
      <Card>
        <CardHeader>
          <CardTitle>Breaks</CardTitle>
          <CardDescription>{summary(draft)}</CardDescription>
        </CardHeader>
        <CardContent className="flex flex-col gap-5">
          <div className="flex items-center gap-3">
            <Switch id="enabled" checked={draft.enabled} onCheckedChange={(enabled) => set({ enabled })} />
            <Label htmlFor="enabled">Play breaks on a timer</Label>
          </div>
          <div className="grid gap-4 sm:grid-cols-3">
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="interval">Every (minutes)</Label>
              <Input
                id="interval"
                type="number"
                min={1}
                max={240}
                value={Number.isNaN(draft.intervalMinutes) ? '' : draft.intervalMinutes}
                onChange={(e) => set({ intervalMinutes: e.target.valueAsNumber })}
              />
              <span className="text-xs text-muted-foreground">From the end of the last break.</span>
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="per-break">Ads per break</Label>
              <Select value={String(draft.adsPerBreak)} onValueChange={(v) => set({ adsPerBreak: Number(v) })}>
                <SelectTrigger id="per-break" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {[1, 2, 3, 4, 5].map((n) => (
                    <SelectItem key={n} value={String(n)}>
                      {n}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="gap">Gap between ads (seconds)</Label>
              <Input
                id="gap"
                type="number"
                min={0}
                max={30}
                step={0.5}
                value={Number.isNaN(draft.gapMs) ? '' : draft.gapMs / 1000}
                onChange={(e) => set({ gapMs: Math.round(e.target.valueAsNumber * 1000) })}
              />
            </div>
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>Active hours</CardTitle>
          <CardDescription>
            When the timer may play breaks, in this computer&apos;s time. A day with no hours is active all day. A
            range that ends before it starts runs past midnight.
          </CardDescription>
        </CardHeader>
        <CardContent className="flex flex-col divide-y">
          {WEEKDAYS.map((day) => (
            <DayRow key={day.key} day={day.key} label={day.long} draft={draft} onChange={set} />
          ))}
        </CardContent>
      </Card>

      <div className="flex items-center gap-3">
        <Button onClick={save} disabled={!dirty || errors.length > 0}>
          <Save /> Save
        </Button>
        {dirty && (
          <Button variant="ghost" onClick={() => setDraft(saved)}>
            Discard changes
          </Button>
        )}
        {errors.length > 0 && <span className="text-sm text-destructive">{errors[0]}</span>}
      </div>
    </div>
  )
}

function DayRow({
  day,
  label,
  draft,
  onChange,
}: {
  day: Weekday
  label: string
  draft: ScheduleSettings
  onChange: (patch: Partial<ScheduleSettings>) => void
}) {
  const list = draft.activeHours[day]

  function setDay(next: typeof list) {
    onChange({ activeHours: { ...draft.activeHours, [day]: next } })
  }

  function copyToAll() {
    const all = Object.fromEntries(WEEKDAYS.map((d) => [d.key, list.map((r) => ({ ...r }))]))
    onChange({ activeHours: all as ScheduleSettings['activeHours'] })
  }

  return (
    <div className="flex flex-wrap items-start gap-3 py-3 first:pt-0 last:pb-0">
      <div className="w-28 pt-1.5 font-medium">{label}</div>
      <div className="flex flex-1 flex-col gap-2">
        {list.length === 0 && <span className="pt-1.5 text-sm text-muted-foreground">All day</span>}
        {list.map((range, i) => (
          <div key={i} className="flex items-center gap-2">
            <Input
              type="time"
              aria-label={`${label} start`}
              className="w-32"
              value={range.start}
              onChange={(e) => setDay(list.map((r, j) => (j === i ? { ...r, start: e.target.value } : r)))}
            />
            <span className="text-muted-foreground">to</span>
            <Input
              type="time"
              aria-label={`${label} end`}
              className="w-32"
              value={range.end}
              onChange={(e) => setDay(list.map((r, j) => (j === i ? { ...r, end: e.target.value } : r)))}
            />
            {range.end && range.start && range.end < range.start && (
              <span className="text-xs text-muted-foreground">next day</span>
            )}
            <Button
              size="icon-sm"
              variant="ghost"
              aria-label="Remove range"
              onClick={() => setDay(list.filter((_, j) => j !== i))}
            >
              <X />
            </Button>
          </div>
        ))}
      </div>
      <div className="flex gap-1">
        <Button size="sm" variant="ghost" onClick={() => setDay([...list, { start: '08:00', end: '18:00' }])}>
          <Plus /> Hours
        </Button>
        <Button size="sm" variant="ghost" onClick={copyToAll}>
          <CopyCheck /> Copy to all days
        </Button>
      </div>
    </div>
  )
}
