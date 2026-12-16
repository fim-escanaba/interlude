import {
  AudioLines,
  CalendarClock,
  Megaphone,
  ScrollText,
  SlidersHorizontal,
  Volume2,
  type LucideIcon,
} from 'lucide-react'

export interface NavItem {
  path: string
  label: string
  icon: LucideIcon
}

/** Every page in the app, in sidebar order (see docs/SPEC.md). */
export const NAV_ITEMS: NavItem[] = [
  { path: '/now-playing', label: 'Now Playing', icon: AudioLines },
  { path: '/ads', label: 'Ads', icon: Megaphone },
  { path: '/schedule', label: 'Schedule', icon: CalendarClock },
  { path: '/audio', label: 'Audio', icon: Volume2 },
  { path: '/mixer', label: 'Mixer', icon: SlidersHorizontal },
  { path: '/play-log', label: 'Play Log', icon: ScrollText },
]

/** Where the app opens. */
export const HOME_PATH = '/now-playing'
