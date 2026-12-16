import { useEffect } from 'react'
import { Navigate, Route, Routes } from 'react-router'
import { AppShell } from '@/components/AppShell'
import { Toaster } from '@/components/ui/sonner'
import { onEvent } from '@/lib/ipc'
import { HOME_PATH, NAV_ITEMS } from '@/lib/nav'
import { Ads } from '@/pages/Ads'
import { Audio } from '@/pages/Audio'
import { Mixer } from '@/pages/Mixer'
import { NowPlaying } from '@/pages/NowPlaying'
import { PlayLog } from '@/pages/PlayLog'
import { Schedule } from '@/pages/Schedule'

/** The page for each nav path. */
const PAGES: Record<string, React.ComponentType> = {
  '/now-playing': NowPlaying,
  '/ads': Ads,
  '/schedule': Schedule,
  '/audio': Audio,
  '/mixer': Mixer,
  '/play-log': PlayLog,
}

export default function App() {
  useEffect(
    () => onEvent('hello', (hello) => console.info(`Connected to ${hello.name} ${hello.version}`)),
    [],
  )

  return (
    <>
      <Routes>
        <Route element={<AppShell />}>
          {NAV_ITEMS.map(({ path }) => {
            const Page = PAGES[path]
            return <Route key={path} path={path} element={<Page />} />
          })}
        </Route>
        <Route path="*" element={<Navigate to={HOME_PATH} replace />} />
      </Routes>
      <Toaster position="bottom-right" richColors />
    </>
  )
}
