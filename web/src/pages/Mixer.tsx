import { useEffect, useState } from 'react'
import { Radar, Save } from 'lucide-react'
import { toast } from 'sonner'
import { ApplyDucking } from '@/components/ApplyDucking'
import { DuckingCheckCard } from '@/components/DuckingCheckCard'
import { MixerDot } from '@/components/MixerCard'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { command, useStatus, type FoundMixer, type MixerName, type MixerSettings } from '@/lib/ipc'
import { run } from '@/lib/run'

function parseChannels(text: string): number[] {
  return text
    .split(/[\s,]+/)
    .filter(Boolean)
    .map(Number)
}

export function Mixer() {
  const status = useStatus()
  const mixer = status?.mixer
  const connected = mixer?.state === 'connected'
  const [saved, setSaved] = useState<MixerSettings>()
  const [draft, setDraft] = useState<MixerSettings>()
  const [micText, setMicText] = useState('')
  const [found, setFound] = useState<FoundMixer[]>()
  const [searching, setSearching] = useState(false)
  const [names, setNames] = useState<MixerName[]>([])

  useEffect(() => {
    run(command('mixer_get')).then((s) => {
      if (s) {
        setSaved(s)
        setDraft(s)
        setMicText(s.micChannels.join(', '))
      }
    })
  }, [])

  // The mixer's names for the numbers being edited.
  const wantChannels = draft ? [draft.pcChannel, ...parseChannels(micText)].filter(Number.isInteger) : []
  // Empty when there's nothing to ask; a string so the effect runs only when it changes.
  const namesQuery =
    connected && draft ? JSON.stringify({ channels: wantChannels, buses: [draft.duckBus] }) : ''
  useEffect(() => {
    if (!namesQuery) return
    const timer = window.setTimeout(() => {
      command('mixer_names', JSON.parse(namesQuery))
        .then(setNames)
        .catch(() => setNames([]))
    }, 300)
    return () => window.clearTimeout(timer)
  }, [namesQuery])

  if (!draft || !saved) return null
  const micChannels = parseChannels(micText)
  const next: MixerSettings = { ...draft, micChannels }
  const dirty = JSON.stringify(next) !== JSON.stringify(saved)
  const numbersOk =
    Number.isInteger(next.pcChannel) && Number.isInteger(next.duckBus) && micChannels.every(Number.isInteger)
  const nameOf = (kind: MixerName['kind'], n: number) =>
    connected ? names.find((x) => x.kind === kind && x.number === n)?.name : undefined

  async function save() {
    const result = await run(command('mixer_set', { settings: next }))
    if (result) {
      setSaved(result)
      setDraft(result)
      setMicText(result.micChannels.join(', '))
      toast.success('Mixer settings saved.')
    }
  }

  async function discover() {
    setSearching(true)
    const result = await run(command('mixer_discover'))
    setSearching(false)
    if (result) setFound(result)
  }

  const setExpected = (key: keyof MixerSettings['expected'], value: number) =>
    setDraft({ ...draft, expected: { ...draft.expected, [key]: value } })

  return (
    <div className="flex max-w-3xl flex-col gap-4">
      <Card>
        <CardHeader className="flex flex-row items-start justify-between gap-4">
          <div className="flex flex-col gap-1.5">
            <CardTitle>Connection</CardTitle>
            <CardDescription>
              A Behringer X Air (XR12, XR16, XR18, X18) or Midas MR mixer on this network. Optional: ads play either way.
            </CardDescription>
          </div>
          {mixer && <MixerDot mixer={mixer} />}
        </CardHeader>
        <CardContent className="flex flex-col gap-4">
          <div className="flex items-center gap-3">
            <Switch
              id="mixer-enabled"
              checked={draft.enabled}
              onCheckedChange={(enabled) => setDraft({ ...draft, enabled })}
            />
            <Label htmlFor="mixer-enabled">Connect to a mixer</Label>
          </div>
          <span className="-mt-2 text-xs text-muted-foreground">Off sends nothing on the network.</span>

          <div className="flex flex-col gap-1.5">
            <Label htmlFor="mixer-host">Mixer address</Label>
            <div className="flex gap-2">
              <Input
                id="mixer-host"
                className="max-w-64"
                placeholder="192.168.1.20"
                value={draft.host}
                onChange={(e) => setDraft({ ...draft, host: e.target.value })}
              />
              <Button variant="outline" onClick={discover} disabled={searching}>
                <Radar /> {searching ? 'Searching…' : 'Discover'}
              </Button>
            </div>
            {found && found.length === 0 && (
              <span className="text-xs text-muted-foreground">
                No mixer answered. Check this PC is on the mixer&apos;s network (Ethernet or its Wi-Fi).
              </span>
            )}
            {found && found.length > 0 && (
              <div className="flex flex-wrap gap-2">
                {found.map((f) => (
                  <Button key={f.ip} variant="secondary" size="sm" onClick={() => setDraft({ ...draft, host: f.ip })}>
                    {f.model} · {f.name} · {f.ip}
                  </Button>
                ))}
              </div>
            )}
          </div>

          {mixer && mixer.state !== 'disabled' && (
            <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1 text-sm">
              {mixer.model && (
                <>
                  <dt className="text-muted-foreground">Model</dt>
                  <dd>{mixer.model}</dd>
                  <dt className="text-muted-foreground">Name</dt>
                  <dd>{mixer.name}</dd>
                  <dt className="text-muted-foreground">Firmware</dt>
                  <dd>{mixer.firmware}</dd>
                </>
              )}
              {mixer.state === 'unreachable' && (
                <>
                  <dt className="text-muted-foreground">Unreachable since</dt>
                  <dd>{mixer.since ? new Date(mixer.since).toLocaleTimeString() : '—'}</dd>
                  <dt className="text-muted-foreground">Last error</dt>
                  <dd>{mixer.lastError}</dd>
                </>
              )}
            </dl>
          )}
          {mixer?.warning && <p className="text-sm text-amber-500">{mixer.warning}</p>}
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>Channels</CardTitle>
          <CardDescription>
            Which channel carries this PC, which ones are the mics, and the bus that keys the duck. The mixer&apos;s names
            show beside the numbers once connected.
          </CardDescription>
        </CardHeader>
        <CardContent className="grid gap-4 sm:grid-cols-3">
          <NumberField
            id="pc-channel"
            label="PC channel"
            value={draft.pcChannel}
            name={nameOf('channel', draft.pcChannel)}
            onChange={(pcChannel) => setDraft({ ...draft, pcChannel })}
          />
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="mic-channels">Mic channels</Label>
            <Input id="mic-channels" value={micText} onChange={(e) => setMicText(e.target.value)} />
            <span className="text-xs text-muted-foreground">
              {micChannels
                .map((c) => {
                  const name = nameOf('channel', c)
                  return name ? `${String(c).padStart(2, '0')} · ${name}` : null
                })
                .filter(Boolean)
                .join(', ') || 'Separated by commas'}
            </span>
          </div>
          <NumberField
            id="duck-bus"
            label="Duck bus"
            value={draft.duckBus}
            name={nameOf('bus', draft.duckBus)}
            onChange={(duckBus) => setDraft({ ...draft, duckBus })}
          />
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>Expected gate settings</CardTitle>
          <CardDescription>What the check compares the PC channel&apos;s gate against.</CardDescription>
        </CardHeader>
        <CardContent className="grid gap-4 sm:grid-cols-5">
          <ExpectField id="thr" label="Threshold (dB)" step={0.5} value={draft.expected.thresholdDb} onChange={(v) => setExpected('thresholdDb', v)} />
          <ExpectField id="range" label="Range (dB)" step={1} value={draft.expected.rangeDb} onChange={(v) => setExpected('rangeDb', v)} />
          <ExpectField id="attack" label="Attack (ms)" step={1} value={draft.expected.attackMs} onChange={(v) => setExpected('attackMs', v)} />
          <ExpectField id="hold" label="Hold (ms)" step={10} value={draft.expected.holdMs} onChange={(v) => setExpected('holdMs', v)} />
          <ExpectField id="release" label="Release (ms)" step={50} value={draft.expected.releaseMs} onChange={(v) => setExpected('releaseMs', v)} />
        </CardContent>
      </Card>

      <div className="flex items-center gap-3">
        <Button onClick={save} disabled={!dirty || !numbersOk}>
          <Save /> Save
        </Button>
        {dirty && (
          <Button
            variant="ghost"
            onClick={() => {
              setDraft(saved)
              setMicText(saved.micChannels.join(', '))
            }}
          >
            Discard changes
          </Button>
        )}
      </div>

      {saved.enabled && (
        <DuckingCheckCard connected={connected} settingsKey={JSON.stringify(saved)}>
          {(check, update) => <ApplyDucking check={check} onApplied={update} />}
        </DuckingCheckCard>
      )}
    </div>
  )
}

function NumberField(props: {
  id: string
  label: string
  value: number
  name: string | null | undefined
  onChange: (v: number) => void
}) {
  return (
    <div className="flex flex-col gap-1.5">
      <Label htmlFor={props.id}>{props.label}</Label>
      <Input
        id={props.id}
        type="number"
        min={1}
        max={16}
        value={Number.isNaN(props.value) ? '' : props.value}
        onChange={(e) => props.onChange(e.target.valueAsNumber)}
        aria-invalid={!Number.isInteger(props.value)}
      />
      <span className="text-xs text-muted-foreground">
        {props.name ? `${String(props.value).padStart(2, '0')} · ${props.name}` : ' '}
      </span>
    </div>
  )
}

function ExpectField(props: { id: string; label: string; step: number; value: number; onChange: (v: number) => void }) {
  return (
    <div className="flex flex-col gap-1.5">
      <Label htmlFor={props.id}>{props.label}</Label>
      <Input
        id={props.id}
        type="number"
        step={props.step}
        value={Number.isNaN(props.value) ? '' : props.value}
        onChange={(e) => props.onChange(e.target.valueAsNumber)}
        aria-invalid={!Number.isFinite(props.value)}
      />
    </div>
  )
}
