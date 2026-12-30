import {localBridge} from "./tools/dev-bridge.mjs"
import { fileURLToPath } from 'node:url'
import tailwindcss from '@tailwindcss/vite'
import { defineConfig } from 'vite'

export default defineConfig(({ mode }) => ({
  resolve: { alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) } },
  base: './', worker: {format:'es'},
  server: { host: '127.0.0.1', strictPort: true },
  build: {
    manifest: true,
    outDir: mode === 'sample' ? 'node_modules/.cache/triai-sample' : mode === 'web' ? 'dist-web' : 'dist',
  },
  plugins: [...(mode==="browser"?[localBridge()]:[]), tailwindcss(), {
    name: 'exclude-sample-from-desktop',
    transformIndexHtml(html) {
      const digest = process.env.VITE_TRIAI_PUBLIC_ATLAS
      if (mode !== 'web' || !digest) return
      if (!/^[a-f0-9]{64}$/.test(digest)) throw Error('Expected a SHA-256 digest for the public atlas')
      // Only public atlas sites start directly in the workspace. The placeholder
      // is visible before the JS bundle arrives and replaced by React on mount.
      const loading = `<div id="root"><div role="status" style="position:fixed;inset:0;display:grid;place-content:center;justify-items:center;gap:14px;background:white;color:#42516a;font:14px system-ui,sans-serif">
        <style>@keyframes tri-boot-spin{to{transform:rotate(360deg)}}.tri-boot-ring{width:32px;height:32px;border:3px solid #e1eaff;border-top-color:#346ad0;border-radius:50%;animation:tri-boot-spin .85s linear infinite}@media(prefers-reduced-motion:reduce){.tri-boot-ring{animation:none}}</style>
        <span class="tri-boot-ring" aria-hidden="true"></span>正在加载 TriAI…
      </div></div>`
      return {
        html: html.replace('<div id="intro" hidden></div>', '').replace('<div id="root"></div>', loading),
        tags: [{tag:'meta', attrs:{name:'triai-atlas', content:digest}, injectTo:'head'}],
      }
    },
    generateBundle(_, bundle) {
      if (mode === 'sample') return
      const required = new Set(['loader','action-search-bar','ai-file-tree','ai-citations','ai-sources','ai-diff-review',
        'gradient-button','smooth-tab','morphic-navbar','liquid-glass-button','ai-chat','ai-message-queue','ai-suggestions','ai-context-meter',
        'wheel-picker','command-button','empty-state','helpful-rating','apple-activity-card','particle-button',
        'ai-connect','ai-tool-approval','ai-code-run','ai-schedule','ai-plan','ai-todo','notification-stack'])
      for (const chunk of Object.values(bundle)) {
        if (chunk.type !== 'chunk') continue
        for (const [id, info] of Object.entries(chunk.modules)) {
          const name = id.replaceAll('\\','/').split('/components/kokonutui/')[1]
          if (name?.endsWith('.tsx') && info.renderedLength > 0) required.delete(name.slice(0,-4))
        }
      }
      if (required.size) this.error('正式入口缺少 Kokonut UI 组件 ' + [...required].join(', '))
      for (const output of Object.values(bundle)) {
        if (output.type === 'chunk' && Object.keys(output.modules).some(
          id => mode !== 'web' && id.replaceAll('\\','/').includes('/src/browser-dev/') || /\/src\/(?:sample\.ts|SampleApp\.tsx|api\/fixture\.ts)$/.test(id.replaceAll('\\', '/'))
        )) this.error('样本数据不能打包到正式客户端')
      }
    },
  }],
}))
