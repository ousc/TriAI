import * as Menu from '@radix-ui/react-select'
import { Check, ChevronDown, ChevronUp } from 'lucide-react'
import { Children, isValidElement, useRef, useState, type AriaAttributes, type ReactNode } from 'react'
import './Select.css'

type Choice = { value?: string | number; children: ReactNode; disabled?: boolean }
type Section = { label: string; children: ReactNode }

// Descriptors let the trigger keep its text when a list is replaced or filtered.
function Option(_props: Choice) { return null }
function Group(_props: Section) { return null }

export type SelectProps = AriaAttributes & {
  children: ReactNode
  id?: string
  value?: string | number
  onValueChange?: (value: string) => void
  disabled?: boolean
  required?: boolean
}

export function Select({ children, value, onValueChange, disabled, required, ...aria }: SelectProps) {
  const trigger = useRef<HTMLButtonElement>(null)
  const [open, setOpen] = useState(false)
  const labels = new Map<string, string>()
  const enabled = new Set<string>()
  // Radix reserves the empty string for a reset. Prefix every option to keep
  // the user's empty filter distinct from every possible repository identifier.
  const items = (nodes: ReactNode): ReactNode => Children.map(nodes, node => {
    if (isValidElement<Section>(node) && node.type === Group) {
      return <Menu.Group>
        <Menu.Label className="tri-select-group">{node.props.label}</Menu.Label>
        {items(node.props.children)}
      </Menu.Group>
    }
    if (!isValidElement<Choice>(node) || node.type !== Option) return null
    const text = Children.toArray(node.props.children).join('')
    const raw = String(node.props.value ?? text)
    labels.set(raw, text)
    if (!node.props.disabled) enabled.add(raw)
    return <Menu.Item className="tri-select-item" value={':' + raw} textValue={text}
      disabled={node.props.disabled} data-value={raw}>
      <Menu.ItemText>{text}</Menu.ItemText>
      <Menu.ItemIndicator><Check aria-hidden /></Menu.ItemIndicator>
    </Menu.Item>
  })
  const menu = items(children)
  const selected = String(value ?? enabled.values().next().value ?? '')
  const empty = !labels.has(selected) || (required && selected === '')
  const inactive = !!disabled || !enabled.size
  return <Menu.Root value={empty ? '' : ':' + selected} required={required} disabled={inactive}
    open={open && !inactive} onOpenChange={next => {
      if (next && trigger.current?.matches(':disabled')) return
      setOpen(next)
    }}
    onValueChange={encoded => {
      const next = encoded.slice(1)
      if (!inactive && !trigger.current?.matches(':disabled') && encoded.startsWith(':') &&
          enabled.has(next) && next !== selected) onValueChange?.(next)
    }}>
    <Menu.Trigger {...aria} ref={trigger} className="field tri-select-trigger" value={selected}>
      <Menu.Value placeholder={labels.get('') ?? '请选择'}>{labels.get(selected)}</Menu.Value>
      <Menu.Icon asChild><ChevronDown aria-hidden /></Menu.Icon>
    </Menu.Trigger>
    <Menu.Portal>
      <Menu.Content position="popper" align="start" sideOffset={5} collisionPadding={10}
        className="tri-select-content">
        <Menu.ScrollUpButton className="tri-select-scroll"><ChevronUp aria-hidden /></Menu.ScrollUpButton>
        <Menu.Viewport className="tri-select-viewport">{menu}</Menu.Viewport>
        <Menu.ScrollDownButton className="tri-select-scroll"><ChevronDown aria-hidden /></Menu.ScrollDownButton>
      </Menu.Content>
    </Menu.Portal>
  </Menu.Root>
}

Select.Option = Option
Select.Group = Group
