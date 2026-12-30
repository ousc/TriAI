import GradientButton from '../kokonutui/gradient-button'
import { Primitive } from '@radix-ui/react-primitive'
import { forwardRef, type ComponentPropsWithoutRef } from 'react'

export const Button = forwardRef<HTMLButtonElement, ComponentPropsWithoutRef<'button'>>(
  function Button({...props}, ref) {
    if (props.className?.split(/\s+/).includes('primary')) {
      return <GradientButton ref={ref} {...props} />
    }
    return <Primitive.button ref={ref} {...props} />
  }
)
