import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './kokonut.css'
import './style.css'
import './ui/layout/desktop.css'
import { diagnose } from './api/diagnostics'

// Vite replaces MODE at build time. The release graph has no fixture imports.
const entry = import.meta.env.MODE === 'sample'
  ? import('./SampleApp').then(module => module.SampleApp)
  : import('./App').then(module => module.DesktopApp)
const root = createRoot(document.getElementById('root')!, {
  // PageBoundary records a redacted diagnostic for caught errors.
  onCaughtError: () => {},
  onUncaughtError: error => { diagnose(error) },
  onRecoverableError: error => { diagnose(error) },
})
void entry.then(Entry => root.render(<StrictMode><Entry /></StrictMode>))
