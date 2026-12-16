import path from 'node:path'
import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

// Tauri loads the dev server from devUrl in ../app/tauri.conf.json, and the
// built files from dist/ in release builds. The backend is reached through
// Tauri commands and events, not HTTP, so there's no proxy.
export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      '@': path.resolve(import.meta.dirname, './src'),
    },
  },
  // Keep Rust errors visible in the `tauri dev` terminal.
  clearScreen: false,
  server: {
    port: 5173,
    // Tauri expects exactly this port; fail instead of picking another.
    strictPort: true,
  },
})
