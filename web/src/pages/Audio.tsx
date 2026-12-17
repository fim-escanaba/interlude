import { useCallback, useEffect, useState } from 'react'
import { AudioWaveform, RefreshCw, Save } from 'lucide-react'
import { toast } from 'sonner'
import { DeviceWarning } from '@/components/DeviceWarning'
import { DuckingSection } from '@/components/DuckingSection'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import { command, useStatus, type AudioSettings } from '@/lib/ipc'
import { run } from '@/lib/run'

/** Select can't hold null; this stands for "System default". */
const SYSTEM_DEFAULT = '\u0000default'

export function Audio() {
  const status = useStatus()
  const [saved, setSaved] = useState<AudioSettings>()
  const [draft, setDraft] = useState<AudioSettings>()
  const [devices, setDevices] = useState<string[]>([])
  const [testing, setTesting] = useState(false)

  const loadDevices = useCallback(() => run(command('audio_devices')).then((d) => d && setDevices(d)), [])
  useEffect(() => {
    loadDevices()
    run(command('audio_get')).then((s) => {
      if (s) {
        setSaved(s)
        setDraft(s)
      }
    })
  }, [loadDevices])

  if (!draft || !saved) return null
  const dirty = JSON.stringify(draft) !== JSON.stringify(saved)
  const trimOk = Number.isFinite(draft.adTrimDb) && draft.adTrimDb >= -24 && draft.adTrimDb <= 12
  const targetOk = Number.isFinite(draft.targetLufs) && draft.targetLufs >= -30 && draft.targetLufs <= -6
  // The saved device may be unplugged; still show it.
  const options = draft.device && !devices.includes(draft.device) ? [draft.device, ...devices] : devices

  async function save() {
    if (!draft) return
    const result = await run(command('audio_set', { settings: draft }))
    if (result) {
      setSaved(result)
      setDraft(result)
      toast.success('Audio settings saved.')
    }
  }

  async function testTone() {
    setTesting(true)
    await run(command('audio_test_tone'))
    setTimeout(() => setTesting(false), 1000)
  }

  return (
    <div className="flex max-w-3xl flex-col gap-4">
      <DeviceWarning output={status?.output} />
      <Card>
        <CardHeader>
          <CardTitle>Output</CardTitle>
          <CardDescription>
            Where ads play. If this device is unplugged, ads play on the system default until it&apos;s back.
          </CardDescription>
        </CardHeader>
        <CardContent className="flex flex-col gap-5">
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="device">Output device</Label>
            <div className="flex gap-2">
              <Select
                value={draft.device ?? SYSTEM_DEFAULT}
                onValueChange={(v) => setDraft({ ...draft, device: v === SYSTEM_DEFAULT ? null : v })}
              >
                <SelectTrigger id="device" className="flex-1">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value={SYSTEM_DEFAULT}>System default</SelectItem>
                  {options.map((name) => (
                    <SelectItem key={name} value={name}>
                      {name}
                      {!devices.includes(name) && ' (not connected)'}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              <Button variant="outline" size="icon" aria-label="Refresh device list" onClick={loadDevices}>
                <RefreshCw />
              </Button>
            </div>
            {status?.output.active && (
              <span className="text-xs text-muted-foreground">Playing on {status.output.active}.</span>
            )}
          </div>
          <div>
            <Button variant="secondary" onClick={testTone} disabled={testing || dirty}>
              <AudioWaveform /> Test tone
            </Button>
            <p className="mt-1.5 text-xs text-muted-foreground">
              1 second of 1 kHz at −20 dBFS on the output device{dirty ? ', once you save' : ''}.
            </p>
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>Levels</CardTitle>
          <CardDescription>
            Every ad is evened out to the loudness target (up to ±12 dB), then the ad trim moves them all together.
            A limiter holds peaks at −1 dB, so quiet ads with sharp peaks still reach the target.
          </CardDescription>
        </CardHeader>
        <CardContent className="grid gap-4 sm:grid-cols-2">
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="target">Loudness target (LUFS)</Label>
            <Input
              id="target"
              type="number"
              step={0.5}
              min={-30}
              max={-6}
              value={Number.isNaN(draft.targetLufs) ? '' : draft.targetLufs}
              onChange={(e) => setDraft({ ...draft, targetLufs: e.target.valueAsNumber })}
              aria-invalid={!targetOk}
            />
            <span className="text-xs text-muted-foreground">−30 to −6. −14 matches Spotify.</span>
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="trim">Ad trim (dB)</Label>
            <Input
              id="trim"
              type="number"
              step={0.5}
              min={-24}
              max={12}
              value={Number.isNaN(draft.adTrimDb) ? '' : draft.adTrimDb}
              onChange={(e) => setDraft({ ...draft, adTrimDb: e.target.valueAsNumber })}
              aria-invalid={!trimOk}
            />
            <span className="text-xs text-muted-foreground">−24 to +12. Turns every ad up or down.</span>
          </div>
        </CardContent>
      </Card>

      <div className="flex items-center gap-3">
        <Button onClick={save} disabled={!dirty || !trimOk || !targetOk}>
          <Save /> Save
        </Button>
        {dirty && (
          <Button variant="ghost" onClick={() => setDraft(saved)}>
            Discard changes
          </Button>
        )}
      </div>

      <DuckingSection breakPlaying={status !== undefined && status.schedule.phase !== 'idle'} />
    </div>
  )
}
