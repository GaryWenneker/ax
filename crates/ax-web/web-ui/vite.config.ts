import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react-swc';

export default defineConfig({
  plugins: [react()],
  build: {
    outDir: 'dist',
    assetsDir: 'assets',
    sourcemap: false,
    rollupOptions: {
      output: {
        manualChunks: undefined,
      },
    },
  },
  server: {
    proxy: {
      '/api': {
        // AX_VITE_API_TARGET lets the mocked e2e run point API calls a spec does not
        // mock at a closed port, so they fail instead of reaching a real ax web.
        target: process.env.AX_VITE_API_TARGET || 'http://localhost:7070',
        changeOrigin: true,
      },
    },
  },
});
