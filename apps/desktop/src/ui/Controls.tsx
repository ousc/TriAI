import { CircleAlert, CircleCheck, Info } from 'lucide-react'
import { useId, type ComponentProps, type ReactNode } from 'react'

export function Notice({ tone = 'info', children, id }: {
  tone?: 'info' | 'error' | 'success'
  children: ReactNode
  id?: string
}) {
  const Icon = { error: CircleAlert, success: CircleCheck, info: Info }[tone]
  return <p id={id} role={tone === 'error' ? 'alert' : 'status'} aria-atomic="true" data-tone={tone} className="notice">
    <Icon aria-hidden="true" />{children}
  </p>
}

export function Field({ label, error, children, ...props }: {
  label: string
  error?: string
  children: ReactNode
} & Omit<ComponentProps<'select'>, 'className' | 'id'>) {
  const id = useId()
  return <>
    <label htmlFor={id}>{label}
      <select {...props} id={id} className="field" aria-invalid={!!error} aria-describedby={error ? id + '-error' : undefined}>
        {children}
      </select>
    </label>
    {error && <Notice id={id + '-error'} tone="error">{error}</Notice>}
  </>
}
