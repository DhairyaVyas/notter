import { defineConfig } from 'vitest/config'

// Unit tests for the frontend (currently the editor module). The editor needs a
// DOM (ProseMirror, HTML parsing of inline <u> tags), so tests run in jsdom.
export default defineConfig({
  test: {
    environment: 'jsdom',
    include: ['src/**/*.test.ts'],
  },
})
