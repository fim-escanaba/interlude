import { NavLink, Outlet, useLocation } from 'react-router'
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarHeader,
  SidebarInset,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarProvider,
  SidebarTrigger,
} from '@/components/ui/sidebar'
import { ErrorBoundary } from '@/components/ErrorBoundary'
import { useAppInfo } from '@/lib/ipc'
import { NAV_ITEMS } from '@/lib/nav'

/** Layout for every page: navigation on the left, the page on the right. */
export function AppShell() {
  const { pathname } = useLocation()
  const current = NAV_ITEMS.find((page) => pathname.startsWith(page.path))
  const info = useAppInfo()

  return (
    <SidebarProvider>
      <Sidebar>
        <SidebarHeader className="flex-row items-center gap-3 px-4 py-4">
          <img src="/favicon.svg" alt="" className="size-8 shrink-0" />
          <span className="font-semibold leading-tight">Interlude</span>
        </SidebarHeader>
        <SidebarContent>
          <SidebarGroup>
            <SidebarGroupContent>
              {/* A gap between items, so the current page and a hovered one don't run together. */}
              <SidebarMenu className="gap-1.5">
                {NAV_ITEMS.map((item) => (
                  <SidebarMenuItem key={item.path}>
                    <SidebarMenuButton asChild isActive={item === current}>
                      <NavLink to={item.path}>
                        <item.icon />
                        <span>{item.label}</span>
                      </NavLink>
                    </SidebarMenuButton>
                  </SidebarMenuItem>
                ))}
              </SidebarMenu>
            </SidebarGroupContent>
          </SidebarGroup>
        </SidebarContent>
        <SidebarFooter>
          <div className="px-2 py-1.5 text-xs text-muted-foreground">
            {info ? `Version ${info.version}` : ' '}
          </div>
        </SidebarFooter>
      </Sidebar>

      {/* Fixed to the window's height: the header stays put and only the page scrolls. */}
      <SidebarInset className="h-svh min-w-0 bg-muted">
        <header className="flex h-14 items-center gap-2 border-b bg-card px-4">
          <SidebarTrigger />
          <div aria-hidden className="mx-1 h-5 w-px bg-border" />
          <h1 className="text-base font-medium">{current?.label}</h1>
        </header>
        <div className="flex min-h-0 flex-1 flex-col overflow-auto p-6">
          {/* Keyed by page, so moving to another page clears an error. */}
          <ErrorBoundary key={pathname}>
            <Outlet />
          </ErrorBoundary>
        </div>
      </SidebarInset>
    </SidebarProvider>
  )
}
