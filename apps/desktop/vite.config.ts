import { fileURLToPath } from 'node:url'
import tailwindcss from '@tailwindcss/vite'
import { defineConfig } from 'vite'

export default defineConfig(({ mode }) => ({
  resolve: { alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) } },
  base: './',
  server: { host: '127.0.0.1', strictPort: true },
  build: {
    manifest: true,
    outDir: mode === 'sample' ? 'node_modules/.cache/triai-sample' : 'dist',
  },
  plugins: [tailwindcss(), {
    name: 'exclude-sample-from-desktop',
    generateBundle(_, bundle) {
      if (mode === 'sample') return
      const required = new Set(['loader','action-search-bar','ai-file-tree','ai-citations','ai-sources','ai-diff-review'])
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
          id => /\/src\/(?:sample\.ts|SampleApp\.tsx|api\/fixture\.ts)$/.test(id.replaceAll('\\', '/'))
        )) this.error('样本数据不能打包到正式客户端')
      }
    },
  }],
}))
