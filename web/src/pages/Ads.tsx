import { useCallback, useEffect, useRef, useState } from 'react'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { open } from '@tauri-apps/plugin-dialog'
import { CircleAlert, FileAudio, Loader2, Pause, Play, Plus, Trash2, Upload } from 'lucide-react'
import { toast } from 'sonner'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from '@/components/ui/alert-dialog'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip'
import { formatDate, formatDb, formatDuration, formatLufs } from '@/lib/format'
import { AD_EXTENSIONS, adSrc, command, onEvent, type Ad, type ImportProgress, type ImportResult } from '@/lib/ipc'
import { run } from '@/lib/run'

export function Ads() {
  const [ads, setAds] = useState<Ad[]>()
  const [progress, setProgress] = useState<ImportProgress>()
  const [importing, setImporting] = useState(false)
  const [failures, setFailures] = useState<ImportResult[]>([])
  const [dragging, setDragging] = useState(false)

  const load = useCallback(() => run(command('ads_list')).then((list) => list && setAds(list)), [])
  useEffect(() => {
    load()
  }, [load])
  useEffect(() => onEvent('ads_progress', setProgress), [])

  const add = useCallback(
    async (paths: string[]) => {
      if (paths.length === 0 || importing) return
      setImporting(true)
      setFailures([])
      try {
        const results = await run(command('ads_add', { paths }))
        if (!results) return
        const added = results.filter((r) => r.ad).length
        if (added) toast.success(`Added ${added} ad${added === 1 ? '' : 's'}.`)
        setFailures(results.filter((r) => r.error))
        await load()
      } finally {
        setImporting(false)
        setProgress(undefined)
      }
    },
    [importing, load],
  )

  // Files dropped anywhere on the window, while this page is open.
  useEffect(() => {
    let stop: (() => void) | undefined
    let cancelled = false
    getCurrentWebview()
      .onDragDropEvent(({ payload }) => {
        if (payload.type === 'enter' || payload.type === 'over') setDragging(true)
        else if (payload.type === 'leave') setDragging(false)
        else if (payload.type === 'drop') {
          setDragging(false)
          void add(payload.paths)
        }
      })
      .then((fn) => (cancelled ? fn() : (stop = fn)))
    return () => {
      cancelled = true
      stop?.()
    }
  }, [add])

  async function pick() {
    const picked = await open({ multiple: true, filters: [{ name: 'Audio', extensions: AD_EXTENSIONS }] })
    if (picked) void add(Array.isArray(picked) ? picked : [picked])
  }

  return (
    <div className="flex max-w-5xl flex-col gap-4">
      {dragging && <DropOverlay />}
      <Card>
        <CardHeader>
          <CardTitle>Ad library</CardTitle>
          <CardDescription>
            Add MP3, WAV, FLAC or OGG files with the button or by dropping them on this window. Each is
            measured and evened out to the loudness target on the Audio page.
          </CardDescription>
        </CardHeader>
        <CardContent className="flex flex-col gap-3">
          <div className="flex items-center gap-3">
            <Button onClick={pick} disabled={importing}>
              {importing ? <Loader2 className="animate-spin" /> : <Plus />} Add files
            </Button>
            {progress && (
              <span className="text-sm text-muted-foreground">
                Measuring {progress.current} of {progress.total}: {progress.fileName}
              </span>
            )}
          </div>
          {failures.length > 0 && (
            <Alert variant="destructive">
              <CircleAlert />
              <AlertTitle>
                {failures.length} file{failures.length === 1 ? " wasn't" : "s weren't"} added
              </AlertTitle>
              <AlertDescription>
                <ul className="list-disc pl-4">
                  {failures.map((f) => (
                    <li key={f.path}>
                      <span className="font-medium">{f.fileName}</span>: {f.error}
                    </li>
                  ))}
                </ul>
              </AlertDescription>
            </Alert>
          )}
          <p className="text-xs text-muted-foreground">Preview plays on this computer&apos;s default speakers.</p>
        </CardContent>
      </Card>

      {ads && <AdsTable ads={ads} onChange={load} />}
    </div>
  )
}

function DropOverlay() {
  return (
    <div className="pointer-events-none fixed inset-0 z-50 flex items-center justify-center bg-background/80 backdrop-blur-sm">
      <div className="flex flex-col items-center gap-3 rounded-xl border-2 border-dashed border-primary px-16 py-12">
        <Upload className="size-10" />
        <p className="text-lg font-medium">Drop audio files to add them</p>
        <p className="text-sm text-muted-foreground">MP3, WAV, FLAC or OGG</p>
      </div>
    </div>
  )
}

