import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig } from 'vite'

// Set by the Tauri CLI when developing on a phone (Android), so the phone can
// reach the dev server over the network.
const host = process.env.TAURI_DEV_HOST

// https://vite.dev/config/  ·  https://v2.tauri.app/start/frontend/vite/
export default defineConfig({
  plugins: [svelte()],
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
