import { forwardRef, type ComponentPropsWithoutRef } from 'react'
import * as RadixCheckbox from '@radix-ui/react-checkbox'
import * as RadixSwitch from '@radix-ui/react-switch'
import { Primitive } from '@radix-ui/react-primitive'
import { Check } from 'lucide-react'
import { clsx } from 'clsx'
import './fields.css'

// Keep the editable element itself as the ref and event target for selection,
// native validation, composition events and combobox focus management.
export const Input = forwardRef<HTMLInputElement, ComponentPropsWithoutRef<'input'>>(
  function Input({ className, ...props }, ref) {
    return <Primitive.input {...props} ref={ref} className={clsx('tri-input', className)} />
  }
)

export const Textarea = forwardRef<HTMLTextAreaElement, ComponentPropsWithoutRef<'textarea'>>(
  function Textarea({ className, ...props }, ref) {
    return <textarea {...props} ref={ref} className={clsx('tri-textarea', className)} />
  }
)

type ToggleProps = Omit<ComponentPropsWithoutRef<typeof RadixSwitch.Root>,
  'asChild' | 'children' | 'onChange' | 'onCheckedChange' | 'type' | 'role' | 'aria-checked'> & {
    onCheckedChange?: (checked: boolean) => void
  }

export const Checkbox = forwardRef<HTMLButtonElement, ToggleProps>(
  function Checkbox({ className, onCheckedChange, ...props }, ref) {
    return <RadixCheckbox.Root {...props} ref={ref} type="button" className={clsx('tri-checkbox', className)}
      onCheckedChange={checked => onCheckedChange?.(checked === true)}>
      <RadixCheckbox.Indicator aria-hidden="true"><Check /></RadixCheckbox.Indicator>
    </RadixCheckbox.Root>
  }
)

export const Switch = forwardRef<HTMLButtonElement, ToggleProps>(
  function Switch({ className, ...props }, ref) {
    return <RadixSwitch.Root {...props} ref={ref} type="button" className={clsx('tri-switch', className)}>
      <RadixSwitch.Thumb aria-hidden="true" />
    </RadixSwitch.Root>
  }
)
