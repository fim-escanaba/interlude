import type { ScheduleSettings, TimeRange, Weekday } from '@/lib/ipc'

export const WEEKDAYS: { key: Weekday; short: string; long: string }[] = [
  { key: 'mon', short: 'Mon', long: 'Monday' },
  { key: 'tue', short: 'Tue', long: 'Tuesday' },
  { key: 'wed', short: 'Wed', long: 'Wednesday' },
  { key: 'thu', short: 'Thu', long: 'Thursday' },
  { key: 'fri', short: 'Fri', long: 'Friday' },
  { key: 'sat', short: 'Sat', long: 'Saturday' },
  { key: 'sun', short: 'Sun', long: 'Sunday' },
]

/** "08:00" → "8:00". */
function time(text: string): string {
  return text.replace(/^0(\d)/, '$1')
}

function ranges(list: TimeRange[]): string {
  if (list.length === 0) return 'all day'
  return list.map((r) => `${time(r.start)}–${time(r.end)}`).join(', ')
}

/** Days as "Mon–Fri", "Mon, Wed, Fri", "Sat–Sun" (runs of 3+ use a dash). */
function days(indexes: number[]): string {
  if (indexes.length === 7) return 'every day'
  const parts: string[] = []
  let i = 0
  while (i < indexes.length) {
    let j = i
    while (j + 1 < indexes.length && indexes[j + 1] === indexes[j] + 1) j++
    const run = indexes.slice(i, j + 1).map((d) => WEEKDAYS[d].short)
    parts.push(run.length >= 3 ? `${run[0]}–${run[run.length - 1]}` : run.join(', '))
    i = j + 1
  }
  return parts.join(', ')
}

/** "A break with 2 ads every 15 minutes, 8:00–18:00 Mon–Fri, all day Sat–Sun." */
export function summary(s: ScheduleSettings): string {
  const ads = s.adsPerBreak === 1 ? '1 ad' : `${s.adsPerBreak} ads`
  const every = s.intervalMinutes === 1 ? 'every minute' : `every ${s.intervalMinutes} minutes`
  // Group days with the same hours, in the order they first appear.
  const groups = new Map<string, number[]>()
  WEEKDAYS.forEach((d, i) => {
    const key = ranges(s.activeHours[d.key])
    groups.set(key, [...(groups.get(key) ?? []), i])
  })
  const when = [...groups].map(([hours, idx]) => `${hours} ${days(idx)}`).join('; ')
  return `A break with ${ads} ${every}, ${when}.`
}

/** Problems a schedule has, keyed by field, as the backend would report them. */
export function validate(s: ScheduleSettings): string[] {
  const errors: string[] = []
  if (!Number.isInteger(s.intervalMinutes) || s.intervalMinutes < 1 || s.intervalMinutes > 240)
    errors.push('The interval must be between 1 and 240 minutes.')
  if (!Number.isInteger(s.adsPerBreak) || s.adsPerBreak < 1 || s.adsPerBreak > 5)
    errors.push('A break can have 1 to 5 ads.')
  if (!Number.isFinite(s.gapMs) || s.gapMs < 0 || s.gapMs > 30_000) errors.push('The gap can be 0 to 30 seconds.')
  for (const d of WEEKDAYS) {
    for (const r of s.activeHours[d.key]) {
      if (!/^\d\d:\d\d$/.test(r.start) || !/^\d\d:\d\d$/.test(r.end)) errors.push(`${d.long}: enter both times.`)
      else if (r.start === r.end) errors.push(`${d.long}: a range can't start and end at the same time.`)
    }
  }
  return errors
}
