import { useEffect, useState } from 'react'
import { AudioLines, ChevronDown, Plus, Save, X } from 'lucide-react'
import { toast } from 'sonner'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import { Slider } from '@/components/ui/slider'
import { appName } from '@/lib/format'
import { command, type DuckMode, type DuckingSettings, type SessionView } from '@/lib/ipc'
import { run } from '@/lib/run'

const MODES: { value: DuckMode; label: string; help: string }[] = [
  {
    value: 'duck',
    label: 'Turn down',
    help: 'Lowers each app’s own volume (as in the Volume Mixer) during a break, then brings it back.',
  },
  {
    value: 'pause',
    label: 'Pause',
    help: 'Pauses apps that are playing, through Windows media controls, and resumes them after. If an app has no media controls, that break turns it down instead.',
  },
  { value: 'off', label: 'Off', help: 'Other apps keep playing during breaks.' },
]

const RAMP_MAX = 5000

function hasTarget(targets: string[], name: string) {
  return targets.some((t) => t.toLowerCase() === name.trim().toLowerCase())
}

export function DuckingSection({ breakPlaying }: { breakPlaying: boolean }) {
  const [saved, setSaved] = useState<DuckingSettings>()
  const [draft, setDraft] = useState<DuckingSettings>()
  const [typed, setTyped] = useState('')
  const [sessions, setSessions] = useState<SessionView[]>()
  const [testing, setTesting] = useState(false)

  useEffect(() => {
    run(command('ducking_get')).then((s) => {
      if (s) {
        setSaved(s)
        setDraft(s)
      }
    })
  }, [])

  if (!draft || !saved) return null
  const dirty = JSON.stringify(draft) !== JSON.stringify(saved)
  const rampsOk = [draft.rampDownMs, draft.rampUpMs].every((ms) => Number.isInteger(ms) && ms >= 0 && ms <= RAMP_MAX)
  const help = MODES.find((m) => m.value === draft.mode)?.help

  function add(name: string) {
    const clean = name.trim()
    if (!draft || !clean || hasTarget(draft.targets, clean)) return
    setDraft({ ...draft, targets: [...draft.targets, clean] })
  }

  async function save() {
    if (!draft) return
    const result = await run(command('ducking_set', { settings: draft }))
    if (result) {
      setSaved(result)
      setDraft(result)
      toast.success('Ducking settings saved.')
    }
  }

  async function test() {
    setTesting(true)
    const done = await run(command('ducking_test'))
    setTesting(false)
    if (done !== undefined) toast.success('Ducking test finished.')
  }

  // One entry per app, with the devices it plays on.
  const apps = new Map<string, { name: string; devices: string[] }>()
  for (const s of sessions ?? []) {
    const key = s.processName.toLowerCase()
    const app = apps.get(key) ?? { name: s.processName, devices: [] }
    if (!app.devices.includes(s.device)) app.devices.push(s.device)
    apps.set(key, app)
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Ducking</CardTitle>
        <CardDescription>What happens to music and other apps while ads play.</CardDescription>
      </CardHeader>
      <CardContent className="flex flex-col gap-5">
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="duck-mode">During a break</Label>
          <Select value={draft.mode} onValueChange={(v) => setDraft({ ...draft, mode: v as DuckMode })}>
            <SelectTrigger id="duck-mode" className="w-56">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {MODES.map((m) => (
                <SelectItem key={m.value} value={m.value}>
                  {m.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <span className="text-xs text-muted-foreground">{help}</span>
        </div>

        {draft.mode !== 'off' && (
          <>
            <div className="flex flex-col gap-2">
              <Label htmlFor="duck-add">Apps</Label>
              <div className="flex min-h-8 flex-wrap gap-1.5">
                {draft.targets.length === 0 && (
                  <span className="text-sm text-muted-foreground">No apps yet. Add one below.</span>
                )}
                {draft.targets.map((t) => (
                  <Badge key={t} variant="secondary" className="gap-1 pr-1">
                    {t}
                    <button
                      type="button"
                      aria-label={`Remove ${t}`}
                      className="rounded-sm p-0.5 hover:bg-foreground/10"
                      onClick={() => setDraft({ ...draft, targets: draft.targets.filter((x) => x !== t) })}
                    >
                      <X className="size-3" />
                    </button>
                  </Badge>
                ))}
              </div>
              <div className="flex flex-wrap gap-2">
                <form
                  className="flex gap-2"
                  onSubmit={(e) => {
                    e.preventDefault()
                    add(typed)
                    setTyped('')
                  }}
                >
                  <Input
                    id="duck-add"
                    className="w-48"
                    placeholder="App.exe"
                    value={typed}
                    onChange={(e) => setTyped(e.target.value)}
                  />
                  <Button type="submit" variant="outline" disabled={!typed.trim() || hasTarget(draft.targets, typed)}>
                    <Plus /> Add
                  </Button>
                </form>
                <DropdownMenu onOpenChange={(open) => open && run(command('ducking_sessions')).then((s) => setSessions(s ?? []))}>
                  <DropdownMenuTrigger asChild>
                    <Button variant="outline">
                      Add a running app <ChevronDown />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="start" className="max-h-80 min-w-72">
                    <DropdownMenuLabel>Apps with sound on this computer</DropdownMenuLabel>
                    {sessions === undefined && <DropdownMenuItem disabled>Looking…</DropdownMenuItem>}
                    {sessions !== undefined && apps.size === 0 && (
                      <DropdownMenuItem disabled>No apps are using sound right now.</DropdownMenuItem>
                    )}
                    {[...apps.values()].map((app) => {
                      const added = hasTarget(draft.targets, app.name)
                      return (
                        <DropdownMenuItem key={app.name} disabled={added} onSelect={() => add(app.name)}>
                          <div className="flex flex-col">
                            <span>
                              {appName(app.name)}
                              {added && ' (added)'}
                            </span>
                            <span className="text-xs text-muted-foreground">
                              {app.name} · {app.devices.join(', ')}
                            </span>
                          </div>
                        </DropdownMenuItem>
                      )
                    })}
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
              <span className="text-xs text-muted-foreground">
                Matched by program name. In pause mode Spotify’s media name is also Spotify.exe.
              </span>
            </div>

            <div className="flex max-w-md flex-col gap-2">
              <div className="flex justify-between">
                <Label htmlFor="duck-depth">Turn down by</Label>
                <span className="text-sm tabular-nums">−{Math.abs(draft.duckDb)} dB</span>
              </div>
              <Slider
                id="duck-depth"
                min={-40}
                max={-3}
                step={1}
                value={[draft.duckDb]}
                onValueChange={([v]) => setDraft({ ...draft, duckDb: v })}
              />
              <span className="text-xs text-muted-foreground">
                Relative to each app’s own volume. −15 dB keeps music faintly audible; −40 dB is nearly silent.
              </span>
            </div>

            <div className="grid max-w-md gap-4 sm:grid-cols-2">
              <RampInput
                id="ramp-down"
                label="Fade down (ms)"
                value={draft.rampDownMs}
                onChange={(v) => setDraft({ ...draft, rampDownMs: v })}
              />
              <RampInput
                id="ramp-up"
                label="Fade back up (ms)"
                value={draft.rampUpMs}
                onChange={(v) => setDraft({ ...draft, rampUpMs: v })}
              />
            </div>
          </>
        )}

        <div className="flex flex-wrap items-center gap-3">
          <Button onClick={save} disabled={!dirty || !rampsOk}>
            <Save /> Save
          </Button>
          {dirty && (
            <Button variant="ghost" onClick={() => setDraft(saved)}>
              Discard changes
            </Button>
          )}
          {saved.mode !== 'off' && (
            <Button variant="secondary" onClick={test} disabled={testing || dirty || breakPlaying}>
              <AudioLines /> {testing ? 'Testing…' : 'Test ducking'}
            </Button>
          )}
        </div>
        {saved.mode !== 'off' && (
          <p className="-mt-3 text-xs text-muted-foreground">
            The test {saved.mode === 'pause' ? 'pauses' : 'turns down'} the apps for 3 seconds without playing an ad
            {dirty ? ', once you save' : ''}.
          </p>
        )}
      </CardContent>
    </Card>
  )
}

function RampInput(props: { id: string; label: string; value: number; onChange: (v: number) => void }) {
  const ok = Number.isInteger(props.value) && props.value >= 0 && props.value <= RAMP_MAX
  return (
    <div className="flex flex-col gap-1.5">
      <Label htmlFor={props.id}>{props.label}</Label>
      <Input
        id={props.id}
        type="number"
        min={0}
        max={RAMP_MAX}
        step={100}
        value={Number.isNaN(props.value) ? '' : props.value}
        onChange={(e) => props.onChange(e.target.valueAsNumber)}
        aria-invalid={!ok}
      />
    </div>
  )
}
