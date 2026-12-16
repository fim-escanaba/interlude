import { TriangleAlert } from 'lucide-react'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import type { OutputState } from '@/lib/ipc'

/** Shown while the chosen output device isn't the one playing. */
export function DeviceWarning({ output }: { output: OutputState | undefined }) {
  if (!output?.warning) return null
  return (
    <Alert variant="destructive">
      <TriangleAlert />
      <AlertTitle>Output device unavailable</AlertTitle>
      <AlertDescription>{output.warning}</AlertDescription>
    </Alert>
  )
}
