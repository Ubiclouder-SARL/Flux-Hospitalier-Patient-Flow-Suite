import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// The dev server proxies everything the app calls on the backend, so the UI can be
// iterated on with `cargo run serve` running separately.
export default defineConfig({
  plugins: [react()],
  server: {
    port: 5173,
    proxy: {
      '/api': { target: 'http://127.0.0.1:8443', changeOrigin: true },
      '/health': { target: 'http://127.0.0.1:8443', changeOrigin: true },
      '/ws': { target: 'ws://127.0.0.1:8443', ws: true },
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    sourcemap: false,
  },
});
