import type { MixerChannel, MixerState } from '@/lib/ipc'

/**
 * The X Air fader map (`app/src/xair/addr.rs`, `level`): position 0–1 ↔
 * −∞..+10 dB. null is −∞.
 */
export function faderToDb(f: number): number | null {
  if (f >= 0.5) return f * 40 - 30
  if (f >= 0.25) return f * 80 - 50
  if (f >= 0.0625) return f * 160 - 70
  if (f > 0) return f * 480 - 90
  return null
}

/** "−10.0 dB", "+4.5 dB", "−∞". */
export function formatFaderDb(db: number | null): string {
  if (db === null || db <= -90) return '−∞'
  const rounded = Math.round(db * 10) / 10
  if (rounded === 0) return '0.0 dB'
  return `${rounded > 0 ? '+' : '−'}${Math.abs(rounded).toFixed(1)} dB`
}

/** "Ch 05 · PC". */
export function channelLabel(channel: Pick<MixerChannel, 'number' | 'name'>): string {
  const number = `Ch ${String(channel.number).padStart(2, '0')}`
  return channel.name ? `${number} · ${channel.name}` : number
}

export const STATE_LABELS: Record<MixerState, string> = {
  disabled: 'Off',
  connecting: 'Connecting…',
  connected: 'Connected',
  unreachable: 'Unreachable',
}

export const STATE_DOTS: Record<MixerState, string> = {
  disabled: 'bg-muted-foreground',
  connecting: 'bg-amber-500 animate-pulse',
  connected: 'bg-emerald-500',
  unreachable: 'bg-red-500',
}
