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
// Kokonut AI Attachment FileChip. Preview files locally before explicit submission.
import { useEffect, useRef, useState, type Dispatch, type SetStateAction } from 'react'
import { motion, useReducedMotion } from 'motion/react'
import { Paperclip, X, Files } from 'lucide-react'
import { Button } from '@/preview/ui/button'
import { Dialog, DialogTrigger, DialogContent, DialogTitle } from '@/preview/ui/dialog'
import './attachments.css'

const sizeOf = (bytes: number) =>
  bytes < 1000
    ? bytes + ' B'
    : bytes < 999000
      ? Math.ceil(bytes / 1000) + ' KB'
      : (bytes / 1000000).toFixed(1) + ' MB'

function FileChip({ file, remove }: { file: File; remove?: () => void }) {
  const reduced = useReducedMotion()
  const [preview, setPreview] = useState<{ file: File; url: string }>()
  const [failed, fail] = useState<File>()
  const url = preview?.file === file && failed !== file ? preview.url : undefined
  useEffect(() => {
    if (!/^image\/(png|jpe?g|gif|webp|avif|bmp|apng)$/i.test(file.type)) return
    const url = URL.createObjectURL(file)
    setPreview({ file, url })
    return () => URL.revokeObjectURL(url)
  }, [file])
  const extension = file.name.match(/\.([a-z0-9]{1,5})$/i)?.[1].toUpperCase() || 'FILE'
  const label = (
    <span className="ta-name">
      <strong title={file.name}>{file.name}</strong>
      <small>{sizeOf(file.size)}</small>
    </span>
  )
  return (
    <motion.div
      className="ta-chip"
      initial={reduced ? false : { opacity: 0, y: 4 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.16 }}
    >
      {url ? (
        <Dialog>
          <DialogTrigger asChild>
            <Button variant="ghost" type="button" aria-label={'预览 ' + file.name} className="ta-preview">
              <img src={url} alt="" onError={() => fail(file)} />
              {label}
            </Button>
          </DialogTrigger>
          <DialogContent className="ta-lightbox" aria-describedby={undefined}>
            <DialogTitle>{file.name}</DialogTitle>
            <img src={url} alt={file.name} />
          </DialogContent>
        </Dialog>
      ) : (
        <div className="ta-info">
          <span className="ta-sheet">
            <span />
            {extension}
          </span>
          {label}
        </div>
      )}
      {remove && (
        <Button
          type="button"
          size="icon-xs"
          variant="ghost"
          className="ta-remove"
          aria-label={'移除 ' + file.name}
          onClick={remove}
        >
          <X />
        </Button>
      )}
    </motion.div>
  )
}
function Chips({ files, remove }: { files: File[]; remove?: (index: number) => void }) {
  return files.length ? (
    <div className={'ta-files ' + (remove ? 'ta-draft' : 'ta-sent')} role="group" aria-label="附件">
      {files.map((file, i) => (
        <FileChip
          file={file}
          key={JSON.stringify([file.name, file.size, file.lastModified, i])}
          remove={remove ? () => remove(i) : undefined}
        />
      ))}
    </div>
  ) : null
}
export function SentFiles({ files }: { files: File[] }) {
  return <Chips files={files} />
}
export function Attachments({
  files,
  setFiles,
}: {
  files: File[]
  setFiles: Dispatch<SetStateAction<File[]>>
}) {
  const input = useRef<HTMLInputElement>(null)
  const [drag, highlight] = useState(false)
  useEffect(() => {
    const host = input.current?.closest<HTMLElement>('[data-composer],form') ?? input.current?.parentElement
    if (!host) return
    const add = (items: FileList) => {
      const list = Array.from(items)
      if (list.length) setFiles((prev) => [...prev, ...list])
    }
    const over = (e: DragEvent) => {
      if (!e.dataTransfer?.types.includes('Files')) return
      e.preventDefault()
      e.dataTransfer.dropEffect = 'copy'
      highlight(true)
    }
    const leave = (e: DragEvent) => {
      if (!(e.relatedTarget instanceof Node && host.contains(e.relatedTarget))) highlight(false)
    }
    const drop = (e: DragEvent) => {
      highlight(false)
      if (!e.dataTransfer?.types.includes('Files')) return
      e.preventDefault()
      e.stopPropagation()
      add(e.dataTransfer.files)
    }
    const paste = (e: ClipboardEvent) => {
      const data = e.clipboardData
      if (!data?.files.length) return
      if (!data.types.includes('text/plain')) e.preventDefault()
      add(data.files)
    }
    host.addEventListener('dragover', over)
    host.addEventListener('dragleave', leave)
    host.addEventListener('drop', drop)
    host.addEventListener('paste', paste)
    return () => {
      host.removeEventListener('dragover', over)
      host.removeEventListener('dragleave', leave)
      host.removeEventListener('drop', drop)
      host.removeEventListener('paste', paste)
    }
  }, [setFiles])
  return (
    <>
      <input
        ref={input}
        type="file"
        multiple
        hidden
        style={{ display: 'none' }}
        onChange={(e) => {
          const picked = Array.from(e.currentTarget.files ?? [])
          e.currentTarget.value = ''
          if (picked.length) setFiles((prev) => [...prev, ...picked])
        }}
      />
      <Button
        className="ta-add"
        type="button"
        variant="ghost"
        size="icon-sm"
        title="添加附件"
        aria-label="添加附件"
        onClick={() => input.current?.click()}
      >
        <Paperclip />
      </Button>
      <Chips files={files} remove={(i) => setFiles((prev) => prev.filter((_, j) => j !== i))} />
      {drag && (
        <span className="ta-drop">
          <Files size={16} />
          松开以添加
        </span>
      )}
    </>
  )
}
