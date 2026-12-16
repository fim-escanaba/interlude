import { useState } from 'react'
import { Wand2 } from 'lucide-react'
import { toast } from 'sonner'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Button } from '@/components/ui/button'
import { command, type DuckingCheck, type MixerChange } from '@/lib/ipc'
import { run } from '@/lib/run'

/**
 * "Apply recommended setup": shows exactly what it would change, and writes it
 * once confirmed. Hidden until the backend says the writes are confirmed on a
 * real mixer.
 */
export function ApplyDucking({ check, onApplied }: { check: DuckingCheck; onApplied: (check: DuckingCheck) => void }) {
  const [plan, setPlan] = useState<MixerChange[]>()
  const [applying, setApplying] = useState(false)

  if (!check.applyAvailable) {
    return (
      <p className="text-xs text-muted-foreground">
        Fix anything above in X Air Edit. Interlude can set this up for you once the mixer settings it writes have
        been confirmed on a real mixer.
      </p>
    )
  }
  if (check.items.every((i) => i.level === 'ok' || i.level === 'info')) return null

  async function review() {
    const changes = await run(command('mixer_ducking_plan'))
    if (!changes) return
    if (changes.length === 0) toast.info('Nothing to change.')
    else setPlan(changes)
  }

  async function apply() {
    setApplying(true)
    const result = await run(command('mixer_ducking_apply'))
    setApplying(false)
    setPlan(undefined)
    if (result) {
      onApplied(result.check)
      toast.success(`Changed ${result.changes.length} mixer setting${result.changes.length === 1 ? '' : 's'}.`)
    }
  }

  return (
    <>
      <div>
        <Button variant="secondary" onClick={review}>
          <Wand2 /> Apply recommended setup…
        </Button>
      </div>
      <AlertDialog open={plan !== undefined} onOpenChange={(open) => !open && setPlan(undefined)}>
        <AlertDialogContent className="sm:max-w-lg">
          <AlertDialogHeader>
            <AlertDialogTitle>Change these mixer settings?</AlertDialogTitle>
            <AlertDialogDescription>
              Interlude will write these to the mixer now. X Air Edit shows the changes too. Output routing isn&apos;t
              touched.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <ul className="flex max-h-72 flex-col divide-y overflow-y-auto rounded-md border text-sm">
            {plan?.map((c) => (
              <li key={c.address} className="flex flex-wrap justify-between gap-x-4 px-3 py-1.5">
                <span>{c.label}</span>
                <span className="tabular-nums text-muted-foreground">
                  {c.from} → <span className="text-foreground">{c.to}</span>
                </span>
              </li>
            ))}
          </ul>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={applying}>Cancel</AlertDialogCancel>
            <AlertDialogAction
              disabled={applying}
              onClick={(e) => {
                e.preventDefault()
                apply()
              }}
            >
              {applying ? 'Applying…' : `Change ${plan?.length ?? 0} setting${plan?.length === 1 ? '' : 's'}`}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  )
}
