import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig, type Plugin } from 'vite'

// Set by the Tauri CLI when developing on a phone (Android), so the phone can
// reach the dev server over the network.
const host = process.env.TAURI_DEV_HOST

/**
 * The emoji list (emojibase-data, its own file loaded the first time the
 * emoji picker opens) with only what the picker uses: no skin tone variants
 * or codes, about half the size.
 */
function slimEmojiData(): Plugin {
  return {
    name: 'notter-slim-emoji-data',
    enforce: 'pre',
    transform(code, id) {
      if (!id.split('?')[0].replace(/\\/g, '/').endsWith('/emojibase-data/en/compact.json')) return null
      const all = JSON.parse(code) as { label?: string; unicode?: string; tags?: string[]; group?: number }[]
      const slim = all
        .filter((e) => typeof e.group === 'number' && e.group !== 2)
        .map(({ label, unicode, tags, group }) => ({ label, unicode, tags, group }))
      return { code: JSON.stringify(slim), map: null }
    },
  }
}

// https://vite.dev/config/  ·  https://v2.tauri.app/start/frontend/vite/
export default defineConfig({
  plugins: [svelte(), slimEmojiData()],
  // Keep Rust errors visible in the terminal.
  clearScreen: false,
  server: {
    // Tauri expects this fixed port (see devUrl in src-tauri/tauri.conf.json).
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: 'ws', host, port: 1421 } : undefined,
    watch: {
      // Rust code is watched by Tauri, not Vite.
      ignored: ['**/src-tauri/**', '**/crates/**', '**/target/**'],
    },
  },
  envPrefix: ['VITE_', 'TAURI_ENV_*'],
  build: {
    sourcemap: !!process.env.TAURI_ENV_DEBUG,
  },
})
