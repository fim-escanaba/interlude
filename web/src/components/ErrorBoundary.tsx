import { Component, type ErrorInfo, type ReactNode } from 'react'
import { CircleAlert, RotateCw } from 'lucide-react'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'

/**
 * Shows what went wrong, with a reload button, when its children throw while
 * rendering, instead of React unmounting everything and leaving a blank window.
 * Breaks keep playing either way: the schedule runs in the backend.
 */
export class ErrorBoundary extends Component<{ children: ReactNode }, { error?: Error }> {
  state: { error?: Error } = {}

  static getDerivedStateFromError(error: Error) {
    return { error }
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error('Page error', error, info.componentStack)
  }

  render() {
    const { error } = this.state
    if (!error) return this.props.children
    return (
      <div className="flex max-w-2xl flex-col gap-4 p-6">
        <Alert variant="destructive">
          <CircleAlert />
          <AlertTitle>This page ran into a problem</AlertTitle>
          <AlertDescription>
            <p>The schedule keeps running. Reload the window, or pick another page.</p>
            <p className="mt-2 font-mono text-xs break-all">{error.message}</p>
          </AlertDescription>
        </Alert>
        <Button variant="outline" className="self-start" onClick={() => window.location.reload()}>
          <RotateCw /> Reload
        </Button>
      </div>
    )
  }
}
