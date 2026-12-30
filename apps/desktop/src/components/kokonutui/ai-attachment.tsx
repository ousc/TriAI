'use client'

/**
 * @author: @kokonutui
 * @description: AI Attachment
 * @version: 1.1.0
 * @date: 2026-11-05
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 */

// FileChip adapted for a verified local source range. No upload or simulated reading.
import { X } from 'lucide-react'
import { Button } from '@/components/ui/Button'
import { motion, useReducedMotion } from 'motion/react'

const sizeOf = (bytes: number) =>
  bytes < 1000
    ? `${bytes} B`
    : bytes < 999_000
      ? `${Math.ceil(bytes / 1000)} KB`
      : `${(bytes / 1_000_000).toFixed(1)} MB`

type Props = { path: string; range: string; quote: string; onRemove?: () => void }
export default function AIAttachment({ path, range, quote, onRemove }: Props) {
  const reduced = useReducedMotion()
  const file = { name: path, size: new TextEncoder().encode(quote).length }
  const extension = path.match(/\.([a-z0-9]{1,4})$/i)?.[1].toUpperCase() ?? 'TXT'
  return (
    <motion.div
      initial={reduced ? false : { opacity: 0, y: 3 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.14 }}
    >
      <div className="flex w-full min-w-0 items-center gap-2.5 rounded-2xl bg-white p-2 pr-3 ring-1 ring-black/[0.08]">
        <span className="relative flex h-10 w-8 shrink-0 items-end justify-center rounded-[6px] bg-amber-50 pb-1 ring-1 ring-amber-500/15">
          <span className="absolute top-0 right-0 size-2 rounded-bl-[3px] bg-amber-500/20" />
          <span className="font-bold text-[8px] text-amber-700 tracking-wide">{extension}</span>
        </span>
        <span className="min-w-0 flex-1">
          <span className="block truncate font-medium text-[13px] text-zinc-900 " title={file.name}>
            {file.name}
          </span>
          <span className="mt-0.5 block truncate text-[11.5px] text-zinc-500 tabular-nums ">
            {range} · {sizeOf(file.size)}
          </span>
        </span>
        {onRemove && (
          <Button type="button" aria-label="移除选段" title="移除选段" onClick={onRemove}>
            <X size={15} />
          </Button>
        )}
      </div>
      <pre className="honey-quote">{quote}</pre>
    </motion.div>
  )
}
