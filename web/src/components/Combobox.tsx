import { useEffect, useMemo, useRef, useState } from 'react'
import { Check, ChevronDown } from 'lucide-react'
import { Popover } from 'radix-ui'
import { Input } from '@/components/ui/input'
import { cn } from '@/lib/utils'

export interface ComboboxOption {
  value: string
  /** Shown faintly on the right, e.g. what a role prints as. */
  hint?: string
}

/**
 * A text input with a dropdown of suggestions that narrows as you type. Any
 * text can be entered; picking a suggestion just fills it in. Arrow keys move
 * through the list, Enter picks, Escape closes.
 */
export function Combobox({
  id,
  value,
  onChange,
  options,
  placeholder,
  emptyText = 'No matches. Press Enter to keep what you typed.',
}: {
  id: string
  value: string
  onChange: (value: string) => void
  options: ComboboxOption[]
  placeholder?: string
  emptyText?: string
}) {
  const [open, setOpen] = useState(false)
  const [active, setActive] = useState(-1)
  // While true the whole list shows, as when opened with the arrow button.
  const [showAll, setShowAll] = useState(false)
  const inputRef = useRef<HTMLInputElement>(null)
  const listRef = useRef<HTMLUListElement>(null)

  const shown = useMemo(() => {
    const q = value.trim().toLowerCase()
    if (!q || showAll) return options
    return options.filter((o) => o.value.toLowerCase().includes(q))
  }, [options, value, showAll])

  useEffect(() => {
    listRef.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: 'nearest' })
  }, [active])

  function pick(option: ComboboxOption) {
    onChange(option.value)
    setOpen(false)
    setActive(-1)
  }

  function onKeyDown(e: React.KeyboardEvent<HTMLInputElement>) {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      if (!open) {
        setOpen(true)
        setActive(0)
        return
      }
      const step = e.key === 'ArrowDown' ? 1 : -1
      setActive((i) => (shown.length ? (i + step + shown.length) % shown.length : -1))
    } else if (e.key === 'Enter' && open) {
      // Picks the highlighted suggestion instead of submitting the form.
      e.preventDefault()
      if (active >= 0 && shown[active]) pick(shown[active])
      else setOpen(false)
    } else if (e.key === 'Escape' && open) {
      e.preventDefault()
      setOpen(false)
    }
  }

  return (
    <Popover.Root open={open && (shown.length > 0 || value.trim() !== '')} onOpenChange={setOpen}>
      <Popover.Anchor asChild>
        <div className="relative">
          <Input
            ref={inputRef}
            id={id}
            role="combobox"
            aria-expanded={open}
            aria-controls={`${id}-list`}
            aria-autocomplete="list"
            autoComplete="off"
            placeholder={placeholder}
            className="pr-8"
            value={value}
            onChange={(e) => {
              onChange(e.target.value)
              setShowAll(false)
              setOpen(true)
              setActive(-1)
            }}
            onFocus={() => setOpen(true)}
            onClick={() => setOpen(true)}
            onKeyDown={onKeyDown}
          />
          <button
            type="button"
            tabIndex={-1}
            aria-label="Show all options"
            className="absolute inset-y-0 right-0 flex w-8 items-center justify-center text-muted-foreground hover:text-foreground"
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => {
              setShowAll(true)
              setOpen((o) => !o)
              inputRef.current?.focus()
            }}
          >
            <ChevronDown className={cn('size-4 transition-transform', open && 'rotate-180')} />
          </button>
        </div>
      </Popover.Anchor>
      <Popover.Portal>
        <Popover.Content
          align="start"
          sideOffset={4}
          // Typing stays in the input.
          onOpenAutoFocus={(e) => e.preventDefault()}
          onInteractOutside={(e) => {
            if (e.target instanceof Node && inputRef.current?.parentElement?.contains(e.target)) {
              e.preventDefault()
            }
          }}
          className="z-50 w-(--radix-popover-trigger-width) rounded-lg border bg-popover p-1 text-popover-foreground shadow-md data-[state=open]:animate-in data-[state=open]:fade-in-0"
        >
          {shown.length === 0 ? (
            <p className="px-2 py-1.5 text-xs text-muted-foreground">{emptyText}</p>
          ) : (
            <ul id={`${id}-list`} ref={listRef} role="listbox" className="max-h-64 overflow-auto">
              {shown.map((option, i) => {
                const chosen = option.value.toLowerCase() === value.trim().toLowerCase()
                return (
                  <li
                    key={option.value}
                    data-index={i}
                    role="option"
                    aria-selected={i === active}
                    className={cn(
                      'flex cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-sm',
                      i === active ? 'bg-accent text-accent-foreground' : 'hover:bg-muted',
                    )}
                    onMouseDown={(e) => e.preventDefault()}
                    onMouseEnter={() => setActive(i)}
                    onClick={() => pick(option)}
                  >
                    <Check className={cn('size-3.5 shrink-0', chosen ? 'opacity-100' : 'opacity-0')} />
                    <span className="min-w-0 flex-1 truncate">{option.value}</span>
                    {option.hint && (
                      <span className="shrink-0 text-xs text-muted-foreground">{option.hint}</span>
                    )}
                  </li>
                )
              })}
            </ul>
          )}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  )
}
