import { Placeholder } from '@/components/Placeholder'
import { useStatus } from '@/lib/ipc'

export function NowPlaying() {
  const status = useStatus()
  return (
    <Placeholder title="Now Playing">
      <p>
        The current ad and its progress, the countdown to the next break, which apps are ducked,
        and the mixer.
      </p>
      {status && (
        <p className="mt-3">Running since {new Date(status.startedAt).toLocaleString()}.</p>
      )}
    </Placeholder>
  )
}
