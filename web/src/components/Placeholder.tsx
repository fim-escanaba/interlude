import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'

/** Stands in for a page that a later phase builds. */
export function Placeholder({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <Card className="max-w-2xl">
      <CardHeader>
        <CardTitle>{title}</CardTitle>
        <CardDescription>Coming in a later version.</CardDescription>
      </CardHeader>
      <CardContent className="text-sm text-muted-foreground">{children}</CardContent>
    </Card>
  )
}