function AdsTable({ ads, onChange }: { ads: Ad[]; onChange: () => void }) {
  const audio = useRef<HTMLAudioElement>(null)
  const [previewing, setPreviewing] = useState<number>()

  function preview(ad: Ad) {
    const player = audio.current
    if (!player) return
    if (previewing === ad.id) {
      player.pause()
      setPreviewing(undefined)
      return
    }
    player.src = adSrc(ad)
    player.play().then(
      () => setPreviewing(ad.id),
      (err) => toast.error(`Couldn't preview: ${err}`),
    )
  }

  if (ads.length === 0) {
    return (
      <Card>
        <CardContent className="flex flex-col items-center gap-2 py-10 text-muted-foreground">
          <FileAudio className="size-8" />
          No ads yet.
        </CardContent>
      </Card>
    )
  }

  return (
    <Card className="py-0">
      <audio ref={audio} onEnded={() => setPreviewing(undefined)} onPause={() => setPreviewing(undefined)} />
      <Table>
        <TableHeader>
          <TableRow>
            <TableHead className="w-16 pl-4">On</TableHead>
            <TableHead>Title</TableHead>
            <TableHead className="text-right">Length</TableHead>
            <TableHead className="text-right">Loudness</TableHead>
            <TableHead className="text-right">Gain</TableHead>
            <TableHead>Added</TableHead>
            <TableHead className="w-24 pr-4" />
          </TableRow>
        </TableHeader>
        <TableBody>
          {ads.map((ad) => (
            <TableRow key={ad.id} className={ad.enabled ? undefined : 'text-muted-foreground'}>
              <TableCell className="pl-4">
                <Switch
                  checked={ad.enabled}
                  aria-label={ad.enabled ? 'Disable' : 'Enable'}
                  onCheckedChange={(enabled) => run(command('ads_update', { id: ad.id, enabled })).then(onChange)}
                />
              </TableCell>
              <TableCell className="max-w-72">
                <TitleCell ad={ad} onChange={onChange} />
              </TableCell>
              <TableCell className="text-right tabular-nums">{formatDuration(ad.durationMs)}</TableCell>
              <TableCell className="text-right tabular-nums">{formatLufs(ad.loudnessLufs)}</TableCell>
              <TableCell className="text-right tabular-nums">
                <Tooltip>
                  <TooltipTrigger className="cursor-default">{formatDb(ad.appliedGainDb)}</TooltipTrigger>
                  <TooltipContent>
                    Normalization {formatDb(ad.gainDb)}, plus the ad trim. File true peak{' '}
                    {ad.truePeakDbtp.toFixed(1)} dBTP;{' '}
                    {ad.limitingDb >= 0.05
                      ? `the limiter turns its loudest peaks down about ${ad.limitingDb.toFixed(1)} dB.`
                      : 'no limiting needed.'}
                  </TooltipContent>
                </Tooltip>
              </TableCell>
              <TableCell className="text-muted-foreground">{formatDate(ad.createdAt)}</TableCell>
              <TableCell className="pr-4">
                <div className="flex justify-end gap-1">
                  <Button
                    size="icon-sm"
                    variant="ghost"
                    aria-label={previewing === ad.id ? 'Stop preview' : 'Preview'}
                    onClick={() => preview(ad)}
                  >
                    {previewing === ad.id ? <Pause /> : <Play />}
                  </Button>
                  <RemoveButton ad={ad} onRemoved={onChange} />
                </div>
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </Card>
  )
}

/** The title; click to rename, Enter to save, Escape to cancel. */
function TitleCell({ ad, onChange }: { ad: Ad; onChange: () => void }) {
  const [editing, setEditing] = useState(false)
  const [text, setText] = useState(ad.title)

  async function save() {
    setEditing(false)
    const title = text.trim()
    if (title === ad.title) return
    const updated = await run(command('ads_update', { id: ad.id, title }))
    if (updated) onChange()
    else setText(ad.title)
  }

  if (editing) {
    return (
      <Input
        autoFocus
        value={text}
        maxLength={200}
        onChange={(e) => setText(e.target.value)}
        onBlur={save}
        onKeyDown={(e) => {
          if (e.key === 'Enter') e.currentTarget.blur()
          if (e.key === 'Escape') {
            setText(ad.title)
            setEditing(false)
          }
        }}
      />
    )
  }
  return (
    <button
      type="button"
      className="block w-full truncate rounded px-1 text-left hover:bg-muted"
      title={`${ad.title} (${ad.originalFilename}). Click to rename.`}
      onClick={() => {
        setText(ad.title)
        setEditing(true)
      }}
    >
      {ad.title}
    </button>
  )
}

function RemoveButton({ ad, onRemoved }: { ad: Ad; onRemoved: () => void }) {
  return (
    <AlertDialog>
      <AlertDialogTrigger asChild>
        <Button size="icon-sm" variant="ghost" aria-label="Remove">
          <Trash2 />
        </Button>
      </AlertDialogTrigger>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>Remove “{ad.title}”?</AlertDialogTitle>
          <AlertDialogDescription>
            Its file is deleted from the library. If it&apos;s playing, it stops. The play log keeps its past plays.
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>Cancel</AlertDialogCancel>
          <AlertDialogAction
            variant="destructive"
            onClick={() => run(command('ads_remove', { id: ad.id })).then(onRemoved)}
          >
            Remove
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}
