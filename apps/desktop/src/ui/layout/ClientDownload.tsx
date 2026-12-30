import {Download} from 'lucide-react'
import {Button} from '@/preview/ui/button'

const releases='https://github.com/ousc/TriAI/releases'

export function ClientDownload(){
  return <Button asChild variant="ghost" className="download-client">
    <a href={releases} target="_blank" rel="noopener noreferrer" aria-label="下载客户端" title="下载客户端">
      <Download aria-hidden/><span>下载客户端</span>
    </a>
  </Button>
}
