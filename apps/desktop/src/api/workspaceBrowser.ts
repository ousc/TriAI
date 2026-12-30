// Both builds use the same workspace and HTTP contract. Standalone package
// readers and native clients must never issue browser workspace requests.
export const workspaceBrowser = (import.meta.env.DEV && import.meta.env.MODE === 'browser') ||
  (import.meta.env.MODE === 'web' && !!import.meta.env.VITE_TRIAI_PUBLIC_ATLAS)
